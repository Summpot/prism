use super::{monitoring, shared::*};
use crate::{
    backend::Ping,
    links,
    metrics::{self, Bytes},
    model::{
        Model,
        dialog::{Confirm, Dialog},
    },
    navigation::Page,
};
use cpui::{Color, Gradient, TableColumn as Col, Ui};
use cpui_icons::IconName as Icon;

pub fn home(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let theme = ui.theme();
    let hero = Gradient::linear(
        112.0,
        theme.surface,
        theme
            .surface
            .mix(theme.accent, if theme.is_dark() { 0.12 } else { 0.08 }),
    );
    ui.column()
        .w_fill()
        .gap(15)
        .p(21)
        .bg_gradient(hero)
        .rounded(15)
        .border(1, theme.border.mix(theme.accent, 0.16))
        .children(|ui| {
            if m.profiles.active().is_none() {
                welcome(m, ui);
            } else {
                connection(m, ui);
            }
        });
    if m.profiles.active().is_none() {
        getting_started(m, ui);
        if m.totals.sessions_count > 0 {
            overview_stats(m, ui);
        }
        return;
    }
    if m.connected() {
        identity(m, ui);
    }
    if m.connected() || m.totals.sessions_count > 0 {
        overview_stats(m, ui);
    }
    card(ui, |ui| {
        ui.row().w_fill().gap(9).items_center().children(|ui| {
            section(ui, Icon::Containers, s.client_discovered_services);
            ui.badge(m.status.known_services.len());
            ui.spacer();
            if m.connected() && m.status.fake_lan_broadcast {
                ui.badge(s.client_lan_active).success().icon(Icon::Rss);
            }
        });
        if !m.connected() {
            empty(
                ui,
                Icon::WifiOff,
                s.client_not_connected_service,
                s.client_connect_hint,
            );
        } else if m.status.known_services.is_empty() {
            empty(
                ui,
                Icon::Hourglass,
                s.client_waiting_services,
                s.client_waiting_hint,
            );
        } else {
            services(m, ui);
        }
    });
}

pub(super) fn welcome(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let theme = ui.theme();
    ui.row().w_fill().gap(15).items_center().children(|ui| {
        tile(ui, Icon::Wifi, theme.accent, 48);
        ui.column().w_fill().gap(5).children(|ui| {
            ui.text(s.home_welcome).text_size(20).font_semibold();
            ui.text(s.home_welcome_hint).muted().w_fill();
        });
        network_art(ui, theme.accent);
    });
    quick(m, ui, false);
}

fn quick(m: &mut Model, ui: &mut Ui<'_>, switching: bool) {
    let s = m.strings();
    let explicit = links::explicit_input(&m.quick);
    let mut protocol = if explicit {
        let scheme = m
            .quick
            .split_once("://")
            .map_or("auto", |(scheme, _)| scheme);
        let id = m
            .quick
            .split_once('?')
            .and_then(|(_, query)| {
                url::form_urlencoded::parse(query.as_bytes())
                    .find(|(k, _)| k.eq_ignore_ascii_case("transport"))
                    .map(|(_, v)| links::transport(&v))
            })
            .unwrap_or_else(|| links::transport(scheme));
        links::TRANSPORTS
            .iter()
            .position(|(key, _)| *key == id)
            .unwrap_or(0)
    } else {
        m.quick_protocol
    };
    let choices = links::TRANSPORTS
        .iter()
        .enumerate()
        .map(|(i, (_, name))| {
            (
                i,
                if i == 0 {
                    s.client_auto_transport
                } else {
                    *name
                },
            )
        })
        .collect::<Vec<_>>();
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        if ui
            .select(&mut protocol, &choices)
            .w(134)
            .aria_label(s.client_transport)
            .disabled(explicit)
            .when(explicit, |b| b.tooltip(s.client_scheme_hint))
            .changed()
        {
            m.quick_protocol = protocol;
            m.quick_ping = None;
        }
        let input = ui
            .text_input(&mut m.quick)
            .icon(Icon::Globe)
            .placeholder(s.client_quick_placeholder)
            .aria_label(s.client_quick)
            .clearable()
            .w_fill()
            .when(switching, |b| b.autofocus())
            .response();
        if input.changed() {
            m.quick_ping = None;
        }
        if ui
            .button(s.common_paste)
            .icon(Icon::Clipboard)
            .outline()
            .when(switching, |b| b.icon_only().tooltip(s.common_paste))
            .clicked()
        {
            if let Some(text) = ui.clipboard_text().filter(|v| !v.trim().is_empty()) {
                m.quick = text.trim().into();
                m.quick_ping = None;
            } else {
                m.fail(s.common_clipboard_empty, None, None);
            }
        }
        let label = if !switching {
            s.client_connect
        } else if m.running() {
            s.home_quick_switch
        } else {
            s.client_connect_save
        };
        let go = ui
            .button(label)
            .icon(Icon::Power)
            .primary()
            .disabled(m.quick.trim().is_empty())
            .clicked();
        if go || input.submitted() {
            m.import_text(&m.quick_value(), true);
        }
    });
    if !m.quick.trim().is_empty() {
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            if ui
                .button(s.client_test_latency)
                .icon(Icon::Timer)
                .small()
                .ghost()
                .clicked()
            {
                m.test_address("", &m.quick_value());
            }
            if let Some((_, result)) = m.quick_ping {
                latency(ui, result, s);
            }
            if ui
                .button(s.client_copy_connection)
                .icon(Icon::Link)
                .small()
                .ghost()
                .tooltip(s.home_quick_default)
                .clicked()
            {
                match links::parse_profile(&m.quick_value()) {
                    Ok(profile) => copy(m, ui, &links::connection_uri(&profile)),
                    Err(err) => m.fail(s.invalid(err), None, None),
                }
            }
        });
    }
}

