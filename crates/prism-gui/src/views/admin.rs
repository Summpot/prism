//! The console shares the selected tunnel and identity with the client.
//! A route stays selected while connecting, negotiating access or signing in.
mod records;
mod users;

use crate::{
    i18n::Strings,
    metrics::{self, Bytes},
    model::{
        Grid, Model, Retry,
        dialog::{Confirm, Dialog},
    },
    navigation::Page,
};
use cpui::{TableColumn as Col, Ui};
use cpui_icons::IconName as Icon;
use prism_native::prism::{control::ControlErrorCode, telemetry::now_unix_ms};

use super::{client, monitoring, settings, shared::*};

pub fn toolbar(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    if !m.verified() {
        if m.connected() {
            status(m, ui);
        }
        return;
    }
    let page = m.page();
    ui.badge(s.users_session_admin)
        .icon(Icon::ShieldCheck)
        .primary();
    if let Some(last) = m.admin.last
        && ui.window_size().0 > 1100.0
    {
        let at = now_unix_ms().saturating_sub(last.elapsed().as_millis() as u64);
        let date = metrics::date(at, "—");
        ui.text(
            s.admin_last_success
                .replace("{time}", date.split_whitespace().last().unwrap_or("—")),
        )
        .text_sm()
        .muted();
    }
    if page.interval().is_some() {
        let mut auto = !m.admin.paused.contains(&page);
        if ui.switch(&mut auto, s.admin_auto).changed() {
            if auto {
                m.admin.paused.remove(&page);
                m.refresh();
            } else {
                m.admin.paused.insert(page);
            }
        }
    }
    let pending = m.admin.load.is_some() || m.admin_busy();
    let dirty = page == Page::ServerMiddleware && m.admin.editor.dirty();
    if ui
        .button(s.common_refresh)
        .outline()
        .small()
        .icon(Icon::Refresh)
        .loading(pending)
        .disabled(pending || dirty)
        .when(dirty, |b| b.tooltip(s.admin_must_save))
        .clicked()
    {
        m.refresh();
    }
}

pub fn page(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let page = m.page();
    if !m.verified() {
        gate(m, ui);
        return;
    }
    let ready = m.admin.loaded.contains(&page);
    if let Some((_, error)) = m.admin.error.as_ref().filter(|(failed, _)| *failed == page) {
        let message = if error.message.contains("negotiated") {
            s.admin_unsupported
        } else if page == Page::Users && error.code == ControlErrorCode::NotFound {
            s.admin_unavailable_users
        } else {
            s.admin_load_retry
        };
        let detail = error.message.clone();
        card(ui, |ui| {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                tile(ui, Icon::Alert, ui.theme().danger, 36);
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(message).font_semibold().w_fill();
                    if !detail.is_empty() {
                        ui.text(&detail)
                            .text_sm()
                            .muted()
                            .w_fill()
                            .line_clamp(3)
                            .selectable();
                    }
                });
                if ready && icon_button(ui, Icon::Close, s.common_dismiss) {
                    m.admin.error = None;
                }
            });
        });
    } else if !ready {
        card(ui, |ui| busy(ui, s.common_loading));
    }
    if !ready {
        return;
    }
    ui.key(page, |ui| match page {
        Page::Overview => overview(m, ui),
        Page::Runtime => runtime(m, ui, false),
        Page::ServerMiddleware => settings::middleware(m, ui, true),
        Page::Connections => records::connections(m, ui),
        Page::Services => records::services(m, ui, false),
        Page::ServerTraffic => traffic(m, ui),
        Page::Connectors => records::connectors(m, ui),
        Page::Users => users::accounts(m, ui),
        _ => unreachable!("client route in admin console"),
    });
}

