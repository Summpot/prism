//! A single embedded node per application. Each virtual TCP stream carries
//! the same Yamux session and Prism handshake as the TCP transport.

use std::{
    fmt,
    io::{ErrorKind, Write},
    net::{Ipv6Addr, SocketAddr, SocketAddrV6},
    path::Path,
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use tokio_yamux::session::SessionType;
use yggdrasil_tcp::{Address, Network, NodeConfig, TcpListener, TcpStream};

use super::{
    Transport, TransportDialOptions, TransportListenOptions, TransportListener, TransportSession,
    yamux::YamuxSession,
};
use crate::prism::config::YggdrasilConfig;

#[cfg(test)]
mod tests;

pub struct YggdrasilNetwork(Network);

impl fmt::Debug for YggdrasilNetwork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("YggdrasilNetwork")
            .field(&self.address())
            .finish()
    }
}

impl YggdrasilNetwork {
    pub async fn start(config: &YggdrasilConfig, workdir: &Path) -> Result<Arc<Self>> {
        config.validate()?;
        let key = config
            .private_key_path
            .as_deref()
            .unwrap_or(Path::new("yggdrasil.key"));
        let key = workdir.join(key);
        let mut node = tokio::task::spawn_blocking(move || {
            identity(&key).with_context(|| format!("load Yggdrasil identity {}", key.display()))
        })
        .await??;
        node.peers.clone_from(&config.peers);
        node.listen.clone_from(&config.listen);
        node.allowed_public_keys
            .clone_from(&config.allowed_public_keys);
        node.group_password.clone_from(&config.group_password);
        node.node_info_privacy = true;
        let network = Network::start(&node)
            .await
            .context("start Yggdrasil node")?;
        Ok(Arc::new(Self(network)))
    }

    /// Measure reachability using the same stack as a live tunnel.
    pub async fn probe(&self, addr: SocketAddr) -> Result<()> {
        self.0.connect(addr).await?;
        Ok(())
    }

    pub fn address(&self) -> Ipv6Addr {
        self.0.address()
    }
}

// Publish a complete key atomically, even when two processes start together.
// Never replace a pre-existing identity, including one we cannot parse.
fn identity(path: &Path) -> Result<NodeConfig> {
    let mut node = NodeConfig::generate();
    if !path.try_exists()? {
        let dir = path.parent().context("invalid private_key_path")?;
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(node.private_key_pem()?.as_bytes())?;
        file.as_file().sync_all()?;
        match file.persist_noclobber(path) {
            Ok(_) => return Ok(node),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.error.into()),
        }
    }
    node.load_private_key(path)?;
    Ok(node)
}

/// Resolve explicit overlay targets before normal DNS or transport fallback.
/// An explicit scheme must agree with a forced transport.
pub fn target(server_addr: &str, transport: &str) -> Result<Option<SocketAddrV6>> {
    let raw = server_addr.trim();
    let parts = raw.split_once("://");
    let transport = transport.trim();
    let selected = transport.eq_ignore_ascii_case("yggdrasil");
    let prefixed = parts.is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("yggdrasil"));
    if !selected && !prefixed {
        return Ok(None);
    }
    ensure!(
        (parts.is_none() || prefixed)
            && (transport.is_empty() || transport.eq_ignore_ascii_case("auto") || selected),
        "Yggdrasil server_addr scheme conflicts with transport"
    );
    let addr = parts.map_or(raw, |(_, addr)| addr);
    let peer: SocketAddrV6 = addr
        .parse()
        .context("expected Yggdrasil server_addr [IPv6]:port")?;
    ensure!(
        Address::from_bytes(peer.ip().octets()).is_valid()
            && peer.port() != 0
            && !addr.contains('%'),
        "expected a Yggdrasil node address and a nonzero port"
    );
    Ok(Some(peer))
}

pub(crate) fn validate_dial(
    server_addr: &str,
    transport: &str,
    network: Option<&YggdrasilNetwork>,
) -> Result<()> {
    if let Some(peer) = target(server_addr, transport)? {
        let network = network.context("yggdrasil requires [tunnel.yggdrasil]")?;
        ensure!(
            *peer.ip() != network.address(),
            "cannot dial the local Yggdrasil node"
        );
    }
    Ok(())
}

fn bind_port(addr: &str, local: Ipv6Addr) -> Result<u16> {
    let addr = addr.trim();
    if let Some(port) = addr.strip_prefix(':') {
        ensure!(
            port.bytes().all(|b| b.is_ascii_digit()),
            "expected Yggdrasil listen_addr :port"
        );
        return port.parse().context("expected Yggdrasil listen_addr :port");
    }
    let bind: SocketAddrV6 = addr
        .parse()
        .context("expected Yggdrasil listen_addr :port or [IPv6]:port")?;
    ensure!(
        (bind.ip().is_unspecified() || *bind.ip() == local) && !addr.contains('%'),
        "Yggdrasil can only listen on its own address [{local}]"
    );
    Ok(bind.port())
}

pub struct YggdrasilTransport;

#[async_trait]
impl Transport for YggdrasilTransport {
    fn name(&self) -> &'static str {
        "yggdrasil"
    }

    async fn listen(
        &self,
        addr: &str,
        opts: TransportListenOptions,
    ) -> Result<Box<dyn TransportListener>> {
        let network = opts
            .yggdrasil
            .context("yggdrasil requires [tunnel.yggdrasil]")?;
        let listener = network.0.listen(bind_port(addr, network.address())?)?;
        Ok(Box::new(Listener { listener, network }))
    }

    async fn dial(
        &self,
        addr: &str,
        opts: TransportDialOptions,
    ) -> Result<Arc<dyn TransportSession>> {
        let network = opts
            .yggdrasil
            .context("yggdrasil requires [tunnel.yggdrasil]")?;
        let stream = network.0.connect(addr.parse()?).await?;
        Ok(session(stream, SessionType::Client, network))
    }
}

struct Listener {
    listener: TcpListener,
    network: Arc<YggdrasilNetwork>,
}

#[async_trait]
impl TransportListener for Listener {
    async fn accept(&self) -> Result<Arc<dyn TransportSession>> {
        let stream = self.listener.accept().await?;
        Ok(session(stream, SessionType::Server, self.network.clone()))
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        Some(self.listener.local_addr())
    }

    async fn close(&self) -> Result<()> {
        self.listener.close();
        Ok(())
    }
}

fn session(
    stream: TcpStream,
    role: SessionType,
    network: Arc<YggdrasilNetwork>,
) -> Arc<dyn TransportSession> {
    let remote = Some(stream.peer_addr());
    let local = Some(stream.local_addr());
    Arc::new(YamuxSession::start_owned(
        stream, role, remote, local, network,
    ))
}
