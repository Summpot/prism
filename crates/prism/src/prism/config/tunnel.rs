//! Tunnel file settings. Keep connector, terminal client and service defaults local to their inputs.

use super::{
    FileAcmeConfig, MdnsConfig, QuicClientConfig, QuicServerConfig, StringOrVec,
    TunnelClientConfig, TunnelConfig, TunnelConnectorConfig, TunnelEndpointConfig,
    TunnelServiceConfig, WebSocketClientConfig, WebSocketServerConfig, normalize_middleware_ref,
    optimizer::{FileOptimizer, FileOptimizerClient},
    optional_middleware,
};
use anyhow::{Context, ensure};
use serde::Deserialize;
use std::{path::PathBuf, time::Duration};

/// Peering settings belong to the local node, never to a shared client profile.
#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct YggdrasilConfig {
    pub private_key_path: Option<PathBuf>,
    pub peers: Vec<String>,
    pub listen: Vec<String>,
    pub allowed_public_keys: Vec<String>,
    pub group_password: String,
}

impl YggdrasilConfig {
    /// Validate file and desktop settings before creating the local identity.
    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            !self.peers.is_empty() || !self.listen.is_empty(),
            "tunnel.yggdrasil requires at least one peer or peering listener"
        );
        if let Some(path) = &self.private_key_path {
            ensure!(
                !path.as_os_str().is_empty(),
                "empty Yggdrasil private_key_path"
            );
        }
        // Report positions only. Peering URIs can contain user info and passwords.
        for (i, uri) in self.peers.iter().enumerate() {
            ensure!(
                yggdrasil_tcp::validate_peer_uri(uri).is_ok(),
                "invalid Yggdrasil peers[{i}] URI"
            );
        }
        for (i, uri) in self.listen.iter().enumerate() {
            ensure!(
                yggdrasil_tcp::validate_listen_uri(uri).is_ok(),
                "invalid Yggdrasil listen[{i}] URI"
            );
        }
        for (i, key) in self.allowed_public_keys.iter().enumerate() {
            ensure!(
                key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
                "Yggdrasil allowed_public_keys[{i}] must contain 64 hex digits"
            );
        }
        Ok(())
    }
}

impl std::fmt::Debug for YggdrasilConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Even peering URIs can contain credentials in their query strings.
        f.debug_struct("YggdrasilConfig")
            .field("private_key_path", &self.private_key_path)
            .field("peers", &self.peers.len())
            .field("listen", &self.listen.len())
            .field("allowed_public_keys", &self.allowed_public_keys.len())
            .finish_non_exhaustive()
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileTunnel {
    auth_token: Option<String>,
    auto_listen_services: Option<bool>,
    allow_unauthenticated: Option<bool>,
    yggdrasil: Option<YggdrasilConfig>,
    endpoints: Option<Vec<FileTunnelEndpoint>>,
    connector: Option<FileTunnelConnector>,
    client: Option<FileTunnelClient>,
    services: Option<Vec<FileTunnelService>>,
    mdns: Option<FileMdns>,
    acme: Option<FileAcmeConfig>,
}

