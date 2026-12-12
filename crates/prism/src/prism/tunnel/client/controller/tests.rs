use super::*;

use crate::prism::control::{
    AuthSessionSnapshot, ControlCallContext, ControlEventWatches, ControlHandler,
};
use crate::prism::identity::{AuthIdentity, UserRole};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct LoginRecorder {
    attempts: AtomicUsize,
    sessions: AtomicUsize,
}

#[async_trait::async_trait]
impl ControlHandler for LoginRecorder {
    fn features(&self) -> u64 {
        control::client_features()
    }
    fn auth_enabled(&self) -> bool {
        true
    }
    fn event_watches(&self) -> ControlEventWatches {
        ControlEventWatches::default()
    }
    async fn authenticate(&self, token: &str) -> Result<AuthIdentity, ControlRpcError> {
        self.attempts.fetch_add(1, Ordering::Relaxed);
        if token != "panel" && token != "member" {
            return Err(ControlRpcError::unauthorized("bad credentials"));
        }
        let is_admin = token == "panel";
        Ok(AuthIdentity {
            user_id: "test".into(),
            username: "tester".into(),
            role: if is_admin {
                UserRole::Admin
            } else {
                UserRole::Member
            },
            service_rules: vec![],
            is_admin,
        })
    }
    async fn dispatch(
        &self,
        method: ControlMethod,
        ctx: &ControlCallContext,
    ) -> Result<ControlPayload, ControlRpcError> {
        match method {
            ControlMethod::AuthSession => {
                self.sessions.fetch_add(1, Ordering::Relaxed);
                Ok(ControlPayload::AuthSession(match &ctx.identity {
                    Some(id) => AuthSessionSnapshot::from_identity(id, None),
                    None => AuthSessionSnapshot::unauthenticated(),
                }))
            }
            ControlMethod::Connections => Ok(ControlPayload::Connections(Vec::new())),
            _ => Err(ControlRpcError::not_found("unhandled")),
        }
    }
}

async fn recording_client() -> (Client, Arc<LoginRecorder>) {
    let client = Client::new(test_config()).unwrap();
    let (a, b) = tokio::io::duplex(4096);
    let recorder = Arc::new(LoginRecorder::default());
    tokio::spawn(control::serve(Box::new(b), recorder.clone(), None));
    let channel = control::connect(Box::new(a), control::client_features())
        .await
        .unwrap();
    *client.control.write().await = Some(channel);
    (client, recorder)
}

#[tokio::test]
async fn optional_auth_preserves_first_result_and_skips_masked_and_explicit_logins() {
    let (client, log) = recording_client().await;
    let call = |method, token| ClientController::call_with_optional_auth(&client, method, token);
    for token in [None, Some("  "), Some("  ***hidden  ")] {
        assert_eq!(
            call(ControlMethod::Connections, token).await,
            Err(ControlRpcError::unauthorized("authentication required"))
        );
    }
    assert_eq!(log.attempts.load(Ordering::Relaxed), 0);
    assert_eq!(
        call(
            ControlMethod::Authenticate {
                token: "invalid".into()
            },
            Some("panel")
        )
        .await,
        Err(ControlRpcError::unauthorized("bad credentials"))
    );
    assert_eq!(log.attempts.load(Ordering::Relaxed), 1);
    assert_eq!(
        call(ControlMethod::Connections, Some("invalid")).await,
        Err(ControlRpcError::unauthorized("authentication required"))
    );
    assert_eq!(
        call(ControlMethod::AuthSession, Some("invalid")).await,
        Ok(ControlPayload::AuthSession(
            AuthSessionSnapshot::unauthenticated()
        ))
    );
    assert_eq!(log.attempts.load(Ordering::Relaxed), 3);
    assert_eq!(log.sessions.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn optional_auth_retries_once_for_a_missing_session_or_insufficient_role() {
    let (client, log) = recording_client().await;
    let call =
        |method, token| ClientController::call_with_optional_auth(&client, method, Some(token));
    let Ok(ControlPayload::AuthSession(session)) =
        call(ControlMethod::AuthSession, " member ").await
    else {
        panic!("missing session")
    };
    assert!(session.authenticated);
    assert!(!session.is_admin);
    assert_eq!(log.sessions.load(Ordering::Relaxed), 2);
    assert_eq!(log.attempts.load(Ordering::Relaxed), 1);
    assert_eq!(
        call(ControlMethod::Connections, "member").await,
        Err(ControlRpcError::forbidden("admin role required"))
    );
    assert_eq!(log.attempts.load(Ordering::Relaxed), 2);
    assert_eq!(
        call(ControlMethod::Connections, "panel").await,
        Ok(ControlPayload::Connections(Vec::new()))
    );
    assert_eq!(
        call(ControlMethod::Connections, "ignored").await,
        Ok(ControlPayload::Connections(Vec::new()))
    );
    assert_eq!(log.attempts.load(Ordering::Relaxed), 3);
}

fn test_config() -> TunnelClientConfig {
    TunnelClientConfig {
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
    }
}

#[tokio::test]
async fn a_stop_during_restart_waits_for_the_replacement_without_blocking_status() {
    use futures_util::FutureExt;
    use tokio::sync::{oneshot, watch};

    let _log_guard = crate::prism::logging::TEST_LOG_MUTEX.lock().await;
    let config = test_config();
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
