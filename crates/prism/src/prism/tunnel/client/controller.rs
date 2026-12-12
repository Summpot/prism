//! Sidecar lifetime, status and in-band calls for a terminal client.

use std::{
    future::Future,
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use tokio::sync::{Mutex, MutexGuard, RwLock};

use super::{Client, ClientLogEntry, ClientStatusSnapshot, LOG_TARGET};
use crate::prism::config::TunnelClientConfig;
use crate::prism::control::{self, ControlMethod, ControlPayload, ControlRpcError};

fn spawn_on_runtime<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future<Output = ()> + Send + 'static,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.spawn(fut),
        Err(_) => {
            static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
            RUNTIME
                .get_or_init(|| {
                    tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .thread_name("prism-client")
                        .build()
                        .expect("failed to create prism client tokio runtime")
                })
                .handle()
                .spawn(fut)
        }
    }
}

struct ActiveClientInstance {
    client: Arc<Client>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    join: Option<tokio::task::JoinHandle<()>>,
}

/// Dynamic lifecycle controller for terminal client sidecar.
#[derive(Clone, Default)]
pub struct ClientController {
    active: Arc<RwLock<Option<ActiveClientInstance>>>,
    changes: Arc<Mutex<()>>,
    middleware_dir: Option<PathBuf>,
}

impl ClientController {
    /// Creates a new client controller.
    pub fn new(middleware_dir: Option<PathBuf>) -> Self {
        Self {
            middleware_dir,
            ..Self::default()
        }
    }

    /// Attaches an already running Client instance.
    pub async fn attach(&self, client: Arc<Client>, shutdown_tx: tokio::sync::watch::Sender<bool>) {
        let _change = self.change().await;
        *self.active.write().await = Some(ActiveClientInstance {
            client,
            shutdown_tx,
            join: None,
        });
    }

    /// Starts or restarts the client sidecar with the given configuration.
    pub async fn start(&self, config: TunnelClientConfig) -> anyhow::Result<()> {
        self.change().await.start(config).await
    }

    /// Stops the currently running client sidecar, if any.
    pub async fn stop(&self) {
        self.change().await.stop().await;
    }

    pub(crate) async fn change(&self) -> ClientChange<'_> {
        ClientChange {
            controller: self,
            _guard: self.changes.lock().await,
        }
    }

    /// Returns a real-time status snapshot of the client.
    pub async fn status(&self) -> ClientStatusSnapshot {
        let guard = self.active.read().await;
        if let Some(instance) = guard.as_ref() {
            instance.client.status().await
        } else {
            ClientStatusSnapshot::default()
        }
    }

    /// Returns true if a client instance is actively running.
    #[allow(dead_code)]
    pub async fn is_running(&self) -> bool {
        self.active.read().await.is_some()
    }

    /// Returns recent logs up to `limit`.
    pub async fn logs(&self, limit: usize) -> Vec<ClientLogEntry> {
        crate::prism::logging::get_recent_logs(limit)
    }

    /// Clears all stored logs.
    pub async fn clear_logs(&self) {
        crate::prism::logging::clear_recent_logs();
    }

    /// Appends a log entry directly.
    #[allow(dead_code)]
    pub async fn add_log(&self, level: &str, target: &str, message: &str) {
        crate::prism::logging::append_log_entry(
            level.to_string(),
            target.to_string(),
            message.to_string(),
        );
    }

    /// Opens an in-band control stream to the connected tunnel server.
    #[allow(dead_code)]
    pub async fn open_control_stream(
        &self,
    ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
        let guard = self.active.read().await;
        let client = match guard.as_ref() {
            Some(inst) => inst.client.clone(),
            None => anyhow::bail!("client sidecar is not running"),
        };
        client.open_control_stream().await
    }

    /// RPC to the connected server's `$control` control channel.
    pub async fn control_rpc(
        &self,
        method: ControlMethod,
        token: Option<&str>,
    ) -> Result<ControlPayload, ControlRpcError> {
        let mut last_err = ControlRpcError::unavailable("client sidecar is not running");
        for attempt in 0..10 {
            let client = {
                let guard = self.active.read().await;
                match guard.as_ref() {
                    Some(inst) => inst.client.clone(),
                    None => {
                        return Err(ControlRpcError::unavailable(
                            "client sidecar is not running",
                        ));
                    }
                }
            };
            match Self::call_with_optional_auth(&client, method.clone(), token).await {
                Ok(res) => return Ok(res),
                Err(err) => {
                    let retryable = matches!(
                        err.code,
                        crate::prism::control::ControlErrorCode::Unavailable
                    ) && (err.message.contains("not connected")
                        || err.message.contains("not running")
                        || err.message.contains("closed"));
                    last_err = err;
                    if !retryable || attempt == 9 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
        tracing::warn!(target: LOG_TARGET,
            err = %last_err,
            "tunnel client: $control RPC failed"
        );
        Err(last_err)
    }

    async fn call_with_optional_auth(
        client: &Client,
        method: ControlMethod,
        token: Option<&str>,
    ) -> Result<ControlPayload, ControlRpcError> {
        let valid_token = token
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.starts_with("***"));

        if matches!(method, ControlMethod::Authenticate { .. }) {
            return client.control_rpc(method).await;
        }

        match client.control_rpc(method.clone()).await {
            Ok(ControlPayload::AuthSession(ref s)) if !s.authenticated => {
                if let Some(token) = valid_token {
                    let auth_res = client
                        .control_rpc(ControlMethod::Authenticate {
                            token: token.to_string(),
                        })
                        .await;
                    if auth_res.is_ok() {
                        return client.control_rpc(method).await;
                    }
                }
                Ok(ControlPayload::AuthSession(s.clone()))
            }
            Ok(res) => Ok(res),
            Err(err)
                if matches!(
                    err.code,
                    crate::prism::control::ControlErrorCode::Unauthorized
                        | crate::prism::control::ControlErrorCode::Forbidden
                ) =>
            {
                // If unauthorized or forbidden and caller supplied a valid token, try authenticating once and retrying.
                if let Some(token) = valid_token {
                    let auth_res = client
                        .control_rpc(ControlMethod::Authenticate {
                            token: token.to_string(),
                        })
                        .await;
                    if auth_res.is_ok() {
                        return client.control_rpc(method).await;
                    }
                }
                Err(err)
            }
            Err(err) => Err(err),
        }
    }

    /// Subscribe to `$control` events from the current control channel, if any.
    pub async fn control_events(
        &self,
    ) -> Option<tokio::sync::broadcast::Receiver<control::ControlEvent>> {
        let guard = self.active.read().await;
        let ch = match guard.as_ref() {
            Some(inst) => inst.client.control_channel().await,
            None => None,
        };
        ch.map(|c| c.subscribe_events())
    }
}

/// A lifecycle change can include a storage update. Keep its lock independent
/// of the active slot so status reads need not wait for a sidecar to exit.
pub(crate) struct ClientChange<'a> {
    controller: &'a ClientController,
    _guard: MutexGuard<'a, ()>,
}

