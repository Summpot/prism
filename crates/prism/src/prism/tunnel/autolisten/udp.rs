//! UDP flows stay pinned to the provider selected by auto-listen.

use std::{
    collections::{HashMap, hash_map::Entry},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Context;
use tokio::{io::AsyncWriteExt, net::UdpSocket, sync::watch};

use super::{DesiredSvc, LOG_TARGET};
use crate::prism::{
    net,
    shutdown::wait_for_shutdown,
    tunnel::{datagram, manager::Manager, protocol, transport::BoxedStream},
};

pub(super) const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

struct UdpFlow {
    writer: tokio::io::WriteHalf<BoxedStream>,
    reader: tokio::task::JoinHandle<()>,
    last: Instant,
}

impl UdpFlow {
    fn start(
        stream: BoxedStream,
        socket: Arc<UdpSocket>,
        peer: SocketAddr,
        svc: &DesiredSvc,
    ) -> Self {
        let (mut input, writer) = tokio::io::split(stream);
        let name = svc.name.clone();
        let cid = svc.client_id.clone();
        let reader = tokio::spawn(async move {
            let mut buf = vec![0; 64 * 1024];
            let result: anyhow::Result<()> = async {
                while let Some(n) = datagram::read_resizable(&mut input, &mut buf).await? {
                    socket.send_to(&buf[..n], peer).await?;
                }
                Ok(())
            }
            .await;
            if let Err(err) = result {
                tracing::debug!(target: LOG_TARGET, service=%name, cid=%cid, peer=%peer, err=%err, "tunnel: auto-listen udp flow ended");
            }
        });

        tracing::debug!(target: LOG_TARGET, service=%svc.name, cid=%svc.client_id, peer=%peer, "tunnel: auto-listen udp flow created");
        Self {
            writer,
            reader,
            last: Instant::now(),
        }
    }
}

impl Drop for UdpFlow {
    fn drop(&mut self) {
        // Reconciliation can abort the listener before its loop returns.
        self.reader.abort();
    }
}

pub(super) async fn run(
    mgr: Arc<Manager>,
    svc: DesiredSvc,
    idle: Duration,
    stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let sock = UdpSocket::bind(&svc.addr)
        .await
        .with_context(|| format!("tunnel: auto-listen udp bind {}", svc.addr))?;
    let local = sock.local_addr().ok();
    tracing::info!(target: LOG_TARGET, service=%svc.name, cid=%svc.client_id, bind=%svc.addr, local=?local, "tunnel: auto-listen udp ready");
    serve_bound(mgr, svc, sock, idle, stop).await
}

async fn serve_bound(
    mgr: Arc<Manager>,
    svc: DesiredSvc,
    sock: UdpSocket,
    idle: Duration,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let sock = Arc::new(sock);
    let idle = if idle.is_zero() {
        DEFAULT_IDLE_TIMEOUT
    } else {
        idle
    };
    let mut flows = HashMap::<SocketAddr, UdpFlow>::new();
    let mut buf = vec![0; 64 * 1024];
    let mut tick = tokio::time::interval(Duration::from_secs(5));

    loop {
        let (n, peer) = tokio::select! {
            _ = wait_for_shutdown(&mut stop) => break,
            _ = tick.tick() => {
                let now = Instant::now();
                flows.retain(|_, flow| now.duration_since(flow.last) <= idle);
                continue;
            }
            result = sock.recv_from(&mut buf) => result?,
        };
        if n > protocol::MAX_DATAGRAM_BYTES as usize {
            continue;
        }

        let Some(entry) = net::udp_peer_entry(&mut flows, peer) else {
            tracing::warn!(target: LOG_TARGET, peer = %peer, "tunnel: auto-listen max udp flows reached, dropping datagram");
            continue;
        };
        let flow = match entry {
            Entry::Occupied(flow) => flow.into_mut(),
            Entry::Vacant(slot) => {
                let stream = mgr
                    .dial_service_udp_from_client(&svc.client_id, &svc.name)
                    .await
                    .map_err(|_| anyhow::anyhow!("tunnel: service not found"))?;
                slot.insert(UdpFlow::start(stream, sock.clone(), peer, &svc))
            }
        };
        flow.last = Instant::now();
        datagram::write(&mut flow.writer, &buf[..n]).await?;
        flow.writer.flush().await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::tunnel::transport::testing::outgoing_session;
    use tokio::io::AsyncReadExt;

    #[tokio::test]
    async fn pinned_udp_flows_end_even_when_reconciliation_aborts_the_listener() {
        let mgr = Arc::new(Manager::new());
        let service = protocol::RegisteredService {
            name: "game".into(),
            proto: "udp".into(),
            ..Default::default()
        };
        let (primary, mut primary_rx) = outgoing_session(1, 4096);
        let (chosen, mut chosen_rx) = outgoing_session(1, 4096);
        mgr.register_client("primary".into(), primary, vec![service.clone()])
            .await
            .unwrap();
        mgr.register_client("chosen".into(), chosen, vec![service])
            .await
            .unwrap();

        let listener = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let svc = DesiredSvc {
            client_id: "chosen".into(),
            name: "game".into(),
            proto: "udp".into(),
            addr: addr.to_string(),
        };
        let (_stop, rx) = watch::channel(false);
        let task = tokio::spawn(serve_bound(mgr, svc, listener, Duration::ZERO, rx));
        let player = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            player.send_to(b"ping", addr).await.unwrap();
            let mut stream = chosen_rx.recv().await.unwrap();
            assert!(primary_rx.try_recv().is_err());
            let (kind, name) = protocol::read_proxy_stream_header(&mut stream)
                .await
                .unwrap();
            assert_eq!(kind, protocol::ProxyStreamKind::Udp);
            assert_eq!(name, "game");
            let mut packets = datagram::DatagramConn::new(stream);
            let mut buf = [0; 16];
            let n = packets.read_datagram(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"ping");
            packets.write_datagram(b"pong").await.unwrap();
            let n = player.recv(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"pong");

            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
            assert_eq!(packets.into_inner().read(&mut buf).await.unwrap(), 0);
            UdpSocket::bind(addr)
                .await
                .expect("reader retained the listener socket");
        })
        .await
        .expect("pinned flow stalled or its reader outlived the listener");
    }
}
