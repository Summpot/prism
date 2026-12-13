//! Rendered identically by the desktop host and cpui-test. Each page owns a
//! stable key for focus, input composition, table offsets and scroll position.
mod admin;
mod client;
mod dialogs;
mod monitoring;
mod settings;
mod shared;

use cpui::{Bitmap, Color, FileDialog, FileDialogOutcome, Ui};
use cpui_icons::IconName as Icon;

use crate::{
    backend::Command,
    model::{Model, dialog::Dialog},
    navigation::Page,
};
use shared::*;

fn route_icon(page: Page) -> Icon {
    match page {
        Page::Home => Icon::Home,
        Page::Profiles => Icon::Layers,
        Page::Traffic | Page::ServerTraffic => Icon::ArrowLeftRight,
        Page::Logs => Icon::Terminal,
        Page::Optimizer => Icon::Zap,
        Page::Middleware | Page::ServerMiddleware => Icon::Modules,
        Page::Settings => Icon::Gear,
        Page::Overview => Icon::Server,
        Page::Connections => Icon::Link,
        Page::Services => Icon::Containers,
        Page::Connectors => Icon::Diagram,
        Page::Runtime => Icon::Cpu,
        Page::Users => Icon::Users,
    }
}

pub fn show(m: &mut Model, ui: &mut Ui<'_>, logo: &Bitmap) {
    files(m, ui);
    let before = m.prefs.clone();
    let s = m.strings();
    let theme = ui.theme();
    let narrow = ui.window_size().0 < 970.0;
    let collapsed = m.prefs.collapsed || narrow;
    let pad = if narrow || m.prefs.compact { 16 } else { 24 };
    let base = if theme.is_dark() {
        Color::hex(0x10131c)
    } else {
        Color::hex(0xf5f7fb)
    };
    ui.row()
        .fill()
        .gap(0)
        .items_stretch()
        .bg(base)
        .children(|ui| {
            sidebar(m, ui, logo, collapsed, narrow);
            ui.column().w(1).h_fill().bg(theme.border).children(|_| {});
            ui.column().fill().gap(0).children(|ui| {
                let page = m.page();
                ui.row()
                    .w_fill()
                    .px(pad)
                    .h(if m.prefs.compact { 58 } else { 72 })
                    .items_center()
                    .gap(12)
                    .children(|ui| {
                        ui.text(page.title(s)).text_size(22).font_bold();
                        ui.spacer();
                        if page.admin() {
                            admin::toolbar(m, ui);
                        } else if page != Page::Home {
                            if let Some(profile) = m.profiles.active() {
                                ui.text(&profile.name)
                                    .text_sm()
                                    .muted()
                                    .line_clamp(1)
                                    .truncate();
                            }
                            status(m, ui);
                            if page != Page::Profiles
                                && icon_button(
                                    ui,
                                    Icon::Power,
                                    if m.running() {
                                        s.client_disconnect
                                    } else {
                                        s.client_connect
                                    },
                                )
                            {
                                m.toggle_connection();
                            }
                        }
                    });
                if m.offline {
                    ui.column().w_fill().px(pad).pb(8).children(|ui| {
                        ui.alert(s.common_storage_offline).warning();
                    });
                }
                banner(m, ui, pad);
                ui.key(page, |ui| {
                    let spacing = if m.prefs.compact { 10 } else { 16 };
                    if page == Page::Logs {
                        ui.column()
                            .fill()
                            .px(pad)
                            .pb(pad)
                            .gap(spacing)
                            .children(|ui| monitoring::logs(m, ui));
                    } else {
                        ui.scroll()
                            .fill()
                            .px(pad)
                            .pb(pad)
                            .gap(spacing)
                            .scrollbar_gutter()
                            .children(|ui| match page {
                                Page::Home => client::home(m, ui),
                                Page::Profiles => client::profiles(m, ui),
                                Page::Traffic => monitoring::traffic(m, ui),
                                Page::Middleware => settings::middleware(m, ui, false),
                                Page::Optimizer => settings::optimizer(m, ui),
                                Page::Settings => settings::preferences(m, ui, logo),
                                _ => admin::page(m, ui),
                            });
                    }
                });
            });
        });
    dialogs::show(m, ui);
    if let Some(note) = &mut m.notice
        && !note.notified
    {
        ui.toast(&note.text).key("prism-notice").success();
        note.notified = true;
    }
    if m.prefs != before {
        let (light, dark) = m.prefs.themes();
        ui.set_themes(light, dark);
        ui.set_appearance(m.prefs.appearance());
        ui.set_locale(m.prefs.locale.locale());
        if before.locale != m.prefs.locale {
            m.banner = None;
            m.form_error = None;
            m.notice = None;
        }
        m.save_preferences();
    }
    if m.pending_activation() {
        ui.waker().wake();
    }
}

