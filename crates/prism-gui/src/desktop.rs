//! Native window and shell lifecycle. A tray-only launch need not create a
//! hidden window. Closing the last window keeps the Tokio owner alive only
//! when there is a tray icon to bring the user back.
use std::{sync::Arc, time::Instant};

use cpui::{App, AppControl, Bitmap, Options, Ui, Window};
use cpui_desktop::{Acquired, SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use cpui_notify::{Notification, Notifications};
use prism_native::prism::storage::StorageEngine;

use crate::{
    backend::Bridge,
    i18n::Language,
    integration::{self, Paths},
    model::Model,
    preferences::{MIN_HEIGHT, MIN_WIDTH, Preferences},
    profiles::LocalData,
    views,
};

pub fn icon() -> Bitmap {
    Bitmap::from_png(include_bytes!("../../prism/icons/icon.png")).expect("embedded Prism icon")
}

pub fn options(prefs: &Preferences, logo: &Bitmap) -> Options {
    let (light, dark) = prefs.themes();
    Options::new("Prism")
        .app_id(integration::ID)
        .icon(logo.clone())
        .size(prefs.width, prefs.height)
        .min_size(MIN_WIDTH, MIN_HEIGHT)
        .centered()
        .themes(light, dark)
        .appearance(prefs.appearance())
        .locale(prefs.locale.locale())
}

pub fn run() -> anyhow::Result<()> {
    integration::wait_for_restart();
    #[cfg(target_os = "macos")]
    integration::macos::install();
    let paths = Paths::resolve();
    let instance = match SingleInstance::acquire(&paths.instance_id())? {
        Acquired::Forwarded => return Ok(()),
        Acquired::Held(instance) => instance,
    };
    let _ = rustls::crypto::ring::default_provider().install_default();
    prism_native::prism::logging::init_desktop_or_test_subscriber();
    let legacy = (!paths.isolated).then(prism_native::prism::runtime_paths::legacy_profiles_path);
    let data = LocalData::open(&paths.data, legacy.as_deref());
    let mut model = Model::new(
        Preferences::load(&paths.preferences),
        data.profiles,
        data.totals,
        data.storage.is_none(),
    );
    let mut silent = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--autostart" {
            silent = true;
        } else {
            model.enqueue(&arg.to_string_lossy());
        }
    }
    silent &= model.pending_links.is_empty();
    let logo = icon();
    let options = options(&model.prefs, &logo);
    let desktop = Desktop {
        model,
        logo,
        instance,
        storage: data.storage,
        paths,
        silent,
        bridge: None,
        tray: None,
        tray_state: None,
        notifications: None,
        notified_error: None,
        close_requested: false,
        minimize: false,
    };
    cpui::run_in_background(options, desktop)?;
    Ok(())
}

#[derive(PartialEq)]
struct TrayState {
    lang: Language,
    visible: bool,
    running: bool,
    tooltip: String,
    installing: bool,
}

struct Desktop {
    model: Model,
    logo: Bitmap,
    bridge: Option<Bridge>,
    tray: Option<Tray>,
    tray_state: Option<TrayState>,
    notifications: Option<Notifications>,
    notified_error: Option<String>,
    close_requested: bool,
    minimize: bool,
    silent: bool,
    storage: Option<Arc<StorageEngine>>,
    paths: Paths,
    // Release the instance only after the DB and background tasks have drained.
    instance: SingleInstance,
}

impl Desktop {
    fn init(&mut self, app: &mut AppControl<'_>) {
        self.instance.wake_with(app.waker());
        self.tray = Tray::new(integration::ID, &self.logo)
            .map_err(|err| tracing::warn!(%err,"system tray unavailable"))
            .ok();
        self.model.has_tray = self.tray.is_some();
        if let Some(tray) = &self.tray {
            tray.wake_with(app.waker());
        }
        self.notifications = Notifications::new("Prism", app.waker()).ok();
        self.bridge = Some(
            Bridge::new(
                app.waker(),
                self.storage.take(),
                self.paths.preferences.clone(),
            )
            .expect("start desktop runtime"),
        );
        self.model.startup(self.paths.isolated);
        self.minimize = self.silent && !self.model.has_tray;
    }

    fn pump(&mut self) {
        let Some(bridge) = &self.bridge else {
            return;
        };
        for event in bridge.events() {
            self.model.event(event);
        }
        self.model.tick(Instant::now());
        self.submit();
    }

    fn submit(&mut self) {
        if let Some(bridge) = &self.bridge {
            for command in self.model.commands.drain(..) {
                bridge.submit(command);
            }
            let (view, next) = self.model.schedule();
            bridge.schedule(view, next);
        }
        self.update_tray();
    }

    fn update_tray(&mut self) {
        let Some(tray) = &self.tray else {
            return;
        };
        let m = &self.model;
        let s = m.strings();
        let active = if m.connected() {
            &m.status.server_addr
        } else {
            s.client_connecting
        };
        let tooltip = if m.running() {
            s.tray_running.replace("{0}", active)
        } else {
            s.tray_idle.into()
        };
        let state = TrayState {
            lang: m.prefs.locale,
            visible: m.visible,
            running: m.running(),
            tooltip,
            installing: m.update.installing,
        };
        if self.tray_state.as_ref() != Some(&state) {
            tray.set_tooltip(&state.tooltip);
            let toggle = if m.running() {
                s.tray_disconnect
            } else {
                s.tray_connect
            };
            let visibility = if m.visible {
                TrayItem::new("hide", s.tray_hide)
            } else {
                TrayItem::new("show", s.tray_open)
            };
            tray.set_menu(
                &TrayMenu::new()
                    .item(visibility)
                    .item(TrayItem::new("toggle", toggle).disabled(m.update.installing))
                    .separator()
                    .item(TrayItem::new("quit", s.tray_exit).disabled(m.update.installing)),
            );
            self.tray_state = Some(state);
        }
    }

