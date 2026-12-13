//! An update may be prepared while the client is still running. Only the
//! owner of the verified temporary file can proceed to installation.
use std::path::PathBuf;

use minisign_verify::{PublicKey, Signature};

use super::{
    ManifestPlatform, USER_AGENT, bounded_body, parse_minisign_pubkey, parse_minisign_signature,
};

/// A verified asset in a private, randomly named directory. Its name is
/// fixed locally. Manifest versions and URLs are never used as filesystem paths.
pub struct PreparedUpdate {
    work: tempfile::TempDir,
    asset: PathBuf,
    package: Package,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Package {
    Installer,
    AppBundle,
    AppImageArchive,
    AppImage,
    Binary,
}

fn package(url: &str) -> anyhow::Result<Package> {
    let url = url::Url::parse(url)?;
    let path = url.path();
    anyhow::ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && path
                .to_ascii_lowercase()
                .starts_with("/summpot/prism/releases/download/"),
        "invalid Prism release URL"
    );
    if path.ends_with("-setup.exe") {
        Ok(Package::Installer)
    } else if path.ends_with(".app.tar.gz") {
        Ok(Package::AppBundle)
    } else if path.ends_with(".AppImage.tar.gz") {
        Ok(Package::AppImageArchive)
    } else if path.ends_with(".AppImage") {
        Ok(Package::AppImage)
    } else if path.rsplit('/').next().is_some_and(|name| {
        name.starts_with("prism-gui_")
            && (name.ends_with("-unknown-linux-gnu") || name.ends_with("-apple-darwin"))
    }) {
        Ok(Package::Binary)
    } else {
        anyhow::bail!("unsupported Prism update package")
    }
}

pub async fn prepare_update(
    client: &reqwest::Client,
    pubkey: &str,
    target: &ManifestPlatform,
    version: &str,
) -> anyhow::Result<PreparedUpdate> {
    let package = package(&target.url)?;
    let key = parse_minisign_pubkey(pubkey)?;
    let signature = parse_minisign_signature(&target.signature)?;
    tracing::info!(%version, "downloading Prism update");
    let response = client
        .get(&target.url)
        .timeout(std::time::Duration::from_secs(300))
        .header("User-Agent", USER_AGENT)
        .send()
        .await?
        .error_for_status()?;
    let bytes = bounded_body(response, 384 * 1024 * 1024).await?;
    tokio::task::spawn_blocking(move || stage_verified(&bytes, key, signature, package)).await?
}

fn stage_verified(
    bytes: &[u8],
    key: PublicKey,
    signature: Signature,
    package: Package,
) -> anyhow::Result<PreparedUpdate> {
    key.verify(bytes, &signature, false)
        .map_err(|err| anyhow::anyhow!("signature verification failed: {err}"))?;
    let work = tempfile::Builder::new().prefix("prism-update-").tempdir()?;
    let asset = work.path().join(if package == Package::Installer {
        "setup.exe"
    } else {
        "asset"
    });
    std::fs::write(&asset, bytes)?;
    Ok(PreparedUpdate {
        work,
        asset,
        package,
    })
}

impl PreparedUpdate {
    /// Only called once the desktop has persisted pending edits and released its listener.
    pub fn install(self) -> anyhow::Result<()> {
        #[cfg(target_os = "windows")]
        {
            anyhow::ensure!(
                self.package == Package::Installer,
                "expected a Windows installer"
            );
            // Keep the directory alive until CreateProcess has mapped the executable.
            let _work = self.work;
            spawn_windows_installer_and_restart(&self.asset)
        }

        #[cfg(not(windows))]
        {
            if self.package == Package::Binary {
                self_replace::self_replace(&self.asset)?;
                drop(self);
                return restart_app();
            }
            #[cfg(target_os = "linux")]
            if matches!(self.package, Package::AppImage | Package::AppImageArchive) {
                use std::os::unix::fs::PermissionsExt;
                let destination = std::env::var_os("APPIMAGE")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute() && p.is_file())
                    .ok_or_else(|| anyhow::anyhow!("not running an AppImage"))?;
                let source = if self.package == Package::AppImageArchive {
                    self.extract("AppImage")?
                } else {
                    self.asset.clone()
                };
                // Writing through an executing image can fail with ETXTBSY. Install a
                // complete, synced sibling and atomically replace the old path.
                let mut staged = tempfile::NamedTempFile::new_in(destination.parent().unwrap())?;
                std::io::copy(&mut std::fs::File::open(source)?, &mut staged)?;
                staged
                    .as_file()
                    .set_permissions(std::fs::Permissions::from_mode(0o755))?;
                staged.as_file().sync_all()?;
                drop(staged.persist(&destination)?);
                drop(self);
                return restart(&destination);
            }
            #[cfg(target_os = "macos")]
            if self.package == Package::AppBundle {
                return self.replace_bundle();
            }
            anyhow::bail!("wrong package type for this installation")
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn extract(&self, extension: &str) -> anyhow::Result<PathBuf> {
        let status = std::process::Command::new("tar")
            .arg("-xzf")
            .arg(&self.asset)
            .arg("-C")
            .arg(self.work.path())
            .status()?;
        anyhow::ensure!(status.success(), "could not extract update archive");
        let mut entries = std::fs::read_dir(self.work.path())?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|p| !p.is_symlink() && p.extension().is_some_and(|ext| ext == extension));
        let path = entries
            .next()
            .ok_or_else(|| anyhow::anyhow!("missing application in update archive"))?;
        anyhow::ensure!(entries.next().is_none(), "ambiguous update archive");
        Ok(path)
    }

