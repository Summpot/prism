//! Local player listeners share one ingress configuration. Only the tunnel
//! connection snapshot changes while the client is running.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{RwLock, watch},
    task::JoinSet,
};

use super::{Client, ConnectionState, LOG_TARGET, match_target_service};
use crate::prism::{
    config::OptimizerClientConfig,
    middleware::{HandshakeResult, PollResult, WasmProtocolSession},
    net,
    shutdown::wait_for_shutdown,
    tunnel::{
        optimizer::{self, SharedOptimizerStats},
        protocol::{self, FLAG_OPTIMIZER, FLAG_RAW, ProxyStreamKind},
    },
};

struct Ingress {
    connection: Arc<RwLock<ConnectionState>>,
    wasm_engine: wasmtime::Engine,
    wasm_module: Option<Arc<wasmtime::Module>>,
    middleware: Option<String>,
    optimizer: Option<OptimizerClientConfig>,
    optimizer_stats: SharedOptimizerStats,
}

pub(super) fn start(
    client: &Client,
    listeners: Vec<TcpListener>,
    shutdown: &watch::Receiver<bool>,
) -> JoinSet<()> {
    let ingress = Arc::new(Ingress {
        connection: client.connection.clone(),
        wasm_engine: client.wasm_engine.clone(),
        wasm_module: client.wasm_module.clone(),
        middleware: client.config.middleware.clone(),
        optimizer: client.config.optimizer.clone(),
        optimizer_stats: client.optimizer_stats.clone(),
    });
    let mut tasks = JoinSet::new();
    for listener in listeners {
        tasks.spawn(ingress.clone().listen(listener, shutdown.clone()));
    }
    tasks
}

impl Ingress {
    async fn listen(self: Arc<Self>, listener: TcpListener, mut shutdown: watch::Receiver<bool>) {
        loop {
            let accepted = tokio::select! {
                _ = wait_for_shutdown(&mut shutdown) => break,
                result = listener.accept() => result,
            };
            match accepted {
                Ok((socket, peer)) => {
                    let ingress = self.clone();
                    tokio::spawn(async move {
                        if let Err(err) = ingress.handle(socket, peer).await {
                            tracing::warn!(target: LOG_TARGET, peer = %peer, err = %err, "tunnel client: player connection error");
                        }
                    });
                }
                Err(err) => {
                    tracing::warn!(target: LOG_TARGET, err = %err, "tunnel client: accept error");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }

    async fn handshake(
        &self,
        player_socket: &mut TcpStream,
    ) -> anyhow::Result<(Option<String>, Vec<u8>)> {
        let Some(module) = &self.wasm_module else {
            return Ok((None, Vec::new()));
        };
        let mut session = WasmProtocolSession::new(&self.wasm_engine, module)?;
        let mut buf = Vec::new();
        let mut temp = [0u8; 4096];

        loop {
            let n = tokio::time::timeout(Duration::from_secs(5), player_socket.read(&mut temp))
                .await
                .map_err(|_| anyhow::anyhow!("timeout waiting for player handshake"))??;

            if n == 0 {
                anyhow::bail!("player disconnected before handshake");
            }
            buf.extend_from_slice(&temp[..n]);

            match session.poll(&buf)? {
                PollResult::Handshake(HandshakeResult::NeedMoreData) => {
                    if buf.len() > 64 * 1024 {
                        anyhow::bail!("handshake packet exceeded 64KB");
                    }
                    continue;
                }
                PollResult::Handshake(HandshakeResult::RouteMatch { host, rewrite }) => {
                    let initial = rewrite.unwrap_or(buf);
                    return Ok((host, initial));
                }
                PollResult::Handshake(HandshakeResult::NoMatch) => {
                    anyhow::bail!("handshake did not match protocol");
                }
                PollResult::Stream(_) => {
                    anyhow::bail!("unexpected stream state during handshake");
                }
            }
        }
    }

    async fn handle(
        &self,
        mut player_socket: TcpStream,
        peer_addr: SocketAddr,
    ) -> anyhow::Result<()> {
        net::set_nodelay(&player_socket);
        tracing::info!(target: LOG_TARGET, peer = %peer_addr, "Incoming player connection from {peer_addr}");

        let (host, initial_bytes) = self.handshake(&mut player_socket).await?;
        let local_ip = player_socket.local_addr().ok().map(|a| a.ip().to_string());
        let (target_service, session) = {
            let state = self.connection.read().await;
            let matched = host
                .as_deref()
                .and_then(|name| match_target_service(&state.services, Some(name)))
                .or_else(|| match_target_service(&state.services, local_ip.as_deref()));
            let Some(service) = matched else {
                if self.wasm_module.is_some() {
                    anyhow::bail!(
                        "no matching service found for host: {:?} (local: {:?})",
                        host,
                        local_ip
                    );
                }
                anyhow::bail!("no active services available to route player");
            };
            (service, state.session())
        };

        tracing::info!(target: LOG_TARGET,
            peer = %peer_addr,
            service = %target_service.name,
            "Player {peer_addr} routed to service '{}'",
            target_service.name
        );

        let Some(sess) = session else {
            anyhow::bail!("tunnel client is not currently connected to server");
        };

        let mut prpx_stream = sess.open_stream().await?;

        let use_optimizer = self.optimizer.as_ref().is_some_and(|t| t.enabled)
            || target_service.optimizer.as_ref().is_some_and(|t| t.enabled);

        let flags = if use_optimizer {
            FLAG_OPTIMIZER
        } else {
            FLAG_RAW
        };

        protocol::write_proxy_stream_header_with_flags(
            &mut prpx_stream,
            ProxyStreamKind::Tcp,
            &target_service.name,
            flags,
        )
        .await?;

        tracing::debug!(target: LOG_TARGET,
            peer = %peer_addr,
            service = %target_service.name,
            optimizer = use_optimizer,
            "tunnel client: bridged to PRPX stream"
        );

        if use_optimizer {
            net::set_nodelay(&player_socket);
            let mut opt_cfg = target_service
                .optimizer
                .as_ref()
                .map(optimizer::OptimizerConfig::from)
                .unwrap_or_else(|| {
                    self.optimizer
                        .as_ref()
                        .map(optimizer::OptimizerConfig::from)
                        .unwrap_or(optimizer::OptimizerConfig {
                            enabled: true,
                            ..Default::default()
                        })
                });
            opt_cfg.enabled = true;
            if let Some(client_opt) = self.optimizer.as_ref() {
                if let Some(w) = client_opt.zstd_window_log {
                    opt_cfg.zstd_window_log = w;
                    opt_cfg.zstd_window_log_downlink = w;
                }
                if let Some(ref path) = client_opt.zstd_dictionary {
                    opt_cfg.dictionary = optimizer::resolve_dictionary(Some(path), "");
                }
            }
            let mw_name = self
                .middleware
                .clone()
                .or_else(|| target_service.middleware.clone());
            return optimizer::pipeline::run_player_facing(
                prpx_stream,
                player_socket,
                opt_cfg,
                mw_name,
                None,
                vec![self.optimizer_stats.clone()],
                initial_bytes,
                Duration::ZERO,
                target_service.name.clone(),
                optimizer::pipeline::ParamsRole::Opener,
            )
            .await;
        } else {
            if !initial_bytes.is_empty() {
                prpx_stream.write_all(&initial_bytes).await?;
            }
            let _ = tokio::io::copy_bidirectional(&mut player_socket, &mut prpx_stream).await;
        }

        Ok(())
    }
}
