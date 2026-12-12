use crate::prism::shutdown::wait_for_shutdown;
use std::sync::Arc;

use tokio::io::AsyncWriteExt;

use crate::prism::auth::AuthManager;
use crate::prism::control::ControlHandler;
use crate::prism::tunnel::{
    manager::Manager,
    protocol,
    transport::{BoxedStream, TransportListenOptions, TransportSession, transport_by_name},
};

mod access;
mod sidecar;
use access::Admission;

const LOG_TARGET: &str = module_path!();

#[derive(Debug, Clone, Default)]
pub struct QuicServerOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebSocketServerOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebTransportServerOptions {
    pub cert_file: String,
    pub key_file: String,
}

#[derive(Clone)]
pub struct ServerOptions {
    pub listen_addr: String,
    pub transport: String,
    pub auth_token: String,
    pub allow_unauthenticated: bool,
    pub quic: QuicServerOptions,
    pub websocket: WebSocketServerOptions,
    pub webtransport: WebTransportServerOptions,
    pub manager: Arc<Manager>,
    pub auth_manager: Option<Arc<crate::prism::auth::AuthManager>>,
    pub control: Option<Arc<dyn ControlHandler>>,
}

pub struct Server {
    opts: ServerOptions,
}

impl Server {
    pub fn new(opts: ServerOptions) -> anyhow::Result<Self> {
        Ok(Self { opts })
    }

    #[allow(dead_code)]
    pub fn manager(&self) -> Arc<Manager> {
        self.opts.manager.clone()
    }

    pub async fn listen_and_serve(
        &self,
        ctx: tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let tr = transport_by_name(&self.opts.transport)?;

        let ln = tr
            .listen(
                &self.opts.listen_addr,
                TransportListenOptions {
                    quic: crate::prism::tunnel::transport::QuicListenOptions {
                        cert_file: self.opts.quic.cert_file.clone(),
                        key_file: self.opts.quic.key_file.clone(),
                        next_protos: vec![],
                    },
                    websocket: crate::prism::tunnel::transport::WebSocketListenOptions {
                        cert_file: self.opts.websocket.cert_file.clone(),
                        key_file: self.opts.websocket.key_file.clone(),
                    },
                    webtransport: crate::prism::tunnel::transport::WebTransportListenOptions {
                        cert_file: self.opts.webtransport.cert_file.clone(),
                        key_file: self.opts.webtransport.key_file.clone(),
                    },
                },
            )
            .await?;

        tracing::info!(
            addr = %self.opts.listen_addr,
            transport = %tr.name(),
            "tunnel: listening"
        );

        let mut shutdown = ctx.clone();
        let conn_semaphore = Arc::new(tokio::sync::Semaphore::new(1024));
        loop {
            tokio::select! {
                _ = wait_for_shutdown(&mut shutdown) => break,
                sess = ln.accept() => {
                    let sess = sess?;
                    let Ok(permit) = conn_semaphore.clone().try_acquire_owned() else {
                        tracing::warn!("tunnel: max concurrent sessions (1024) reached, rejecting new session");
                        let _ = sess.close().await;
                        continue;
                    };
                    let mgr = self.opts.manager.clone();
                    let token = self.opts.auth_token.clone();
                    let auth_mgr = self.opts.auth_manager.clone();
                    let control = self.opts.control.clone();
                    let allow_unauth = self.opts.allow_unauthenticated;
                    tokio::spawn(async move {
                        let _permit = permit;
                        if let Err(err) = handle_session(mgr, sess, token, auth_mgr, control, allow_unauth).await {
                            tracing::warn!(err=%err, "tunnel: session ended with error");
                        }
                    });
                }
            }
        }

        ln.close().await?;
        Ok(())
    }
}

async fn receive_registration(
    session: &dyn TransportSession,
) -> anyhow::Result<(BoxedStream, protocol::RegisterRequest)> {
    // Each phase has its own deadline.
    const REGISTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
    let mut stream = tokio::time::timeout(REGISTER_TIMEOUT, session.accept_stream())
        .await
        .map_err(|_| anyhow::anyhow!("tunnel: register stream accept timeout"))??;
    let request = tokio::time::timeout(REGISTER_TIMEOUT, protocol::read_register_request(&mut stream))
        .await
        .map_err(|_| anyhow::anyhow!("tunnel: register request read timeout"))??;
    Ok((stream, request))
}

async fn handle_session(
    mgr: Arc<Manager>,
    sess: Arc<dyn TransportSession>,
    auth_token: String,
    auth_mgr: Option<Arc<AuthManager>>,
    control: Option<Arc<dyn ControlHandler>>,
    allow_unauthenticated: bool,
) -> anyhow::Result<()> {
    let remote = sess
        .remote_addr()
        .map(|a| a.to_string())
        .unwrap_or_default();

    let (reg, req) = match receive_registration(sess.as_ref()).await {
        Ok(registration) => registration,
        Err(err) => {
            // The manager only owns sessions after registration. Dropping the
            // last handle here can leave the transport driver running.
            sess.close().await;
            return Err(err);
        }
    };

    let admission = access::admit(req, auth_token, auth_mgr, allow_unauthenticated).await;
    let (access, identity) = match admission {
        Admission::Sidecar(access, identity) => (access, identity),
        Admission::Rejected(message) => {
            tracing::warn!(connector=%remote, "{message}");
            sess.close().await;
            return Ok(());
        }
        Admission::Connector(services) => {
            let cid = mgr.next_client_id("c");
            mgr.register_client(cid.clone(), sess.clone(), services)
                .await?;
            tracing::info!(cid=%cid, client=%remote, "tunnel: connector connected");

            // Hold an accept loop to detect disconnects and close unexpected streams.
            while let Ok(mut st) = sess.accept_stream().await {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(1), st.shutdown()).await;
            }

            mgr.unregister_client(&cid).await;
            tracing::info!(cid=%cid, client=%remote, "tunnel: connector disconnected");
            return Ok(());
        }
    };

    let cid = mgr.next_client_id("cs");
    mgr.register_client_session(cid.clone(), sess.clone())
        .await?;
    tracing::info!(
        cid = %cid,
        client = %remote,
        user = ?identity.as_ref().map(|i| &i.username),
        "tunnel: client sidecar connected"
    );

    sidecar::serve(sess.as_ref(), reg, mgr.clone(), access, identity, control).await;
    mgr.unregister_client_session(&cid).await;
    tracing::info!(cid=%cid, client=%remote, "tunnel: client sidecar disconnected");

    Ok(())
}

#[cfg(test)]
mod tests;
