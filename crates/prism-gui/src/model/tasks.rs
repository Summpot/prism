use prism_native::prism::{auth::UserRole, control::ControlMethod as Method};

use super::{Confirm, Dialog, Model, Page, Retry, Update};
use crate::{
    admin_api::Request,
    backend::{Command, Event, LocalEdit},
    links,
    profiles::UpdateChannel,
};

impl Model {
    pub fn refresh(&mut self) {
        let page = self.page();
        if !self.verified() || !page.admin() || self.admin_busy() || self.admin.load.is_some() {
            return;
        }
        if page == Page::ServerMiddleware && self.admin.editor.dirty() {
            return;
        }
        self.admin.next = None;
        let ticket = self.remote(Request::Load(page));
        self.admin.load = Some((ticket, page));
    }

    pub fn change(&mut self, method: Method) {
        if !self.verified() || self.admin_busy() {
            return;
        }
        self.form_error = None;
        self.admin.load = None;
        self.admin.revoking_current = matches!(&method, Method::AuthRevokeToken { token_id }
            if self.admin.current_token.as_ref() == Some(token_id));
        let page = self.page();
        let ticket = self.remote(Request::Change(page, method));
        self.admin.change = Some((ticket, page));
    }

    pub fn load_local(&mut self) {
        if !self.local.pending {
            self.local.pending = true;
            self.local.error = None;
            self.commands.push(Command::Local(LocalEdit::Load));
        }
    }

    pub fn edit_middleware(&mut self, remote: bool, reset: bool) {
        let editor = self.editor(remote);
        let name = editor.name.clone();
        if editor.pending || name.is_empty() {
            return;
        }
        if reset {
            if remote {
                self.change(Method::ResetMiddlewareConfig { name });
            } else {
                self.local.pending = true;
                self.commands.push(Command::Local(LocalEdit::Reset(name)));
            }
        } else if let Some(config) = editor.config() {
            if remote {
                self.change(Method::PutMiddlewareConfig { name, config });
            } else {
                self.local.pending = true;
                self.commands
                    .push(Command::Local(LocalEdit::Apply(name, config)));
            }
        } else {
            self.fail(self.strings().middleware_validation, None, None);
        }
    }

    pub fn confirm(&mut self, action: Confirm) {
        let s = self.strings();
        self.close_dialog();
        match action {
            Confirm::Delete(id) => {
                if self.running() && self.profiles.selected(&id) {
                    self.disconnect();
                }
                self.pings.remove(&id);
                self.profiles.remove(&id);
                self.save();
                self.toast(s.client_profile_deleted);
            }
            Confirm::Switch(id) => {
                if self.profiles.select(&id) {
                    self.save();
                    self.connect();
                }
            }
            Confirm::SignOut => {
                self.profiles.credential(String::new(), None);
                self.save();
                self.disconnect();
                self.toast(s.client_signed_out);
            }
            Confirm::ClearLogs => {
                self.logs.entries.clear();
                self.commands.push(Command::ClearLogs);
            }
            Confirm::ClearStats => self.commands.push(Command::ResetStats),
            Confirm::ResetMiddleware(remote) => self.edit_middleware(remote, true),
            Confirm::DiscardMiddleware(remote, next) => self.editor_mut(remote).select(&next),
            Confirm::Reload => self.change(Method::Reload),
            Confirm::Close(id) => self.change(Method::CloseConnection { id }),
            Confirm::Role(user) => {
                let role = if user.role == UserRole::Admin {
                    UserRole::Member
                } else {
                    UserRole::Admin
                };
                self.change(Method::PutAuthUser {
                    user_id: user.id,
                    role,
                    service_rules: user.service_rules,
                });
            }
            Confirm::Revoke(token_id, _) => self.change(Method::AuthRevokeToken { token_id }),
        }
    }

    pub fn check_update(&mut self) {
        if self.update.installing || self.update.checking.is_some() {
            return;
        }
        let ticket = self.ticket();
        self.update.auto = None;
        self.update.checking = Some(ticket);
        self.update.error = None;
        self.update.check = None;
        self.update.artifact = None;
        self.update.prompt = false;
        self.commands.push(Command::Check(
            ticket,
            self.profiles.settings.update_channel.clone(),
        ));
    }

    pub fn set_channel(&mut self, channel: UpdateChannel) {
        if self.update.installing {
            return;
        }
        self.profiles.settings.update_channel = channel.id().into();
        self.update = Update::default();
        self.save();
    }

