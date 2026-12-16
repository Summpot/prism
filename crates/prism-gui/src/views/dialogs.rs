use cpui::Ui;
use cpui_icons::IconName as Icon;
use prism_native::prism::{
    auth::{TokenType, UserRole},
    control::ControlMethod as Method,
    storage::ClientProfile,
    telemetry::SessionInfo,
    tunnel::manager::ServiceSnapshot,
};

use super::{client, shared::*};
use crate::{
    backend::Command,
    i18n::Strings,
    links,
    metrics::{self, Bytes},
    model::{
        Model,
        dialog::{Confirm, Dialog, NewToken, ProfileEdit, SignIn, UserEdit},
    },
};

const ID: &str = "prism.dialog";

#[derive(Default)]
enum Action {
    #[default]
    None,
    Dismiss,
    Discard,
    Keep,
    Done,
    Confirm,
    Copy(String),
    Save(bool),
    Ping(String),
    File,
    Import(String),
    Accept(bool),
    Customize,
    GitHub,
    Browser(String),
    Verify(String),
    Callback(String),
    Connect(String),
    Revert,
    Submit(Method),
    Install,
}

pub fn show(m: &mut Model, ui: &mut Ui<'_>) {
    let pending = m.pending_form();
    let Some(mut dialog) = m.dialog.take() else {
        if ui.is_dialog_open(ID) {
            ui.close_dialog(ID);
        }
        return;
    };
    if !ui.is_dialog_open(ID) {
        ui.open_dialog(ID);
    }
    let s = m.strings();
    let title = if m.discard {
        s.client_unsaved
    } else {
        title(m, &dialog)
    };
    let protected = pending || m.update.installing || matches!(dialog, Dialog::Secret(_));
    let mut action = Action::None;
    ui.dialog(ID).title(title).children(|ui| {
        ui.key((std::mem::discriminant(&dialog), m.discard), |ui| {
            if m.discard {
                ui.text(s.common_discard_body);
                ui.row().w_fill().gap(8).justify_end().children(|ui| {
                    if ui.button(s.common_cancel).outline().clicked() {
                        action = Action::Keep;
                    }
                    if ui.button(s.common_discard).danger().clicked() {
                        action = Action::Discard;
                    }
                });
                return;
            }
            if let Some(error) = &m.form_error {
                ui.alert(error).danger();
            }
            if !m.verified()
                && (matches!(dialog, Dialog::Create(_) | Dialog::Edit(_))
                    || matches!(&dialog, Dialog::Confirm(item) if item.requires_admin()))
            {
                ui.alert(s.admin_check_pending).warning();
            }
            match &mut dialog {
                Dialog::Profile(edit) => profile(m, ui, edit, &mut action),
                Dialog::Import(text) => import(m, ui, text, &mut action),
                Dialog::Preview(items) => review(m, ui, items, &mut action),
                Dialog::SignIn(login) => sign_in(m, ui, login, &mut action),
                Dialog::ReviewToken {
                    token,
                    who,
                    address,
                } => review_token(m, ui, token, who.as_deref(), address, &mut action),
                Dialog::Confirm(item) => confirm(m, ui, item, &mut action),
                Dialog::Create(draft) => token_form(m, ui, draft, &mut action),
                Dialog::Edit(draft) => user_form(m, ui, draft, &mut action),
                Dialog::Secret(value) => {
                    ui.alert(s.users_token_copy_hint).warning();
                    ui.column()
                        .w_fill()
                        .p(12)
                        .bg_muted()
                        .rounded_md()
                        .children(|ui| {
                            ui.text(&*value).mono().w_fill().selectable();
                        });
                    ui.row().w_fill().gap(10).justify_end().children(|ui| {
                        if ui
                            .button(s.common_copy)
                            .outline()
                            .icon(Icon::Copy)
                            .clicked()
                        {
                            action = Action::Copy(value.clone());
                        }
                        if ui.button(s.common_done).primary().clicked() {
                            action = Action::Done;
                        }
                    });
                }
                Dialog::Connection(item) => session(m, ui, item, &mut action),
                Dialog::Service(item) => service(m, ui, item, &mut action),
                Dialog::Update => update(m, ui, &mut action),
            }
        });
    });
    if ui.dialog_dismissed(ID) {
        if !protected {
            action = if m.discard {
                Action::Keep
            } else {
                Action::Dismiss
            };
        }
        if protected || dialog.dirty() {
            ui.open_dialog(ID);
        }
    }
    m.dialog = Some(dialog);
    resolve(m, ui, action);
    if m.dialog.is_none() {
        ui.close_dialog(ID);
    }
}

