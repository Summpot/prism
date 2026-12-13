//! Per-user desktop integration. Handles and URI arguments stay native all
//! the way from the shell to cpui-desktop. No command shells parse user input.
use directories::BaseDirs;
use std::{env, path::PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{autostart, protocol, set_autostart};
#[cfg(all(unix, not(target_os = "macos")))]
mod xdg;
#[cfg(all(unix, not(target_os = "macos")))]
pub use xdg::{autostart, protocol, set_autostart};
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::{autostart, protocol, set_autostart};

pub const ID: &str = "xyz.prism.desktop";

pub struct Paths {
    pub data: PathBuf,
    pub preferences: PathBuf,
    pub isolated: bool,
}

impl Paths {
    pub fn resolve() -> Self {
        // An isolated desktop used for testing should never seize the real
        // protocol registration or update the user's login items.
        if let Some(value) = env::var_os("PRISM_GUI_WORKDIR").filter(|s| !s.is_empty()) {
            let data = PathBuf::from(value);
            return Self {
                preferences: data.join("desktop_ui.json"),
                data,
                isolated: true,
            };
        }
        let base = BaseDirs::new();
        let data = prism_native::prism::runtime_paths::resolve_desktop_data_dir();
        #[cfg(target_os = "linux")]
        let data = if data.join("prism.redb").is_file()
            && std::fs::OpenOptions::new()
                .write(true)
                .open(data.join("prism.redb"))
                .is_ok()
        {
            data
        } else {
            base.as_ref()
                .map(|d| d.data_local_dir().join("prism"))
                .unwrap_or(data)
        };
        let preferences = base
            .as_ref()
            .map(|d| d.config_dir().join("prism"))
            .unwrap_or_else(|| data.clone())
            .join("desktop_ui.json");
        #[cfg(target_os = "macos")]
        let preferences = base
            .as_ref()
            .map(|d| d.home_dir().join(".config/prism/desktop_ui.json"))
            .filter(|p| p.is_file() && !preferences.exists())
            .unwrap_or(preferences);
        Self {
            data,
            preferences,
            isolated: false,
        }
    }

    pub fn instance_id(&self) -> String {
        if self.isolated {
            use std::hash::{Hash, Hasher};
            let mut hash = std::hash::DefaultHasher::new();
            self.data.hash(&mut hash);
            format!("{ID}.{:x}", hash.finish())
        } else {
            ID.into()
        }
    }
}

pub fn wait_for_restart() {
    let Some(pid) = env::var("PRISM_RESTART_PID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&p| p > 0 && p != std::process::id() && p <= i32::MAX as u32)
    else {
        return;
    };
    #[cfg(windows)]
    windows::wait_for(pid);
    #[cfg(unix)]
    {
        use std::time::{Duration, Instant};
        let until = Instant::now() + Duration::from_secs(5);
        // SAFETY: signal zero only checks for a live process, with a positive PID.
        while Instant::now() < until && unsafe { libc::kill(pid as i32, 0) } == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

pub fn browse(raw: &str) -> anyhow::Result<()> {
    let url = url::Url::parse(raw)?;
    anyhow::ensure!(
        url.scheme() == "https"
            && matches!(url.host_str(), Some("github.com"))
            && url.username().is_empty()
            && url.password().is_none()
    );
    #[cfg(windows)]
    windows::open(url.as_str())?;
    #[cfg(unix)]
    {
        let command = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        anyhow::ensure!(
            std::process::Command::new(command)
                .arg(url.as_str())
                .status()?
                .success()
        );
    }
    Ok(())
}

#[cfg(unix)]
fn write_item(path: &std::path::Path, content: Option<String>) -> anyhow::Result<()> {
    use std::fs;
    if let Some(body) = content {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, body)?;
    } else if path.is_file() {
        fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_rejects_other_schemes_and_hosts() {
        for url in [
            "file:///tmp/thing",
            "https://github.com@fake.local/a",
            "http://github.com",
            "prism://test",
        ] {
            assert!(browse(url).is_err());
        }
    }
}
