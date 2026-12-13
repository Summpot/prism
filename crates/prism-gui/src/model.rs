//! The application state machine. The view and the tray share actions.
//! No I/O is performed here. Tests drive the same actions and deliver replies
//! explicitly, including delayed messages from a previously selected server.
mod console;
pub mod dialog;
mod session;
mod tasks;

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use prism_native::prism::{
    config::OptimizerClientConfig,
    control::ControlRpcError,
    storage::{ClientCumulativeStats, ClientProfile},
    tunnel::client::ClientStatusSnapshot,
    updater::{ManifestPlatform, UpdateCheckResponse},
};

use crate::{
    admin_api::Access,
    backend::{Command, Observe, Ping},
    extensions::Editor,
    i18n::Strings,
    links,
    logs::Logbook,
    metrics::History,
    navigation::{Navigation, Page},
    preferences::Preferences,
    profiles::Profiles,
};
pub use console::{Console, Grid};
use dialog::{Confirm, Dialog, ProfileEdit};

#[derive(Default)]
pub struct Account {
    pub access: Access,
    pub ready: bool,
    pub guest: bool,
    pub error: Option<ControlRpcError>,
    pub probe: Option<u64>,
    pub next: Option<Instant>,
    pub oauth: Option<OAuth>,
    pub signing_in: Option<u64>,
    pub avatar: Option<cpui::Bitmap>,
}

pub struct OAuth {
    pub state: String,
    pub url: Option<String>,
    pub expires: Instant,
}

#[derive(Default)]
pub struct Update {
    pub auto: Option<Instant>,
    pub checking: Option<u64>,
    pub check: Option<UpdateCheckResponse>,
    pub artifact: Option<ManifestPlatform>,
    pub error: Option<String>,
    pub installing: bool,
    pub reconnect: bool,
    pub prompt: bool,
    pub dismissed: Option<String>,
}

#[derive(Clone, Copy)]
pub enum Retry {
    Connect,
    Storage,
    Account,
    Register,
    Import,
}

pub struct Banner {
    pub title: String,
    pub details: Option<String>,
    pub retry: Option<Retry>,
}

pub struct Notice {
    pub text: String,
    pub until: Instant,
    pub notified: bool,
}

#[derive(Default)]
pub struct Model {
    pub nav: Navigation,
    pub settings_tab: crate::navigation::Tab,
    pub prefs: Preferences,
    pub profiles: Profiles,
    pub status: ClientStatusSnapshot,
    pub totals: ClientCumulativeStats,
    pub history: History,
    pub since: Option<Instant>,
    pub applied_optimizer: Option<OptimizerClientConfig>,
    pub lifetime: bool,
    pub logs: Logbook,
    pub local: Editor,
    pub admin: Console,
    pub account: Account,
    pub update: Update,
    pub quick: String,
    pub quick_protocol: usize,
    pub quick_open: bool,
    pub profile_grid: Grid,
    pub pings: HashMap<String, Ping>,
    pub quick_ping: Option<(String, Ping)>,
    pub dialog: Option<Dialog>,
    pub discard: bool,
    pub form_error: Option<String>,
    pub banner: Option<Banner>,
    pub notice: Option<Notice>,
    pub visible: bool,
    pub isolated: bool,
    pub offline: bool,
    pub has_tray: bool,
    pub registered: Option<bool>,
    pub startup_pending: bool,
    pub quit: bool,
    pub commands: Vec<Command>,
    pub choose_import: bool,
    pub choose_export: bool,
    pub pending_links: VecDeque<String>,
    pending_files: VecDeque<Vec<ClientProfile>>,
    seen: VecDeque<(u64, Instant)>,
    generation: u64,
    counter: u64,
    save_due: Option<Instant>,
    prefs_due: Option<Instant>,
}

impl Model {
    pub fn new(
        prefs: Preferences,
        profiles: Profiles,
        totals: ClientCumulativeStats,
        offline: bool,
    ) -> Self {
        Self {
            prefs,
            profiles,
            totals,
            offline,
            ..Default::default()
        }
    }