fn resolve(m: &mut Model, ui: &mut Ui<'_>, action: Action) {
    match action {
        Action::None => return,
        Action::Keep => m.discard = false,
        Action::Dismiss if m.dialog.as_ref().is_some_and(Dialog::dirty) => m.discard = true,
        Action::Dismiss | Action::Discard | Action::Done => {
            if matches!(m.dialog, Some(Dialog::Update)) {
                m.update.dismissed = m.update.check.as_ref().and_then(|c| c.version.clone());
            }
            let pending = m.account.signing_in.is_some();
            m.close_dialog();
            if pending {
                m.connect();
            }
        }
        Action::Confirm => {
            if let Some(Dialog::Confirm(item)) = m.dialog.take() {
                m.confirm(item);
            }
        }
        Action::Copy(value) => copy(m, ui, &value),
        Action::Save(connect) => {
            if let Some(Dialog::Profile(edit)) = &m.dialog {
                m.save_profile(edit.draft.clone(), connect);
            }
        }
        Action::Ping(addr) => m.test_address("", &addr),
        Action::File => m.choose_import = true,
        Action::Import(text) => m.import_text(&text, false),
        Action::Accept(connect) => {
            if let Some(Dialog::Preview(items)) = m.dialog.take() {
                m.accept_import(items, connect);
            }
        }
        Action::Customize => {
            if let Some(Dialog::Preview(items)) = m.dialog.take()
                && let Some(p) = items.into_iter().next()
            {
                m.show(Dialog::Profile(ProfileEdit::new(p)));
            }
        }
        Action::GitHub => m.github(),
        Action::Browser(url) => m.commands.push(Command::Browser(url)),
        Action::Verify(token) => m.verify_token(&token),
        Action::Callback(raw) => m.receive_callback(&raw, true),
        Action::Connect(address) => m.connect_for_callback(&address),
        Action::Revert => {
            if let Some(Dialog::Profile(edit)) = &mut m.dialog {
                edit.draft.clone_from(&edit.original);
                m.form_error = None;
                m.quick_ping = None;
            }
        }
        Action::Submit(method) => m.change(method),
        Action::Install => m.install(),
    }
    ui.request_repaint();
}

fn title(m: &Model, d: &Dialog) -> &'static str {
    let s = m.strings();
    match d {
        Dialog::Profile(edit) => {
            if m.profiles.find(&edit.draft.id).is_some() {
                s.client_edit_profile
            } else {
                s.client_new_profile
            }
        }
        Dialog::Import(_) => s.common_import,
        Dialog::Preview(_) => s.client_import_review,
        Dialog::SignIn(_) => s.client_login_title,
        Dialog::ReviewToken { .. } => s.client_oauth_review,
        Dialog::Edit(_) => s.admin_users_edit_title,
        Dialog::Create(_) => s.users_token_modal_title,
        Dialog::Secret(_) => s.users_token_created,
        Dialog::Service(_) => s.admin_service_details,
        Dialog::Connection(_) => s.admin_session_details,
        Dialog::Update => s.client_update_prompt_title,
        Dialog::Confirm(item) => match item {
            Confirm::Delete(_) => s.client_delete_profile,
            Confirm::Switch(_) => s.client_switch,
            Confirm::SignOut => s.client_sign_out,
            Confirm::ClearLogs => s.client_logs_clear,
            Confirm::ClearStats => s.client_reset_stats,
            Confirm::ResetMiddleware(_) => s.middleware_reset_defaults,
            Confirm::DiscardMiddleware(..) => s.client_unsaved,
            Confirm::Reload => s.admin_reload,
            Confirm::Close(_) => s.admin_disconnect,
            Confirm::Role(_) => s.admin_role_confirm,
            Confirm::Revoke(..) => s.users_revoke,
        },
    }
}