fn network_art(ui: &mut Ui<'_>, accent: Color) {
    // A small network motif, unrelated to the live traffic charts.
    ui.canvas(130, 60).paint(|p| {
        let points = [(7., 37.), (44., 8.), (66., 50.), (92., 20.), (120., 44.)];
        for (a, b) in [(0, 1), (0, 2), (1, 2), (1, 3), (2, 3), (3, 4), (2, 4)] {
            p.line(points[a], points[b], 1.5, accent.alpha(0.25));
        }
        for (index, at) in points.into_iter().enumerate() {
            p.circle(
                at,
                if index == 3 { 8.0 } else { 5.0 },
                5.,
                accent.alpha(0.15),
            );
            p.circle(at, if index == 3 { 5.0 } else { 3.5 }, 2.6, accent);
        }
    });
}

fn getting_started(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    ui.grid_cols(2).w_fill().gap(16).children(|ui| {
        for (icon, title, hint, import) in [
            (Icon::Plus, s.client_new_profile, s.home_profile_hint, false),
            (Icon::Download, s.common_import, s.home_import_hint, true),
        ] {
            card(ui, |ui| {
                ui.row().items_center().gap(10).children(|ui| {
                    if ui.button(title).outline().icon(icon).clicked() {
                        if import {
                            m.show(Dialog::Import(String::new()));
                        } else {
                            m.edit_profile(None);
                        }
                    }
                });
                description(ui, hint);
            });
        }
    });
    card(ui, |ui| {
        section(ui, Icon::Compass, s.home_steps);
        ui.grid_cols(3).w_fill().gap(20).children(|ui| {
            for (icon, title, hint) in [
                (Icon::Server, s.home_step_server, s.home_step_server_hint),
                (
                    Icon::ShieldCheck,
                    s.home_step_account,
                    s.home_step_account_hint,
                ),
                (Icon::Link, s.home_step_play, s.home_step_play_hint),
            ] {
                let accent = ui.theme().accent;
                ui.column().w_fill().gap(6).children(|ui| {
                    tile(ui, icon, accent, 32);
                    ui.text(title).font_semibold();
                    description(ui, hint);
                });
            }
        });
    });
}

