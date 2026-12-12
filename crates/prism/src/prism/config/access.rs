//! File credentials, legacy panel fallback and startup access checks.

use super::{Config, StringOrVec};
use crate::prism::identity::{AuthConfig, GitHubOAuthConfig, default_member_role};
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileAuthConfig {
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    legacy_token: Option<String>,
    #[serde(default)]
    panel_token: Option<String>,
    github: Option<FileGitHubOAuthConfig>,
}

impl std::fmt::Debug for FileAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAuthConfig")
            .field("mode", &self.mode)
            .field("legacy_token", &self.legacy_token.as_ref().map(|_| "***"))
            .field("panel_token", &self.panel_token.as_ref().map(|_| "***"))
            .field("github", &self.github)
            .finish()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileGitHubOAuthConfig {
    #[serde(default)]
    enabled: bool,
    client_id: Option<String>,
    client_secret: Option<String>,
    redirect_uri: Option<String>,
    #[serde(default)]
    admin_users: Option<StringOrVec>,
    #[serde(default)]
    admin_orgs: Option<StringOrVec>,
    #[serde(default)]
    allowed_users: Option<StringOrVec>,
    #[serde(default)]
    allowed_orgs: Option<StringOrVec>,
    default_role: Option<String>,
}

impl std::fmt::Debug for FileGitHubOAuthConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileGitHubOAuthConfig")
            .field("enabled", &self.enabled)
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "***"))
            .field("redirect_uri", &self.redirect_uri)
            .field("admin_users", &self.admin_users)
            .field("admin_orgs", &self.admin_orgs)
            .field("allowed_users", &self.allowed_users)
            .field("allowed_orgs", &self.allowed_orgs)
            .field("default_role", &self.default_role)
            .finish()
    }
}

