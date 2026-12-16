mod access;
mod acme;
mod files;
mod optimizer;
mod routes;
mod tunnel;
pub use tunnel::YggdrasilConfig;

use access::FileAuthConfig;
use acme::FileAcmeConfig;
pub use files::*;
pub(crate) use optimizer::defaults as optimizer_defaults;
pub use optimizer::{OptimizerClientConfig, OptimizerConfig};

use routes::{FileProxyListener, FileRoute};
use tunnel::FileTunnel;

use std::time::Duration;

use serde::{Deserialize, Deserializer};

fn deserialize_ignored_any<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    let _ = serde::de::IgnoredAny::deserialize(deserializer)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub listeners: Vec<ProxyListenerConfig>,
    pub admin_addr: String,
    pub admin_allow_remote: bool,
    pub logging: LoggingConfig,
    pub routes: Vec<RouteConfig>,
    pub max_header_bytes: usize,
    pub reload: ReloadConfig,
    pub proxy_protocol_v2: bool,
    pub buffer_size: usize,
    pub upstream_dial_timeout: Duration,
    pub timeouts: Timeouts,
    pub tunnel: TunnelConfig,
    pub auth: crate::prism::identity::AuthConfig,
    pub acme: Option<AcmeConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeouts {
    pub handshake_timeout: Duration,
    pub idle_timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyListenerConfig {
    pub listen_addr: String,
    pub protocol: String, // tcp | udp
    pub upstream: String, // Default upstream when no route matches (legacy/simple mode).
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadConfig {
    pub enabled: bool,
    pub poll_interval: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggingConfig {
    pub level: String,
    pub format: String,
    pub output: String,
    pub add_source: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteConfig {
    pub host: Vec<String>,
    pub upstreams: Vec<String>,
    pub middlewares: Vec<String>,
    pub strategy: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MdnsConfig {
    pub enabled: bool,
    /// Domain suffix for mDNS names, e.g. "local"
    pub domain: String,
    /// Optional subdomain label, e.g. "prism" -> `<name>.prism.local`
    pub subdomain: String,
    /// Listen address for the local proxy (e.g. ":25565"), bound on 0.0.0.0 for LAN access.
    pub listen_addr: String,
    /// Middleware names used for hostname extraction on the local proxy.
    pub middlewares: Vec<String>,
    /// Whether to broadcast Minecraft LAN discovery packets (224.0.2.60:4445).
    pub minecraft_lan: bool,
    /// MOTD prefix for Minecraft LAN broadcast reflection.
    pub motd_prefix: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct TunnelConfig {
    pub auth_token: String,
    pub auto_listen_services: bool,
    pub allow_unauthenticated: bool,
    pub yggdrasil: Option<YggdrasilConfig>,
    pub endpoints: Vec<TunnelEndpointConfig>,
    pub connector: Option<TunnelConnectorConfig>,
    pub client: Option<TunnelClientConfig>,
    pub services: Vec<TunnelServiceConfig>,
    pub mdns: MdnsConfig,
}

impl std::fmt::Debug for TunnelConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelConfig")
            .field("auth_token", if self.auth_token.is_empty() { &"" } else { &"***" })
            .field("auto_listen_services", &self.auto_listen_services)
            .field("allow_unauthenticated", &self.allow_unauthenticated)
            .field("yggdrasil", &self.yggdrasil)
            .field("endpoints", &self.endpoints)
            .field("connector", &self.connector)
            .field("client", &self.client)
            .field("services", &self.services)
            .field("mdns", &self.mdns)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelEndpointConfig {
    pub listen_addr: String,
    pub transport: String,
    pub quic: QuicServerConfig,
    pub websocket: WebSocketServerConfig,
}

#[derive(Clone, PartialEq, Eq)]
pub struct TunnelConnectorConfig {
    pub server_addr: String,
    pub transport: String,
    pub auth_token: String,
    pub dial_timeout_ms: Option<i64>,
    pub dial_timeout: Duration,
    pub quic: Option<QuicClientConfig>,
    pub websocket: Option<WebSocketClientConfig>,
    pub doh_servers: Vec<String>,
}

impl std::fmt::Debug for TunnelConnectorConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelConnectorConfig")
            .field("server_addr", &self.server_addr)
            .field("transport", &self.transport)
            .field("auth_token", if self.auth_token.is_empty() { &"" } else { &"***" })
            .field("dial_timeout_ms", &self.dial_timeout_ms)
            .field("dial_timeout", &self.dial_timeout)
            .field("quic", &self.quic)
            .field("websocket", &self.websocket)
            .field("doh_servers", &self.doh_servers)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct TunnelClientConfig {
    pub server_addr: String,
    pub transport: String,
    pub auth_token: String,
    pub listen_addr: String,
    pub middleware: Option<String>,
    pub fake_lan_broadcast: bool,
    pub motd_prefix: String,
    pub optimizer: Option<OptimizerClientConfig>,
    pub websocket: Option<WebSocketClientConfig>,
    pub doh_servers: Vec<String>,
}

impl std::fmt::Debug for TunnelClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TunnelClientConfig")
            .field("server_addr", &self.server_addr)
            .field("transport", &self.transport)
            .field("auth_token", if self.auth_token.is_empty() { &"" } else { &"***" })
            .field("listen_addr", &self.listen_addr)
            .field("middleware", &self.middleware)
            .field("fake_lan_broadcast", &self.fake_lan_broadcast)
            .field("motd_prefix", &self.motd_prefix)
            .field("optimizer", &self.optimizer)
            .field("websocket", &self.websocket)
            .field("doh_servers", &self.doh_servers)
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuicServerConfig {
    pub cert_file: String,
    pub key_file: String,
    pub use_acme: Option<bool>,
}

fn use_managed_cert(explicit: Option<bool>, cert_file: &str, enabled: bool) -> bool {
    explicit.unwrap_or_else(|| enabled && cert_file.trim().is_empty())
}

impl QuicServerConfig {
    pub fn should_use_acme(&self, acme_enabled: bool) -> bool {
        use_managed_cert(self.use_acme, &self.cert_file, acme_enabled)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuicClientConfig {
    pub server_name: String,
    pub insecure_skip_verify: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebSocketServerConfig {
    pub cert_file: String,
    pub key_file: String,
    pub use_acme: Option<bool>,
}

impl WebSocketServerConfig {
    pub fn should_use_acme(&self, acme_enabled: bool) -> bool {
        use_managed_cert(self.use_acme, &self.cert_file, acme_enabled)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebSocketClientConfig {
    pub server_name: String,
    pub insecure_skip_verify: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct CloudflareAcmeConfig {
    pub api_token: String,
    pub zone_id: String,
    pub propagation_timeout_secs: u64,
}

impl std::fmt::Debug for CloudflareAcmeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudflareAcmeConfig")
            .field("api_token", &if self.api_token.is_empty() { "" } else { "***" })
            .field("zone_id", &self.zone_id)
            .field("propagation_timeout_secs", &self.propagation_timeout_secs)
            .finish()
    }
}

impl Default for CloudflareAcmeConfig {
    fn default() -> Self {
        Self {
            api_token: String::new(),
            zone_id: String::new(),
            propagation_timeout_secs: 120,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcmeConfig {
    pub enabled: bool,
    pub domains: Vec<String>,
    pub email: Option<String>,
    pub directory_url: String,
    pub storage_dir: String,
    pub cert_file: String,
    pub key_file: String,
    pub renew_before_days: u32,
    pub auto_renew: bool,
    pub cloudflare: CloudflareAcmeConfig,
}

impl Default for AcmeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            domains: Vec::new(),
            email: None,
            directory_url: "production".to_string(),
            storage_dir: String::new(),
            cert_file: String::new(),
            key_file: String::new(),
            renew_before_days: 30,
            auto_renew: true,
            cloudflare: CloudflareAcmeConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelServiceConfig {
    pub name: String,
    pub proto: String,
    pub local_addr: String,
    pub route_only: bool,
    pub remote_addr: String,
    /// Advanced host label used for rewrite middlewares when this service is dialed as
    /// an upstream (`tunnel:<service>`). Leave empty to preserve the client's protocol host.
    /// This supports $1, $2... substitutions from route wildcard captures.
    pub masquerade_host: String,
    pub middleware: Option<String>,
    pub optimizer: Option<OptimizerConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    /// Accepted and ignored for backward compatibility (role concept removed).
    #[serde(default, deserialize_with = "deserialize_ignored_any")]
    #[allow(dead_code)]
    role: (),

    #[serde(default)]
    listeners: Vec<FileProxyListener>,

    #[serde(default)]
    admin_addr: String,

    #[serde(default)]
    admin_allow_remote: bool,

    #[serde(default)]
    panel_token: Option<String>,

    /// Accepted and ignored for backward compatibility (metrics support removed).
    #[serde(default, deserialize_with = "deserialize_ignored_any")]
    #[allow(dead_code)]
    metrics: (),

    logging: Option<FileLogging>,

    #[serde(default)]
    routes: Vec<FileRoute>,

    #[serde(default)]
    max_header_bytes: i64,

    reload: Option<FileReload>,

    #[serde(default)]
    proxy_protocol_v2: bool,

    #[serde(default)]
    buffer_size: i64,

    #[serde(default)]
    upstream_dial_timeout_ms: i64,

    timeouts: Option<FileTimeouts>,

    tunnel: Option<FileTunnel>,

    auth: Option<FileAuthConfig>,

    acme: Option<FileAcmeConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileLogging {
    level: Option<String>,
    format: Option<String>,
    output: Option<String>,
    #[serde(default)]
    add_source: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileReload {
    #[serde(default)]
    enabled: bool,
    poll_interval_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTimeouts {
    handshake_timeout_ms: Option<i64>,
    idle_timeout_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StringOrVec {
    One(String),
    Many(Vec<String>),
}

impl StringOrVec {
    fn into_vec(self) -> Vec<String> {
        match self {
            StringOrVec::One(s) => vec![s],
            StringOrVec::Many(v) => v,
        }
    }
}

impl Config {
    fn from_file_config(fc: FileConfig) -> anyhow::Result<Config> {
        let routes = fc
            .routes
            .into_iter()
            .enumerate()
            .map(|(index, route)| route.into_route(index))
            .collect::<anyhow::Result<_>>()?;
        let (tunnel, tunnel_acme) = fc.tunnel.unwrap_or_default().into_settings()?;
        let mut cfg = Config {
            listeners: fc.listeners.into_iter().map(Into::into).collect(),
            admin_addr: fc.admin_addr.trim().to_string(),
            admin_allow_remote: fc.admin_allow_remote,
            logging: LoggingConfig {
                level: "info".into(),
                format: "json".into(),
                output: "stderr".into(),
                add_source: false,
            },
            routes,
            max_header_bytes: (fc.max_header_bytes).clamp(0, 1024 * 1024) as usize,
            reload: ReloadConfig {
                enabled: fc.reload.as_ref().map(|r| r.enabled).unwrap_or(true),
                poll_interval: Duration::from_millis(
                    fc.reload
                        .as_ref()
                        .and_then(|r| r.poll_interval_ms)
                        .unwrap_or(1000)
                        .max(0) as u64,
                ),
            },
            proxy_protocol_v2: fc.proxy_protocol_v2,
            buffer_size: (fc.buffer_size).max(0) as usize,
            upstream_dial_timeout: Duration::from_millis(
                (fc.upstream_dial_timeout_ms).max(0) as u64
            ),
            timeouts: Timeouts {
                handshake_timeout: Duration::from_millis(
                    fc.timeouts
                        .as_ref()
                        .and_then(|t| t.handshake_timeout_ms)
                        .unwrap_or(3000)
                        .max(0) as u64,
                ),
                idle_timeout: Duration::from_millis(
                    fc.timeouts
                        .as_ref()
                        .and_then(|t| t.idle_timeout_ms)
                        .unwrap_or(0)
                        .max(0) as u64,
                ),
            },
            tunnel,
            auth: fc.auth.unwrap_or_default().resolve(fc.panel_token),
            acme: fc.acme.or(tunnel_acme).map(Into::into),
        };

        if cfg.max_header_bytes == 0 {
            cfg.max_header_bytes = 64 * 1024;
        }
        if cfg.buffer_size == 0 {
            cfg.buffer_size = 32 * 1024;
        }
        if cfg.upstream_dial_timeout == Duration::from_millis(0) {
            cfg.upstream_dial_timeout = Duration::from_millis(5000);
        }

        // --- Logging ---
        if let Some(l) = &fc.logging {
            if let Some(level) = &l.level
                && !level.trim().is_empty()
            {
                cfg.logging.level = level.trim().to_string();
            }
            if let Some(fmt) = &l.format
                && !fmt.trim().is_empty()
            {
                cfg.logging.format = fmt.trim().to_string();
            }
            if let Some(out) = &l.output
                && !out.trim().is_empty()
            {
                cfg.logging.output = out.trim().to_string();
            }
            cfg.logging.add_source = l.add_source;
        }

        access::validate(&cfg)?;
        Ok(cfg)
    }
}

pub(crate) fn optional_middleware(value: Option<&str>) -> anyhow::Result<Option<String>> {
    value
        .filter(|name| !name.trim().is_empty())
        .map(normalize_middleware_ref)
        .transpose()
}

pub fn normalize_middleware_ref(s: &str) -> anyhow::Result<String> {
    // Configs refer to middleware modules by name only (no paths/extensions).
    // Normalization:
    // - trim
    // - lowercase
    // - treat '-' as '_'
    // Validation:
    // - no path separators
    // - no '.' and no extension
    let mut out = s.trim().to_ascii_lowercase();
    out = out.replace('-', "_");

    if out.is_empty() {
        anyhow::bail!("empty middleware name");
    }
    if out.contains('/') || out.contains('\\') {
        anyhow::bail!("middleware name must not contain path separators");
    }
    if out.contains('.') {
        anyhow::bail!("middleware name must not contain '.' or file extensions");
    }
    Ok(out)
}

pub fn restart_required_reasons(current: &Config, next: &Config) -> Vec<String> {
    let mut reasons = Vec::new();

    if current.listeners != next.listeners {
        reasons.push("listener topology changed".to_string());
    }
    if current.admin_addr.trim() != next.admin_addr.trim() {
        reasons.push("admin_addr changed".to_string());
    }
    if current.tunnel.auth_token != next.tunnel.auth_token {
        reasons.push("tunnel auth_token changed".to_string());
    }
    if current.tunnel.auto_listen_services != next.tunnel.auto_listen_services {
        reasons.push("tunnel auto_listen_services changed".to_string());
    }
    if current.tunnel.yggdrasil != next.tunnel.yggdrasil {
        reasons.push("tunnel yggdrasil changed".to_string());
    }
    if current.tunnel.endpoints != next.tunnel.endpoints {
        reasons.push("tunnel endpoints changed".to_string());
    }
    if current.tunnel.connector != next.tunnel.connector {
        reasons.push("tunnel connector changed".to_string());
    }
    if current.tunnel.client != next.tunnel.client {
        reasons.push("tunnel client changed".to_string());
    }
    if current.tunnel.services != next.tunnel.services {
        reasons.push("tunnel services changed".to_string());
    }
    if current.tunnel.mdns != next.tunnel.mdns {
        reasons.push("tunnel mdns changed".to_string());
    }

    reasons
}

#[cfg(test)]
mod tests {
    use super::files::load_fixture as load;
    use super::*;

    #[test]
    fn legacy_configs_default_to_standalone_role() {
        let toml = r#"
admin_addr = ":8080"

[[listeners]]
listen_addr = ":25565"
protocol = "tcp"

[[routes]]
host = "example.com"
upstreams = ["127.0.0.1:25565"]
middlewares = ["minecraft"]
"#;

        let cfg = load(toml).expect("load_config");
        assert_eq!(cfg.listeners.len(), 1);
    }

    fn parse_test_config(s: &str) -> Config {
        let fc: FileConfig = toml::from_str(s).expect("parse toml");
        Config::from_file_config(fc).expect("convert to runtime config")
    }

    #[test]
    fn legacy_metrics_section_is_ignored() {
        let toml = r#"
admin_addr = ":8080"

[metrics]
enabled = true
store_path = "local.sqlite"
"#;
        let cfg = load(toml).expect("load_config");
        assert_eq!(cfg.admin_addr, ":8080");
    }

    #[test]
    fn restart_required_reasons_detect_listener_changes() {
        let current = parse_test_config(
            r#"
[[listeners]]
listen_addr = ":25565"

[[routes]]
hosts = ["play.example.com"]
upstreams = ["127.0.0.1:25566"]
middlewares = ["minecraft"]
"#,
        );

        let next = parse_test_config(
            r#"
[[listeners]]
listen_addr = ":25566"

[[routes]]
hosts = ["play.example.com"]
upstreams = ["127.0.0.1:25566"]
middlewares = ["minecraft"]
"#,
        );

        let reasons = restart_required_reasons(&current, &next);
        assert!(reasons.iter().any(|reason| reason.contains("listener")));
    }

    #[test]
    fn reject_legacy_routing_parser_dir_field() {
        let toml = r#"
routing_parser_dir = "./parsers"

[[routes]]
host = "example.com"
upstreams = ["127.0.0.1:1234"]
"#;

        let err = load(toml).unwrap_err();
        let msg = format!("{err:#}").to_ascii_lowercase();
        assert!(
            msg.contains("routing_parser_dir"),
            "expected error mentioning routing_parser_dir, got: {msg}"
        );
    }

    #[test]
    fn yggdrasil_config_is_local_redacted_and_requires_restart() {
        let text = r#"
[tunnel]
auth_token = "test-token"

[tunnel.yggdrasil]
private_key_path = "keys/node.key"
listen = ["tcp://127.0.0.1:4567?password=listen-secret"]
peers = ["tls://127.0.0.1:7890?password=peer-secret"]
group_password = "group-secret"

[[tunnel.endpoints]]
transport = "Yggdrasil"
listen_addr = ":7000"
"#;
        let unauthenticated = text.replace("test-token", "");
        assert!(
            load(&unauthenticated)
                .unwrap_err()
                .to_string()
                .contains("authentication")
        );
        let config = parse_test_config(text);
        assert_eq!(config.tunnel.endpoints[0].transport, "yggdrasil");
        let node = config.tunnel.yggdrasil.as_ref().unwrap();
        assert_eq!(node.peers.len(), 1);
        assert_eq!(node.listen.len(), 1);
        assert_eq!(node.group_password, "group-secret");
        assert!(!format!("{:?}", config.tunnel).contains("secret"));
        let file: FileConfig = toml::from_str(text).unwrap();
        assert!(!format!("{:?}", file.tunnel).contains("secret"));
        let changed = parse_test_config(&text.replace("group-secret", "changed"));
        assert_eq!(
            restart_required_reasons(&config, &changed),
            ["tunnel yggdrasil changed"]
        );
        assert!(toml::from_str::<FileConfig>("[tunnel.yggdrasil]\npeer = []").is_err());
    }

    #[test]
    fn restart_required_reasons_detect_connector_and_client_changes() {
        let current = parse_test_config(
            r#"
[tunnel.connector]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "token1"

[tunnel.client]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "token1"
listen_addr = "127.0.0.1:25565"
middleware = "minecraft"
"#,
        );

        let next_connector_changed = parse_test_config(
            r#"
[tunnel.connector]
server_addr = "relay2.example.com:7000"
transport = "quic"
auth_token = "token1"

[tunnel.client]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "token1"
listen_addr = "127.0.0.1:25565"
middleware = "minecraft"
"#,
        );

        let next_client_changed = parse_test_config(
            r#"
[tunnel.connector]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "token1"

[tunnel.client]
server_addr = "relay.example.com:7000"
transport = "quic"
auth_token = "token1"
listen_addr = "127.0.0.1:25566"
middleware = "minecraft"
fake_lan_broadcast = true
"#,
        );

        let reasons_conn = restart_required_reasons(&current, &next_connector_changed);
        assert!(reasons_conn.iter().any(|r| r.contains("connector")));

        let reasons_client = restart_required_reasons(&current, &next_client_changed);
        assert!(reasons_client.iter().any(|r| r.contains("client")));
    }

    #[test]
    fn restart_required_reasons_detect_mdns_changes() {
        let current = parse_test_config(
            r#"
[tunnel.mdns]
enabled = false
domain = "local"
subdomain = "prism"
listen_addr = ":25565"
middlewares = ["minecraft"]
"#,
        );

        let next = parse_test_config(
            r#"
[tunnel.mdns]
enabled = true
domain = "local"
subdomain = "prism"
listen_addr = ":25565"
middlewares = ["minecraft"]
"#,
        );

        let reasons = restart_required_reasons(&current, &next);
        assert!(reasons.iter().any(|reason| reason.contains("mdns")));
    }
}
