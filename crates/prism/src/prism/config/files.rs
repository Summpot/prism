//! Startup path precedence, first-run templates and file parsing.

use super::{Config, FileConfig};
use anyhow::Context;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct ResolvedConfigPath {
    pub path: PathBuf,
    pub source: ConfigPathSource,
}

#[derive(Debug, Clone, Copy)]
pub enum ConfigPathSource {
    Flag,
    Env,
    Cwd,
    Default,
}

impl std::fmt::Display for ConfigPathSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigPathSource::Flag => write!(f, "flag"),
            ConfigPathSource::Env => write!(f, "env"),
            ConfigPathSource::Cwd => write!(f, "cwd"),
            ConfigPathSource::Default => write!(f, "default"),
        }
    }
}

pub fn resolve_config_path(
    explicit_flag_path: Option<PathBuf>,
) -> anyhow::Result<ResolvedConfigPath> {
    if let Some(p) = explicit_flag_path {
        let p = normalize_explicit_path(&p)?;
        return Ok(ResolvedConfigPath {
            path: p,
            source: ConfigPathSource::Flag,
        });
    }

    // clap already maps PRISM_CONFIG into the flag value when unset, but keep the design's precedence
    // clear by treating it as "env" when present.
    if let Some(p) = std::env::var_os("PRISM_CONFIG")
        && !p.is_empty()
    {
        let p = normalize_explicit_path(Path::new(&p))?;
        return Ok(ResolvedConfigPath {
            path: p,
            source: ConfigPathSource::Env,
        });
    }

    if let Ok(p) = discover_config_path(Path::new(".")) {
        return Ok(ResolvedConfigPath {
            path: p,
            source: ConfigPathSource::Cwd,
        });
    }

    Ok(ResolvedConfigPath {
        path: default_config_path()?,
        source: ConfigPathSource::Default,
    })
}

fn normalize_explicit_path(p: &Path) -> anyhow::Result<PathBuf> {
    let p = p.to_path_buf();

    if p.as_os_str().is_empty() {
        anyhow::bail!("config: empty config path");
    }

    let meta = fs::metadata(&p);
    if let Ok(m) = meta {
        if m.is_dir() {
            if let Ok(discovered) = discover_config_path(&p) {
                return Ok(discovered);
            }
            return Ok(p.join("prism.toml"));
        }
        return Ok(p);
    }

    // Non-existent path: default to .toml if no extension.
    let mut out = p;
    if out.extension().is_none() {
        out.set_extension("toml");
    }
    Ok(out)
}

fn discover_config_path(dir: &Path) -> anyhow::Result<PathBuf> {
    let candidates = ["prism.toml", "prism.yaml", "prism.yml"];
    for c in candidates {
        let p = dir.join(c);
        if let Ok(m) = fs::metadata(&p)
            && m.is_file()
        {
            return Ok(p);
        }
    }
    anyhow::bail!("config: no prism.* found")
}

fn default_config_path() -> anyhow::Result<PathBuf> {
    // Linux: system-wide default.
    #[cfg(target_os = "linux")]
    {
        return Ok(PathBuf::from("/etc/prism/prism.toml"));
    }

    // Other OSes: per-user config dir.
    #[cfg(not(target_os = "linux"))]
    {
        let proj = crate::prism::runtime_paths::user_project_dirs()
            .context("config: resolve user config dir")?;
        Ok(proj.config_dir().join("prism.toml"))
    }
}

pub fn ensure_config_file(path: &Path) -> anyhow::Result<bool> {
    if path.as_os_str().is_empty() {
        anyhow::bail!("config: empty config path");
    }

    match fs::metadata(path) {
        Ok(m) => {
            if m.is_file() {
                return Ok(false);
            }
            anyhow::bail!(
                "config: {} exists but is not a regular file",
                path.display()
            );
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err).with_context(|| format!("config: stat {}", path.display())),
    }

    let format = config_format(path).map_err(|_| {
        anyhow::anyhow!(
            "config: unsupported config extension {:?} (expected .toml or .yaml/.yml)",
            path.extension()
        )
    })?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("config: mkdir {}", parent.display()))?;
    }

    // Create once (O_EXCL equivalent).
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    let mut f = opts
        .open(path)
        .with_context(|| format!("config: create {}", path.display()))?;
    let token = crate::prism::identity::generate_random_state();
    let content = render_default(format, &token);
    f.write_all(content.as_bytes())
        .with_context(|| format!("config: write {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        if let Some(parent) = path.parent() {
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    Ok(true)
}

enum ConfigFormat {
    Toml,
    Yaml,
}

fn config_format(path: &Path) -> Result<ConfigFormat, String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "toml" => Ok(ConfigFormat::Toml),
        "yaml" | "yml" => Ok(ConfigFormat::Yaml),
        _ => Err(ext),
    }
}

