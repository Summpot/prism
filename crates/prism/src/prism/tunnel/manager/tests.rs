use super::*;
use futures_util::FutureExt;
use std::net::SocketAddr;

struct SlowClose;

#[async_trait::async_trait]
impl TransportSession for SlowClose {
    async fn open_stream(&self) -> anyhow::Result<BoxedStream> {
        unreachable!()
    }
    async fn accept_stream(&self) -> anyhow::Result<BoxedStream> {
        unreachable!()
    }
    async fn close(&self) {
        tokio::task::yield_now().await;
    }
    fn remote_addr(&self) -> Option<SocketAddr> {
        None
    }
    fn local_addr(&self) -> Option<SocketAddr> {
        None
    }
}

fn service(name: &str) -> RegisteredService {
    RegisteredService {
        name: name.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn replacing_a_provider_publishes_a_consistent_catalog_before_close_finishes() {
    let manager = Manager::new();
    let changes = manager.subscribe();
    for id in ["a", "b"] {
        manager
            .register_client(
                id.into(),
                Arc::new(SlowClose),
                vec![service("shared"), service(id)],
            )
            .await
            .unwrap();
    }
    let primary = |rows: Vec<ServiceSnapshot>| {
        rows.into_iter()
            .find(|s| s.primary && s.service.name == "shared")
            .unwrap()
            .client_id
    };
    assert_eq!(primary(manager.snapshot_services().await), "a");

    let replacing = manager.register_client(
        "a".into(),
        Arc::new(SlowClose),
        vec![service("shared"), service("new")],
    );
    tokio::pin!(replacing);
    assert!(replacing.as_mut().now_or_never().is_none());
    let rows = manager
        .snapshot_services()
        .now_or_never()
        .expect("close held the catalog lock");
    assert_eq!(primary(rows), "b");
    assert_eq!(*changes.borrow(), 3);
    replacing.await.unwrap();

    let removing = manager.unregister_client("b");
    tokio::pin!(removing);
    assert!(removing.as_mut().now_or_never().is_none());
    assert_eq!(*changes.borrow(), 4);
    assert_eq!(primary(manager.snapshot_services().await), "a");
    removing.await;
    let names: Vec<_> = manager
        .active_services()
        .await
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert_eq!(names, ["new", "shared"]);
    manager.unregister_client("missing").await;
    assert_eq!(*changes.borrow(), 4);
}

#[tokio::test]
async fn replacing_a_sidecar_does_not_lock_the_registry_during_close() {
    let manager = Manager::new();
    let changes = manager.subscribe();
    manager
        .register_client_session("player".into(), Arc::new(SlowClose))
        .await
        .unwrap();
    let replacing = manager.register_client_session("player".into(), Arc::new(SlowClose));
    tokio::pin!(replacing);
    assert!(replacing.as_mut().now_or_never().is_none());
    assert_eq!(manager.client_sessions_count().now_or_never(), Some(1));
    replacing.await.unwrap();
    manager.unregister_client_session("player").await;
    assert_eq!(manager.client_sessions_count().await, 0);
    assert!(!changes.has_changed().unwrap());
}

#[test]
fn concurrent_catalog_notifications_do_not_lose_versions() {
    let manager = Manager::new();
    manager.bump_changed();
    let changes = manager.subscribe();
    assert_eq!(*changes.borrow(), 0);
    let start = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                start.wait();
                for _ in 0..256 {
                    manager.bump_changed();
                }
            });
        }
    });
    assert_eq!(*changes.borrow(), 1024);
}

#[tokio::test]
async fn service_optimization_preserves_caller_flags_and_can_only_enable_the_stream() {
    use crate::prism::tunnel::transport::testing::outgoing_session;

    for enabled in [None, Some(false), Some(true)] {
        let manager = Manager::new();
        let (provider, mut streams) = outgoing_session(1, 256);
        let mut game = service("game");
        game.optimizer = enabled.map(|enabled| crate::prism::config::OptimizerConfig {
            enabled,
            ..Default::default()
        });
        manager
            .register_client("one".into(), provider, vec![game])
            .await
            .unwrap();
        for flags in [protocol::FLAG_RAW, protocol::FLAG_OPTIMIZER, 0x80] {
            let (_stream, _) = manager
                .dial_service_tcp_with_flags("game", flags)
                .await
                .unwrap();
            let mut remote = streams.try_recv().unwrap();
            let (kind, name, actual) = protocol::read_proxy_stream_header_with_flags(&mut remote)
                .await
                .unwrap();
            assert_eq!(kind, ProxyStreamKind::Tcp);
            assert_eq!(name, "game");
            let expected = if enabled == Some(true) {
                flags | protocol::FLAG_OPTIMIZER
            } else {
                flags
            };
            assert_eq!(actual, expected);
        }
    }
}