fn cancel(ui: &mut Ui<'_>, s: &Strings, action: &mut Action) {
    if ui.button(s.common_cancel).outline().clicked() {
        *action = Action::Dismiss;
    }
}

fn profile(m: &Model, ui: &mut Ui<'_>, edit: &mut ProfileEdit, action: &mut Action) {
    let s = m.strings();
    let p = &mut edit.draft;
    let current = m.profiles.selected(&p.id);
    field(ui, s.client_profile_name, |ui| {
        ui.text_input(&mut p.name)
            .w_fill()
            .placeholder(s.client_profile_optional)
            .aria_label(s.client_profile_name);
    });
    field(ui, s.client_relay_address, |ui| {
        ui.row().w_fill().items_center().gap(6).children(|ui| {
            ui.text_input(&mut p.server_addr)
                .w_fill()
                .icon(Icon::Globe)
                .autofocus()
                .clearable()
                .placeholder(s.client_relay_placeholder)
                .aria_label(s.client_relay_address);
            if let Some((addr, ping)) = &m.quick_ping
                && links::matches_address(&p.server_addr, addr)
            {
                client::latency(ui, *ping, s);
            }
            if icon_button(ui, Icon::Timer, s.client_test_latency) {
                *action = Action::Ping(links::connection_input(&p.server_addr, &p.transport));
            }
        });
    });
    ui.grid_cols(2).w_fill().gap(12).children(|ui| {
        field(ui, s.client_transport, |ui| {
            let choices = links::TRANSPORTS.map(|(key, name)| {
                (
                    key.to_owned(),
                    if key == "auto" {
                        s.client_auto_transport
                    } else {
                        name
                    },
                )
            });
            ui.select(&mut p.transport, &choices)
                .aria_label(s.client_transport)
                .w_fill();
        });
        field(ui, s.client_listen_address, |ui| {
            ui.text_input(&mut p.listen_addr)
                .w_fill()
                .placeholder(links::LISTEN)
                .aria_label(s.client_listen_address);
        });
    });
    field(ui, s.client_auth_token, |ui| {
        ui.text_input(&mut p.auth_token)
            .w_fill()
            .password()
            .revealable()
            .icon(Icon::Key)
            .aria_label(s.client_auth_token)
            .placeholder(s.client_token_placeholder);
        let changed = !edit.original.auth_token.is_empty()
            && !edit
                .original
                .server_addr
                .eq_ignore_ascii_case(&p.server_addr);
        description(
            ui,
            if changed {
                s.client_credential_reset
            } else {
                s.client_auth_hint
            },
        );
    });
    switch(
        ui,
        s.client_lan_broadcast,
        s.client_lan_broadcast_hint,
        &mut p.fake_lan_broadcast,
        false,
    );
    if m.running() && !current {
        description(ui, s.client_import_live);
    }
    ui.row().w_fill().gap(8).children(|ui| {
        if *p != edit.original
            && m.profiles.find(&p.id).is_some()
            && ui.button(s.client_revert).ghost().clicked()
        {
            *action = Action::Revert;
        }
        ui.spacer();
        cancel(ui, s, action);
        let live = current && m.running();
        if !live && ui.button(s.common_save).outline().clicked() {
            *action = Action::Save(false);
        }
        if ui
            .button(if live {
                s.client_reconnect_save
            } else {
                s.client_connect_save
            })
            .primary()
            .clicked()
        {
            *action = Action::Save(true);
        }
    });
}