pub(super) fn connection(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let Some(profile) = m.profiles.active().cloned() else {
        return;
    };
    let t = ui.theme();
    let tint = if m.connected() { t.success } else { t.accent };
    ui.row().w_fill().items_center().gap(14).children(|ui| {
        tile(ui, Icon::Server, tint, 48);
        ui.column().w_fill().gap(5).children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                ui.text(&profile.name)
                    .font_semibold()
                    .text_size(20)
                    .truncate();
                status(m, ui);
            });
            ui.row().w_fill().items_center().gap(6).children(|ui| {
                if profile.server_addr != profile.name {
                    ui.text(&profile.server_addr)
                        .mono()
                        .text_sm()
                        .muted()
                        .truncate();
                } else {
                    eyebrow(ui, s.client_current_profile);
                }
                if icon_button(ui, Icon::Copy, s.client_copy_server) {
                    copy(m, ui, &profile.server_addr);
                }
                if !m.quick_open && icon_button(ui, Icon::Link, s.client_copy_connection) {
                    copy(m, ui, &links::connection_uri(&profile));
                }
                if let Some(&result) = m.pings.get(&profile.id) {
                    latency(ui, result, s);
                }
            });
        });
        if ui
            .button(if m.running() {
                s.client_disconnect
            } else {
                s.client_connect
            })
            .icon(Icon::Power)
            .primary()
            .large()
            .when(m.running(), |b| b.outline())
            .disabled(m.update.installing)
            .clicked()
        {
            m.toggle_connection();
        }
    });
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        let mut selected = None;
        if m.profiles.items.len() > 5 {
            let items = m
                .profiles
                .items
                .iter()
                .map(|p| {
                    (
                        p.id.as_str(),
                        if p.name == p.server_addr {
                            p.name.clone()
                        } else {
                            format!("{} · {}", p.name, p.server_addr)
                        },
                    )
                })
                .collect::<Vec<_>>();
            let mut id = profile.id.as_str();
            if ui
                .combobox(&mut id, &items)
                .aria_label(s.client_switch_profile)
                .w(220)
                .tooltip(s.client_profile_search)
                .changed()
            {
                selected = Some(id.to_owned());
            }
        } else {
            let switch = ui
                .button(s.client_switch_profile)
                .icon(Icon::Layers)
                .icon_end(Icon::ChevronDown)
                .outline()
                .response();
            ui.dropdown_menu(&switch).children(|ui| {
                ui.menu_label(s.client_current_profile);
                for p in &m.profiles.items {
                    let current = profile.id == p.id;
                    if ui
                        .menu_item(&p.name)
                        .icon(if current { Icon::Check } else { Icon::Server })
                        .description(&p.server_addr)
                        .clicked()
                        && !current
                    {
                        selected = Some(p.id.clone());
                    }
                }
                ui.menu_separator();
                if ui
                    .menu_item(s.nav_tunnel_config)
                    .icon(Icon::ArrowRight)
                    .clicked()
                {
                    m.navigate(Page::Profiles);
                }
            });
        }
        if let Some(id) = selected {
            m.select_profile(&id, false);
        }
        let small = ui.window_size().0 < 1090.0;
        if ui
            .button(s.common_edit)
            .icon(Icon::Edit)
            .ghost()
            .aria_label(s.client_edit_profile)
            .tooltip(s.client_edit_profile)
            .when(small, |b| b.icon_only())
            .clicked()
        {
            m.edit_profile(Some(&profile.id));
        }
        if !m.quick_open
            && ui
                .button(s.client_test_latency)
                .icon(Icon::Timer)
                .ghost()
                .when(small, |b| b.icon_only().tooltip(s.client_test_latency))
                .clicked()
        {
            m.test_address(&profile.id, &links::connection_uri(&profile));
        }
        if ui
            .button(s.client_share_config)
            .icon(Icon::Share)
            .ghost()
            .when(small, |b| b.icon_only().tooltip(s.client_share_config))
            .clicked()
        {
            share(m, ui, &profile.id);
        }
        ui.spacer();
        if ui
            .button(s.home_quick_connect)
            .icon(if m.quick_open { Icon::Close } else { Icon::Zap })
            .outline()
            .tooltip(s.home_quick_action)
            .clicked()
        {
            m.quick_open = !m.quick_open;
        }
    });
    if m.quick_open {
        ui.separator();
        quick(m, ui, true);
    }
    let transport = links::transport_name(
        m.status
            .actual_transport
            .as_deref()
            .unwrap_or(&profile.transport),
        s.client_auto_transport,
    );
    ui.row()
        .w_fill()
        .gap(10)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            ui.badge(transport).primary();
            ui.text(s.client_listener).muted().text_sm();
            ui.text(&profile.listen_addr).mono().text_sm().selectable();
            ui.spacer();
            if let Some(start) = m.since {
                ui.icon(Icon::Clock).size(15).text_color(t.muted_foreground);
                ui.text(metrics::duration(start.elapsed().as_secs()))
                    .text_sm()
                    .tabular_nums(true);
            } else if m.running() {
                ui.spinner().size(15);
                ui.text(s.client_status_retry).text_sm().muted();
                if ui.button(s.client_open_logs).link().small().clicked() {
                    m.navigate(Page::Logs);
                }
            }
        });
}