fn sidebar(m: &mut Model, ui: &mut Ui<'_>, logo: &Bitmap, collapsed: bool, narrow: bool) {
    let theme = ui.theme();
    let s = m.strings();
    let current = m.page();
    let server = current.admin();
    let mut target = current;
    ui.column()
        .w(if collapsed { 68 } else { 218 })
        .h_fill()
        .px(if collapsed { 18 } else { 12 })
        .py(14)
        .gap(10)
        .bg(theme.surface)
        .children(|ui| {
            ui.row()
                .h(40)
                .w_fill()
                .gap(10)
                .items_center()
                .px(if collapsed { 0 } else { 5 })
                .children(|ui| {
                    ui.image(logo).size(32, 32).alt("Prism");
                    if !collapsed {
                        ui.text("Prism").font_bold().text_size(20);
                        ui.spacer();
                        if icon_button(ui, Icon::SidebarCollapsed, s.nav_collapse) {
                            m.prefs.collapsed = true;
                        }
                    }
                });
            if collapsed
                && !narrow
                && ui
                    .button(s.nav_expand)
                    .ghost()
                    .icon(Icon::Sidebar)
                    .icon_only()
                    .w_fill()
                    .tooltip(s.nav_expand)
                    .clicked()
            {
                m.prefs.collapsed = false;
            }
            let (title, icon) = if server {
                (s.nav_back, Icon::ArrowLeft)
            } else {
                (s.nav_admin, Icon::Shield)
            };
            if ui
                .button(title)
                .outline()
                .icon(icon)
                .w_fill()
                .when(collapsed, |b| b.icon_only().tooltip(title))
                .clicked()
            {
                target = m.nav.other_workspace();
            }
            ui.scroll().fill().gap(4).children(|ui| {
                let groups = if server {
                    [
                        (s.nav_admin, &Page::ADMIN[..3]),
                        (s.nav_monitor, &Page::ADMIN[3..5]),
                        (s.nav_config, &Page::ADMIN[5..]),
                    ]
                } else {
                    [
                        (s.nav_workspace, &Page::CLIENT[..2]),
                        (s.nav_monitor, &Page::CLIENT[2..4]),
                        (s.nav_config, &Page::CLIENT[4..6]),
                    ]
                };
                for (group, (label, pages)) in groups.into_iter().enumerate() {
                    if !collapsed {
                        ui.sidebar_label(label);
                    } else if group > 0 {
                        ui.separator();
                    }
                    for &page in pages {
                        nav_item(ui, &mut target, page, page.title(s), collapsed);
                    }
                }
            });
            if !server {
                nav_item(ui, &mut target, Page::Settings, s.nav_settings, collapsed);
            }
            if current == Page::Home && m.connected() {
                return;
            }
            ui.separator();
            ui.row()
                .w_fill()
                .h(42)
                .items_center()
                .gap(10)
                .px(if collapsed { 0 } else { 5 })
                .children(|ui| {
                    if m.signed_in() {
                        let name = m.account.access.name();
                        if let Some(image) = m.account.avatar.as_ref() {
                            ui.avatar(name).size(32).image(image);
                        } else {
                            ui.avatar(name).size(32);
                        }
                        if !collapsed {
                            ui.column().w_fill().gap(1).children(|ui| {
                                ui.text(name).font_semibold().truncate();
                                ui.text(if m.verified() {
                                    s.client_admin
                                } else {
                                    s.client_member
                                })
                                .muted()
                                .text_sm();
                            });
                        }
                    } else {
                        let info = if m.connected() {
                            s.client_anonymous_badge
                        } else if m.running() {
                            s.client_connecting
                        } else {
                            s.common_offline
                        };
                        tile(
                            ui,
                            if m.connected() {
                                Icon::User
                            } else {
                                Icon::WifiOff
                            },
                            theme.muted_foreground,
                            32,
                        );
                        if !collapsed {
                            ui.column().w_fill().gap(1).children(|ui| {
                                ui.text(info).font_medium().truncate();
                                ui.text(
                                    m.profiles
                                        .active()
                                        .map_or(s.client_no_server, |p| p.server_addr.as_str()),
                                )
                                .text_sm()
                                .muted()
                                .truncate();
                            });
                        }
                    }
                });
        });
    if target != current {
        m.navigate(target);
        ui.request_repaint();
    }
}

fn nav_item(ui: &mut Ui<'_>, target: &mut Page, page: Page, label: &str, collapsed: bool) {
    ui.key(page, |ui| {
        if collapsed {
            let selected = *target == page;
            if ui
                .button(label)
                .icon(route_icon(page))
                .icon_only()
                .w_fill()
                .when(!selected, |b| b.ghost())
                .tooltip(label)
                .clicked()
            {
                *target = page;
            }
        } else {
            ui.sidebar_item(target, page, label).icon(route_icon(page));
        }
    });
}

fn files(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    if std::mem::take(&mut m.choose_import) {
        ui.show_file_dialog(
            "import",
            FileDialog::open_file()
                .title(s.client_import_title)
                .filter(s.common_import, &["json", "txt", "prism"]),
        );
    }
    if std::mem::take(&mut m.choose_export) {
        ui.show_file_dialog(
            "export",
            FileDialog::save_file()
                .file_name("prism.log")
                .filter(s.client_logs_file, &["log", "txt"]),
        );
    }
    for import in [true, false] {
        match ui.file_dialog_outcome(if import { "import" } else { "export" }) {
            Some(FileDialogOutcome::Chosen(paths)) if !paths.is_empty() => {
                let path = paths[0].clone();
                m.commands.push(if import {
                    Command::Import(path)
                } else {
                    Command::Export(path, m.logs.text())
                });
            }
            Some(FileDialogOutcome::Unavailable) => m.fail(s.common_file_failed, None, None),
            _ => (),
        }
    }
    for path in ui.dropped_files().iter().take(20) {
        m.commands.push(Command::Import(path.clone()));
    }
    if let Some(text) = ui.dropped_text()
        && m.dialog.is_none()
    {
        m.import_text(text, false);
    }
    if ui.files_hovering() && m.dialog.is_none() {
        m.show(Dialog::Import(String::new()));
    }
}
#[cfg(test)]
mod tests;