fn import(m: &Model, ui: &mut Ui<'_>, text: &mut String, action: &mut Action) {
    let s = m.strings();
    description(ui, s.client_import_hint);
    ui.textarea(text)
        .h(122)
        .w_fill()
        .autofocus()
        .placeholder(s.client_import_placeholder)
        .aria_label(s.client_import_link);
    ui.row().w_fill().gap(8).children(|ui| {
        if ui
            .button(s.common_paste)
            .icon(Icon::Clipboard)
            .outline()
            .clicked()
            && let Some(value) = ui.clipboard_text()
        {
            *text = value;
        }
        if ui
            .button(s.common_file)
            .icon(Icon::FolderOpen)
            .outline()
            .clicked()
        {
            *action = Action::File;
        }
    });
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        cancel(ui, s, action);
        if ui
            .button(s.common_continue)
            .primary()
            .icon_end(Icon::ArrowRight)
            .disabled(text.trim().is_empty())
            .clicked()
        {
            *action = Action::Import(text.clone());
        }
    });
}

fn review(m: &Model, ui: &mut Ui<'_>, items: &[ClientProfile], action: &mut Action) {
    let s = m.strings();
    if items
        .iter()
        .any(|p| !p.auth_token.is_empty() || p.listen_addr != links::LISTEN)
    {
        ui.alert(s.client_import_warning).warning();
    }
    if let [p] = items {
        pair(ui, s.client_profile_name, &p.name);
        pair(ui, s.client_relay_address, &p.server_addr);
        pair(
            ui,
            s.client_transport,
            links::transport_name(&p.transport, s.client_auto_transport),
        );
        pair(ui, s.client_listen_address, &p.listen_addr);
        pair(
            ui,
            s.client_lan_broadcast,
            if p.fake_lan_broadcast {
                s.common_enabled
            } else {
                s.common_disabled
            },
        );
        if !p.auth_token.is_empty() {
            pair(ui, s.client_auth_token, "••••••••");
        }
    } else {
        pair(ui, s.client_import_count, items.len());
        ui.scroll().w_fill().h(192).gap(8).children(|ui| {
            for p in items {
                pair(ui, &p.name, &p.server_addr);
            }
        });
    }
    if m.running() && items.len() == 1 {
        description(ui, s.client_import_live);
    }
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        if items.len() == 1 && icon_button(ui, Icon::Edit, s.common_edit) {
            *action = Action::Customize;
        }
        ui.spacer();
        cancel(ui, s, action);
        if ui
            .button(s.common_import)
            .when(items.len() == 1, |b| b.outline())
            .when(items.len() > 1, |b| b.primary())
            .clicked()
        {
            *action = Action::Accept(false);
        }
        if items.len() == 1 && ui.button(s.client_import_apply).primary().clicked() {
            *action = Action::Accept(true);
        }
    });
}

fn sign_in(m: &Model, ui: &mut Ui<'_>, login: &mut SignIn, action: &mut Action) {
    let s = m.strings();
    pair(ui, s.client_relay_address, &m.status.server_addr);
    if m.account.signing_in.is_some() {
        busy(ui, s.client_login_busy);
        cancel(ui, s, action);
        return;
    }
    if let Some(oauth) = &m.account.oauth {
        section(ui, Icon::Clock, s.client_wait_github);
        description(ui, s.client_github_browser_hint);
        if let Some(url) = &oauth.url
            && ui
                .button(s.client_reopen_authorization)
                .outline()
                .icon(Icon::ExternalLink)
                .clicked()
        {
            *action = Action::Browser(url.clone());
        }
        let input = ui
            .text_input(&mut login.callback)
            .autofocus()
            .w_fill()
            .password()
            .revealable()
            .placeholder(s.client_callback_placeholder)
            .aria_label(s.client_callback_placeholder)
            .response();
        ui.row().w_fill().gap(8).justify_end().children(|ui| {
            cancel(ui, s, action);
            if ui
                .button(s.client_verify)
                .primary()
                .disabled(login.callback.trim().is_empty())
                .clicked()
                || input.submitted()
            {
                *action = Action::Callback(login.callback.clone());
            }
        });
    } else {
        if m.page().admin() {
            description(ui, s.admin_auth_hint);
        }
        if m.account.access.github {
            if ui
                .button(s.client_github_login)
                .icon(Icon::ExternalLink)
                .primary()
                .w_fill()
                .clicked()
            {
                *action = Action::GitHub;
            }
            ui.separator();
        } else if !m.account.ready && m.account.probe.is_some() {
            busy(ui, s.admin_verify);
        }
        field(ui, s.client_token_login, |ui| {
            if ui
                .text_input(&mut login.token)
                .icon(Icon::Key)
                .w_fill()
                .password()
                .revealable()
                .placeholder(s.client_token_placeholder)
                .aria_label(s.client_token_login)
                .autofocus()
                .submitted()
            {
                *action = Action::Verify(login.token.clone());
            }
        });
        ui.row().w_fill().gap(8).justify_end().children(|ui| {
            cancel(ui, s, action);
            if ui
                .button(s.client_use_token)
                .when(!m.account.access.github, |b| b.primary())
                .when(m.account.access.github, |b| b.outline())
                .disabled(login.token.trim().is_empty())
                .clicked()
            {
                *action = Action::Verify(login.token.clone());
            }
        });
    }
}

