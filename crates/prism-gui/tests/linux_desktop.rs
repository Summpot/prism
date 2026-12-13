//! Real CPUI windows and a private StatusNotifierWatcher, exercised in release CI.
//! Run with xvfb-run -a dbus-run-session -- cargo test -p prism-gui --test linux_desktop -- --ignored
#![cfg(target_os = "linux")]

use prism_native::prism::storage::{ClientAppSettings, ClientProfile, StorageEngine};
use std::{
    net::TcpListener,
    process::{Child, Command},
    time::Duration,
};
use tokio::{
    sync::mpsc,
    time::{sleep, timeout},
};
use x11rb::{
    connection::Connection as _,
    protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask, MapState, Window},
};
use zbus::{
    Connection, Proxy,
    zvariant::{OwnedValue, Value},
};

struct Panel(mpsc::UnboundedSender<String>);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Panel {
    fn register_status_notifier_item(&self, name: &str) {
        let _ = self.0.send(name.to_owned());
    }
}

struct Desktop(Child);
impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn expect_label(menu: &Proxy<'_>, id: i32, text: &str) {
    timeout(Duration::from_secs(8), async {
        loop {
            let label: zbus::Result<OwnedValue> = menu.call("GetProperty", &(id, "label")).await;
            if label.ok().and_then(|l| String::try_from(l).ok()).as_deref() == Some(text) {
                return;
            }
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("tray menu item {id} did not become {text}"));
}

async fn click(menu: &Proxy<'_>, id: i32) {
    let _: () = menu
        .call("Event", &(id, "clicked", Value::new(0_i32), 0u32))
        .await
        .unwrap();
}

fn windows(x: &x11rb::rust_connection::RustConnection, root: Window) -> Vec<Window> {
    // Ignore Winit's invisible helpers. The Xvfb server has no other clients.
    x.query_tree(root)
        .unwrap()
        .reply()
        .unwrap()
        .children
        .into_iter()
        .filter(|&id| {
            x.get_window_attributes(id)
                .unwrap()
                .reply()
                .is_ok_and(|a| a.map_state == MapState::VIEWABLE)
                && x.get_geometry(id)
                    .unwrap()
                    .reply()
                    .is_ok_and(|g| g.width >= 880 && g.height >= 600)
        })
        .collect()
}

#[tokio::test]
#[ignore = "requires its own Xvfb display and private dbus-run-session"]
async fn silent_launch_tray_activation_and_close_to_tray() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    std::fs::write(
        root.join("desktop_ui.json"),
        r#"{"locale":"en","close_to_tray":true}"#,
    )
    .unwrap();
    // Keep the transport at the handshake, listening only on loopback. The
    // tray must allow cancellation during connection establishment.
    let relay = TcpListener::bind("127.0.0.1:0").unwrap();
    relay.set_nonblocking(true).unwrap();
    let local = TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = ClientProfile {
        id: "studio".into(),
        name: "Studio".into(),
        server_addr: relay.local_addr().unwrap().to_string(),
        transport: "tcp".into(),
        auth_token: String::new(),
        listen_addr: local.local_addr().unwrap().to_string(),
        fake_lan_broadcast: false,
    };
    let prefs = ClientAppSettings {
        auto_connect: false,
        active_profile_id: Some(profile.id.clone()),
        ..Default::default()
    };
    let path = root.join("prism.redb");
    StorageEngine::open(&path)
        .unwrap()
        .save_client_state(&[profile], &prefs)
        .unwrap();
    drop(local);

    let (send, mut recv) = mpsc::unbounded_channel();
    let bus: Connection = zbus::connection::Builder::session()
        .unwrap()
        .name("org.kde.StatusNotifierWatcher")
        .unwrap()
        .serve_at("/StatusNotifierWatcher", Panel(send))
        .unwrap()
        .build()
        .await
        .unwrap();
    let (x, screen) = x11rb::connect(None).unwrap();
    let desktop = x.setup().roots[screen].root;
    let mut process = Desktop(
        Command::new(env!("CARGO_BIN_EXE_prism-gui"))
            .env("PRISM_GUI_WORKDIR", root)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("PRISM_RESTART_PID")
            .arg("--autostart")
            .spawn()
            .unwrap(),
    );
    let service = timeout(Duration::from_secs(10), recv.recv())
        .await
        .unwrap()
        .unwrap();
    let menu = Proxy::new(&bus, service.as_str(), "/MenuBar", "com.canonical.dbusmenu")
        .await
        .unwrap();
    let tray = Proxy::new(
        &bus,
        service.as_str(),
        "/StatusNotifierItem",
        "org.kde.StatusNotifierItem",
    )
    .await
    .unwrap();
    let lang: serde_json::Value =
        serde_json::from_str(include_str!("../../../messages/en.json")).unwrap();
    let label = |key: &str| lang[key].as_str().unwrap();

    expect_label(&menu, 1, label("tray_open")).await;
    assert!(windows(&x, desktop).is_empty());
    expect_label(&menu, 2, label("tray_connect")).await;
    click(&menu, 2).await;
    expect_label(&menu, 2, label("tray_disconnect")).await;
    let _stream = timeout(Duration::from_secs(8), async {
        loop {
            if let Ok((s, _)) = relay.accept() {
                return s;
            }
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    click(&menu, 2).await;
    expect_label(&menu, 2, label("tray_connect")).await;
    let _: () = tray.call("Activate", &(0_i32, 0_i32)).await.unwrap();
    expect_label(&menu, 1, label("tray_hide")).await;
    let window = timeout(Duration::from_secs(8), async {
        loop {
            if let [id] = windows(&x, desktop).as_slice() {
                return *id;
            }
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    let atom = |name: &[u8]| x.intern_atom(false, name).unwrap().reply().unwrap().atom;
    let event = ClientMessageEvent::new(
        32,
        window,
        atom(b"WM_PROTOCOLS"),
        [atom(b"WM_DELETE_WINDOW"), 0, 0, 0, 0],
    );
    x.send_event(false, window, EventMask::NO_EVENT, event)
        .unwrap()
        .check()
        .unwrap();
    x.flush().unwrap();
    expect_label(&menu, 1, label("tray_open")).await;
    assert!(process.0.try_wait().unwrap().is_none());
    click(&menu, 1).await;
    expect_label(&menu, 1, label("tray_hide")).await;
    click(&menu, 1).await;
    expect_label(&menu, 1, label("tray_open")).await;
    expect_label(&menu, 4, label("tray_exit")).await;
    click(&menu, 4).await;
    let status = timeout(Duration::from_secs(8), async {
        loop {
            if let Some(status) = process.0.try_wait().unwrap() {
                return status;
            }
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    assert!(status.success());
    assert_eq!(
        StorageEngine::open(&path)
            .unwrap()
            .load_profiles()
            .unwrap()
            .len(),
        1
    );
}
