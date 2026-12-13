use directories::BaseDirs;
use std::{env, path::PathBuf, process::Command};

fn desktop(arg: &str) -> anyhow::Result<String> {
    let exe = env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .unwrap_or(env::current_exe()?);
    let exe = exe.to_string_lossy();
    anyhow::ensure!(!exe.contains(['\n', '\r']));
    let quoted = exe
        .replace('\\', r"\\\\")
        .replace('"', r#"\\""#)
        .replace('$', r"\\$")
        .replace(char::from(96), "\\\\\u{60}")
        .replace('%', "%%");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Prism\nExec=\"{quoted}\"{arg}\nIcon=prism\nTerminal=false\nCategories=Network;\n"
    ))
}

fn startup() -> Option<PathBuf> {
    BaseDirs::new().map(|d| d.config_dir().join("autostart/prism.desktop"))
}

pub fn protocol() -> anyhow::Result<()> {
    let base = BaseDirs::new().ok_or_else(|| anyhow::anyhow!("no XDG data directory"))?;
    let path = base.data_dir().join("applications/prism.desktop");
    super::write_item(
        &path,
        Some(desktop(" %u")? + "MimeType=x-scheme-handler/prism;\n"),
    )?;
    anyhow::ensure!(
        Command::new("xdg-mime")
            .args(["default", "prism.desktop", "x-scheme-handler/prism"])
            .status()?
            .success()
    );
    Ok(())
}

pub fn autostart() -> bool {
    startup().is_some_and(|p| p.is_file())
}

pub fn set_autostart(on: bool, silent: bool) -> anyhow::Result<()> {
    let body = if on {
        Some(
            desktop(if silent { " --autostart" } else { "" })? + "X-GNOME-Autostart-enabled=true\n",
        )
    } else {
        None
    };
    super::write_item(
        &startup().ok_or_else(|| anyhow::anyhow!("no XDG config directory"))?,
        body,
    )
}