fn review_token(
    m: &Model,
    ui: &mut Ui<'_>,
    token: &str,
    who: Option<&str>,
    address: &mut String,
    action: &mut Action,
) {
    let s = m.strings();
    if let Some(user) = who {
        pair(ui, s.admin_col_username, user);
    }
    if let Some(p) = m.profiles.active() {
        pair(ui, s.client_relay_address, &p.server_addr);
    } else {
        field(ui, s.client_relay_address, |ui| {
            ui.text_input(address)
                .autofocus()
                .w_fill()
                .icon(Icon::Globe)
                .placeholder(s.client_relay_placeholder)
                .aria_label(s.client_relay_address);
        });
    }
    description(
        ui,
        if m.connected() {
            s.client_oauth_hint
        } else {
            s.client_connect_first
        },
    );
    ui.row().w_fill().justify_end().gap(8).children(|ui| {
        cancel(ui, s, action);
        if m.connected() {
            if ui
                .button(s.client_confirm_token)
                .loading(m.account.signing_in.is_some())
                .primary()
                .clicked()
            {
                *action = Action::Verify(token.into());
            }
        } else if ui
            .button(s.client_connect)
            .primary()
            .loading(m.running())
            .disabled(m.profiles.active().is_none() && address.trim().is_empty())
            .clicked()
        {
            *action = Action::Connect(address.clone());
        }
    });
}

fn confirm(m: &Model, ui: &mut Ui<'_>, item: &Confirm, action: &mut Action) {
    let s = m.strings();
    let name = |id: &str| {
        m.profiles
            .find(id)
            .map_or_else(|| "—".into(), |p| p.name.clone())
    };
    let (text, button, danger) = match item {
        Confirm::Delete(id) => (
            s.client_profile_confirm.replace("{name}", &name(id)),
            s.common_delete,
            true,
        ),
        Confirm::Switch(id) => (
            s.client_switch_body.replace("{name}", &name(id)),
            s.client_switch,
            false,
        ),
        Confirm::SignOut => (s.client_logout_hint.into(), s.client_sign_out, true),
        Confirm::ClearLogs => (
            s.client_logs_clear_confirm.into(),
            s.client_logs_clear,
            true,
        ),
        Confirm::ClearStats => (s.client_traffic_reset_confirm.into(), s.common_reset, true),
        Confirm::ResetMiddleware(remote) => (
            s.middleware_reset_body
                .replace("{name}", &m.editor(*remote).name),
            s.common_reset,
            true,
        ),
        Confirm::DiscardMiddleware(..) => (s.common_discard_body.into(), s.common_discard, true),
        Confirm::Reload => (s.admin_reload_confirm.into(), s.admin_reload, false),
        Confirm::Close(_) => (s.admin_close_confirm.into(), s.admin_disconnect, true),
        Confirm::Role(user) => (
            s.admin_role_check.replace("{name}", &user.username),
            if user.role == UserRole::Admin {
                s.admin_role_demote
            } else {
                s.admin_role_promote
            },
            true,
        ),
        Confirm::Revoke(_, name) => (
            s.admin_revoke_confirm.replace("{name}", name),
            s.users_revoke,
            true,
        ),
    };
    ui.text(text).w_fill();
    if let Confirm::Delete(id) = item
        && m.running()
        && m.profiles.selected(id)
    {
        ui.alert(s.client_delete_live).warning();
    }
    if let Confirm::Close(id) = item {
        ui.text(id).mono().text_sm().muted().selectable();
    }
    if let Confirm::Revoke(id, _) = item
        && m.admin.current_token.as_ref() == Some(id)
    {
        ui.alert(s.admin_revoke_current).warning();
    }
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        cancel(ui, s, action);
        if ui
            .button(button)
            .primary()
            .disabled(item.requires_admin() && (!m.verified() || m.admin_busy()))
            .when(danger, |b| b.danger())
            .clicked()
        {
            *action = Action::Confirm;
        }
    });
}