fn identity(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let stored = m
        .profiles
        .active()
        .is_some_and(|p| !p.auth_token.is_empty());
    card(ui, |ui| {
        if m.signed_in() {
            let name = m.account.access.name().to_string();
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                if let Some(bitmap) = &m.account.avatar {
                    ui.avatar(&name).image(bitmap);
                } else {
                    ui.avatar(&name);
                }
                ui.text(&name).font_semibold().truncate();
                role_badge(m, ui);
                ui.spacer();
                if ui.button(s.client_reauth).outline().small().clicked() {
                    m.sign_in();
                }
                if ui
                    .button(s.client_sign_out)
                    .ghost()
                    .small()
                    .icon(Icon::LogOut)
                    .clicked()
                {
                    m.show(Dialog::Confirm(Confirm::SignOut));
                }
            });
        } else if m.account.error.is_some() {
            setting(ui, s.client_provider_error, "", |ui| {
                if ui
                    .button(s.common_retry)
                    .small()
                    .outline()
                    .icon(Icon::Refresh)
                    .clicked()
                {
                    m.probe();
                }
            });
        } else if !m.account.ready {
            busy(ui, s.common_restoring_session);
        } else {
            let hint = if stored {
                s.client_auth_rejected
            } else if m.account.guest {
                s.client_guest_note
            } else if m.status.known_services.is_empty() {
                s.client_login_needed
            } else {
                s.home_login_hint
            };
            setting(
                ui,
                if stored {
                    s.common_attention
                } else {
                    s.client_anonymous_badge
                },
                hint,
                |ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        if stored {
                            if ui.button(s.client_forget).ghost().small().clicked() {
                                m.show(Dialog::Confirm(Confirm::SignOut));
                            }
                        } else if !m.account.guest
                            && ui.button(s.client_anonymous).ghost().small().clicked()
                        {
                            m.account.guest = true;
                        }
                        if ui
                            .button(s.client_login_title)
                            .outline()
                            .icon(Icon::LogIn)
                            .clicked()
                        {
                            m.sign_in();
                        }
                    });
                },
            );
        }
    });
}

pub fn role_badge(m: &Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    if m.verified() {
        ui.badge(s.client_admin).primary().icon(Icon::ShieldCheck);
    } else {
        ui.badge(s.client_member);
    }
}

fn overview_stats(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let live = m.connected();
    let bytes = Bytes::session(&m.status.stats);
    let lifetime = m.lifetime || !live;
    let total = if lifetime {
        bytes.with_history(&m.totals)
    } else {
        bytes
    };
    card(ui, |ui| {
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            section(
                ui,
                Icon::ArrowLeftRight,
                if live {
                    s.home_live
                } else {
                    s.client_history_stats
                },
            );
            if live {
                ui.segmented(&mut m.lifetime)
                    .small()
                    .aria_label(s.traffic_scope)
                    .children(|g| {
                        g.item(false, s.client_session);
                        g.item(true, s.client_lifetime);
                    });
            }
            ui.spacer();
            if lifetime
                && m.totals.sessions_count > 0
                && icon_button(ui, Icon::RotateCcw, s.client_reset_stats)
            {
                m.show(Dialog::Confirm(Confirm::ClearStats));
            }
            if ui
                .button(s.client_traffic_details)
                .small()
                .ghost()
                .icon_end(Icon::ArrowRight)
                .clicked()
            {
                m.navigate(Page::Traffic);
            }
        });
        ui.row().w_fill().items_center().gap(16).children(|ui| {
            ui.grid_cols(3).w_fill().gap(8).children(|ui| {
                stat(ui, s.client_raw, metrics::bytes(total.raw), None);
                stat(ui, s.client_wire, metrics::bytes(total.wire), None);
                let success = ui.theme().success;
                stat(
                    ui,
                    s.client_saved,
                    metrics::pct(total.ratio()),
                    Some(success),
                );
            });
            if live {
                ui.column().w(230).gap(2).children(|ui| {
                    monitoring::chart(ui, s, &m.history, 30., 43);
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.text(metrics::rate(m.history.latest().total))
                            .font_semibold()
                            .text_sm();
                        ui.spacer();
                        eyebrow(ui, s.traffic_30s);
                    });
                });
            }
        });
        ui.row()
            .w_fill()
            .items_center()
            .gap(10)
            .flex_wrap()
            .children(|ui| {
                if lifetime {
                    eyebrow(ui, s.traffic_finished);
                    ui.text(m.totals.sessions_count).text_sm().font_medium();
                    eyebrow(ui, s.traffic_last);
                    ui.text(metrics::date(
                        m.totals.last_session_at,
                        s.traffic_no_sessions,
                    ))
                    .text_sm();
                } else {
                    for (label, d) in [
                        (s.traffic_uplink, &m.status.stats.uplink),
                        (s.traffic_downlink, &m.status.stats.downlink),
                    ] {
                        let size = Bytes {
                            raw: d.raw_bytes,
                            wire: d.wire_bytes,
                        };
                        eyebrow(ui, label);
                        ui.text(metrics::bytes(size.wire))
                            .text_sm()
                            .tabular_nums(true);
                        ui.text(metrics::pct(size.ratio()))
                            .text_sm()
                            .muted()
                            .tooltip(s.traffic_ratio);
                    }
                }
            });
    });
}

