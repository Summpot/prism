use super::super::files::load_fixture as load;

#[test]
fn tunnel_optimizer_defaults() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.client]
server_addr = "relay.example.com:7000"

[tunnel.client.optimizer]
enabled = true

[[tunnel.services]]
name = "minecraft-survival"
local_addr = "127.0.0.1:25565"

[tunnel.services.optimizer]
enabled = true
"#;

    let cfg = load(toml).expect("load_config");

    let client = cfg.tunnel.client.as_ref().expect("client configured");
    assert_eq!(client.transport, "auto");
    assert!(!client.fake_lan_broadcast);
    assert_eq!(client.motd_prefix, "[Prism] ");
    let c_opt = client.optimizer.as_ref().expect("client optimizer");
    assert!(c_opt.enabled);
    assert_eq!(c_opt.zstd_window_log, Some(23));

    let svc = &cfg.tunnel.services[0];
    let s_opt = svc.optimizer.as_ref().expect("service optimizer");
    assert!(s_opt.enabled);
    assert_eq!(s_opt.flush_interval_ms, Some(20));
    assert_eq!(s_opt.zstd_window_log, Some(23));
    assert_eq!(s_opt.zstd_level, Some(3));
}

#[test]
fn tunnel_optimizer_custom_config() {
    let toml = r#"
admin_addr = ":8080"

[tunnel.client]
server_addr = "relay.example.com:7000"

[tunnel.client.optimizer]
enabled = true
zstd_window_log = 22

[[tunnel.services]]
name = "minecraft-survival"
local_addr = "127.0.0.1:25565"

[tunnel.services.optimizer]
enabled = true
flush_interval_ms = 15
zstd_window_log = 22
zstd_level = 4
"#;

    let cfg = load(toml).expect("load_config");

    let client = cfg.tunnel.client.as_ref().expect("client");
    let c_opt = client.optimizer.as_ref().expect("client optimizer");
    assert!(c_opt.enabled);
    assert_eq!(c_opt.zstd_window_log, Some(22));

    let svc = &cfg.tunnel.services[0];
    let s_opt = svc.optimizer.as_ref().expect("service optimizer");
    assert!(s_opt.enabled);
    assert_eq!(s_opt.flush_interval_ms, Some(15));
    assert_eq!(s_opt.zstd_window_log, Some(22));
    assert_eq!(s_opt.zstd_level, Some(4));
}
