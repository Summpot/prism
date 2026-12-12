//! Signed in-app updater. Checks the GitHub release manifest, verifies the
//! asset with minisign, then replaces the running binary.

use std::collections::HashMap;
#[allow(unused_imports)]
use std::path::PathBuf;
use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};

pub(crate) const USER_AGENT: &str = "Prism-Client-Updater";

pub const DEFAULT_PUBKEY: &str =
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDYyQkZCRDc2OEM4QjQxNzQKUldSMFFZdU1kcjIvWW81cTdBZU9MTkZ6T2QvazhFWWM2RTU1T2tJUUVIOFYwSlgwYmQwUmk1Z0kK";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResponse {
    pub available: bool,
    pub current_version: String,
    pub version: Option<String>,
    pub date: Option<String>,
    pub body: Option<String>,
    pub channel: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestPlatform {
    pub signature: String,
    pub url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub platforms: HashMap<String, ManifestPlatform>,
}

pub fn parse_minisign_pubkey(raw: &str) -> anyhow::Result<PublicKey> {
    let trimmed = raw.trim();
    if let Ok(pk) = PublicKey::from_base64(trimmed) {
        return Ok(pk);
    }
    if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD.decode(trimmed) {
        if let Ok(s) = String::from_utf8(decoded_bytes) {
            for line in s.lines() {
                let l = line.trim();
                if l.starts_with("RW") {
                    if let Ok(pk) = PublicKey::from_base64(l) {
                        return Ok(pk);
                    }
                }
            }
        }
    }
    for line in trimmed.lines() {
        let l = line.trim();
        if l.starts_with("RW") {
            if let Ok(pk) = PublicKey::from_base64(l) {
                return Ok(pk);
            }
        }
    }
    anyhow::bail!("failed to parse Minisign public key from provided configuration")
}

pub fn parse_minisign_signature(raw: &str) -> anyhow::Result<Signature> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::bail!("signature is empty");
    }
    // 1. Try decoding directly as raw multiline format
    if let Ok(sig) = Signature::decode(trimmed) {
        return Ok(sig);
    }
    // 2. Try decoding from base64 (Tauri updater format)
    if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD.decode(trimmed) {
        if let Ok(s) = String::from_utf8(decoded_bytes) {
            if let Ok(sig) = Signature::decode(&s) {
                return Ok(sig);
            }
        }
    }
    anyhow::bail!("failed to parse Minisign signature: invalid format or encoding")
}

pub fn current_platform_keys() -> &'static [&'static str] {
    platform_keys(std::env::consts::OS, std::env::consts::ARCH)
}

fn platform_keys(os: &str, arch: &str) -> &'static [&'static str] {
    match (os, arch) {
        ("windows", "x86_64") => &["windows-x86_64"],
        ("windows", "aarch64") => &["windows-aarch64"],
        ("macos", "x86_64") => &["darwin-x86_64"],
        ("macos", "aarch64") => &["darwin-aarch64"],
        ("linux", "x86_64") => &["linux-x86_64"],
        ("linux", "aarch64") => &["linux-aarch64"],
        _ => &[],
    }
}

