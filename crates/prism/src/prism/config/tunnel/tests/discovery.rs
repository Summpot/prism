use super::load;

#[test]
fn tunnel_mdns_config_toml_parsing() {
    let toml = r#"
admin_addr = ":8080"

[tunnel]
auth_token = "secret"

[tunnel.connector]
server_addr = "127.0.0.1:7000"

[[tunnel.services]]
name = "home-mc"
local_addr = "127.0.0.1:25565"

[tunnel.mdns]
enabled = true
domain = "local"
subdomain = "prism"
listen_addr = ":25565"
middlewares = ["minecraft"]
"#;

    let cfg = load(toml).expect("load_config");
    assert!(cfg.tunnel.mdns.enabled);
    assert_eq!(cfg.tunnel.mdns.domain, "local");
    assert_eq!(cfg.tunnel.mdns.subdomain, "prism");
    assert_eq!(cfg.tunnel.mdns.listen_addr, ":25565");
    assert_eq!(cfg.tunnel.mdns.middlewares, vec!["minecraft".to_string()]);
}

#[test]
fn tunnel_mdns_defaults() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.mdns]
enabled = true
"#;

    let cfg = load(toml).expect("load_config");
    assert!(cfg.tunnel.mdns.enabled);
    assert_eq!(cfg.tunnel.mdns.domain, "local");
    assert_eq!(cfg.tunnel.mdns.subdomain, "");
    assert_eq!(cfg.tunnel.mdns.listen_addr, "");
    assert!(cfg.tunnel.mdns.middlewares.is_empty());
    assert!(!cfg.tunnel.mdns.minecraft_lan);
    assert_eq!(cfg.tunnel.mdns.motd_prefix, "[Prism] ");
}

#[test]
fn tunnel_mdns_minecraft_lan() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.mdns]
enabled = true
minecraft_lan = true
motd_prefix = "[Custom] "
"#;

    let cfg = load(toml).expect("load_config");
    assert!(cfg.tunnel.mdns.enabled);
    assert!(cfg.tunnel.mdns.minecraft_lan);
    assert_eq!(cfg.tunnel.mdns.motd_prefix, "[Custom] ");
}

#[test]
fn test_tunnel_client_discovery_minecraft_lan() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.client]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "secret"
listen_addr = "127.0.0.1:25565"
middleware = "minecraft"

[tunnel.client.optimizer]
enabled = true
zstd_window_log = 23

[tunnel.client.discovery.minecraft_lan]
enabled = true
motd_prefix = "[Custom] "
"#;

    let cfg = load(toml).expect("load_config");
    let client = cfg.tunnel.client.expect("client config");
    assert_eq!(client.server_addr, "relay.example.com:7000");
    assert_eq!(client.transport, "quic");
    assert_eq!(client.listen_addr, "127.0.0.1:25565");
    assert_eq!(client.middleware, Some("minecraft".into()));
    assert!(client.fake_lan_broadcast);
    assert_eq!(client.motd_prefix, "[Custom] ");

    let opt = client.optimizer.expect("traffic optimizer");
    assert!(opt.enabled);
    assert_eq!(opt.zstd_window_log(), 23);
}
