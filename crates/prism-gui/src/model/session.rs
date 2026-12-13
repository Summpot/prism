use prism_native::prism::{
    auth,
    control::{ControlErrorCode, ControlPayload, ControlRpcError},
    tunnel::client::ClientStatusSnapshot,
};
use std::{
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

use super::{Account, Console, Dialog, Model, OAuth, Page, Retry, dialog::SignIn};
use crate::{
    admin_api::{self, Purpose, Reply, Request},
    backend::Command,
    links::{self, Callback, Invalid},
    metrics::History,
};

impl Model {
    fn reset_access(&mut self) {
        self.account = Account::default();
        self.admin = Console::default();
        self.since = None;
        if self.dialog.as_ref().is_some_and(Dialog::needs_tunnel) {
            self.close_dialog();
        }
    }

    pub fn connect(&mut self) {
        if self.update.installing {
            return;
        }
        if self.profiles.active().is_none() {
            self.edit_profile(None);
            return;
        }
        match self.profiles.config() {
            Ok(cfg) => {
                self.flush();
                self.generation += 1;
                self.reset_access();
                self.history = History::default();
                self.banner = None;
                self.applied_optimizer = cfg.optimizer.clone();
                self.status = ClientStatusSnapshot {
                    running: true,
                    state: "connecting".into(),
                    server_addr: cfg.server_addr.clone(),
                    transport: cfg.transport.clone(),
                    listen_addr: cfg.listen_addr.clone(),
                    fake_lan_broadcast: cfg.fake_lan_broadcast,
                    ..Default::default()
                };
                self.commands
                    .push(Command::Start(self.generation, Box::new(cfg)));
            }
            Err(reason) => self.fail(self.strings().invalid(reason), None, None),
        }
    }

    pub fn disconnect(&mut self) {
        self.generation += 1;
        self.reset_access();
        self.status = ClientStatusSnapshot::default();
        self.history = History::default();
        self.applied_optimizer = None;
        self.commands.push(Command::Stop);
    }

    pub fn toggle_connection(&mut self) {
        if self.running() {
            self.disconnect();
        } else if self.profiles.active().is_none() && !self.quick.trim().is_empty() {
            self.import_text(&self.quick_value(), true);
        } else {
            self.connect();
        }
    }

    pub(super) fn status_changed(&mut self, run: u64, at: Instant, status: ClientStatusSnapshot) {
        if run != self.generation {
            return;
        }
        let connected = self.connected();
        self.status = status;
        if self.connected() {
            if !connected {
                self.history = History::default();
                self.since = Some(at);
                self.probe();
            }
            self.history.sample(at, &self.status.stats);
        } else if connected {
            self.reset_access();
            self.history = History::default();
        }
    }

    pub fn remote(&mut self, request: Request) -> u64 {
        let ticket = self.ticket();
        self.commands.push(Command::Remote {
            run: self.generation,
            ticket,
            request,
        });
        ticket
    }

    pub fn probe(&mut self) {
        if !self.connected() || self.account.probe.is_some() || self.account.signing_in.is_some() {
            return;
        }
        self.account.next = None;
        self.account.probe = Some(self.remote(Request::Probe));
    }

    pub fn sign_in(&mut self) {
        if !self.connected() {
            self.connect();
            return;
        }
        self.show(Dialog::SignIn(SignIn::default()));
        if !self.account.ready || self.account.error.is_some() {
            self.probe();
        }
    }

    pub fn github(&mut self) {
        if !self.connected() || self.account.signing_in.is_some() {
            return;
        }
        let state = auth::generate_random_state();
        self.form_error = None;
        self.account.oauth = Some(OAuth {
            state: state.clone(),
            url: None,
            expires: Instant::now() + Duration::from_secs(600),
        });
        self.account.signing_in = Some(self.remote(Request::Login(state)));
    }

    pub fn verify_token(&mut self, token: &str) {
        if self.account.signing_in.is_some() {
            return;
        }
        let token = token.trim();
        if !self.connected() {
            self.form_error = Some(self.strings().client_connect_first.into());
            return;
        }
        if token.is_empty() || token.starts_with("***") || token.chars().any(char::is_control) {
            self.form_error = Some(self.strings().client_token_invalid.into());
            return;
        }
        self.form_error = None;
        self.account.oauth = None;
        self.account.signing_in = Some(self.remote(Request::Token(token.into())));
    }

    pub fn receive_callback(&mut self, raw: &str, manual: bool) {
        let s = self.strings();
        if self.account.signing_in.is_some() {
            return;
        }
        let pending = self.account.oauth.as_ref().map(|p| p.state.as_str());
        match links::callback(raw, pending, manual) {
            Ok(Callback::Token { token, username }) => {
                if self.signed_in() && !matches!(self.dialog, Some(Dialog::SignIn(_))) {
                    self.fail(s.client_callback_saved, None, None);
                } else {
                    self.show(Dialog::ReviewToken {
                        token,
                        who: username,
                        address: String::new(),
                    });
                }
            }
            Ok(Callback::Code(code)) if self.connected() => {
                self.form_error = None;
                let device_id = self.profiles.settings.device_id.clone();
                self.account.signing_in = Some(self.remote(Request::Exchange { code, device_id }));
            }
            Ok(Callback::Code(_)) => self.fail(s.client_connect_first, None, None),
            Err(Invalid::State) if pending.is_none() => {
                self.fail(s.client_oauth_unsolicited, None, None)
            }
            Err(Invalid::Denied) => {
                self.account.oauth = None;
                self.fail(s.client_callback_bad, None, None);
            }
            Err(reason) => self.fail(s.invalid(reason), None, None),
        }
    }

    /// Legacy token callbacks may open a fresh install. Get a destination from
    /// the user, establish an anonymous tunnel, then ask for verification. Never
    /// save or send a token merely because the OS delivered a URI.
    pub fn connect_for_callback(&mut self, address: &str) {
        if self.running() || !matches!(self.dialog, Some(Dialog::ReviewToken { .. })) {
            return;
        }
        if self.profiles.active().is_none() {
            let Ok(profile) = links::parse_profile(address) else {
                self.form_error = Some(self.strings().client_address_invalid.into());
                return;
            };
            if !profile.auth_token.is_empty() || profile.listen_addr != links::LISTEN {
                self.form_error = Some(self.strings().client_address_invalid.into());
                return;
            }
            self.profiles.import(vec![profile]);
            self.save();
        }
        self.form_error = None;
        self.connect();
    }

    pub fn enqueue(&mut self, raw: &str) {
        let raw = raw.trim();
        let Some((scheme, rest)) = raw.split_once("://") else {
            return;
        };
        if raw.len() > links::MAX_IMPORT || self.pending_links.len() >= 128 {
            return;
        }
        // Some launchers deliver the same URL via both argv and an OS event.
        // Coalesce the burst, preserving case-sensitive codes, then let the
        // user open the same link again if they canceled the first time.
        let now = Instant::now();
        while self
            .seen
            .front()
            .is_some_and(|(_, time)| now.duration_since(*time) >= Duration::from_secs(2))
        {
            self.seen.pop_front();
        }
        let mut hash = std::hash::DefaultHasher::new();
        scheme.to_ascii_lowercase().hash(&mut hash);
        rest.hash(&mut hash);
        let key = hash.finish();
        if self.seen.iter().any(|(id, _)| *id == key)
            || self.pending_links.iter().any(|uri| uri == raw)
        {
            return;
        }
        self.seen.push_back((key, now));
        if self.seen.len() > 128 {
            self.seen.pop_front();
        }
        if links::is_callback(raw) && self.account.oauth.is_some() {
            self.pending_links.push_front(raw.into());
        } else {
            self.pending_links.push_back(raw.into());
        }
    }

    pub(super) fn process_links(&mut self) {
        while let Some(raw) = self.pending_links.front() {
            let auth = links::is_callback(raw);
            if self.dialog.is_some()
                && !(auth
                    && matches!(self.dialog, Some(Dialog::SignIn(_)))
                    && self.account.signing_in.is_none())
            {
                return;
            }
            let raw = self.pending_links.pop_front().unwrap();
            if auth {
                self.receive_callback(&raw, false);
            } else {
                match links::parse_profile(&raw) {
                    Ok(p) => self.show(Dialog::Preview(vec![p])),
                    Err(reason) => {
                        self.fail(self.strings().invalid(reason), None, Some(Retry::Import))
                    }
                }
            }
        }
    }

    fn access_received(&mut self, result: admin_api::Result<Reply>) {
        self.account.probe = None;
        let previously_verified = self.verified();
        let had_admin = self.account.access.admin();
        let mut retry = 30;
        match result {
            Ok(Reply::Access(access)) => {
                if had_admin
                    && (!access.admin()
                        || self.account.access.session.user_id != access.session.user_id)
                {
                    self.admin = Console::default();
                    if self.dialog.as_ref().is_some_and(Dialog::needs_tunnel)
                        && !matches!(self.dialog, Some(Dialog::SignIn(_)))
                    {
                        self.close_dialog();
                    }
                }
                if self.account.access.session.avatar_url != access.session.avatar_url {
                    self.account.avatar = None;
                    if let Some(url) = &access.session.avatar_url {
                        self.commands.push(Command::Avatar(url.clone()));
                    }
                }
                if access.session.authenticated {
                    self.account.guest = false;
                }
                self.account.access = access;
                self.account.error = None;
                self.account.ready = true;
                if (!previously_verified || !self.admin.loaded.contains(&self.page()))
                    && self.verified()
                    && self.page().admin()
                {
                    self.refresh();
                }
            }
            Err(error) => {
                self.account.error = Some(error);
                self.account.ready = false;
                retry = 3;
            }
            _ => return,
        }
        self.account.next = Some(Instant::now() + Duration::from_secs(retry));
    }

    pub(super) fn reply(
        &mut self,
        ticket: u64,
        purpose: Purpose,
        result: admin_api::Result<Reply>,
    ) {
        let s = self.strings();
        match purpose {
            Purpose::Probe if self.account.probe == Some(ticket) => self.access_received(result),
            Purpose::Load(page) if self.admin.load == Some((ticket, page)) => {
                self.admin.load = None;
                self.admin.schedule(page);
                match result {
                    Ok(Reply::Data(items)) => {
                        if page != Page::ServerMiddleware || !self.admin.editor.dirty() {
                            if page == Page::Users {
                                self.admin.identify_token(&items, &self.profiles);
                            }
                            self.admin.populate(items);
                            if page == Page::ServerTraffic {
                                self.admin.history.record(
                                    Instant::now(),
                                    &self.admin.stats,
                                    Duration::from_secs(7),
                                );
                            }
                        }
                        self.admin.loaded.insert(page);
                        self.admin.last = Some(Instant::now());
                        self.admin.error = None;
                    }
                    Err(err) => self.admin_error(page, err, false),
                    _ => (),
                }
            }
            Purpose::Change(page) if self.admin.change == Some((ticket, page)) => {
                let form = self.pending_form();
                self.admin.change = None;
                let revoking_current = std::mem::take(&mut self.admin.revoking_current);
                match result {
                    Ok(Reply::Data(items)) => {
                        self.admin.error = None;
                        if form {
                            self.close_dialog();
                        }
                        if revoking_current
                            && matches!(
                                items.as_slice(),
                                [ControlPayload::AuthRevokeToken { revoked: true }]
                            )
                        {
                            self.profiles.credential(String::new(), None);
                            self.save();
                            self.disconnect();
                            self.toast(s.admin_revoked_current);
                            return;
                        }
                        for item in items {
                            self.changed(item);
                        }
                        if self.page().admin() {
                            self.refresh();
                        }
                    }
                    Err(err) => {
                        if err.code == ControlErrorCode::NotFound && page == Page::Connections {
                            self.toast(s.admin_closed_already);
                            self.refresh();
                        } else {
                            self.admin_error(page, err, form);
                            if self.page() != page {
                                self.refresh();
                            } else {
                                self.admin.schedule(page);
                            }
                        }
                    }
                    _ => (),
                }
            }
            Purpose::Token | Purpose::Login | Purpose::Exchange
                if self.account.signing_in == Some(ticket) =>
            {
                self.account.signing_in = None;
                match result {
                    Ok(Reply::Browser(url)) => {
                        if let Some(oauth) = self.account.oauth.as_mut() {
                            oauth.url = Some(url.clone());
                            self.commands.push(Command::Browser(url));
                        }
                    }
                    Ok(Reply::Credential(token, identity)) => {
                        self.profiles.credential(token, Some(identity));
                        self.save();
                        self.close_dialog();
                        self.connect();
                        self.toast(s.client_sign_in_success);
                    }
                    Err(_) => {
                        self.account.oauth = None;
                        self.form_error = Some(
                            if purpose == Purpose::Exchange {
                                s.client_github_exchange_failed
                            } else {
                                s.client_authorization_failed
                            }
                            .into(),
                        );
                    }
                    _ => (),
                }
            }
            _ => (), // a dismissed dialog or a reply from the previous tunnel
        }
    }

    fn admin_error(&mut self, page: Page, err: ControlRpcError, form: bool) {
        let s = self.strings();
        let label = if err.message.contains("negotiated") {
            s.admin_unsupported
        } else {
            s.admin_failure
        };
        if matches!(
            err.code,
            ControlErrorCode::Unauthorized | ControlErrorCode::Forbidden
        ) {
            self.probe();
        }
        if form {
            self.form_error = Some(label.into());
        } else if self.page() != page {
            self.fail(label, Some(err.message), None);
        } else {
            self.admin.error = Some((page, err));
        }
    }

    fn changed(&mut self, response: ControlPayload) {
        let s = self.strings();
        match response {
            ControlPayload::Reload { seq } => {
                self.admin.seq = Some(seq);
                self.toast(s.admin_reload_done.replace("{seq}", &seq.to_string()));
            }
            ControlPayload::ConnectionClosed { .. } => self.toast(s.admin_closed),
            ControlPayload::AuthUser(user) => {
                self.toast(s.admin_role_done);
                // The server binds an identity to the lifetime of the channel.
                // Reconnect to pick up our own role or ACL change immediately.
                if self.account.access.session.user_id.as_ref() == Some(&user.id) {
                    self.connect();
                }
            }
            ControlPayload::AuthCreateToken { raw_token, .. } => {
                self.show(Dialog::Secret(raw_token))
            }
            ControlPayload::AuthRevokeToken { revoked } => self.toast(if revoked {
                s.admin_revoke_done
            } else {
                s.admin_failure
            }),
            ControlPayload::MiddlewareConfigUpdated { name, config, .. } => {
                self.admin.editor.commit(&name, config);
                self.toast(s.middleware_saved.replace("{name}", &name));
            }
            ControlPayload::MiddlewareConfigReset { name, .. } => {
                self.admin.editor.commit(&name, Default::default());
                self.toast(s.middleware_reset_ok.replace("{name}", &name));
            }
            _ => (),
        }
    }
}