impl ClientChange<'_> {
    /// Starts or restarts the client sidecar with the given configuration.
    pub(crate) async fn start(self, config: TunnelClientConfig) -> anyhow::Result<()> {
        self.stop().await;

        tracing::info!(target: LOG_TARGET,
            "Starting client sidecar connecting to {}",
            config.server_addr
        );

        let mut client = Client::new(config)?;
        if let Some(ref dir) = self.controller.middleware_dir {
            client = client.with_middleware_dir(dir.clone());
        }
        let client = Arc::new(client);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        // Do not yield between spawning a task and publishing its shutdown handle.
        let mut active = self.controller.active.write().await;
        let c = client.clone();
        let join = spawn_on_runtime(async move {
            if let Err(err) = c.run(shutdown_rx).await {
                tracing::warn!(target: LOG_TARGET, err = %err, "tunnel client: run exited with error");
            }
        });

        *active = Some(ActiveClientInstance {
            client,
            shutdown_tx,
            join: Some(join),
        });

        Ok(())
    }

    /// Stops the currently running client sidecar, if any.
    pub(crate) async fn stop(&self) {
        let instance = {
            let mut guard = self.controller.active.write().await;
            guard.take()
        };
        if let Some(instance) = instance {
            let _ = instance.shutdown_tx.send(true);
            if let Some(join) = instance.join {
                if tokio::time::timeout(Duration::from_secs(3), join)
                    .await
                    .is_err()
                {
                    tracing::warn!(target: LOG_TARGET, "tunnel client: stop timed out waiting for sidecar exit");
                }
            }
            tracing::info!(target: LOG_TARGET, "Client sidecar stopped");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_stop_during_restart_waits_for_the_replacement_without_blocking_status() {
        use futures_util::FutureExt;
        use tokio::sync::{oneshot, watch};

        let _log_guard = crate::prism::logging::TEST_LOG_MUTEX.lock().await;
        let config = TunnelClientConfig {
            server_addr: "127.0.0.1:0".into(),
            transport: "tcp".into(),
            auth_token: String::new(),
            listen_addr: "127.0.0.1:0".into(),
            middleware: None,
            fake_lan_broadcast: false,
            motd_prefix: String::new(),
            optimizer: None,
            websocket: None,
            doh_servers: Vec::new(),
        };
        let controller = ClientController::new(None);
        let other = controller.clone();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (release, hold) = oneshot::channel();
        *controller.active.write().await = Some(ActiveClientInstance {
            client: Arc::new(Client::new(config.clone()).unwrap()),
            shutdown_tx,
            join: Some(tokio::spawn(async move {
                let _ = hold.await;
            })),
        });

        // Pause the restart after detaching the old instance, before the replacement.
        let restart = controller.start(config);
        tokio::pin!(restart);
        assert!(restart.as_mut().now_or_never().is_none());
        assert!(*shutdown_rx.borrow());
        let status = other
            .status()
            .now_or_never()
            .expect("status must remain available");
        assert!(!status.running);

        let stop = other.stop();
        tokio::pin!(stop);
        assert!(
            stop.as_mut().now_or_never().is_none(),
            "stop returned before restart published its client"
        );
        release.send(()).unwrap();
        restart.await.unwrap();
        stop.await;
        assert!(!controller.is_running().await);
    }
}