    pub fn install(&mut self) {
        if self.update.installing || self.update.checking.is_some() {
            return;
        }
        let Some(version) = self
            .update
            .check
            .as_ref()
            .and_then(|c| c.version.as_ref())
            .cloned()
        else {
            return;
        };
        let Some(platform) = self.update.artifact.clone() else {
            return;
        };
        self.flush();
        self.update.installing = true;
        self.update.error = None;
        self.commands.push(Command::Install(platform, version));
    }

    pub fn event(&mut self, event: Event) {
        let s = self.strings();
        match event {
            Event::SaveFailed => self.fail(s.common_storage_error, None, Some(Retry::Storage)),
            Event::Status(id, at, status) => self.status_changed(id, at, *status),
            Event::Stopped(id, err) => {
                if id != self.generation {
                    return;
                }
                self.disconnect();
                if let Some(err) = err {
                    self.fail(s.client_tunnel_error, Some(err), Some(Retry::Connect));
                }
            }
            Event::Totals(totals) => self.totals = totals,
            Event::Remote {
                ticket,
                purpose,
                result,
            } => self.reply(ticket, purpose, result),
            Event::Local { changed, result } => {
                self.local.pending = false;
                match result {
                    Ok(items) => {
                        self.local.replace(items);
                        if changed {
                            self.toast(s.middleware_saved.replace("{name}", &self.local.name));
                        }
                    }
                    Err(err) => self.local.error = Some(err),
                }
            }
            Event::Logs(entries) => {
                self.logs.entries = entries;
                self.logs.changed = true;
            }
            Event::Imported(Ok(items)) => {
                if matches!(self.dialog, Some(Dialog::Import(_)) | None) {
                    self.show(Dialog::Preview(items));
                } else {
                    self.pending_files.push_back(items);
                }
            }
            Event::Imported(Err(reason)) => self.fail(s.invalid(reason), None, Some(Retry::Import)),
            Event::Exported(true) => self.toast(s.client_logs_saved),
            Event::Exported(false) => self.fail(s.common_file_failed, None, None),
            Event::Ping(id, address, result) => {
                if id.is_empty() {
                    if self
                        .quick_ping
                        .as_ref()
                        .is_some_and(|(server, _)| server == &address)
                    {
                        self.quick_ping = Some((address, result));
                    }
                } else if self
                    .profiles
                    .find(&id)
                    .is_some_and(|p| p.server_addr == address)
                {
                    self.pings.insert(id, result);
                }
            }
            Event::Avatar(url, image) => {
                if self.account.access.session.avatar_url.as_ref() == Some(&url) {
                    self.account.avatar = Some(image);
                }
            }
            Event::BrowserFailed => self.fail(s.common_browser_error, None, None),
            Event::Registered { ok, autostart } => {
                self.registered = Some(ok);
                if !self.startup_pending && (self.profiles.settings.autostart || autostart) {
                    // Migrate startup entries that still launch the old executable.
                    self.set_autostart(true, self.profiles.settings.silent_autostart);
                }
                if !ok {
                    self.fail(s.settings_protocol_failed, None, Some(Retry::Register));
                }
            }
            Event::Autostart(on, silent, ok) => {
                self.startup_pending = false;
                if ok {
                    self.profiles.settings.autostart = on;
                    self.profiles.settings.silent_autostart = silent;
                    self.save();
                } else {
                    self.fail(s.settings_start_failed, None, None);
                }
            }
            Event::Checked(ticket, result) => {
                if self.update.checking != Some(ticket) {
                    return;
                }
                self.update.checking = None;
                match result {
                    Ok((check, artifact)) => {
                        self.update.prompt =
                            check.available && check.version != self.update.dismissed;
                        if self.update.prompt && !self.visible {
                            self.toast(s.client_update_found.replace(
                                "{version}",
                                check.version.as_deref().unwrap_or_default(),
                            ));
                        }
                        self.update.artifact = artifact;
                        self.update.check = Some(check);
                    }
                    Err(err) => self.update.error = Some(err),
                }
            }
            Event::Prepared(prepared) => {
                self.update.reconnect = self.running();
                self.flush();
                self.commands.push(Command::FinishUpdate(prepared));
            }
            Event::InstallFailed(err) => {
                self.update.installing = false;
                if std::mem::take(&mut self.update.reconnect) {
                    self.connect();
                }
                self.update.error = Some(err);
                self.close_dialog();
                self.settings_tab = crate::navigation::Tab::Updates;
                self.navigate(Page::Settings);
            }
        }
    }

    pub fn share(&self, id: &str) -> Result<String, links::Invalid> {
        let p = self
            .profiles
            .find(id)
            .cloned()
            .ok_or(links::Invalid::Address)?;
        Ok(links::share(&links::validate(p)?))
    }
}