pub fn load_config(path: &Path) -> anyhow::Result<Config> {
    let data = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let text = String::from_utf8_lossy(&data);
    let file: FileConfig = match config_format(path) {
        Ok(ConfigFormat::Toml) => {
            toml::from_str(&text).with_context(|| format!("parse toml {}", path.display()))?
        }
        Ok(ConfigFormat::Yaml) => {
            serde_yaml::from_str(&text).with_context(|| format!("parse yaml {}", path.display()))?
        }
        Err(ext) => anyhow::bail!("config: unsupported config extension {}", ext),
    };
    Config::from_file_config(file)
}

// Each format requires a token argument. A formatting error cannot silently leave a shared credential.
fn render_default(format: ConfigFormat, token: &str) -> String {
    const SCHEMA: &str = "https://raw.githubusercontent.com/Summpot/prism/master/prism.schema.json";
    const INTRO: &str = r#"# Prism configuration (auto-generated)
#
# This file was created because Prism could not find a configuration file at the
# resolved config path.
#
# This default config is meant to be runnable without edits and is focused on
# tunnel mode (frp-like): Prism starts a tunnel server and waits for clients to
# connect and register services.
#
# To expose a service to the public internet, configure the tunnel connector with a
# service remote_addr (for example ":25565"); Prism will auto-listen on that port
# on the server side."#;

    match format {
        ConfigFormat::Toml => format!(
            r#"# $schema={SCHEMA}
{INTRO}

admin_addr = "127.0.0.1:8080"

[tunnel]
auth_token = "{}"
auto_listen_services = true

[[tunnel.endpoints]]
listen_addr = ":7000"
transport = "tcp" # tcp | udp | quic

[logging]
level = "info"
format = "json"
output = "stderr"
add_source = false

[reload]
enabled = true
poll_interval_ms = 1000

[timeouts]
handshake_timeout_ms = 3000
idle_timeout_ms = 0

"#,
            token
        ),
        ConfigFormat::Yaml => format!(
            r#"# yaml-language-server: $schema={SCHEMA}
{INTRO}

admin_addr: "127.0.0.1:8080"

tunnel:
  auth_token: "{}"
  auto_listen_services: true
  endpoints:
    - listen_addr: ":7000"
      transport: "tcp" # tcp | udp | quic

logging:
  level: "info"
  format: "json"
  output: "stderr"
  add_source: false

reload:
  enabled: true
  poll_interval_ms: 1000

timeouts:
  handshake_timeout_ms: 3000
  idle_timeout_ms: 0

"#,
            token
        ),
    }
}

#[cfg(test)]
pub(super) fn load_fixture(text: &str) -> anyhow::Result<Config> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prism.toml");
    std::fs::write(&path, text).unwrap();
    load_config(&path)
}

#[cfg(test)]
#[test]
fn defaults_keep_the_installed_config_and_desktop_data_locations() {
    let config = default_config_path();
    let data = crate::prism::runtime_paths::resolve_desktop_data_dir();

    #[cfg(target_os = "linux")]
    {
        assert_eq!(config.unwrap(), Path::new("/etc/prism/prism.toml"));
        assert_eq!(data, Path::new("/var/lib/prism"));
    }

    #[cfg(not(target_os = "linux"))]
    if let Some(installed) = directories::ProjectDirs::from("com", "summpot", "prism") {
        assert_eq!(config.unwrap(), installed.config_dir().join("prism.toml"));
        assert_eq!(data, installed.data_local_dir());
    } else {
        assert!(config.is_err());
        assert_eq!(data, Path::new("."));
    }
}