    fn notify_background(&mut self) {
        if self.model.visible {
            self.notified_error = None;
            return;
        }
        let Some(notify) = self.notifications.as_ref() else {
            return;
        };
        if let Some(note) = &mut self.model.notice
            && !note.notified
        {
            note.notified = true;
            let _ = notify.send(
                "prism.notice",
                Notification::new("Prism").body(&note.text).silent(true),
            );
        }
        if let Some(error) = &self.model.banner
            && self.notified_error.as_ref() != Some(&error.title)
        {
            self.notified_error = Some(error.title.clone());
            let _ = notify.send("prism.error", Notification::new("Prism").body(&error.title));
        }
    }
}

impl App for Desktop {
    fn close_requested(&mut self, _: Window) -> bool {
        if self.model.update.installing && !self.model.has_tray {
            return false;
        }
        self.close_requested = true;
        true
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        let first = self.bridge.is_none();
        if first {
            self.init(app);
        }
        let open = app.windows().contains(&Window::MAIN);
        let mut visible =
            open && app.is_window_visible(Window::MAIN) && !app.is_window_minimized(Window::MAIN);
        let mut show = (first && (!self.silent || !self.model.has_tray)) || app.reopened();
        let mut hide = false;
        if std::mem::take(&mut self.close_requested) {
            self.model.flush();
            if (!self.model.prefs.close_to_tray || !self.model.has_tray)
                && !self.model.update.installing
            {
                self.model.quit = true;
            }
        }
        for activation in self.instance.activations() {
            for arg in activation.args() {
                self.model.enqueue(&arg.to_string_lossy());
            }
            show = true;
            self.minimize = false;
        }
        #[cfg(target_os = "macos")]
        for url in integration::macos::take_links(app.waker()) {
            self.model.enqueue(&url);
            show = true;
        }
        if self
            .notifications
            .as_ref()
            .is_some_and(|n| !n.clicked().is_empty())
        {
            show = true;
        }
        for event in self.tray.iter().flat_map(Tray::events) {
            match event {
                TrayEvent::Clicked => {
                    if visible {
                        hide = true;
                    } else {
                        show = true;
                    }
                }
                TrayEvent::Menu(id) => match id.as_str() {
                    "show" => show = true,
                    "hide" => hide = true,
                    "toggle" => {
                        if !self.model.running() && self.model.profiles.active().is_none() {
                            show = true;
                        }
                        self.model.toggle_connection();
                    }
                    "quit" => self.model.quit = true,
                    _ => (),
                },
                _ => (),
            }
        }
        if show {
            if open {
                app.focus_window(Window::MAIN);
            } else {
                app.open_window(Window::MAIN, options(&self.model.prefs, &self.logo));
            }
            visible = true;
        } else if hide {
            // Wayland cannot hide an already mapped surface. Closing and
            // reopening one window works there, and on Windows and macOS.
            app.close_window(Window::MAIN);
            visible = false;
        } else if open && self.minimize {
            app.minimize_window(Window::MAIN);
            self.minimize = false;
            visible = false;
        }
        self.model.visibility(visible);
        self.pump();
        self.notify_background();
        if self.model.quit {
            app.quit();
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.minimize {
            ui.waker().wake();
        }
        if !ui.window_maximized() {
            let (w, h) = ui.window_size();
            let (w, h) = (w.round() as u32, h.round() as u32);
            if w >= MIN_WIDTH
                && h >= MIN_HEIGHT
                && (w, h) != (self.model.prefs.width, self.model.prefs.height)
            {
                self.model.prefs.width = w;
                self.model.prefs.height = h;
                self.model.save_window_soon();
            }
        }
        views::show(&mut self.model, ui, &self.logo);
        self.submit();
        if self.model.quit {
            ui.quit();
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.model.flush();
        self.submit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn second_launch_forwards_the_entire_uri_and_wakes_the_first_instance() {
        let id = format!(
            "{}.test.{}.{}",
            integration::ID,
            std::process::id(),
            rand::random::<u32>()
        );
        let Acquired::Held(instance) = SingleInstance::acquire_with(&id, ["first"]).unwrap() else {
            panic!("unexpected duplicate");
        };
        let (send, receive) = std::sync::mpsc::channel();
        instance.wake_with(cpui::Waker::new(move || {
            let _ = send.send(());
        }));
        let link = "prism://relay.test:7443?name=工作室%20A&transport=quic";
        assert!(matches!(
            SingleInstance::acquire_with(&id, [link]).unwrap(),
            Acquired::Forwarded
        ));
        receive
            .recv_timeout(Duration::from_secs(5))
            .expect("wake on activation");
        let activations = instance.activations().collect::<Vec<_>>();
        assert_eq!(activations.len(), 1);
        let mut m = Model::default();
        for arg in activations[0].args() {
            m.enqueue(&arg.to_string_lossy());
        }
        m.tick(Instant::now());
        assert!(
            matches!(m.dialog,Some(crate::model::dialog::Dialog::Preview(ref v)) if v.len()==1 && v[0].name=="工作室 A")
        );
        assert_eq!(instance.activations().count(), 0);
    }
}
