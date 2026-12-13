use std::{env, io, ptr};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn wait_for(pid: u32) {
    // SAFETY: the only requested right is SYNCHRONIZE. Close exactly the
    // handle returned by OpenProcess when it succeeds.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, 5000);
            CloseHandle(process);
        }
    }
}

pub fn open(url: &str) -> anyhow::Result<()> {
    let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // SAFETY: wide is NUL-terminated and remains valid throughout ShellExecute.
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            wide.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    anyhow::ensure!(rc as isize > 32);
    Ok(())
}

pub fn protocol() -> anyhow::Result<()> {
    let exe = env::current_exe()?;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(r"Software\Classes\prism")?;
    key.set_value("", &"URL:Prism Protocol")?;
    key.set_value("URL Protocol", &"")?;
    key.create_subkey("DefaultIcon")?
        .0
        .set_value("", &format!("\"{}\",0", exe.display()))?;
    key.create_subkey(r"shell\open\command")?
        .0
        .set_value("", &format!("\"{}\" \"%1\"", exe.display()))?;
    Ok(())
}

pub fn autostart() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN)
        .and_then(|key| key.get_value::<String, _>("Prism"))
        .is_ok_and(|cmd| !cmd.trim().is_empty())
}

pub fn set_autostart(on: bool, silent: bool) -> anyhow::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    if on {
        let arg = if silent { " --autostart" } else { "" };
        key.set_value(
            "Prism",
            &format!("\"{}\"{arg}", env::current_exe()?.display()),
        )?;
    } else if let Err(err) = key.delete_value("Prism")
        && err.kind() != io::ErrorKind::NotFound
    {
        return Err(err.into());
    }
    Ok(())
}