fn gate(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    if !m.connected() {
        card(ui, |ui| {
            section(ui, Icon::Shield, s.admin_not_ready);
            description(ui, s.admin_not_connected_hint);
            ui.separator();
            if m.profiles.active().is_none() {
                client::welcome(m, ui);
                ui.row().gap(8).items_center().children(|ui| {
                    if ui
                        .button(s.common_import)
                        .outline()
                        .icon(Icon::Download)
                        .clicked()
                    {
                        m.show(Dialog::Import(String::new()));
                    }
                    if ui
                        .button(s.client_new_profile)
                        .outline()
                        .icon(Icon::Plus)
                        .clicked()
                    {
                        m.edit_profile(None);
                    }
                });
            } else {
                client::connection(m, ui);
            }
        });
        return;
    }
    card(ui, |ui| {
        if !m.account.ready && m.account.error.is_none() {
            busy(ui, s.admin_verify);
            return;
        }
        ui.row().w_fill().gap(15).items_center().children(|ui| {
            let (title, hint) = if m.account.error.is_some() {
                (s.client_provider_error, s.admin_auth_hint)
            } else if m.signed_in() {
                (s.admin_access_denied, s.admin_access_denied_hint)
            } else {
                (s.admin_login_required, s.admin_auth_hint)
            };
            tile(ui, Icon::LockKeyhole, ui.theme().accent, 48);
            ui.column().w_fill().gap(6).children(|ui| {
                ui.text(title).font_semibold().text_size(18).w_fill();
                description(ui, hint);
            });
        });
        ui.separator();
        pair(ui, s.admin_endpoint, &m.status.server_addr);
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            if m.signed_in() {
                ui.text(
                    s.admin_client_auth
                        .replace("{name}", m.account.access.name()),
                )
                .muted()
                .truncate();
            }
            ui.spacer();
            if ui
                .button(s.common_recheck)
                .icon(Icon::Refresh)
                .outline()
                .loading(m.account.probe.is_some())
                .clicked()
            {
                m.retry(Retry::Account);
            }
            if ui
                .button(if m.signed_in() {
                    s.client_reauth
                } else {
                    s.client_login_title
                })
                .icon(Icon::LogIn)
                .primary()
                .clicked()
            {
                m.sign_in();
            }
        });
    });
}

fn overview(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let t = ui.theme();
    let stats = Bytes::session(&m.admin.stats);
    card(ui, |ui| {
        ui.row().w_fill().gap(12).items_center().children(|ui| {
            tile(ui, Icon::Server, t.accent, 42);
            ui.column().w_fill().gap(4).children(|ui| {
                eyebrow(ui, s.admin_server);
                ui.text(&m.status.server_addr)
                    .font_semibold()
                    .text_size(18)
                    .truncate()
                    .selectable();
            });
            condition(ui, s, m.admin.health);
            if ui
                .button(s.nav_runtime)
                .outline()
                .small()
                .icon(Icon::Cpu)
                .clicked()
            {
                m.navigate(Page::Runtime);
            }
        });
        ui.separator();
        let connectors = m
            .admin
            .services
            .iter()
            .map(|v| v.client_id.as_str())
            .filter(|v| !v.is_empty())
            .collect::<std::collections::HashSet<_>>()
            .len();
        ui.grid_cols(4).w_fill().gap(10).children(|ui| {
            for (route, value, color) in [
                (
                    Page::Connections,
                    m.admin.connections.len().to_string(),
                    t.accent,
                ),
                (
                    Page::Services,
                    m.admin.services.len().to_string(),
                    t.foreground,
                ),
                (Page::Connectors, connectors.to_string(), t.foreground),
                (
                    Page::ServerTraffic,
                    metrics::bytes(stats.saved()),
                    t.success,
                ),
            ] {
                ui.column().w_fill().gap(4).children(|ui| {
                    let label = if route == Page::ServerTraffic {
                        s.client_rate_saved
                    } else {
                        route.title(s)
                    };
                    ui.text(value)
                        .text_size(23)
                        .tabular_nums(true)
                        .font_semibold()
                        .text_color(color)
                        .truncate();
                    if ui
                        .button(label)
                        .link()
                        .small()
                        .icon_end(Icon::ArrowUpRight)
                        .clicked()
                    {
                        m.navigate(route);
                    }
                });
            }
        });
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            eyebrow(ui, s.admin_traffic_global);
            ui.text(stats.summary()).text_sm().tabular_nums(true);
            ui.badge(metrics::pct(stats.ratio())).success();
        });
    });
    records::services(m, ui, true);
    runtime(m, ui, true);
}

