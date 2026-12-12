mod discovery;

use std::time::Duration;

use super::super::files::load_fixture as load;

#[test]
fn endpoint_credentials_keep_explicit_overrides_and_empty_defaults() {
    let cfg = load(
        r#"
[tunnel]
auth_token = " parent-test "
[[tunnel.endpoints]]
listen_addr = " :7000 "
[tunnel.endpoints.quic]
cert_file = " quic.pem "
key_file = " quic.key "
use_acme = true
[tunnel.endpoints.websocket]
cert_file = " ws.pem "
key_file = " ws.key "
[[tunnel.endpoints]]
listen_addr = ":7001"
transport = " WSS "
[tunnel.endpoints.websocket]
use_acme = false
"#,
    )
    .unwrap();
    let endpoints = cfg.tunnel.endpoints;
    assert_eq!(endpoints[0].transport, "tcp");
    assert_eq!(endpoints[0].listen_addr, ":7000");
    assert_eq!(endpoints[0].quic.cert_file, "quic.pem");
    assert_eq!(endpoints[0].quic.key_file, "quic.key");
    assert_eq!(endpoints[0].websocket.cert_file, "ws.pem");
    assert_eq!(endpoints[0].websocket.key_file, "ws.key");
    assert!(endpoints[0].quic.should_use_acme(false));
    assert!(!endpoints[0].websocket.should_use_acme(true));
    assert_eq!(endpoints[1].transport, "wss");
    assert!(endpoints[1].quic.should_use_acme(true));
    assert!(!endpoints[1].quic.should_use_acme(false));
    assert!(!endpoints[1].websocket.should_use_acme(true));
}

#[test]
fn client_and_connector_inherit_tokens_without_merging_discovery_modes() {
    let cfg = load(
        r#"
[tunnel]
auth_token = " parent-test "
[tunnel.connector]
server_addr = "server"
auth_token = " "
doh_servers = "dns1"
[tunnel.connector.websocket]
server_name = " exact "
insecure_skip_verify = true
[tunnel.client]
server_addr = "server"
auth_token = " client-test "
transport = " QuIc "
fake_lan_broadcast = true
motd_prefix = "ignored"
middleware = "  "
doh_servers = ["dns1", "dns2"]
[tunnel.client.discovery.minecraft_lan]
enabled = false
[tunnel.mdns]
domain = " "
fake_lan_broadcast = true
motd_prefix = "legacy"
middlewares = ["Foo-Bar", "ignored.wat"]
[tunnel.mdns.discovery]
[[tunnel.services]]
name = "test"
local_addr = ":9090"
middleware = " Game-Host "
"#,
    )
    .unwrap();
    let debug = format!("{cfg:?}");
    assert!(!debug.contains("parent-test"));
    assert!(!debug.contains("client-test"));
    let tunnel = cfg.tunnel;
    let connector = tunnel.connector.unwrap();
    assert_eq!(connector.auth_token, "parent-test");
    assert_eq!(connector.transport, "auto");
    assert_eq!(connector.doh_servers, ["dns1"]);
    let ws = connector.websocket.unwrap();
    assert_eq!(ws.server_name, "exact");
    assert!(ws.insecure_skip_verify);
    let client = tunnel.client.unwrap();
    assert_eq!(client.auth_token, "client-test");
    assert_eq!(client.transport, "quic");
    assert_eq!(client.middleware, None);
    assert_eq!(client.doh_servers, ["dns1", "dns2"]);
    assert!(!client.fake_lan_broadcast);
    assert_eq!(client.motd_prefix, "[Prism] ");
    assert!(tunnel.mdns.minecraft_lan);
    assert_eq!(tunnel.mdns.motd_prefix, "legacy");
    assert_eq!(tunnel.mdns.domain, "local");
    assert_eq!(tunnel.mdns.middlewares, ["foo_bar"]);
    assert_eq!(tunnel.services[0].middleware.as_deref(), Some("game_host"));
}

#[test]
fn optional_middleware_and_tls_errors_remain_strict() {
    for (body, expected) in [
        (
            "[tunnel.client]\nserver_addr='s'\nmiddleware='../path'",
            "tunnel.client invalid middleware",
        ),
        (
            "[[tunnel.services]]\nname='id'\nlocal_addr=':90'\nmiddleware='bad.wat'",
            "tunnel.services[id] invalid middleware",
        ),
        (
            "[[tunnel.endpoints]]\nlisten_addr=':90'\n[tunnel.endpoints.quic]\nserver_name='wrong'",
            "unknown field",
        ),
        (
            "[tunnel.client]\nserver_addr='s'\n[tunnel.client.websocket]\ncert_file='wrong'",
            "unknown field",
        ),
    ] {
        let err = load(body).unwrap_err();
        assert!(format!("{err:#}").contains(expected), "{err:#}");
    }
}

