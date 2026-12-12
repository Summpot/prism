//! ACME file and environment precedence. Issuance and renewal live in prism::acme.

use super::{AcmeConfig, StringOrVec};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileCloudflareConfig {
    api_token: Option<String>,
    zone_id: Option<String>,
    propagation_timeout_secs: Option<u64>,
}

impl std::fmt::Debug for FileCloudflareConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileCloudflareConfig")
            .field("api_token", &self.api_token.as_ref().map(|_| "***"))
            .field("zone_id", &self.zone_id)
            .field("propagation_timeout_secs", &self.propagation_timeout_secs)
            .finish()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileAcmeConfig {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    domains: Option<StringOrVec>,
    email: Option<String>,
    directory_url: Option<String>,
    storage_dir: Option<String>,
    cert_file: Option<String>,
    key_file: Option<String>,
    renew_before_days: Option<u32>,
    #[serde(default)]
    auto_renew: Option<bool>,
    cloudflare: Option<FileCloudflareConfig>,
}

impl From<FileAcmeConfig> for AcmeConfig {
    fn from(input: FileAcmeConfig) -> Self {
        input.resolve(|name| std::env::var(name).ok())
    }
}

impl FileAcmeConfig {
    // Explicit blank values suppress environment fallback. The long Cloudflare
    // variable name takes precedence over the legacy short name.
    fn resolve(self, env: impl Fn(&str) -> Option<String>) -> AcmeConfig {
        let mut domains = self.domains.map(StringOrVec::into_vec).unwrap_or_default();
        domains.retain(|domain| !domain.trim().is_empty());
        let mut config = AcmeConfig {
            enabled: self.enabled,
            domains,
            email: self
                .email
                .or_else(|| env("ACME_EMAIL"))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            storage_dir: self.storage_dir.unwrap_or_default().trim().to_string(),
            cert_file: self.cert_file.unwrap_or_default().trim().to_string(),
            key_file: self.key_file.unwrap_or_default().trim().to_string(),
            ..Default::default()
        };
        if let Some(url) = self.directory_url {
            config.directory_url = url.trim().to_string();
        }
        if let Some(days) = self.renew_before_days {
            config.renew_before_days = days;
        }
        if let Some(renew) = self.auto_renew {
            config.auto_renew = renew;
        }
        let cloudflare = self.cloudflare.unwrap_or_default();
        let lookup = |field: Option<String>, long: &str, short: &str| {
            field
                .or_else(|| env(long))
                .or_else(|| env(short))
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        config.cloudflare.api_token =
            lookup(cloudflare.api_token, "CLOUDFLARE_API_TOKEN", "CF_API_TOKEN");
        config.cloudflare.zone_id = lookup(cloudflare.zone_id, "CLOUDFLARE_ZONE_ID", "CF_ZONE_ID");
        if let Some(timeout) = cloudflare.propagation_timeout_secs {
            config.cloudflare.propagation_timeout_secs = timeout.max(5);
        }
        config
    }
}

#[cfg(test)]
mod tests {
    use super::super::files::load_fixture as load;
    use super::super::{Config, FileConfig};
    use super::FileAcmeConfig;

    #[test]
    fn top_level_acme_replaces_nested_legacy_section_as_a_unit() {
        let cfg = load(
            r#"
[acme]
domains = [" first.test ", "  ", "*.second.test"]
email = " "
directory_url = " staging "
[acme.cloudflare]
api_token = " "
zone_id = " zone "
propagation_timeout_secs = 0
[tunnel.acme]
enabled = true
cert_file = "legacy.pem"
"#,
        )
        .unwrap();
        let acme = cfg.acme.unwrap();
        assert!(!acme.enabled);
        assert!(acme.cert_file.is_empty());
        assert_eq!(acme.domains, [" first.test ", "*.second.test"]);
        assert_eq!(acme.email, None);
        assert_eq!(acme.directory_url, "staging");
        assert!(acme.cloudflare.api_token.is_empty());
        assert_eq!(acme.cloudflare.zone_id, "zone");
        assert_eq!(acme.cloudflare.propagation_timeout_secs, 5);
        assert_eq!(acme.renew_before_days, 30);
        assert!(acme.auto_renew);

        let legacy = load(
            r#"
[tunnel.acme]
cert_file = " local.pem "
auto_renew = false
email = " test@example.test "
[tunnel.acme.cloudflare]
api_token = "local-secret"
zone_id = ""
"#,
        )
        .unwrap()
        .acme
        .unwrap();
        assert_eq!(legacy.cert_file, "local.pem");
        assert!(!legacy.auto_renew);
        assert_eq!(legacy.email.as_deref(), Some("test@example.test"));
        assert_eq!(legacy.directory_url, "production");
        assert_eq!(legacy.cloudflare.propagation_timeout_secs, 120);
        assert!(!format!("{legacy:?}").contains("local-secret"));
    }

