//! The primary player socket lives for the sidecar's lifetime. Extra loopback
//! addresses follow service indices in the live catalog. Binding them all up
//! front delays the first dial and can exhaust a desktop's file descriptors.
use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
};

use tokio::net::TcpListener;
use tokio_util::task::AbortOnDropHandle;

use super::{Client, ingress::Ingress, loopback_ip_for_service_index};
use crate::prism::net;

// Preserve the previous upper bound on sockets a remote catalog can open.
const MAX_LISTENERS: usize = 255 + 256;
type Listener = AbortOnDropHandle<()>;

pub(super) struct Listeners {
    bound: SocketAddr,
    ingress: Arc<Ingress>,
    primary: Vec<Listener>,
    aliases: BTreeMap<usize, Listener>,
}

impl Listeners {
    pub(super) async fn bind(client: &Client) -> anyhow::Result<Self> {
        let addr = net::normalize_bind_addr(&client.config.listen_addr);
        let socket = TcpListener::bind(&*addr).await?;
        let bound = socket.local_addr()?;
        let ingress = Ingress::new(client);
        let mut primary = vec![accept(&ingress, socket)];
        if bound.ip() != IpAddr::V6(Ipv6Addr::LOCALHOST)
            && let Ok(socket) = TcpListener::bind((Ipv6Addr::LOCALHOST, bound.port())).await
        {
            primary.push(accept(&ingress, socket));
        }
        Ok(Self {
            bound,
            ingress,
            primary,
            aliases: BTreeMap::new(),
        })
    }

    pub(super) fn port(&self) -> u16 {
        self.bound.port()
    }

    /// Return indices without a local listener, so the UI does not offer
    /// another application's address for copying when a port is occupied.
    pub(super) async fn sync(&mut self, count: usize) -> Vec<usize> {
        if self.bound.ip() == IpAddr::V4(Ipv4Addr::UNSPECIFIED) {
            return Vec::new();
        }
        for (_, handle) in self.aliases.split_off(&count) {
            handle.abort();
            let _ = handle.await;
        }
        let mut missing = Vec::new();
        for index in 0..count {
            if self.aliases.contains_key(&index) {
                continue;
            }
            let Some(ip) = loopback_ip_for_service_index(index) else {
                missing.push(index);
                continue;
            };
            if self.bound.ip() == IpAddr::V4(ip) {
                continue;
            }
            if index >= MAX_LISTENERS {
                missing.push(index);
                continue;
            }
            match TcpListener::bind((ip, self.port())).await {
                Ok(socket) => {
                    self.aliases.insert(index, accept(&self.ingress, socket));
                }
                Err(err) => {
                    tracing::warn!(%ip, port = self.port(), %err, "service loopback address unavailable");
                    missing.push(index);
                }
            }
            // A task binding a large catalog must still observe cancellation.
            if index % 16 == 15 {
                tokio::task::yield_now().await;
            }
        }
        missing
    }

    pub(super) async fn close(self) {
        let handles = self.primary.into_iter().chain(self.aliases.into_values());
        for handle in handles {
            handle.abort();
            let _ = handle.await;
        }
    }
}

fn accept(ingress: &Arc<Ingress>, listener: TcpListener) -> Listener {
    AbortOnDropHandle::new(tokio::spawn(ingress.clone().listen(listener)))
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use crate::prism::{config::TunnelClientConfig, tunnel::protocol::RegisteredService};

    #[tokio::test]
    async fn catalog_opens_and_releases_only_its_own_loopback_sockets() {
        let client = Client::new(TunnelClientConfig {
            server_addr: "127.0.0.1:7000".into(),
            transport: "tcp".into(),
            auth_token: String::new(),
            listen_addr: "127.0.0.1:0".into(),
            fake_lan_broadcast: false,
            motd_prefix: String::new(),
            middleware: None,
            optimizer: None,
            websocket: None,
            doh_servers: vec![],
        })
        .unwrap();
        let mut listeners = Listeners::bind(&client).await.unwrap();
        let mut changes = client.subscribe_status();
        let port = listeners.port();
        let catalog = |count: usize| {
            (0..count)
                .map(|i| RegisteredService {
                    name: format!("service-{i}"),
                    proto: "tcp".into(),
                    local_addr: "localhost:25565".into(),
                    ..Default::default()
                })
                .collect()
        };
        let alias = |i| (loopback_ip_for_service_index(i).unwrap(), port);
        let occupied = TcpListener::bind(alias(1)).await.unwrap();
        // A conflicting port must neither suppress subsequent addresses nor
        // shift the index used for the third service.
        client
            .publish_catalog(&mut listeners, catalog(3), None)
            .await;
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        assert_eq!(client.status().await.unavailable_addresses, vec![1]);
        assert!(TcpListener::bind(alias(2)).await.is_err());
        assert!(TcpListener::bind(alias(3)).await.is_ok());
        drop(occupied);
        client
            .publish_catalog(&mut listeners, catalog(3), None)
            .await;
        assert!(changes.has_changed().unwrap());
        assert!(client.status().await.unavailable_addresses.is_empty());
        assert!(TcpListener::bind(alias(1)).await.is_err());
        client
            .publish_catalog(&mut listeners, catalog(1), None)
            .await;
        assert!(TcpListener::bind(alias(1)).await.is_ok());
        assert!(TcpListener::bind(alias(2)).await.is_ok());
        assert!(TcpListener::bind(alias(0)).await.is_err());
        listeners.close().await;
        assert!(TcpListener::bind(alias(0)).await.is_ok());
    }
}
