use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use tokio::sync::RwLock;

pub use crate::prism::services::ServiceSnapshot;
use crate::prism::tunnel::{
    protocol::{self, ProxyStreamKind, RegisteredService},
    transport::{BoxedStream, TransportSession},
};

#[derive(Debug, thiserror::Error)]
pub enum ManagerError {
    #[error("service not found")]
    ServiceNotFound,
}

struct ClientConn {
    sess: Arc<dyn TransportSession>,
    services: HashMap<String, RegisteredService>,
    remote: String,
    started: Instant,
}

struct State {
    clients: HashMap<String, ClientConn>,
    client_sessions: HashMap<String, Arc<dyn TransportSession>>,
    primary: HashMap<String, String>,
}

impl State {
    /// Transfer each primary to the oldest remaining provider before inserting
    /// a replacement. The caller closes the detached session outside the lock.
    fn detach_provider(&mut self, id: &str) -> Option<Arc<dyn TransportSession>> {
        let old = self.clients.remove(id)?;
        for name in old.services.keys() {
            if self.primary.get(name).is_none_or(|owner| owner != id) {
                continue;
            }
            self.primary.remove(name);
            if let Some((next, _)) = self
                .clients
                .iter()
                .filter(|(_, client)| client.services.contains_key(name))
                .min_by_key(|(_, client)| client.started)
            {
                self.primary.insert(name.clone(), next.clone());
            }
        }
        Some(old.sess)
    }
}

pub struct Manager {
    id_seq: AtomicU64,
    state: RwLock<State>,
    changed: tokio::sync::watch::Sender<u64>,
}

impl std::fmt::Debug for Manager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Manager").finish_non_exhaustive()
    }
}