fn services(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let items = &m.status.known_services;
    let columns = [
        Col::new(s.home_service),
        Col::new(s.admin_col_protocol).w(92),
        Col::new(s.home_target),
        Col::new(s.home_virtual).w(172),
    ];
    let mut address = None;
    let h = table_height(items.len(), 47, ui);
    ui.table(&columns, items.len())
        .row_height(47)
        .h(h)
        .show(|row, i| {
            let item = &items[i];
            row.text(&item.name).font_medium();
            row.cell(|ui| {
                ui.badge(item.proto.to_uppercase());
            });
            let host = if !item.masquerade_host.is_empty() {
                &item.masquerade_host
            } else if !item.remote_addr.is_empty() {
                &item.remote_addr
            } else {
                &item.local_addr
            };
            row.text(host).text_sm().muted();
            row.cell(|ui| {
                if m.status.unavailable_addresses.binary_search(&i).is_err()
                    && let Some(addr) = metrics::virtual_address(i, &m.status.listen_addr)
                {
                    if ui
                        .button(&addr)
                        .small()
                        .outline()
                        .icon_end(Icon::Copy)
                        .tooltip(s.client_local_copy)
                        .clicked()
                    {
                        address = Some(addr);
                    }
                } else {
                    ui.text(s.common_unavailable)
                        .muted()
                        .tooltip(s.client_alias_unavailable);
                }
            });
            row.tooltip(format!(
                "{}  ·  {}  ·  {}",
                item.name,
                host,
                item.middleware.as_deref().unwrap_or("—")
            ));
        });
    if let Some(addr) = address {
        copy(m, ui, &addr);
    }
    if !m.status.fake_lan_broadcast {
        description(ui, s.client_lan_note);
    }
}

fn share(m: &mut Model, ui: &mut Ui<'_>, id: &str) {
    match m.share(id) {
        Ok(link) => {
            ui.copy_text(link);
            m.toast(m.strings().client_share_done);
        }
        Err(err) => m.fail(m.strings().invalid(err), None, None),
    }
}

pub fn latency(ui: &mut Ui<'_>, ping: Ping, s: &crate::i18n::Strings) {
    match ping {
        Ping::Pending => {
            ui.spinner().size(16);
        }
        Ping::Ok(ms) => {
            ui.badge(format!("{ms} ms")).success();
        }
        Ping::Timeout | Ping::Failed => {
            let label = if ping == Ping::Timeout {
                s.client_ping_timeout
            } else {
                s.client_ping_failure
            };
            ui.badge("—").danger().icon(Icon::Alert).tooltip(label);
        }
    }
}