fn nonblank(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl FileAuthConfig {
    pub(super) fn resolve(self, legacy_panel_token: Option<String>) -> AuthConfig {
        AuthConfig {
            // An absent file mode has historically been empty. The JSON default is different.
            mode: self.mode.unwrap_or_default().trim().to_string(),
            legacy_token: nonblank(self.legacy_token),
            panel_token: nonblank(self.panel_token).or_else(|| nonblank(legacy_panel_token)),
            github: self.github.map(Into::into),
        }
    }
}

impl From<FileGitHubOAuthConfig> for GitHubOAuthConfig {
    fn from(input: FileGitHubOAuthConfig) -> Self {
        Self {
            enabled: input.enabled,
            client_id: input.client_id.unwrap_or_default().trim().to_string(),
            client_secret: input.client_secret.unwrap_or_default().trim().to_string(),
            redirect_uri: nonblank(input.redirect_uri),
            admin_users: input
                .admin_users
                .map(StringOrVec::into_vec)
                .unwrap_or_default(),
            admin_orgs: input
                .admin_orgs
                .map(StringOrVec::into_vec)
                .unwrap_or_default(),
            allowed_users: input
                .allowed_users
                .map(StringOrVec::into_vec)
                .unwrap_or_default(),
            allowed_orgs: input
                .allowed_orgs
                .map(StringOrVec::into_vec)
                .unwrap_or_default(),
            default_role: input
                .default_role
                .unwrap_or_else(default_member_role)
                .trim()
                .to_string(),
        }
    }
}

// The tunnel opt-out must never relax the separate remote admin policy.
pub(super) fn validate(cfg: &Config) -> anyhow::Result<()> {
    if !cfg.tunnel.endpoints.is_empty()
        && cfg.tunnel.auth_token.is_empty()
        && !cfg.auth.is_auth_configured()
        && !cfg.tunnel.allow_unauthenticated
    {
        anyhow::bail!(
            "config: tunnel endpoints configured without authentication; specify tunnel.auth_token or configure [auth] to secure tunnel access"
        );
    }

    if cfg.admin_allow_remote && !cfg.admin_addr.trim().is_empty() && !cfg.auth.is_auth_configured()
    {
        anyhow::bail!(
            "config: admin_allow_remote is enabled with admin_addr '{}' but no administrative authentication is configured; please configure auth.panel_token, auth.legacy_token, or [auth.github] to prevent unauthenticated remote admin access",
            cfg.admin_addr
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::files::load_fixture as load;

    #[test]
    fn nested_auth_overrides_legacy_only_for_a_nonblank_value() {
        let old =
            load("panel_token = ' primary '\n[auth]\npanel_token = '  '\nlegacy_token = '  '")
                .unwrap();
        assert_eq!(old.auth.panel_token.as_deref(), Some("primary"));
        assert!(old.auth.legacy_token.is_none());
        assert_eq!(old.auth.mode, "");

        let cfg = load(
            r#"
panel_token = "ignored"
[auth]
panel_token = "  nested "
mode = " Token "
[auth.github]
enabled = true
client_id = " id "
client_secret = " only-test-secret "
redirect_uri = "  "
admin_users = "Alice"
allowed_orgs = ["example", " Second "]
"#,
        )
        .unwrap();
        assert_eq!(cfg.auth.panel_token.as_deref(), Some("nested"));
        assert_eq!(cfg.auth.mode, "Token");
        assert!(!format!("{:?}", cfg.auth).contains("only-test-secret"));
        let github = cfg.auth.github.unwrap();
        assert_eq!(github.client_id, "id");
        assert_eq!(github.redirect_uri, None);
        assert_eq!(github.admin_users, ["Alice"]);
        assert_eq!(github.allowed_orgs, ["example", " Second "]);
        assert_eq!(github.default_role, "member");
    }

    #[test]
    fn allowing_uncredentialed_tunnels_does_not_enable_remote_admin() {
        let remote = "admin_allow_remote = true\nadmin_addr = '0.0.0.0:0'\n";
        let server =
            "[tunnel]\nallow_unauthenticated = true\n[[tunnel.endpoints]]\nlisten_addr = ':0'\n";
        assert!(load(server).is_ok());
        for empty in [
            "",
            "panel_token = '  '\n",
            "[auth.github]\nenabled=true\nclient_id='  '\n",
        ] {
            let err = load(&format!("{remote}{empty}{server}")).unwrap_err();
            assert!(
                format!("{err:#}").contains("no administrative authentication"),
                "{err:#}"
            );
        }
        let both = format!("{remote}[[tunnel.endpoints]]\nlisten_addr = ':0'");
        let err = load(&both).unwrap_err();
        assert!(
            format!("{err:#}").contains("endpoints configured without authentication"),
            "{err:#}"
        );
        assert!(
            load(&format!(
                "{both}\n[auth.github]\nenabled=true\nclient_id='configured'"
            ))
            .is_ok()
        );
    }

    #[test]
    fn test_auth_config_parsing() {
        let toml = r#"
[auth]
mode = "hybrid"
legacy_token = "old-secret"

[auth.github]
enabled = true
client_id = "gh_id_123"
client_secret = "gh_sec_456"
redirect_uri = "https://example.com/callback"
admin_users = ["Summpot", "alice"]
admin_orgs = "MyOrg"
allowed_users = ["bob"]
default_role = "member"
"#;

        let cfg = load(toml).expect("load_config");
        assert_eq!(cfg.auth.mode, "hybrid");
        assert_eq!(cfg.auth.legacy_token.as_deref(), Some("old-secret"));

        let gh = cfg.auth.github.expect("github config");
        assert!(gh.enabled);
        assert_eq!(gh.client_id, "gh_id_123");
        assert_eq!(gh.client_secret, "gh_sec_456");
        assert_eq!(
            gh.redirect_uri.as_deref(),
            Some("https://example.com/callback")
        );
        assert_eq!(gh.admin_users, vec!["Summpot", "alice"]);
        assert_eq!(gh.admin_orgs, vec!["MyOrg"]);
        assert_eq!(gh.allowed_users, vec!["bob"]);
        assert_eq!(gh.default_role, "member");
    }
}