impl std::fmt::Debug for FileTunnel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTunnel")
            .field("auth_token", &self.auth_token.as_ref().map(|_| "***"))
            .field("auto_listen_services", &self.auto_listen_services)
            .field("yggdrasil", &self.yggdrasil)
            .field("endpoints", &self.endpoints)
            .field("connector", &self.connector)
            .field("client", &self.client)
            .field("services", &self.services)
            .field("mdns", &self.mdns)
            .field("acme", &self.acme)
            .finish()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileMdns {
    #[serde(default)]
    enabled: bool,
    domain: Option<String>,
    subdomain: Option<String>,
    listen_addr: Option<String>,
    middlewares: Option<StringOrVec>,
    #[serde(default)]
    minecraft_lan: bool,
    #[serde(default)]
    fake_lan_broadcast: bool,
    motd_prefix: Option<String>,
    discovery: Option<FileClientDiscovery>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTunnelEndpoint {
    listen_addr: String,
    transport: Option<String>,
    quic: Option<FileQuicServer>,
    websocket: Option<FileWebSocketServer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTunnelConnector {
    server_addr: String,
    transport: Option<String>,
    auth_token: Option<String>,
    dial_timeout_ms: Option<i64>,
    quic: Option<FileQuicClient>,
    websocket: Option<FileWebSocketClient>,
    #[serde(default)]
    doh_servers: Option<StringOrVec>,
}

impl std::fmt::Debug for FileTunnelConnector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTunnelConnector")
            .field("server_addr", &self.server_addr)
            .field("transport", &self.transport)
            .field("auth_token", &self.auth_token.as_ref().map(|_| "***"))
            .field("dial_timeout_ms", &self.dial_timeout_ms)
            .field("quic", &self.quic)
            .field("websocket", &self.websocket)
            .field("doh_servers", &self.doh_servers)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTunnelClient {
    server_addr: String,
    transport: Option<String>,
    auth_token: Option<String>,
    listen_addr: Option<String>,
    middleware: Option<String>,
    #[serde(default)]
    fake_lan_broadcast: bool,
    motd_prefix: Option<String>,
    optimizer: Option<FileOptimizerClient>,
    discovery: Option<FileClientDiscovery>,
    websocket: Option<FileWebSocketClient>,
    #[serde(default)]
    doh_servers: Option<StringOrVec>,
}

impl std::fmt::Debug for FileTunnelClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTunnelClient")
            .field("server_addr", &self.server_addr)
            .field("transport", &self.transport)
            .field("auth_token", &self.auth_token.as_ref().map(|_| "***"))
            .field("listen_addr", &self.listen_addr)
            .field("middleware", &self.middleware)
            .field("fake_lan_broadcast", &self.fake_lan_broadcast)
            .field("motd_prefix", &self.motd_prefix)
            .field("optimizer", &self.optimizer)
            .field("discovery", &self.discovery)
            .field("websocket", &self.websocket)
            .field("doh_servers", &self.doh_servers)
            .finish()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileClientDiscovery {
    minecraft_lan: Option<FileMinecraftLanDiscovery>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileMinecraftLanDiscovery {
    #[serde(default)]
    enabled: bool,
    motd_prefix: Option<String>,
}

// These protocol-specific type names appear in Serde errors for malformed sections.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuicServer {
    cert_file: Option<String>,
    key_file: Option<String>,
    use_acme: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuicClient {
    server_name: Option<String>,
    #[serde(default)]
    insecure_skip_verify: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileWebSocketServer {
    cert_file: Option<String>,
    key_file: Option<String>,
    use_acme: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileWebSocketClient {
    server_name: Option<String>,
    #[serde(default)]
    insecure_skip_verify: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTunnelService {
    name: String,
    proto: Option<String>,
    local_addr: String,
    #[serde(default)]
    route_only: bool,
    remote_addr: Option<String>,
    masquerade_host: Option<String>,
    middleware: Option<String>,
    optimizer: Option<FileOptimizer>,
}

impl FileTunnel {
    pub(super) fn into_settings(self) -> anyhow::Result<(TunnelConfig, Option<FileAcmeConfig>)> {
        if let Some(node) = &self.yggdrasil {
            node.validate()?;
        }
        let auth_token = trimmed(self.auth_token);
        let cfg = TunnelConfig {
            auto_listen_services: self.auto_listen_services.unwrap_or(true),
            allow_unauthenticated: self.allow_unauthenticated.unwrap_or(false),
            yggdrasil: self.yggdrasil,
            endpoints: self
                .endpoints
                .unwrap_or_default()
                .into_iter()
                .map(Into::into)
                .collect(),
            connector: self.connector.map(|c| c.into_connector(&auth_token)),
            client: self
                .client
                .map(|c| c.into_client(&auth_token))
                .transpose()?,
            services: self
                .services
                .unwrap_or_default()
                .into_iter()
                .map(FileTunnelService::into_service)
                .collect::<anyhow::Result<_>>()?,
            mdns: self.mdns.map(Into::into).unwrap_or_default(),
            auth_token,
        };
        Ok((cfg, self.acme))
    }
}

fn trimmed(value: Option<String>) -> String {
    value.as_deref().unwrap_or_default().trim().to_string()
}

fn inherited_token(token: Option<String>, parent: &str) -> String {
    token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(parent)
        .to_string()
}

fn transport(value: Option<String>, default: &str) -> String {
    value
        .as_deref()
        .unwrap_or(default)
        .trim()
        .to_ascii_lowercase()
}

impl From<FileTunnelEndpoint> for TunnelEndpointConfig {
    fn from(endpoint: FileTunnelEndpoint) -> Self {
        let quic = endpoint.quic.unwrap_or_default();
        let websocket = endpoint.websocket.unwrap_or_default();
        Self {
            listen_addr: endpoint.listen_addr.trim().to_string(),
            transport: transport(endpoint.transport, "tcp"),
            quic: QuicServerConfig {
                cert_file: trimmed(quic.cert_file),
                key_file: trimmed(quic.key_file),
                use_acme: quic.use_acme,
            },
            websocket: WebSocketServerConfig {
                cert_file: trimmed(websocket.cert_file),
                key_file: trimmed(websocket.key_file),
                use_acme: websocket.use_acme,
            },
        }
    }
}

impl From<FileWebSocketClient> for WebSocketClientConfig {
    fn from(ws: FileWebSocketClient) -> Self {
        Self {
            server_name: trimmed(ws.server_name),
            insecure_skip_verify: ws.insecure_skip_verify,
        }
    }
}

impl FileTunnelConnector {
    fn into_connector(self, parent_token: &str) -> TunnelConnectorConfig {
        TunnelConnectorConfig {
            server_addr: self.server_addr.trim().to_string(),
            transport: transport(self.transport, "auto"),
            auth_token: inherited_token(self.auth_token, parent_token),
            dial_timeout_ms: self.dial_timeout_ms,
            dial_timeout: Duration::from_millis(self.dial_timeout_ms.unwrap_or(5000).max(0) as u64),
            quic: self.quic.map(|q| QuicClientConfig {
                server_name: trimmed(q.server_name),
                insecure_skip_verify: q.insecure_skip_verify,
            }),
            websocket: self.websocket.map(Into::into),
            doh_servers: self
                .doh_servers
                .map(StringOrVec::into_vec)
                .unwrap_or_default(),
        }
    }
}

impl FileTunnelClient {
    fn into_client(self, parent_token: &str) -> anyhow::Result<TunnelClientConfig> {
        let middleware = optional_middleware(self.middleware.as_deref())
            .context("config: tunnel.client invalid middleware")?;
        let (fake_lan_broadcast, motd_prefix) =
            lan_settings(self.discovery, self.fake_lan_broadcast, self.motd_prefix);
        Ok(TunnelClientConfig {
            server_addr: self.server_addr.trim().to_string(),
            transport: transport(self.transport, "auto"),
            auth_token: inherited_token(self.auth_token, parent_token),
            listen_addr: trimmed(self.listen_addr),
            middleware,
            fake_lan_broadcast,
            motd_prefix,
            optimizer: self.optimizer.as_ref().map(FileOptimizerClient::settings),
            websocket: self.websocket.map(Into::into),
            doh_servers: self
                .doh_servers
                .map(StringOrVec::into_vec)
                .unwrap_or_default(),
        })
    }
}

impl FileTunnelService {
    fn into_service(self) -> anyhow::Result<TunnelServiceConfig> {
        let middleware = optional_middleware(self.middleware.as_deref()).with_context(|| {
            format!("config: tunnel.services[{}] invalid middleware", self.name)
        })?;
        Ok(TunnelServiceConfig {
            name: self.name.trim().to_string(),
            proto: transport(self.proto, "tcp"),
            local_addr: self.local_addr.trim().to_string(),
            route_only: self.route_only,
            remote_addr: trimmed(self.remote_addr),
            masquerade_host: trimmed(self.masquerade_host),
            middleware,
            optimizer: self.optimizer.as_ref().map(FileOptimizer::settings),
        })
    }
}

// A nested section overrides both legacy fields, even when one key is omitted.
fn lan_settings(
    discovery: Option<FileClientDiscovery>,
    enabled: bool,
    prefix: Option<String>,
) -> (bool, String) {
    let (enabled, prefix) = match discovery.and_then(|d| d.minecraft_lan) {
        Some(lan) => (lan.enabled, lan.motd_prefix),
        None => (enabled, prefix),
    };
    (enabled, prefix.unwrap_or_else(|| "[Prism] ".into()))
}

impl From<FileMdns> for MdnsConfig {
    fn from(mdns: FileMdns) -> Self {
        let (minecraft_lan, motd_prefix) = lan_settings(
            mdns.discovery,
            mdns.minecraft_lan || mdns.fake_lan_broadcast,
            mdns.motd_prefix,
        );
        let domain = trimmed(mdns.domain);
        Self {
            enabled: mdns.enabled,
            domain: if domain.is_empty() {
                "local".into()
            } else {
                domain.to_ascii_lowercase()
            },
            subdomain: trimmed(mdns.subdomain).to_ascii_lowercase(),
            listen_addr: trimmed(mdns.listen_addr),
            // Unlike a route, mDNS ignores invalid names in a discovery list.
            middlewares: mdns
                .middlewares
                .map(StringOrVec::into_vec)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|s| normalize_middleware_ref(&s).ok())
                .collect(),
            minecraft_lan,
            motd_prefix,
        }
    }
}

#[cfg(test)]
mod tests;