    #[cfg(target_os = "macos")]
    fn replace_bundle(self) -> anyhow::Result<()> {
        let source = self.extract("app")?;
        let exe = std::env::current_exe()?;
        let target = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|ext| ext == "app"))
            .ok_or_else(|| anyhow::anyhow!("expected a running app bundle"))?;
        let work = tempfile::tempdir_in(
            target
                .parent()
                .ok_or_else(|| anyhow::anyhow!("missing bundle parent"))?,
        )?;
        let staged = work.path().join("new.app");
        let backup = work.path().join("previous.app");
        let binary = "Contents/MacOS/prism-gui";
        let status = std::process::Command::new("ditto")
            .arg(&source)
            .arg(&staged)
            .status()?;
        anyhow::ensure!(
            status.success() && staged.join(binary).is_file(),
            "invalid Prism app bundle"
        );
        std::fs::rename(target, &backup)?;
        let result =
            std::fs::rename(&staged, target).and_then(|()| spawn_replacement(&target.join(binary)));
        if let Err(err) = result {
            // Keep the recovery copy if the OS also refuses the rollback.
            let _ = std::fs::rename(target, &staged);
            if std::fs::rename(&backup, target).is_err() {
                let recovery = work.keep();
                anyhow::bail!(
                    "restore previous Prism bundle from {}: {err}",
                    recovery.display()
                );
            }
            return Err(err.into());
        }
        drop(work);
        drop(self);
        std::process::exit(0)
    }
}

pub fn clean_restart_args<I, S>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    // Activations are single-use. A URI may also contain a login credential.
    args.into_iter()
        .filter(|arg| arg.as_ref() != "--autostart" && !arg.as_ref().contains("://"))
        .map(|arg| arg.as_ref().to_owned())
        .collect()
}

#[cfg(windows)]
fn spawn_windows_installer_and_restart(path: &std::path::Path) -> anyhow::Result<()> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("missing installation directory"))?;
    // NSIS requires the final /D= argument to be unquoted, even with spaces.
    let mut destination = std::ffi::OsString::from("/D=");
    destination.push(dir);
    std::process::Command::new(path)
        .args(["/S", "/R"])
        .raw_arg(destination)
        .spawn()?;
    std::process::exit(0)
}

fn spawn_replacement(exe: &std::path::Path) -> std::io::Result<()> {
    let args = clean_restart_args(
        std::env::args_os()
            .skip(1)
            .filter_map(|v| v.into_string().ok()),
    );
    std::process::Command::new(exe)
        .args(args)
        .env("PRISM_RESTART_PID", std::process::id().to_string())
        .spawn()?;
    Ok(())
}

fn restart(exe: &std::path::Path) -> anyhow::Result<()> {
    spawn_replacement(exe)?;
    std::process::exit(0)
}

pub fn restart_app() -> anyhow::Result<()> {
    restart(&std::env::current_exe()?)
}

#[cfg(test)]
mod tests {
    use super::super::{DEFAULT_PUBKEY, platform_keys};
    use super::*;

    #[test]
    fn only_verified_bytes_reach_the_installer() {
        // Offline fixture signed by a disposable test key with minisign -S.
        let key = || {
            parse_minisign_pubkey("RWQak0s5nUZuprjjL0ME53MYEwRW3zh2ArFa+1FsQRUzkentriKONgfY")
                .unwrap()
        };
        let signature = || {
            parse_minisign_signature("dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIG1pbmlzaWduIHNlY3JldCBrZXkKUlVRYWswczVuVVp1cHNrcktzbVJDVUdXT2RMd3dEanhCOUxlMCtXZnVETHNXQVRJMDhyd2t6clpGOHF4WDBZaE9MelpLYWZmSUFsTVpmaVpBVGR0ZTRNcjlmdGlnRnJuVGc4PQp0cnVzdGVkIGNvbW1lbnQ6IFByaXNtIHRlc3QgYXNzZXQKaHcwMDNzREgwZ1FXeXJKdXh6TTZUSE9jUjJnaTVnQnhIQWw1NTNUZEdSa0lZSW1RU21WV3ZCRW1jMlZaR2dHN0Z4anl5NFFRVXZwQzltcTlkcWxPQXc9PQo=").unwrap()
        };
        let valid = b"Prism desktop update test fixture";
        let staged = stage_verified(valid, key(), signature(), Package::Installer).unwrap();
        let path = staged.asset.clone();
        assert_eq!(std::fs::read(&path).unwrap(), valid);
        assert_eq!(path.file_name().unwrap(), "setup.exe");
        drop(staged);
        assert!(!path.exists());
        assert!(stage_verified(b"tampered", key(), signature(), Package::Installer).is_err());
        assert!(
            stage_verified(
                valid,
                parse_minisign_pubkey(DEFAULT_PUBKEY).unwrap(),
                signature(),
                Package::Installer
            )
            .is_err()
        );
    }

    #[test]
    fn selects_only_a_package_for_the_current_installation() {
        assert_eq!(
            platform_keys("linux", "x86_64", false),
            ["linux-x86_64-bin"]
        );
        assert_eq!(platform_keys("macos", "aarch64", true), ["darwin-aarch64"]);
        let url = "https://github.com/Summpot/prism/releases/download/dev/";
        assert_eq!(
            package(&format!("{url}Prism_1.2.3_x64-setup.exe")).unwrap(),
            Package::Installer
        );
        assert_eq!(
            package(&format!("{url}Prism_1.2.3_amd64.AppImage.tar.gz")).unwrap(),
            Package::AppImageArchive
        );
        assert_eq!(
            package(&format!("{url}prism-gui_1.2.3_aarch64-apple-darwin")).unwrap(),
            Package::Binary
        );
        assert!(package(&format!("{url}prism_1.2.3_x64.exe")).is_err());
        assert!(package("https://example.org/prism-setup.exe").is_err());
    }
}