fn token_form(m: &Model, ui: &mut Ui<'_>, draft: &mut NewToken, action: &mut Action) {
    let s = m.strings();
    description(ui, s.users_token_modal_description);
    field(ui, s.users_token_name, |ui| {
        ui.text_input(&mut draft.name)
            .w_fill()
            .autofocus()
            .aria_label(s.users_token_name)
            .placeholder(s.users_token_name_placeholder);
    });
    let owners = m
        .admin
        .users
        .iter()
        .map(|u| (u.id.clone(), u.username.as_str()))
        .collect::<Vec<_>>();
    field(ui, s.users_token_owner, |ui| {
        if owners.len() > 6 {
            ui.combobox(&mut draft.owner, &owners)
                .w_fill()
                .aria_label(s.users_token_owner);
        } else {
            ui.select(&mut draft.owner, &owners)
                .w_fill()
                .aria_label(s.users_token_owner);
        }
    });
    ui.grid_cols(2).w_fill().gap(12).children(|ui| {
        field(ui, s.users_token_type, |ui| {
            let types = [
                (TokenType::Client, s.users_token_type_client),
                (TokenType::Admin, s.users_token_type_admin),
                (TokenType::Connector, s.users_token_type_connector),
            ];
            ui.select(&mut draft.kind, &types)
                .w_fill()
                .aria_label(s.users_token_type);
        });
        field(ui, s.users_token_expiry, |ui| {
            let days = [1u64, 7, 30, 90, 365].map(|n| {
                (
                    n,
                    if n == 1 {
                        s.users_day.into()
                    } else {
                        s.users_days.replace("{days}", &n.to_string())
                    },
                )
            });
            ui.select(&mut draft.days, &days)
                .w_fill()
                .aria_label(s.users_token_expiry);
        });
    });
    let valid = !draft.name.trim().is_empty() && owners.iter().any(|(id, _)| id == &draft.owner);
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        if !m.admin_busy() {
            cancel(ui, s, action);
        }
        if ui
            .button(s.users_token_generate)
            .primary()
            .loading(m.admin_busy())
            .disabled(!valid || !m.verified() || m.admin_busy())
            .when(!valid, |b| b.tooltip(s.admin_token_name_required))
            .clicked()
        {
            *action = Action::Submit(Method::AuthCreateToken {
                user_id: draft.owner.clone(),
                name: draft.name.trim().into(),
                token_type: draft.kind,
                expires_in_days: Some(draft.days),
            });
        }
    });
}

fn user_form(m: &Model, ui: &mut Ui<'_>, draft: &mut UserEdit, action: &mut Action) {
    let s = m.strings();
    ui.row().w_fill().items_center().gap(10).children(|ui| {
        ui.avatar(&draft.user.username);
        ui.column().w_fill().gap(2).children(|ui| {
            ui.text(&draft.user.username).font_semibold();
            ui.text(&draft.user.id).muted().text_sm().selectable();
        });
    });
    field(ui, s.users_role, |ui| {
        let choices = [
            (UserRole::Admin, s.users_role_admin),
            (UserRole::Member, s.users_role_member),
            (UserRole::Disabled, s.users_role_disabled),
        ];
        ui.select(&mut draft.role, &choices)
            .w_fill()
            .aria_label(s.users_role);
    });
    field(ui, s.users_rules_label, |ui| {
        ui.textarea(&mut draft.rules)
            .w_fill()
            .h(115)
            .mono()
            .aria_label(s.users_rules_label)
            .placeholder("*");
        description(ui, s.admin_service_rule_hint);
    });
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        if !m.admin_busy() {
            cancel(ui, s, action);
        }
        if ui
            .button(s.users_save_changes)
            .primary()
            .loading(m.admin_busy())
            .disabled(!m.verified() || m.admin_busy())
            .clicked()
        {
            *action = Action::Submit(Method::PutAuthUser {
                user_id: draft.user.id.clone(),
                role: draft.role,
                service_rules: draft.entries(),
            });
        }
    });
}

