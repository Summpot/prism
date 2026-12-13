use directories::BaseDirs;
use objc2::{
    class, msg_send,
    runtime::{AnyClass, AnyObject, ClassBuilder, Sel},
    sel,
};
use std::{
    env,
    ffi::CStr,
    path::PathBuf,
    process::Command,
    sync::{Mutex, OnceLock},
};

const REGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

static WAKE: OnceLock<cpui::Waker> = OnceLock::new();
static LINKS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static HANDLER: OnceLock<PathBuf> = OnceLock::new();

extern "C-unwind" fn received(_: &AnyClass, _: Sel, event: &AnyObject, _reply: *mut AnyObject) {
    // SAFETY: NSAppleEventManager passes a live NSAppleEventDescriptor on the
    // main thread. Copy the NSString before returning to its autorelease pool.
    let url = unsafe {
        let descriptor: *mut AnyObject = msg_send![event,paramDescriptorForKeyword:DIRECT_OBJECT];
        if descriptor.is_null() {
            return;
        }
        let string: *mut AnyObject = msg_send![descriptor, stringValue];
        if string.is_null() {
            return;
        }
        let bytes: *const std::ffi::c_char = msg_send![string, UTF8String];
        if bytes.is_null() {
            return;
        }
        CStr::from_ptr(bytes).to_string_lossy().into_owned()
    };
    if !url
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("prism://"))
    {
        return;
    }
    if let Some(exe) = HANDLER.get() {
        let result = Command::new(exe).arg(url).spawn();
        std::process::exit(i32::from(result.is_err()));
    }
    if let Ok(mut links) = LINKS.lock() {
        links.push(url);
    }
    if let Some(wake) = WAKE.get() {
        wake.wake();
    }
}

/// Install before the application finishes launching, so a cold open is not
/// lost. A normal bundle handles events itself. An unbundled developer build
/// also supports a small LaunchServices bundle pointing to this executable.
pub fn install() {
    let Some(mut builder) = ClassBuilder::new(c"PrismURLReceiver", class!(NSObject)) else {
        return;
    };
    let selector = sel!(handleURL:withReplyEvent:);
    // SAFETY: this is a class method with two descriptor arguments, matching
    // the NSAppleEventManager selector. The class lives for the process.
    unsafe {
        builder.add_class_method(selector, received as extern "C-unwind" fn(_, _, _, _));
        let class = builder.register();
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let manager: *mut AnyObject =
            msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let _: () = msg_send![manager,setEventHandler:class,andSelector:selector,forEventClass:GET_URL,andEventID:GET_URL];
        if let Some(arg) = env::args_os().next().map(PathBuf::from)
            && arg.ends_with("prism-url-handler.app/Contents/MacOS/handler")
            && let Ok(exe) = arg.canonicalize()
        {
            let _ = HANDLER.set(exe);
            let _: () = msg_send![app, run];
            std::process::exit(0);
        }
    }
}

pub fn take_links(wake: cpui::Waker) -> Vec<String> {
    let _ = WAKE.set(wake);
    LINKS
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

fn home() -> anyhow::Result<PathBuf> {
    Ok(BaseDirs::new()
        .ok_or_else(|| anyhow::anyhow!("home directory unavailable"))?
        .home_dir()
        .into())
}

pub fn protocol() -> anyhow::Result<()> {
    let exe = env::current_exe()?;
    let app = if let Some(bundle) = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
    {
        bundle.to_owned()
    } else {
        let bundle = home()?.join("Library/Application Support/Prism/prism-url-handler.app");
        let info = bundle.join("Contents");
        let dir = info.join("MacOS");
        std::fs::create_dir_all(&dir)?;
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.prism.url-handler</string>
<key>CFBundleName</key><string>Prism URL Handler</string>
<key>CFBundleExecutable</key><string>handler</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSUIElement</key><true/>
<key>CFBundleURLTypes</key><array><dict>
<key>CFBundleURLName</key><string>Prism</string>
<key>CFBundleURLSchemes</key><array><string>prism</string></array>
</dict></array></dict></plist>"#;
        std::fs::write(info.join("Info.plist"), plist)?;
        let tmp = dir.join(format!("handler-{}", std::process::id()));
        std::os::unix::fs::symlink(exe, &tmp)?;
        std::fs::rename(tmp, dir.join("handler"))?;
        bundle
    };
    anyhow::ensure!(
        Command::new(REGISTER)
            .arg("-f")
            .arg(app)
            .status()?
            .success()
    );
    Ok(())
}

fn agent() -> anyhow::Result<PathBuf> {
    Ok(home()?.join("Library/LaunchAgents/xyz.prism.desktop.plist"))
}

pub fn autostart() -> bool {
    agent().is_ok_and(|p| p.is_file())
}

pub fn set_autostart(on: bool, silent: bool) -> anyhow::Result<()> {
    let path = agent()?;
    if !on {
        return super::write_item(&path, None);
    }
    let exe = env::current_exe()?
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let arg = if silent {
        "<string>--autostart</string>"
    } else {
        ""
    };
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>Label</key><string>xyz.prism.desktop</string>
<key>ProgramArguments</key><array><string>{exe}</string>{arg}</array>
<key>RunAtLoad</key><true/></dict></plist>"#
    );
    super::write_item(&path, Some(plist))
}