fn extract_commit_identifier(version: &str, notes: Option<&str>) -> Option<String> {
    let from_notes = notes
        .and_then(|text| text.rsplit_once('('))
        .and_then(|(_, suffix)| suffix.split_once(')'))
        .map(|(hash, _)| hash.trim());

    from_notes
        .into_iter()
        .chain(version.split(['.', '-', '+']))
        .find(|part| part.len() >= 7 && part.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

pub fn is_version_newer(
    current_ver: &str,
    remote_ver: &str,
    remote_notes: Option<&str>,
    remote_pub_date: Option<&str>,
    is_dev: bool,
) -> bool {
    if !is_dev {
        return remote_ver > current_ver;
    }

    let local_commit = env!("PRISM_COMMIT_HASH").trim().to_ascii_lowercase();
    let local_build_time: u64 = env!("PRISM_BUILD_TIME").parse().unwrap_or(0);
    let remote_commit = extract_commit_identifier(remote_ver, remote_notes);
    dev_update_available(
        &local_commit,
        local_build_time,
        remote_commit.as_deref(),
        remote_pub_date,
        remote_ver != current_ver,
    )
}

// A matching short hash wins over publication time. Without a usable pair
// of timestamps, prefer a known hash change to the version string.
fn dev_update_available(
    local_commit: &str,
    built_at: u64,
    remote_commit: Option<&str>,
    published: Option<&str>,
    version_changed: bool,
) -> bool {
    let comparable =
        remote_commit.filter(|_| !local_commit.is_empty() && local_commit != "unknown");
    if let Some(remote) = comparable
        && (remote.starts_with(local_commit) || local_commit.starts_with(remote))
    {
        return false;
    }
    if built_at > 0
        && let Some(seconds) = published
            .and_then(|date| humantime::parse_rfc3339(date).ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
        && seconds > 0
    {
        return seconds > built_at;
    }
    comparable.is_some() || version_changed
}

fn signed_platform(manifest: &UpdateManifest, keys: &[&str]) -> Option<ManifestPlatform> {
    for key in keys {
        let Some(platform) = manifest.platforms.get(*key) else {
            continue;
        };
        if !platform.signature.trim().is_empty() {
            return Some(platform.clone());
        }
        tracing::warn!(platform = %key, "platform manifest entry has empty signature; skipping");
    }
    None
}

pub async fn check_update(
    client: &reqwest::Client,
    channel: &str,
    current_version: &str,
) -> anyhow::Result<(UpdateCheckResponse, Option<(UpdateManifest, ManifestPlatform)>)> {
    let is_dev = channel == "dev";
    let endpoint = if is_dev {
        "https://github.com/Summpot/prism/releases/download/dev/latest.json"
    } else {
        "https://github.com/Summpot/prism/releases/latest/download/latest.json"
    };

    let resp = client
        .get(endpoint)
        .header("User-Agent", USER_AGENT)
        .send()
        .await?
        .error_for_status()?;

    let manifest: UpdateManifest = resp.json().await?;

    let matched_platform = signed_platform(&manifest, current_platform_keys());
    let is_newer = is_version_newer(
        current_version,
        &manifest.version,
        manifest.notes.as_deref(),
        manifest.pub_date.as_deref(),
        is_dev,
    );

    let has_platform = matched_platform.is_some();
    let available = is_newer && has_platform;

    let response = UpdateCheckResponse {
        available,
        current_version: current_version.to_string(),
        version: if available { Some(manifest.version.clone()) } else { None },
        date: if available { manifest.pub_date.clone() } else { None },
        body: if available { manifest.notes.clone() } else { None },
        channel: channel.to_string(),
    };

    let update_data = if available {
        matched_platform.map(|p| (manifest, p))
    } else {
        None
    };

    Ok((response, update_data))
}

pub async fn download_and_install_update(
    client: &reqwest::Client,
    pubkey_str: &str,
    target_platform: &ManifestPlatform,
    version: &str,
) -> anyhow::Result<()> {
    tracing::info!(url = %target_platform.url, version = %version, "downloading update asset");

    let resp = client
        .get(&target_platform.url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await?
        .error_for_status()?;

    let asset_bytes = resp.bytes().await?;

    // 1. Minisign verification
    let pk = parse_minisign_pubkey(pubkey_str)?;
    let sig = parse_minisign_signature(&target_platform.signature)
        .map_err(|e| anyhow::anyhow!("failed to decode signature: {e}"))?;
    pk.verify(&asset_bytes, &sig, false)
        .map_err(|e| anyhow::anyhow!("signature verification failed: {e}"))?;

    tracing::info!("update asset signature verified successfully");

    // 2. Perform installation
    let filename = target_platform
        .url
        .rsplit('/')
        .next()
        .unwrap_or("update.bin");

    let temp_dir = std::env::temp_dir();
    let temp_asset_path = temp_dir.join(format!("prism-update-{}-{}", version, filename));
    std::fs::write(&temp_asset_path, &asset_bytes)?;

    #[cfg(target_os = "windows")]
    {
        if filename.ends_with(".exe") {
            tracing::info!(path = ?temp_asset_path, "spawning Windows NSIS installer to update Prism");
            spawn_windows_installer_and_restart(&temp_asset_path)?;
        } else {
            anyhow::bail!("unsupported Windows update package format: {filename}");
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        let target_path = if filename.ends_with(".tar.gz") {
            let unpack_dir = temp_dir.join(format!("prism-unpack-{}", version));
            let _ = std::fs::create_dir_all(&unpack_dir);
            let status = std::process::Command::new("tar")
                .args(["-xzf", temp_asset_path.to_str().unwrap(), "-C", unpack_dir.to_str().unwrap()])
                .status()?;
            if !status.success() {
                anyhow::bail!("failed to extract Linux update tarball");
            }

            let mut extracted: Option<PathBuf> = None;
            if let Ok(entries) = std::fs::read_dir(&unpack_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().map(|e| e == "AppImage").unwrap_or(false)
                        || p.file_name().map(|n| n.to_string_lossy().contains("AppImage")).unwrap_or(false)
                    {
                        extracted = Some(p);
                        break;
                    }
                }
            }
            extracted.ok_or_else(|| anyhow::anyhow!("no AppImage found in downloaded update archive"))?
        } else {
            temp_asset_path
        };

        let mut perms = std::fs::metadata(&target_path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&target_path, perms)?;

        if let Ok(appimage_path) = std::env::var("APPIMAGE") {
            tracing::info!(source = ?target_path, target = ?appimage_path, "replacing running AppImage");
            std::fs::copy(&target_path, &appimage_path)?;
            let args = clean_restart_args(std::env::args().skip(1));
            let pid = std::process::id();
            std::process::Command::new(&appimage_path)
                .args(args)
                .env("PRISM_RESTART_PID", pid.to_string())
                .spawn()?;
            std::process::exit(0);
        } else {
            self_replace::self_replace(&target_path)?;
            restart_app()?;
        }
    }

    #[cfg(target_os = "macos")]
    {
        if filename.ends_with(".tar.gz") {
            let unpack_dir = temp_dir.join(format!("prism-unpack-{}", version));
            let _ = std::fs::create_dir_all(&unpack_dir);
            let status = std::process::Command::new("tar")
                .args(["-xzf", temp_asset_path.to_str().unwrap(), "-C", unpack_dir.to_str().unwrap()])
                .status()?;
            if !status.success() {
                anyhow::bail!("failed to extract macOS app tarball");
            }

            // Find extracted .app directory
            let mut extracted_app: Option<PathBuf> = None;
            if let Ok(entries) = std::fs::read_dir(&unpack_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().map(|e| e == "app").unwrap_or(false) {
                        extracted_app = Some(p);
                        break;
                    }
                }
            }

            if let Some(app_bundle) = extracted_app {
                let current_exe = std::env::current_exe()?;
                // Current exe is inside Prism.app/Contents/MacOS/prism
                let target_app = current_exe
                    .ancestors()
                    .find(|p| p.extension().map(|e| e == "app").unwrap_or(false))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("/Applications/Prism.app"));

                tracing::info!(source = ?app_bundle, target = ?target_app, "replacing macOS app bundle");
                let _ = std::process::Command::new("cp")
                    .args(["-R", app_bundle.to_str().unwrap(), target_app.to_str().unwrap()])
                    .status();

                let _ = std::process::Command::new("open")
                    .args(["-n", target_app.to_str().unwrap()])
                    .spawn();
                std::process::exit(0);
            } else {
                anyhow::bail!("no .app bundle found in downloaded archive");
            }
        } else {
            self_replace::self_replace(&temp_asset_path)?;
            restart_app()?;
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        self_replace::self_replace(&temp_asset_path)?;
        restart_app()?;
    }

    Ok(())
}

pub fn clean_restart_args<I, S>(raw_args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    raw_args
        .into_iter()
        .map(|s| s.as_ref().to_string())
        .filter(|a| a != "--autostart")
        .collect()
}

#[cfg(target_os = "windows")]
fn spawn_windows_installer_and_restart(installer_path: &std::path::Path) -> anyhow::Result<()> {
    let current_exe = std::env::current_exe()?;
    let install_dir = current_exe
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    tracing::info!(
        installer = ?installer_path,
        install_dir = ?install_dir,
        "spawning Windows installer directly to perform silent update and restart"
    );

    let mut cmd = std::process::Command::new(installer_path);
    cmd.arg("/S").arg("/R");
    if !install_dir.is_empty() {
        cmd.arg(format!("/D={install_dir}"));
    }
    cmd.spawn()?;

    std::process::exit(0);
}

pub fn restart_app() -> anyhow::Result<()> {
    let current_exe = std::env::current_exe()?;
    let args = clean_restart_args(std::env::args().skip(1));
    let pid = std::process::id();
    tracing::info!(exe = ?current_exe, pid, args = ?args, "restarting Prism client");
    std::process::Command::new(current_exe)
        .args(args)
        .env("PRISM_RESTART_PID", pid.to_string())
        .spawn()?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests;