fn session(m: &Model, ui: &mut Ui<'_>, item: &SessionInfo, action: &mut Action) {
    let s = m.strings();
    pair(ui, s.admin_col_session_id, &item.id);
    pair(ui, s.admin_client, &item.client);
    pair(ui, s.admin_host, &item.host);
    pair(ui, s.admin_upstream, &item.upstream);
    pair(
        ui,
        s.admin_started,
        metrics::date(item.started_at_unix_ms, "—"),
    );
    pair(
        ui,
        s.client_up,
        Bytes {
            raw: item.uplink_raw_bytes,
            wire: item.uplink_wire_bytes,
        }
        .summary(),
    );
    pair(
        ui,
        s.client_down,
        Bytes {
            raw: item.downlink_raw_bytes,
            wire: item.downlink_wire_bytes,
        }
        .summary(),
    );
    let total = Bytes {
        raw: item.raw_bytes,
        wire: item.wire_bytes,
    };
    pair(ui, s.admin_raw_wire, total.summary());
    pair(ui, s.client_saved, metrics::pct(total.ratio()));
    if ui.button(s.common_done).primary().self_end().clicked() {
        *action = Action::Done;
    }
}

fn service(m: &Model, ui: &mut Ui<'_>, item: &ServiceSnapshot, action: &mut Action) {
    let s = m.strings();
    pair(ui, s.admin_col_service_name, &item.service.name);
    pair(ui, s.admin_col_protocol, item.service.proto.to_uppercase());
    pair(
        ui,
        s.admin_col_role,
        if item.primary {
            s.admin_primary
        } else {
            s.admin_standby
        },
    );
    pair(ui, s.admin_col_client_id, &item.client_id);
    pair(ui, s.admin_col_peer_addr, &item.remote);
    pair(ui, s.admin_col_local_addr, &item.service.local_addr);
    pair(ui, s.admin_col_remote_target, &item.service.remote_addr);
    pair(
        ui,
        s.admin_col_masquerade_sni,
        &item.service.masquerade_host,
    );
    pair(
        ui,
        s.nav_middleware,
        item.service.middleware.as_deref().unwrap_or("—"),
    );
    if item.service.route_only {
        ui.badge(s.admin_route_only);
    }
    if ui.button(s.common_done).primary().self_end().clicked() {
        *action = Action::Done;
    }
}

fn update(m: &Model, ui: &mut Ui<'_>, action: &mut Action) {
    let s = m.strings();
    let Some(check) = &m.update.check else {
        return;
    };
    ui.text(
        s.client_update_prompt_desc
            .replace("{version}", check.version.as_deref().unwrap_or_default()),
    )
    .w_fill();
    if let Some(date) = &check.date {
        eyebrow(ui, date);
    }
    if let Some(notes) = &check.body
        && !notes.trim().is_empty()
    {
        section(ui, Icon::FileText, s.client_update_notes);
        ui.scroll().w_fill().max_h(180).children(|ui| {
            ui.text(notes).text_sm().w_fill().selectable();
        });
    }
    if m.update.installing {
        busy(ui, s.client_update_prompt_updating);
        return;
    }
    if m.running() {
        ui.alert(s.settings_update_disconnect).warning();
    }
    ui.row().w_fill().gap(8).justify_end().children(|ui| {
        if ui.button(s.client_update_prompt_later).outline().clicked() {
            *action = Action::Dismiss;
        }
        if ui
            .button(s.client_update_prompt_confirm)
            .icon(Icon::Download)
            .primary()
            .clicked()
        {
            *action = Action::Install;
        }
    });
}