fn condition(ui: &mut Ui<'_>, s: &Strings, ok: bool) {
    if ok {
        ui.badge(s.admin_healthy).success().icon(Icon::Check);
    } else {
        ui.badge(s.admin_unhealthy).warning().icon(Icon::Alert);
    }
}

fn runtime(m: &mut Model, ui: &mut Ui<'_>, compact: bool) {
    let s = m.strings();
    card(ui, |ui| {
        section(ui, Icon::FileConfig, s.admin_overview_config_ops);
        if !compact {
            ui.row().w_fill().items_center().gap(12).children(|ui| {
                ui.text(s.admin_condition).text_sm().muted().w(145);
                condition(ui, s, m.admin.health);
            });
            pair(ui, s.admin_endpoint, &m.status.server_addr);
        }
        pair(
            ui,
            s.admin_config_file,
            if m.admin.path.is_empty() {
                "—"
            } else {
                &m.admin.path
            },
        );
        if let Some(seq) = m.admin.seq {
            pair(ui, s.admin_reload_seq, format!("#{seq}"));
        }
        ui.separator();
        setting(
            ui,
            s.admin_overview_hot_reload,
            s.admin_runtime_reload_note,
            |ui| {
                if ui
                    .button(s.admin_reload)
                    .outline()
                    .icon(Icon::RotateCcw)
                    .disabled(m.admin_busy())
                    .clicked()
                {
                    m.show(Dialog::Confirm(Confirm::Reload));
                }
            },
        );
    });
}

fn traffic(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    card(ui, |ui| {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            section(ui, Icon::Zap, s.admin_traffic_global);
            ui.spacer();
            let live = if m.admin.connections.len() == 1 {
                s.admin_traffic_live_sessions_one
            } else {
                s.admin_traffic_live_sessions
            }
            .replace("{count}", &m.admin.connections.len().to_string());
            if ui
                .button(live)
                .link()
                .icon_end(Icon::ArrowUpRight)
                .clicked()
            {
                m.navigate(Page::Connections);
            }
        });
        monitoring::totals(ui, s, Bytes::session(&m.admin.stats));
        ui.separator();
        let live = m
            .admin
            .connections
            .iter()
            .fold(Bytes::default(), |acc, v| Bytes {
                raw: acc.raw.saturating_add(v.raw_bytes),
                wire: acc.wire.saturating_add(v.wire_bytes),
            });
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            eyebrow(ui, s.admin_sessions_traffic);
            ui.text(live.summary()).tabular_nums(true);
            ui.spacer();
            if ui
                .button(s.nav_connector_traffic)
                .small()
                .outline()
                .icon(Icon::Diagram)
                .clicked()
            {
                m.navigate(Page::Connectors);
            }
        });
    });
    monitoring::rate_card(ui, s, &m.admin.history);
    if !m.admin.by_service.is_empty() {
        records::per_service(m, ui);
    }
    monitoring::details(ui, s, &m.admin.stats);
}

fn matches_filter(query: &str, columns: &[&str]) -> bool {
    query.is_empty() || columns.iter().any(|v| v.to_lowercase().contains(query))
}

fn lines(ui: &mut Ui<'_>, main: &str, sub: &str) {
    ui.column().w_fill().gap(3).children(|ui| {
        ui.text(main).font_medium().truncate().tooltip(main);
        if !sub.is_empty() {
            ui.text(sub).text_sm().muted().truncate().tooltip(sub);
        }
    });
}

fn count(ui: &mut Ui<'_>, shown: usize, total: usize) {
    if shown == total {
        ui.badge(total);
    } else {
        ui.badge(format!("{shown} / {total}")).primary();
    }
}

fn grid(m: &mut Model, ui: &mut Ui<'_>, make: impl FnOnce(&mut Model, &mut Ui<'_>, &mut Grid)) {
    let page = m.page();
    let mut grid = std::mem::take(m.admin.grid(page));
    card(ui, |ui| make(m, ui, &mut grid));
    *m.admin.grid(page) = grid;
}