    pub fn strings(&self) -> &'static Strings {
        self.prefs.locale.strings()
    }
    pub fn page(&self) -> Page {
        self.nav.current
    }
    pub fn connected(&self) -> bool {
        self.status.running && self.status.state == "connected"
    }
    pub fn running(&self) -> bool {
        self.status.running
    }
    pub fn verified(&self) -> bool {
        self.connected() && self.account.ready && self.account.access.admin()
    }
    pub fn signed_in(&self) -> bool {
        self.connected() && self.account.access.session.authenticated
    }
    pub fn admin_busy(&self) -> bool {
        self.admin.change.is_some()
    }
    pub fn pending_form(&self) -> bool {
        self.admin
            .change
            .is_some_and(|(_, page)| page == Page::Users)
            && matches!(self.dialog, Some(Dialog::Create(_) | Dialog::Edit(_)))
    }
    pub fn pending_activation(&self) -> bool {
        self.dialog.is_none()
            && (!self.pending_links.is_empty()
                || !self.pending_files.is_empty()
                || self.update.prompt)
    }
    pub fn editor(&self, remote: bool) -> &Editor {
        if remote {
            &self.admin.editor
        } else {
            &self.local
        }
    }
    pub fn editor_mut(&mut self, remote: bool) -> &mut Editor {
        if remote {
            &mut self.admin.editor
        } else {
            &mut self.local
        }
    }

    pub fn startup(&mut self, isolated: bool) {
        self.isolated = isolated;
        if !isolated {
            self.commands.push(Command::Register);
            if self.profiles.settings.auto_check_update {
                self.update.auto = Some(Instant::now() + Duration::from_secs(4));
            }
        }
        if self.profiles.active().is_some() && self.profiles.settings.auto_connect {
            self.connect();
        }
    }

    pub fn navigate(&mut self, page: Page) {
        if self.page() == page {
            return;
        }
        self.nav.open(page);
        self.admin.load = None;
        self.admin.next = None;
        self.admin.last = None;
        if page.admin() {
            if self.verified() {
                self.refresh();
            } else if self.connected() {
                self.probe();
            }
        } else if page == Page::Middleware && !self.local.loaded {
            self.load_local();
        }
    }

    pub fn visibility(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible && self.connected() {
            self.probe();
        }
        if visible && self.verified() && self.page().admin() && self.dialog.is_none() {
            self.refresh();
        }
    }

    pub fn show(&mut self, dialog: Dialog) {
        self.discard = false;
        self.form_error = None;
        self.dialog = Some(dialog);
    }
    pub fn close_dialog(&mut self) {
        self.dialog = None;
        self.form_error = None;
        self.discard = false;
        self.account.oauth = None;
        self.account.signing_in = None;
    }

    pub fn fail(&mut self, title: &str, details: Option<String>, retry: Option<Retry>) {
        if self.dialog.is_some() && !matches!(retry, Some(Retry::Storage | Retry::Register)) {
            self.form_error = Some(title.into());
        } else {
            self.banner = Some(Banner {
                title: title.into(),
                details,
                retry,
            });
        }
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            until: Instant::now() + Duration::from_secs(3),
            notified: false,
        });
    }

    pub fn retry(&mut self, action: Retry) {
        self.banner = None;
        match action {
            Retry::Connect => self.connect(),
            Retry::Storage => {
                self.save();
                self.save_preferences();
            }
            Retry::Account => self.probe(),
            Retry::Register => self.register(),
            Retry::Import => self.show(Dialog::Import(String::new())),
        }
    }

    fn ticket(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }
    pub fn save(&mut self) {
        self.save_due = None;
        self.commands.push(Command::Save(self.profiles.clone()));
    }

    pub fn save_preferences(&mut self) {
        self.prefs_due = None;
        self.commands.push(Command::Preferences(self.prefs.clone()));
    }

    pub fn save_optimizer_soon(&mut self) {
        self.save_due = Some(Instant::now() + Duration::from_millis(300));
    }
    pub fn save_window_soon(&mut self) {
        self.prefs_due = Some(Instant::now() + Duration::from_millis(400));
    }

    pub fn flush(&mut self) {
        if self.save_due.is_some() {
            self.save();
        }
        if self.prefs_due.is_some() {
            self.save_preferences();
        }
    }

    fn can_refresh(&self) -> bool {
        self.visible
            && self.verified()
            && self.page().admin()
            && !self.admin.paused.contains(&self.page())
            && self.admin.load.is_none()
            && !self.admin_busy()
            && self.dialog.is_none()
    }

    /// Only schedule timed work that will be consumed by the current view.
    pub fn schedule(&self) -> (Observe, Option<Instant>) {
        let view = match (self.visible, self.page()) {
            (true, Page::Logs) => Observe::Logs,
            (true, Page::Home | Page::Traffic) => Observe::Traffic,
            _ => Observe::None,
        };
        let next = [
            self.save_due,
            self.prefs_due,
            self.update.auto,
            self.can_refresh().then_some(self.admin.next).flatten(),
            (self.visible
                && self.connected()
                && self.account.probe.is_none()
                && self.account.signing_in.is_none())
            .then_some(self.account.next)
            .flatten(),
            self.account.oauth.as_ref().map(|a| a.expires),
            self.notice.as_ref().map(|n| n.until),
        ]
        .into_iter()
        .flatten()
        .min();
        (view, next)
    }

    pub fn tick(&mut self, now: Instant) {
        let due = |at: Option<Instant>| at.is_some_and(|t| now >= t);
        if due(self.save_due) {
            self.save();
        }
        if due(self.prefs_due) {
            self.save_preferences();
        }
        if due(self.notice.as_ref().map(|n| n.until)) {
            self.notice = None;
        }
        if due(self.update.auto) {
            self.update.auto = None;
            if self.profiles.settings.auto_check_update {
                self.check_update();
            }
        }
        if due(self.account.oauth.as_ref().map(|a| a.expires)) {
            self.account.oauth = None;
            self.account.signing_in = None;
            self.fail(self.strings().client_oauth_expired, None, None);
        }
        if self.visible && due(self.account.next) {
            self.probe();
        }
        if self.can_refresh() && due(self.admin.next) {
            self.refresh();
        }
        self.process_links();
        if self.dialog.is_none() && self.visible {
            if let Some(items) = self.pending_files.pop_front() {
                self.show(Dialog::Preview(items));
            } else if self.update.prompt {
                self.update.prompt = false;
                self.show(Dialog::Update);
            }
        }
    }

    pub fn quick_value(&self) -> String {
        let value = self.quick.trim();
        if self.quick_protocol == 0
            || value.contains("://")
            || value.starts_with(['{', '['])
            || value.contains('\n')
        {
            value.into()
        } else {
            format!("{}://{}", links::TRANSPORTS[self.quick_protocol].0, value)
        }
    }

    pub fn edit_profile(&mut self, id: Option<&str>) {
        let value = id
            .and_then(|id| self.profiles.find(id))
            .cloned()
            .unwrap_or_else(links::new_profile);
        self.show(Dialog::Profile(ProfileEdit::new(value)));
    }

    pub fn select_profile(&mut self, id: &str, connect: bool) {
        if self.running() && !self.profiles.selected(id) {
            self.show(Dialog::Confirm(Confirm::Switch(id.into())));
        } else {
            if self.profiles.select(id) {
                self.save();
            }
            if connect && !self.running() {
                self.connect();
            }
        }
    }

    pub fn save_profile(&mut self, profile: ClientProfile, connect: bool) {
        let current = self.profiles.selected(&profile.id);
        let resume = connect || (current && self.running());
        if let Err(reason) = self.profiles.upsert(
            profile,
            connect || (!self.running() && self.profiles.active().is_none()),
        ) {
            self.form_error = Some(self.strings().invalid(reason).into());
            return;
        }
        self.close_dialog();
        self.save();
        if resume {
            self.connect();
        }
        self.toast(self.strings().common_saved);
    }

    pub fn test_address(&mut self, id: &str, address: &str) {
        let s = self.strings();
        let Ok(target) = links::parse_profile(address) else {
            self.fail(s.client_address_invalid, None, None);
            return;
        };
        if id.is_empty() {
            self.quick_ping = Some((target.server_addr.clone(), Ping::Pending));
        } else {
            self.pings.insert(id.into(), Ping::Pending);
        }
        self.commands
            .push(Command::Ping(id.into(), target.server_addr));
    }

    pub fn import_text(&mut self, text: &str, quick: bool) {
        if links::is_callback(text) {
            self.receive_callback(text, true);
            return;
        }
        let items = match links::import(text) {
            Ok(items) => items,
            Err(reason) => {
                self.fail(self.strings().invalid(reason), None, Some(Retry::Import));
                return;
            }
        };
        if quick
            && items.len() == 1
            && items[0].auth_token.is_empty()
            && items[0].listen_addr == links::LISTEN
            && !self.running()
        {
            self.accept_import(items, true);
        } else {
            self.show(Dialog::Preview(items));
        }
    }

    pub fn accept_import(&mut self, items: Vec<ClientProfile>, connect: bool) {
        self.close_dialog();
        self.quick.clear();
        self.quick_protocol = 0;
        self.quick_open = false;
        self.quick_ping = None;
        let id = self.profiles.import(items);
        if let Some(id) = id
            && connect
        {
            self.profiles.select(&id);
        }
        self.save();
        if connect {
            self.connect();
        } else {
            self.navigate(Page::Profiles);
            self.toast(self.strings().client_import_done);
        }
    }

    pub fn register(&mut self) {
        if self.isolated {
            return;
        }
        self.registered = None;
        self.commands.push(Command::Register);
    }

    pub fn set_autostart(&mut self, on: bool, silent: bool) {
        if self.startup_pending || self.isolated {
            return;
        }
        self.startup_pending = true;
        self.commands.push(Command::Autostart(on, silent));
    }
}
#[cfg(test)]
mod tests;