    #[test]
    fn cloudflare_precedence_is_identical_with_or_without_a_provider_table() {
        for text in ["", "[cloudflare]\n"] {
            let settings: FileAcmeConfig = toml::from_str(text).unwrap();
            let config = settings.resolve(|key| Some(format!(" {key} ")));
            assert_eq!(config.email.as_deref(), Some("ACME_EMAIL"));
            assert_eq!(config.cloudflare.api_token, "CLOUDFLARE_API_TOKEN");
            assert_eq!(config.cloudflare.zone_id, "CLOUDFLARE_ZONE_ID");

            let settings: FileAcmeConfig = toml::from_str(text).unwrap();
            let config = settings.resolve(|key| key.starts_with("CF_").then(|| key.to_owned()));
            assert_eq!(config.email, None);
            assert_eq!(config.cloudflare.api_token, "CF_API_TOKEN");
            assert_eq!(config.cloudflare.zone_id, "CF_ZONE_ID");
        }
        let explicit: FileAcmeConfig =
            toml::from_str("email = ''\n[cloudflare]\napi_token=' local '\nzone_id = ' '").unwrap();
        let config = explicit.resolve(|key| panic!("unexpected lookup of {key}"));
        assert_eq!(config.email, None);
        assert_eq!(config.cloudflare.api_token, "local");
        assert!(config.cloudflare.zone_id.is_empty());
    }

    #[test]
    fn test_acme_config_parsing() {
        let toml_content = r#"
[acme]
enabled = true
domains = ["tunnel.example.com", "*.tunnel.example.com"]
email = "admin@example.com"
directory_url = "staging"
renew_before_days = 25
auto_renew = true

[acme.cloudflare]
api_token = "cf-token-12345"
zone_id = "zone-id-67890"
propagation_timeout_secs = 60

[tunnel]
auth_token = "tunnel-secret"

[[tunnel.endpoints]]
listen_addr = ":7001"
transport = "quic"

[tunnel.endpoints.quic]
use_acme = true

[[tunnel.endpoints]]
listen_addr = ":7002"
transport = "wss"
"#;
        let fc: FileConfig = toml::from_str(toml_content).expect("parse toml with acme");
        let cfg = Config::from_file_config(fc).expect("convert to runtime config");

        let acme = cfg.acme.expect("acme should be configured");
        assert!(acme.enabled);
        assert_eq!(
            acme.domains,
            vec!["tunnel.example.com", "*.tunnel.example.com"]
        );
        assert_eq!(acme.email.as_deref(), Some("admin@example.com"));
        assert_eq!(acme.directory_url, "staging");
        assert_eq!(acme.renew_before_days, 25);
        assert!(acme.auto_renew);
        assert_eq!(acme.cloudflare.api_token, "cf-token-12345");
        assert_eq!(acme.cloudflare.zone_id, "zone-id-67890");
        assert_eq!(acme.cloudflare.propagation_timeout_secs, 60);

        assert_eq!(cfg.tunnel.endpoints.len(), 2);
        let ep0 = &cfg.tunnel.endpoints[0];
        assert_eq!(ep0.transport, "quic");
        assert_eq!(ep0.quic.use_acme, Some(true));
        assert!(ep0.quic.should_use_acme(true));

        let ep1 = &cfg.tunnel.endpoints[1];
        assert_eq!(ep1.transport, "wss");
        assert_eq!(ep1.websocket.use_acme, None);
        assert!(ep1.websocket.should_use_acme(true));
        assert!(!ep1.websocket.should_use_acme(false));
    }
}
