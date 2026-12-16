use super::*;
use crate::navigation::Page;
use prism_native::prism::{
    admin::{AdminAuth, AdminState},
    control::{ControlMethod, ControlPayload},
    telemetry::ReloadSignal,
    tunnel::{
        manager::Manager,
        server::{Server, ServerOptions},
    },
};
use tokio::{net::TcpListener, time::timeout};

fn profile(remote: &str, listen: &str) -> TunnelClientConfig {
    let mut data = Profiles::default();
    data.upsert(
        links::parse_profile(&format!("tcp://{remote}")).unwrap(),
        true,
    )
    .unwrap();
    let mut cfg = data.config().unwrap();
    cfg.listen_addr = listen.into();
    cfg.fake_lan_broadcast = false;
    cfg.auth_token = "test-panel".into();
    cfg
}

fn mailbox() -> (Port, sync::Receiver<Event>, Arc<tokio::sync::Notify>) {
    let (sender, inbox) = sync::channel();
    let ping = Arc::new(tokio::sync::Notify::new());
    let wake = ping.clone();
    (
        Port {
            sender,
            wake: Waker::new(move || wake.notify_one()),
        },
        inbox,
        ping,
    )
}

#[tokio::test]
async fn bind_failure_reports_error_and_does_not_count_a_session() {
    let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = profile("127.0.0.1:9", &occupied.local_addr().unwrap().to_string());
    let (_tx, view) = watch::channel(Observe::None);
    let (port, events, wake) = mailbox();
    let conn = Connection::start(5, cfg, None, view, port).unwrap();
    timeout(Duration::from_secs(5), async {
        loop {
            wake.notified().await;
            if events
                .try_iter()
                .any(|e| matches!(e, Event::Stopped(5, Some(_))))
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    assert!(conn.stop().await.is_none());
}

#[tokio::test]
async fn real_tunnel_control_reuses_the_listener_after_disconnect() {
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen = free.local_addr().unwrap().to_string();
    let addr = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let manager = Arc::new(Manager::new());
    let (reload_tx, mut reload_rx) = watch::channel(ReloadSignal::new());
    let control = Arc::new(AdminState {
        sessions: Arc::default(),
        optimizer: Arc::default(),
        config_path: "testing.toml".into(),
        reload_tx,
        auth: AdminAuth {
            panel_token: Some("test-panel".into()),
        },
        tunnel: Some(manager.clone()),
        client: None,
        auth_manager: None,
        storage: None,
    });
    let server = Server::new(ServerOptions {
        listen_addr: addr.clone(),
        transport: "tcp".into(),
        auth_token: String::new(),
        allow_unauthenticated: false,
        quic: Default::default(),
        websocket: Default::default(),
        webtransport: Default::default(),
        manager,
        auth_manager: None,
        control: Some(control),
    })
    .unwrap();
    let (shutdown, rx) = watch::channel(false);
    let task = tokio::spawn(async move { server.listen_and_serve(rx).await });
    let (port, events, wake) = mailbox();
    let (_tx, view) = watch::channel(Observe::None);
    drop(free);
    for id in 1..=2 {
        let conn = Connection::start(
            id,
            profile(&addr, &listen),
            None,
            view.clone(),
            port.clone(),
        )
        .unwrap();
        timeout(Duration::from_secs(12), async {
            loop {
                wake.notified().await;
                for event in events.try_iter() {
                    match event {
                        Event::Status(n, _, s) if n == id && s.state == "connected" => return,
                        Event::Stopped(n, err) if n == id => panic!("client stopped early {err:?}"),
                        _ => (),
                    }
                }
            }
        })
        .await
        .unwrap();
        let probe = admin_api::send(conn.client.clone(), Request::Probe)
            .await
            .unwrap();
        assert!(matches!(probe,Reply::Access(a) if a.admin()));
        let data = admin_api::send(conn.client.clone(), Request::Load(Page::ServerMiddleware))
            .await
            .unwrap();
        assert!(
            matches!(data,Reply::Data(ref parts) if matches!(&parts[..],[ControlPayload::Middlewares(items)] if !items.is_empty()))
        );
        admin_api::send(
            conn.client.clone(),
            Request::Change(Page::Runtime, ControlMethod::Reload),
        )
        .await
        .unwrap();
        assert!(reload_rx.has_changed().unwrap());
        reload_rx.borrow_and_update();
        assert!(
            timeout(Duration::from_secs(5), conn.stop())
                .await
                .unwrap()
                .is_some()
        );
        drop(
            TcpListener::bind(&listen)
                .await
                .expect("client must release its port before stop resolves"),
        );
    }
    shutdown.send_replace(true);
    timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn local_network_is_lazy_shared_and_stops_with_the_last_user() {
    let temp = tempfile::tempdir().unwrap();
    let prefs = temp.path().join("desktop_ui.json");
    let path = temp.path().join("yggdrasil.toml");
    let mut nodes = Networks::default();
    let target = "[202::1]:7000";
    assert!(
        nodes
            .for_target(&prefs, target, "tcp")
            .await
            .unwrap()
            .is_none()
    );
    let error = nodes
        .for_target(&prefs, target, "yggdrasil")
        .await
        .unwrap_err();
    assert!(error.to_string().contains("yggdrasil.toml"));
    assert!(!temp.path().join("yggdrasil.key").exists());
    std::fs::write(&path, "invalid = 'no-credentials-in-errors'").unwrap();
    let error = nodes
        .for_target(&prefs, target, "yggdrasil")
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("no-credentials"));
    std::fs::write(&path, r#"listen = ["tcp://127.0.0.1:0"]"#).unwrap();
    let first = nodes
        .for_target(&prefs, target, "yggdrasil")
        .await
        .unwrap()
        .unwrap();
    let other = nodes
        .for_target(&prefs, target, "yggdrasil")
        .await
        .unwrap()
        .unwrap();
    assert!(Arc::ptr_eq(&first, &other));
    assert!(temp.path().join("yggdrasil.key").is_file());
    drop((first, other));
    assert!(nodes.yggdrasil.upgrade().is_none());
}
