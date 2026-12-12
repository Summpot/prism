//! One registered sidecar shares identity changes between control, the
//! advertised catalog and new service streams.

use std::sync::Arc;

use tokio::sync::{Mutex, watch};

use super::{LOG_TARGET, access::AccessPolicy};
use crate::prism::auth::AuthIdentity;
use crate::prism::control::{self, ControlHandler};
use crate::prism::tunnel::{
    manager::Manager,
    protocol,
    transport::{BoxedStream, TransportSession},
};

struct Sidecar {
    services: Arc<Manager>,
    access: AccessPolicy,
    identity: Arc<Mutex<Option<AuthIdentity>>>,
    changed: watch::Sender<u64>,
    control: Option<Arc<dyn ControlHandler>>,
}

pub(super) async fn serve(
    transport: &dyn TransportSession,
    registration: BoxedStream,
    services: Arc<Manager>,
    access: AccessPolicy,
    identity: Option<AuthIdentity>,
    control: Option<Arc<dyn ControlHandler>>,
) {
    let (changed, updates) = watch::channel(0);
    let sidecar = Arc::new(Sidecar {
        services,
        access,
        identity: Arc::new(Mutex::new(identity)),
        changed,
        control,
    });

    // Losing the catalog writer alone never closed the other streams. Ending
    // the accept loop or cancelling this session must release a blocked write.
    let incoming = sidecar.accept(transport);
    tokio::pin!(incoming);
    tokio::select! {
        _ = &mut incoming => {}
        _ = sidecar.publish(registration, updates) => incoming.await,
    }
}

impl Sidecar {
    async fn publish(&self, mut stream: BoxedStream, mut updates: watch::Receiver<u64>) {
        let mut catalog = self.services.subscribe();
        loop {
            let identity = self.identity.lock().await.clone();
            let visible = self.access.catalog(&self.services, identity.as_ref()).await;
            if protocol::write_service_catalog(&mut stream, &visible)
                .await
                .is_err()
            {
                return;
            }
            let changed = tokio::select! {
                result = catalog.changed() => result,
                result = updates.changed() => result,
            };
            if changed.is_err() {
                return;
            }
        }
    }

    async fn accept(self: &Arc<Self>, transport: &dyn TransportSession) {
        while let Ok(stream) = transport.accept_stream().await {
            let sidecar = self.clone();
            tokio::spawn(async move {
                if let Err(err) = sidecar.relay(stream).await {
                    tracing::debug!(target: LOG_TARGET, err=%err, "tunnel: client stream relay ended");
                }
            });
        }
    }

    async fn relay(&self, mut stream: BoxedStream) -> anyhow::Result<()> {
        let (kind, service, flags) =
            protocol::read_proxy_stream_header_with_flags(&mut stream).await?;

        if service == protocol::CONTROL_SERVICE_NAME {
            // Sign-in is available before authentication. The channel checks
            // the identity and permissions for each management request.
            if let Some(handler) = &self.control {
                if let Err(err) = control::serve_with_shared_identity(
                    stream,
                    handler.clone(),
                    self.identity.clone(),
                    Some(self.changed.clone()),
                )
                .await
                {
                    tracing::debug!(target: LOG_TARGET, err=%err, "tunnel: $control control channel ended");
                }
            } else {
                tracing::warn!(target: LOG_TARGET, "tunnel: $control stream requested but control handler is not configured");
            }
            return Ok(());
        }

        if !self.access.can_dial(&self.identity, &service).await {
            return Ok(());
        }
        let mut upstream = match kind {
            protocol::ProxyStreamKind::Tcp => {
                self.services
                    .dial_service_tcp_with_flags(&service, flags)
                    .await?
                    .0
            }
            protocol::ProxyStreamKind::Udp => self.services.dial_service_udp(&service).await?,
        };
        let _ = tokio::io::copy_bidirectional(&mut stream, &mut upstream).await;
        Ok(())
    }
}
