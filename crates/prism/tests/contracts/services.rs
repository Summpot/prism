use prism_native::prism::tunnel::{manager::ServiceSnapshot, protocol::RegisteredService};
use serde_json::json;

#[test]
fn legacy_catalog_entries_normalize_without_rewriting_the_wire_shape() {
    let service: RegisteredService = serde_json::from_value(json!({
        "name": " game ", "local_addr":" 127.0.0.1:25565 ", "route_only":true,
        "remote_addr":"ignored", "masquerade_host":" Game.Example ",
        "middleware":"  Mixed-Name  "
    }))
    .unwrap();
    let service = service.normalize().unwrap();
    assert_eq!(service.proto, "tcp");
    assert_eq!(service.name, "game");
    assert_eq!(service.local_addr, "127.0.0.1:25565");
    assert!(service.remote_addr.is_empty());
    assert_eq!(service.masquerade_host, "game.example");
    assert_eq!(service.middleware.as_deref(), Some("Mixed-Name"));
    assert_eq!(service.clone().normalize().unwrap(), service);
    let snapshot = ServiceSnapshot {
        service,
        client_id: "local".into(),
        remote: "remote".into(),
        primary: false,
    };
    let json = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(json["service"]["name"], "game");
    assert_eq!(json["client_id"], "local");
    assert_eq!(
        serde_json::from_value::<ServiceSnapshot>(json).unwrap(),
        snapshot
    );
    assert!(RegisteredService::default().normalize().is_none());
}
