//! Signed in-app updater. Checks the GitHub release manifest, verifies the
//! asset with minisign, then replaces the running binary.

use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod install;
pub use install::{PreparedUpdate, clean_restart_args, prepare_update, restart_app};

pub(crate) const USER_AGENT: &str = "Prism-Client-Updater";

pub const DEFAULT_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDYyQkZCRDc2OEM4QjQxNzQKUldSMFFZdU1kcjIvWW81cTdBZU9MTkZ6T2QvazhFWWM2RTU1T2tJUUVIOFYwSlgwYmQwUmk1Z0kK";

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
    let raw = raw.trim();
    let decode = |value: &str| {
        value
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("RW"))
            .find_map(|line| PublicKey::from_base64(line).ok())
    };
    PublicKey::from_base64(raw)
        .ok()
        .or_else(|| decode(raw))
        .or_else(|| {
            let bytes = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
            decode(std::str::from_utf8(&bytes).ok()?)
        })
        .ok_or_else(|| anyhow::anyhow!("invalid Minisign public key"))
}

pub fn parse_minisign_signature(raw: &str) -> anyhow::Result<Signature> {
    let raw = raw.trim();
    anyhow::ensure!(!raw.is_empty(), "signature is empty");
    Signature::decode(raw)
        .ok()
        .or_else(|| {
            let bytes = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
            Signature::decode(std::str::from_utf8(&bytes).ok()?).ok()
        })
        .ok_or_else(|| anyhow::anyhow!("invalid Minisign signature"))
}

/// Keep the existing platform keys for bundled apps. A standalone binary
/// takes a binary update, never a macOS bundle or a Linux AppImage archive.
pub fn current_platform_keys() -> &'static [&'static str] {
    let bundled = match std::env::consts::OS {
        "macos" => std::env::current_exe().is_ok_and(|exe| {
            exe.ancestors()
                .any(|p| p.extension().is_some_and(|e| e == "app"))
        }),
        "linux" => std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()),
        _ => false,
    };
    platform_keys(std::env::consts::OS, std::env::consts::ARCH, bundled)
}

fn platform_keys(os: &str, arch: &str, bundled: bool) -> &'static [&'static str] {
    match (os, arch, bundled) {
        ("windows", "x86_64", _) => &["windows-x86_64", "windows-x86_64-nsis"],
        ("windows", "aarch64", _) => &["windows-aarch64", "windows-aarch64-nsis"],
        ("linux", "x86_64", true) => &["linux-x86_64", "linux-x86_64-appimage"],
        ("linux", "aarch64", true) => &["linux-aarch64", "linux-aarch64-appimage"],
        ("linux", "x86_64", false) => &["linux-x86_64-bin"],
        ("linux", "aarch64", false) => &["linux-aarch64-bin"],
        ("macos", "x86_64", true) => &["darwin-x86_64"],
        ("macos", "aarch64", true) => &["darwin-aarch64"],
        ("macos", "x86_64", false) => &["darwin-x86_64-bin"],
        ("macos", "aarch64", false) => &["darwin-aarch64-bin"],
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
        .find(|part| (7..=64).contains(&part.len()) && part.bytes().all(|c| c.is_ascii_hexdigit()))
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
        let parse = |v: &str| semver::Version::parse(v.trim().trim_start_matches('v'));
        return matches!(
            (parse(current_ver), parse(remote_ver)),
            (Ok(current), Ok(remote)) if remote.cmp_precedence(&current).is_gt()
        );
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
) -> anyhow::Result<(
    UpdateCheckResponse,
    Option<(UpdateManifest, ManifestPlatform)>,
)> {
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

    let manifest: UpdateManifest = serde_json::from_slice(&bounded_body(resp, 1024 * 1024).await?)?;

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
        version: if available {
            Some(manifest.version.clone())
        } else {
            None
        },
        date: if available {
            manifest.pub_date.clone()
        } else {
            None
        },
        body: if available {
            manifest.notes.clone()
        } else {
            None
        },
        channel: channel.to_string(),
    };

    let update_data = if available {
        matched_platform.map(|p| (manifest, p))
    } else {
        None
    };

    Ok((response, update_data))
}

/// Single-step API for callers that do not need to drain a running client.
/// The desktop uses prepare_update and releases its listener before installing.
pub async fn download_and_install_update(
    client: &reqwest::Client,
    pubkey_str: &str,
    target_platform: &ManifestPlatform,
    version: &str,
) -> anyhow::Result<()> {
    prepare_update(client, pubkey_str, target_platform, version)
        .await?
        .install()
}

async fn bounded_body(mut response: reqwest::Response, limit: usize) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        response
            .content_length()
            .is_none_or(|len| len <= limit as u64),
        "update is too large"
    );
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(chunk.len() <= limit - data.len(), "update is too large");
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

#[cfg(test)]
mod tests;