impl Manager {
    pub fn new() -> Self {
        let (tx, _rx) = tokio::sync::watch::channel(0u64);
        Self {
            id_seq: AtomicU64::new(1),
            state: RwLock::new(State {
                clients: HashMap::new(),
                client_sessions: HashMap::new(),
                primary: HashMap::new(),
            }),
            changed: tx,
        }
    }

    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }

    pub fn next_client_id(&self, prefix: &str) -> String {
        let p = if prefix.trim().is_empty() {
            "c"
        } else {
            prefix.trim()
        };
        let n = self.id_seq.fetch_add(1, Ordering::Relaxed);
        format!("{p}-{n}")
    }

    pub async fn register_client(
        &self,
        id: String,
        sess: Arc<dyn TransportSession>,
        services: Vec<RegisteredService>,
    ) -> anyhow::Result<()> {
        if id.trim().is_empty() {
            anyhow::bail!("tunnel: empty client id");
        }

        let mut cc = ClientConn {
            sess,
            services: HashMap::new(),
            remote: String::new(),
            started: Instant::now(),
        };
        if let Some(ra) = cc.sess.remote_addr() {
            cc.remote = ra.to_string();
        }
        for s in services {
            if let Some(ns) = s.normalize() {
                cc.services.insert(ns.name.clone(), ns);
            }
        }

        let mut st = self.state.write().await;
        let replaced = st.detach_provider(&id);

        // First writer wins for routing ownership.
        for name in cc.services.keys() {
            st.primary.entry(name.clone()).or_insert_with(|| id.clone());
        }

        st.clients.insert(id, cc);
        drop(st);
        self.bump_changed();
        if let Some(old) = replaced {
            old.close().await;
        }
        Ok(())
    }

    pub async fn unregister_client(&self, id: &str) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }

        let old = self.state.write().await.detach_provider(id);
        if let Some(old) = old {
            self.bump_changed();
            old.close().await;
        }
    }

    pub async fn register_client_session(
        &self,
        id: String,
        sess: Arc<dyn TransportSession>,
    ) -> anyhow::Result<()> {
        if id.trim().is_empty() {
            anyhow::bail!("tunnel: empty client id");
        }
        let old = self.state.write().await.client_sessions.insert(id, sess);
        if let Some(old) = old {
            old.close().await;
        }
        Ok(())
    }

    pub async fn unregister_client_session(&self, id: &str) {
        let id = id.trim();
        if id.is_empty() {
            return;
        }
        let old = self.state.write().await.client_sessions.remove(id);
        if let Some(sess) = old {
            sess.close().await;
        }
    }

    #[allow(dead_code)]
    pub async fn client_sessions_count(&self) -> usize {
        self.state.read().await.client_sessions.len()
    }

    pub async fn active_services(&self) -> Vec<RegisteredService> {
        let st = self.state.read().await;
        let mut out = Vec::new();
        for (name, cid) in &st.primary {
            if let Some(cc) = st.clients.get(cid) {
                if let Some(svc) = cc.services.get(name) {
                    out.push(svc.clone());
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub async fn snapshot_services(&self) -> Vec<ServiceSnapshot> {
        let st = self.state.read().await;
        let mut out = Vec::new();
        for (cid, cc) in &st.clients {
            for (name, svc) in &cc.services {
                out.push(ServiceSnapshot {
                    service: svc.clone(),
                    client_id: cid.clone(),
                    remote: cc.remote.clone(),
                    primary: st.primary.get(name).is_some_and(|v| v == cid),
                });
            }
        }
        out
    }

    #[allow(dead_code)]
    pub async fn has_service(&self, service: &str) -> bool {
        let st = self.state.read().await;
        st.primary.contains_key(service.trim())
    }

    #[allow(dead_code)]
    pub async fn dial_service_tcp(&self, service: &str) -> Result<BoxedStream, ManagerError> {
        let (st, _svc) = self
            .dial_service_tcp_inner_with_flags(None, service, 0)
            .await?;
        Ok(st)
    }

    pub async fn dial_service_tcp_with_meta(
        &self,
        service: &str,
    ) -> Result<(BoxedStream, RegisteredService), ManagerError> {
        self.dial_service_tcp_inner_with_flags(None, service, 0)
            .await
    }

    pub async fn dial_service_tcp_with_flags(
        &self,
        service: &str,
        flags: u8,
    ) -> Result<(BoxedStream, RegisteredService), ManagerError> {
        self.dial_service_tcp_inner_with_flags(None, service, flags)
            .await
    }

    #[allow(dead_code)]
    pub async fn dial_service_tcp_from_client(
        &self,
        client_id: &str,
        service: &str,
    ) -> Result<BoxedStream, ManagerError> {
        let (st, _svc) = self
            .dial_service_tcp_inner_with_flags(Some(client_id), service, 0)
            .await?;
        Ok(st)
    }

    #[allow(dead_code)]
    pub async fn dial_service_tcp_from_client_with_flags(
        &self,
        client_id: &str,
        service: &str,
        flags: u8,
    ) -> Result<(BoxedStream, RegisteredService), ManagerError> {
        self.dial_service_tcp_inner_with_flags(Some(client_id), service, flags)
            .await
    }

    #[allow(dead_code)]
    pub async fn dial_service_tcp_from_client_with_meta(
        &self,
        client_id: &str,
        service: &str,
    ) -> Result<(BoxedStream, RegisteredService), ManagerError> {
        self.dial_service_tcp_inner_with_flags(Some(client_id), service, 0)
            .await
    }

    pub async fn dial_service_udp(&self, service: &str) -> Result<BoxedStream, ManagerError> {
        self.dial_service_udp_inner(None, service).await
    }

    pub async fn dial_service_udp_from_client(
        &self,
        client_id: &str,
        service: &str,
    ) -> Result<BoxedStream, ManagerError> {
        self.dial_service_udp_inner(Some(client_id), service).await
    }

    async fn dial_service_tcp_inner_with_flags(
        &self,
        client_id: Option<&str>,
        service: &str,
        flags: u8,
    ) -> Result<(BoxedStream, RegisteredService), ManagerError> {
        let service = service.trim();
        if service.is_empty() {
            return Err(ManagerError::ServiceNotFound);
        }

        let (sess, svc): (Arc<dyn TransportSession>, RegisteredService) = {
            let st = self.state.read().await;
            let cid = if let Some(pinned) = client_id {
                pinned.trim().to_string()
            } else {
                st.primary
                    .get(service)
                    .cloned()
                    .ok_or(ManagerError::ServiceNotFound)?
            };

            let cc = st.clients.get(&cid).ok_or(ManagerError::ServiceNotFound)?;
            let svc = cc
                .services
                .get(service)
                .cloned()
                .ok_or(ManagerError::ServiceNotFound)?;
            (cc.sess.clone(), svc)
        };

        let mut effective_flags = flags;
        if svc.optimizer.as_ref().is_some_and(|to| to.enabled) {
            effective_flags |= protocol::FLAG_OPTIMIZER;
        }

        let mut st = sess
            .open_stream()
            .await
            .map_err(|_| ManagerError::ServiceNotFound)?;
        protocol::write_proxy_stream_header_with_flags(
            &mut st,
            ProxyStreamKind::Tcp,
            service,
            effective_flags,
        )
        .await
        .map_err(|_| ManagerError::ServiceNotFound)?;
        Ok((st, svc))
    }

    async fn dial_service_udp_inner(
        &self,
        client_id: Option<&str>,
        service: &str,
    ) -> Result<BoxedStream, ManagerError> {
        let service = service.trim();
        if service.is_empty() {
            return Err(ManagerError::ServiceNotFound);
        }

        let sess: Arc<dyn TransportSession> = {
            let st = self.state.read().await;
            let cid = if let Some(pinned) = client_id {
                pinned.trim().to_string()
            } else {
                st.primary
                    .get(service)
                    .cloned()
                    .ok_or(ManagerError::ServiceNotFound)?
            };

            let cc = st.clients.get(&cid).ok_or(ManagerError::ServiceNotFound)?;
            if !cc.services.contains_key(service) {
                return Err(ManagerError::ServiceNotFound);
            }
            cc.sess.clone()
        };

        let mut st = sess
            .open_stream()
            .await
            .map_err(|_| ManagerError::ServiceNotFound)?;
        protocol::write_proxy_stream_header(&mut st, ProxyStreamKind::Udp, service)
            .await
            .map_err(|_| ManagerError::ServiceNotFound)?;
        Ok(st)
    }

    fn bump_changed(&self) {
        // As with watch::send, no listeners means no recorded notification.
        if self.changed.receiver_count() != 0 {
            self.changed.send_modify(|seq| *seq = seq.wrapping_add(1));
        }
    }
}

#[cfg(test)]
mod tests;