pub fn profiles(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    card(ui, |ui| {
        ui.row().w_fill().items_center().gap(9).children(|ui| {
            search(ui, &mut m.profile_grid.filter, s.client_profile_search);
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
                .icon(Icon::Plus)
                .primary()
                .clicked()
            {
                m.edit_profile(None);
            }
        });
        if m.profiles.items.is_empty() {
            empty(ui, Icon::Layers, s.client_no_profiles, s.client_empty_hint);
            return;
        }
        let needle = m.profile_grid.filter.trim().to_lowercase();
        let mut items = m
            .profiles
            .items
            .iter()
            .filter(|p| {
                [&p.name, &p.server_addr, &p.listen_addr, &p.transport]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&needle))
            })
            .collect::<Vec<_>>();
        if items.is_empty() {
            empty_filter(ui, s, &mut m.profile_grid.filter, s.client_no_profiles);
            return;
        }
        if let Some(sort) = m.profile_grid.sort {
            items.sort_by(|a, b| {
                sort.order(match sort.column {
                    1 => a.server_addr.cmp(&b.server_addr),
                    2 => a.transport.cmp(&b.transport),
                    _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                })
            });
        }
        let columns = [
            Col::new(s.client_profile_name).sortable(),
            Col::new(s.client_relay_address).sortable(),
            Col::new(s.client_transport).w(114).sortable(),
            Col::new(s.common_actions).w(222),
        ];
        #[derive(Clone, Copy)]
        enum Act {
            Edit,
            Toggle,
            Switch,
            Share,
            Delete,
            Test,
        }
        let mut action = None;
        let height = table_height(items.len(), 64, ui);
        let running = m.running();
        let response = ui
            .table(&columns, items.len())
            .row_height(64)
            .h(height)
            .sort(&mut m.profile_grid.sort)
            .show(|row, i| {
                let p = items[i];
                let current = m.profiles.selected(&p.id);
                row.cell(|ui| {
                    ui.column().w_fill().gap(3).children(|ui| {
                        ui.text(&p.name).font_semibold().truncate().tooltip(&p.name);
                        if current {
                            ui.badge(s.client_current).primary().icon(Icon::Check);
                        } else {
                            ui.text(&p.listen_addr).text_sm().muted().truncate();
                        }
                    });
                });
                row.cell(|ui| {
                    ui.column().w_fill().gap(3).children(|ui| {
                        ui.text(&p.server_addr).truncate().tooltip(&p.server_addr);
                        if let Some(result) = m.pings.get(&p.id) {
                            latency(ui, *result, s);
                        } else if current {
                            ui.text(&p.listen_addr).text_sm().muted().truncate();
                        }
                    });
                });
                row.text(links::transport_name(&p.transport, s.client_auto_transport))
                    .text_sm();
                row.cell(|ui| {
                    ui.key(&p.id, |ui| {
                        ui.row().gap(2).items_center().children(|ui| {
                            let stop = current && running;
                            if !current
                                && !running
                                && icon_button(ui, Icon::Check, s.client_activate)
                            {
                                action = Some((i, Act::Switch));
                            }
                            if icon_button(
                                ui,
                                Icon::Power,
                                if stop {
                                    s.client_disconnect
                                } else {
                                    s.client_connect
                                },
                            ) {
                                action = Some((i, Act::Toggle));
                            }
                            if icon_button(ui, Icon::Timer, s.client_test_latency) {
                                action = Some((i, Act::Test));
                            }
                            if icon_button(ui, Icon::Edit, s.common_edit) {
                                action = Some((i, Act::Edit));
                            }
                            if icon_button(ui, Icon::Share, s.client_share_config) {
                                action = Some((i, Act::Share));
                            }
                            if icon_button(ui, Icon::Trash, s.common_delete) {
                                action = Some((i, Act::Delete));
                            }
                        });
                    });
                });
            });
        if let Some((index, act)) = action.or_else(|| response.activated().map(|i| (i, Act::Edit)))
        {
            let p = items[index];
            let id = p.id.clone();
            let address = links::connection_uri(p);
            match act {
                Act::Switch => m.select_profile(&id, false),
                Act::Toggle if m.profiles.selected(&id) => m.toggle_connection(),
                Act::Toggle => m.select_profile(&id, true),
                Act::Test => m.test_address(&id, &address),
                Act::Edit => m.edit_profile(Some(&id)),
                Act::Share => share(m, ui, &id),
                Act::Delete => m.show(Dialog::Confirm(Confirm::Delete(id))),
            }
        }
        description(ui, s.client_secret_link);
    });
}
