use prism_native::prism::tunnel::{
    manager::ServiceSnapshot,
    protocol::{
        ProtocolError, RegisterRequest, RegisteredService, read_register_request,
        read_service_catalog, write_register_request, write_service_catalog,
    },
};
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

fn v1_frame(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    [
        tag.as_slice(),
        &[1],
        &(payload.len() as u32).to_be_bytes(),
        payload,
    ]
    .concat()
}

#[tokio::test]
async fn registration_and_catalog_keep_distinct_v1_tags_and_the_same_service_rules() {
    let services = [" A ", " ", "A", "B"]
        .map(|name| RegisteredService {
            name: name.into(),
            ..Default::default()
        })
        .to_vec();
    let request = RegisterRequest {
        services,
        ..Default::default()
    };
    let mut wire = Vec::new();
    write_register_request(&mut wire, &request).await.unwrap();
    write_service_catalog(&mut wire, &request.services)
        .await
        .unwrap();

    let mut expected = v1_frame(b"PRRG", &serde_json::to_vec(&request).unwrap());
    expected.extend(v1_frame(
        b"PRSC",
        &serde_json::to_vec(&request.services).unwrap(),
    ));
    assert_eq!(wire, expected);

    let mut input = wire.as_slice();
    let received = read_register_request(&mut input).await.unwrap();
    let catalog = read_service_catalog(&mut input).await.unwrap();
    assert!(input.is_empty());
    assert_eq!(received.services, catalog);
    assert_eq!(
        catalog.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["A", "A", "B"]
    );
    assert!(catalog.iter().all(|s| s.proto == "tcp"));
}

#[tokio::test]
async fn registration_and_catalog_validate_the_header_before_reading_json() {
    for tag in [b"PRRG", b"PRSC"] {
        let read = async |mut input: &[u8]| {
            if tag == b"PRRG" {
                read_register_request(&mut input).await.map(|_| ())
            } else {
                read_service_catalog(&mut input).await.map(|_| ())
            }
        };
        let other = if tag == b"PRRG" { b"PRSC" } else { b"PRRG" };
        assert!(matches!(read(other).await, Err(ProtocolError::BadMagic)));
        let mut wire = tag.to_vec();
        wire.push(2);
        assert!(matches!(read(&wire).await, Err(ProtocolError::BadVersion)));
        wire[4] = 1;
        wire.extend(1_048_577u32.to_be_bytes());
        assert!(matches!(
            read(&wire).await,
            Err(ProtocolError::PayloadTooLarge(1_048_577))
        ));
        wire[5..].copy_from_slice(&1_048_576u32.to_be_bytes());
        assert!(matches!(read(&wire).await, Err(ProtocolError::Io(_))));
        assert!(matches!(
            read(&v1_frame(tag, b"?")).await,
            Err(ProtocolError::Json(_))
        ));
    }
}