#[test]
fn malformed_tls_keeps_per_section_diagnostics() {
    for (section, fields, expected) in [
        (
            "[[tunnel.endpoints]]",
            "listen_addr=':90'\nquic=7",
            "FileQuicServer",
        ),
        (
            "[[tunnel.endpoints]]",
            "listen_addr=':90'\nwebsocket=7",
            "FileWebSocketServer",
        ),
        (
            "[tunnel.client]",
            "server_addr='s'\nwebsocket=7",
            "FileWebSocketClient",
        ),
        (
            "[tunnel.connector]",
            "server_addr='s'\nquic=7",
            "FileQuicClient",
        ),
    ] {
        let err = load(&format!("{section}\n{fields}")).unwrap_err();
        assert!(format!("{err:#}").contains(expected), "{err:#}");
    }
}

#[test]
fn tunnel_connector_and_service_optimizer_config() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.connector]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "cluster-secret-token"
dial_timeout_ms = 3500

[tunnel.connector.quic]
server_name = "relay.example.com"
insecure_skip_verify = true

[[tunnel.services]]
name = "minecraft-survival"
proto = "tcp"
local_addr = "127.0.0.1:25565"
middleware = "minecraft"

[tunnel.services.optimizer]
enabled = true
flush_interval_ms = 20
zstd_window_log = 23
zstd_level = 3
"#;

    let cfg = load(toml).expect("load_config");

    let conn = cfg.tunnel.connector.as_ref().expect("connector configured");
    assert_eq!(conn.server_addr, "relay.example.com:7000");
    assert_eq!(conn.transport, "quic");
    assert_eq!(conn.auth_token, "cluster-secret-token");
    assert_eq!(conn.dial_timeout_ms, Some(3500));
    assert_eq!(conn.dial_timeout, Duration::from_millis(3500));
    let quic = conn.quic.as_ref().expect("quic client configured");
    assert_eq!(quic.server_name, "relay.example.com");
    assert!(quic.insecure_skip_verify);

    assert_eq!(cfg.tunnel.services.len(), 1);
    let svc = &cfg.tunnel.services[0];
    assert_eq!(svc.name, "minecraft-survival");
    assert_eq!(svc.proto, "tcp");
    assert_eq!(svc.local_addr, "127.0.0.1:25565");
    assert_eq!(svc.middleware, Some("minecraft".to_string()));

    let opt = svc.optimizer.as_ref().expect("optimizer configured");
    assert!(opt.enabled);
    assert_eq!(opt.flush_interval_ms, Some(20));
    assert_eq!(opt.zstd_window_log, Some(23));
    assert_eq!(opt.zstd_level, Some(3));
    assert_eq!(opt.flush_interval_ms(), 20);
    assert_eq!(opt.zstd_window_log(), 23);
    assert_eq!(opt.zstd_level(), 3);
}

#[test]
fn tunnel_client_sidecar_config() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.client]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "cluster-secret-token"
listen_addr = "127.0.0.1:25565"
middleware = "minecraft"
fake_lan_broadcast = true
motd_prefix = "[Prism] "

[tunnel.client.optimizer]
enabled = true
zstd_window_log = 23
"#;

    let cfg = load(toml).expect("load_config");

    let client = cfg.tunnel.client.as_ref().expect("client configured");
    assert_eq!(client.server_addr, "relay.example.com:7000");
    assert_eq!(client.transport, "quic");
    assert_eq!(client.auth_token, "cluster-secret-token");
    assert_eq!(client.listen_addr, "127.0.0.1:25565");
    assert_eq!(client.middleware, Some("minecraft".to_string()));
    assert!(client.fake_lan_broadcast);
    assert_eq!(client.motd_prefix, "[Prism] ");

    let opt = client
        .optimizer
        .as_ref()
        .expect("client optimizer configured");
    assert!(opt.enabled);
    assert_eq!(opt.zstd_window_log, Some(23));
    assert_eq!(opt.zstd_window_log(), 23);
}
