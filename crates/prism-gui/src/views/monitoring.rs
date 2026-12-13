use super::shared::*;
use crate::{
    i18n::Strings,
    links,
    logs::{self, LEVELS},
    metrics::{self, Bytes, History, Rate, bytes, micros, pct, rate},
    model::{
        Model,
        dialog::{Confirm, Dialog},
    },
    navigation::Page,
};
use cpui::{
    Color, ColorStop, FillRule, Font, GradientShape, LineCap, Path, Rect, Sizing, StrokeStyle, Ui,
};
use cpui_icons::IconName as Icon;
use prism_native::prism::{
    logging::LogEntry,
    tunnel::optimizer::{DirectionStatsSnapshot, OptimizerStatsSnapshot, Quantiles},
};

/// Interpolate with horizontal tangents at sample boundaries. This keeps
/// the curve within the measured range even at an abrupt spike or reset.
pub fn chart(ui: &mut Ui<'_>, s: &Strings, history: &History, seconds: f32, height: i32) {
    let pointer = ui.pointer();
    let latest = history.latest();
    let points = &history.points;
    let offset = points
        .iter()
        .enumerate()
        .take_while(|(i, _)| history.age(*i) > seconds)
        .count();
    let n = points.len() - offset;
    let peak = points
        .iter()
        .skip(offset)
        .map(|r| r.rate.total)
        .max()
        .unwrap_or(0);
    let detailed = height > 70;
    let label = format!("{} · {}", s.traffic_rate, rate(latest.total));
    ui.canvas(Sizing::FILL, height)
        .aria_label(label)
        .paint(|p| {
            let t = *p.theme();
            let (w, h) = p.size();
            if w <= 10.0 || h <= 8.0 {
                return;
            }
            let scale = (w - 8.) / seconds;
            let x = |i: usize| w - 4.0 - scale * history.age(offset + i);
            let y = |v: u64| h - 4.0 - (h - 10.0) * (v as f32 / peak.max(1) as f32).min(1.0);
            if detailed {
                for i in 0..=4 {
                    let at = 6.0 + (h - 10.0) * i as f32 / 4.0;
                    p.line((0., at), (w, at), 1.0, t.border.alpha(0.7));
                }
            }
            if peak == 0 || n < 2 {
                p.line((0., h - 4.), (w, h - 4.), 1.5, t.accent.alpha(0.6));
                if detailed {
                    let f = Font::ui(13.);
                    let text = s.traffic_wait_sample;
                    p.text(
                        f,
                        ((w - p.measure(f, text)) * 0.5, h * 0.5 - 8.),
                        text,
                        t.muted_foreground,
                    );
                }
                return;
            }
            let mut draw = |metric: fn(&Rate) -> u64, color: Color, area: bool| {
                let mut path = Path::new();
                let mut previous = y(metric(&points[offset].rate));
                path.move_to(x(0), previous);
                for i in 1..n {
                    let next = y(metric(&points[offset + i].rate));
                    let mid = (x(i - 1) + x(i)) * 0.5;
                    path.cubic_to(mid, previous, mid, next, x(i), next);
                    previous = next;
                }
                let style = StrokeStyle::new(if area { 2.2 } else { 1.5 }).cap(LineCap::Round);
                p.stroke_path(&path, style, color);
                if area {
                    path.line_to(x(n - 1), h).line_to(x(0), h).close();
                    let stops = [
                        ColorStop::new(color.alpha(0.26), 0.),
                        ColorStop::new(color.alpha(0.015), 1.),
                    ];
                    p.fill_path_gradient(
                        &path,
                        FillRule::NonZero,
                        GradientShape::Linear(180.),
                        &stops,
                        Rect::new(0., 0., w, h),
                    );
                }
                p.circle((x(n - 1), previous), 1.7, 2., color);
            };
            draw(|r| r.total, t.accent, true);
            if detailed {
                draw(|r| r.down, t.success, false);
                draw(|r| r.up, t.warning, false);
            }
            let response = p.response();
            if detailed
                && response.hovered()
                && let Some((px, _)) = pointer
            {
                let local = px - response.rect().x;
                let distance = |i| (x(i) - local).abs();
                let i = (0..n)
                    .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
                    .unwrap_or_default();
                let value = points[offset + i].rate.total;
                p.line((x(i), 4.), (x(i), h - 4.), 1., t.accent.alpha(0.55));
                p.circle((x(i), y(value)), 3., 2., t.accent);
                let text = format!(
                    "{} · {}",
                    s.traffic_ago
                        .replace("{n}", &history.age(offset + i).round().to_string()),
                    rate(value)
                );
                let f = Font::ui(12.);
                let tw = p.measure(f, &text) + 16.;
                let left = (x(i) - tw * 0.5).clamp(0., (w - tw).max(0.));
                p.rounded(Rect::new(left, 4., tw, 25.), 6., t.tooltip);
                p.text(f, (left + 8., 9.), text, t.tooltip_foreground);
            }
        });
}

pub fn traffic(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let live = m.connected();
    if !live {
        ui.alert(s.client_traffic_disconnected_hint)
            .title(s.client_traffic_disconnected)
            .icon(Icon::WifiOff);
    }
    card(ui, |ui| {
        ui.row().w_fill().items_center().children(|ui| {
            section(ui, Icon::ArrowLeftRight, s.traffic_transfer);
            ui.spacer();
            if live {
                ui.segmented(&mut m.lifetime)
                    .small()
                    .aria_label(s.traffic_scope)
                    .children(|group| {
                        group.item(false, s.client_session);
                        group.item(true, s.client_lifetime);
                    });
            } else {
                ui.badge(s.client_lifetime);
            }
        });
        let bytes = Bytes::session(&m.status.stats);
        let lifetime = m.lifetime || !live;
        totals(
            ui,
            s,
            if lifetime {
                bytes.with_history(&m.totals)
            } else {
                bytes
            },
        );
        if lifetime {
            description(
                ui,
                if live {
                    s.traffic_history_hint
                } else {
                    s.traffic_history_offline
                },
            );
        }
        ui.separator();
        ui.row()
            .w_fill()
            .flex_wrap()
            .items_center()
            .gap(10)
            .children(|ui| {
                if live && !lifetime {
                    let status = &m.status;
                    let transport = status
                        .actual_transport
                        .as_deref()
                        .unwrap_or(&status.transport);
                    ui.badge(links::transport_name(transport, s.client_auto_transport))
                        .primary();
                    ui.text(s.client_uptime).muted().text_sm();
                    ui.text(metrics::duration(
                        m.since.map_or(0, |t| t.elapsed().as_secs()),
                    ))
                    .tabular_nums(true);
                    ui.spacer();
                    if ui
                        .button(s.nav_optimizer)
                        .ghost()
                        .icon(Icon::Zap)
                        .small()
                        .icon_end(Icon::ArrowRight)
                        .clicked()
                    {
                        m.navigate(Page::Optimizer);
                    }
                } else {
                    ui.text(s.traffic_finished).text_sm().muted();
                    ui.text(m.totals.sessions_count).font_semibold();
                    ui.text(s.traffic_last).text_sm().muted();
                    ui.text(metrics::date(
                        m.totals.last_session_at,
                        s.traffic_no_sessions,
                    ))
                    .text_sm();
                    ui.spacer();
                    if ui
                        .button(s.client_reset_stats)
                        .icon(Icon::RotateCcw)
                        .ghost()
                        .small()
                        .disabled(m.totals.sessions_count == 0)
                        .clicked()
                    {
                        m.show(Dialog::Confirm(Confirm::ClearStats));
                    }
                }
            });
    });
    if !live {
        return;
    }
    rate_card(ui, s, &m.history);
    details(ui, s, &m.status.stats);
}

pub fn rate_card(ui: &mut Ui<'_>, s: &Strings, history: &History) {
    card(ui, |ui| {
        let t = ui.theme();
        let latest = history.latest();
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            section(ui, Icon::Timer, s.traffic_throughput);
            ui.spacer();
            eyebrow(ui, s.traffic_peak);
            ui.text(rate(
                history
                    .points
                    .iter()
                    .map(|r| r.rate.total)
                    .max()
                    .unwrap_or(0),
            ))
            .font_semibold()
            .tabular_nums(true);
        });
        ui.row().w_fill().gap(18).items_center().children(|ui| {
            for (label, value, tint) in [
                (s.traffic_total, latest.total, t.accent),
                (s.traffic_uplink, latest.up, t.warning),
                (s.traffic_downlink, latest.down, t.success),
            ] {
                ui.row().gap(5).items_center().children(|ui| {
                    ui.icon(Icon::Circle).size(11).text_color(tint);
                    ui.text(label).muted().text_sm();
                    ui.text(rate(value))
                        .text_sm()
                        .font_semibold()
                        .tabular_nums(true);
                });
            }
        });
        chart(ui, s, history, 60., 132);
        ui.row().w_fill().justify_between().children(|ui| {
            eyebrow(ui, s.traffic_graph);
            eyebrow(ui, s.traffic_now);
        });
    });
}

pub fn totals(ui: &mut Ui<'_>, s: &Strings, value: Bytes) {
    let t = ui.theme();
    ui.grid_cols(4).w_fill().gap(12).children(|ui| {
        stat(ui, s.client_raw, bytes(value.raw), None);
        stat(ui, s.client_wire, bytes(value.wire), Some(t.accent));
        stat(ui, s.client_rate_saved, bytes(value.saved()), None);
        stat(ui, s.traffic_ratio, pct(value.ratio()), Some(t.success));
    });
}

pub fn details(ui: &mut Ui<'_>, s: &Strings, stats: &OptimizerStatsSnapshot) {
    card(ui, |ui| {
        ui.row().w_fill().items_center().gap(10).children(|ui| {
            section(ui, Icon::Zap, s.traffic_driver);
            ui.spacer();
            ui.text(format!("{:.2} Mbps", stats.link_rate_bps / 1_000_000.0))
                .font_semibold()
                .tabular_nums(true);
            if stats.link_rate_measured {
                ui.badge(s.traffic_link_measured).success();
            } else {
                ui.badge(s.traffic_link_estimated);
            }
        });
        ui.grid_cols(4).w_fill().gap(12).children(|ui| {
            for (label, value) in [
                (s.traffic_batches_urgent, stats.urgent_batches),
                (s.traffic_batches_timer, stats.timer_batches),
                (s.traffic_batches_threshold, stats.threshold_batches),
                (s.traffic_batches_explicit, stats.explicit_batches),
            ] {
                stat(ui, label, value, None);
            }
        });
        ui.separator();
        ui.row()
            .w_fill()
            .items_center()
            .gap(12)
            .flex_wrap()
            .children(|ui| {
                eyebrow(ui, s.traffic_serial);
                ui.text(micros(stats.batching_delay_us)).tabular_nums(true);
                eyebrow(ui, s.traffic_compression);
                ui.text(micros(
                    stats
                        .compression_time_us
                        .saturating_add(stats.decompression_time_us),
                ))
                .tabular_nums(true);
                ui.spacer();
                if stats.window.window_ms > 0 {
                    ui.text(
                        s.traffic_window
                            .replace("{ms}", &stats.window.window_ms.to_string()),
                    )
                    .text_sm()
                    .muted();
                    ui.text(bytes(stats.window.wire_bytes))
                        .text_sm()
                        .tabular_nums(true);
                }
            });
    });
    ui.grid_cols(2).w_fill().gap(14).children(|ui| {
        direction(ui, s, &stats.uplink, true);
        direction(ui, s, &stats.downlink, false);
    });
}

fn direction(ui: &mut Ui<'_>, s: &Strings, d: &DirectionStatsSnapshot, up: bool) {
    card(ui, |ui| {
        let (icon, title) = if up {
            (Icon::ArrowUp, s.traffic_uplink)
        } else {
            (Icon::ArrowDown, s.traffic_downlink)
        };
        let value = Bytes {
            raw: d.raw_bytes,
            wire: d.wire_bytes,
        };
        ui.row().w_fill().items_center().children(|ui| {
            section(ui, icon, title);
            ui.spacer();
            ui.badge(pct(value.ratio())).success();
        });
        ui.text(value.summary())
            .text_size(17)
            .font_semibold()
            .tabular_nums(true);
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            eyebrow(ui, s.client_saved);
            ui.text(bytes(value.saved())).text_sm();
            ui.spacer();
            eyebrow(ui, s.traffic_batches);
            ui.text(d.batches).text_sm();
        });
        ui.separator();
        quantiles(ui, s, s.traffic_serial, &d.batching_delay);
        quantiles(ui, s, s.traffic_compression, &d.compression_time);
    });
}

fn quantiles(ui: &mut Ui<'_>, s: &Strings, label: &str, stats: &Quantiles) {
    ui.column().w_fill().gap(6).children(|ui| {
        ui.text(label).text_sm().font_medium();
        ui.grid_cols(4).w_fill().gap(6).children(|ui| {
            for (title, value) in [
                (s.traffic_p50, stats.p50_us),
                (s.traffic_p90, stats.p90_us),
                (s.traffic_p99, stats.p99_us),
                (s.traffic_max, stats.max_us),
            ] {
                ui.column().w_fill().gap(3).children(|ui| {
                    eyebrow(ui, title);
                    ui.text(micros(value)).text_sm().tabular_nums(true);
                });
            }
        });
    });
}

pub fn logs(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let t = ui.theme();
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        let log = &mut m.logs;
        let search_changed = search(ui, &mut log.filter, s.client_logs_filter);
        let levels = [
            (0, s.common_all),
            (1, LEVELS[1]),
            (2, LEVELS[2]),
            (3, LEVELS[3]),
            (4, LEVELS[4]),
            (5, LEVELS[5]),
        ];
        let level_changed = ui
            .select(&mut log.level, &levels)
            .aria_label(s.client_logs_level)
            .w(115)
            .changed();
        if (search_changed || level_changed) && log.follow {
            log.jump = true;
        }
        if ui.switch(&mut log.wrap, s.client_logs_word_wrap).changed() && log.follow {
            log.jump = true;
        }
        if ui
            .switch(&mut log.follow, s.client_logs_auto_scroll)
            .changed()
        {
            log.jump = log.follow;
        }
    });
    ui.row()
        .w_fill()
        .gap(8)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            let count = m.logs.matching().len();
            eyebrow(
                ui,
                &s.client_logs_count
                    .replace("{shown}", &count.to_string())
                    .replace("{total}", &m.logs.entries.len().to_string()),
            );
            if m.logs.paused {
                ui.badge(s.client_logs_paused).warning();
            }
            ui.spacer();
            if ui
                .button(s.client_logs_latest)
                .ghost()
                .small()
                .icon(Icon::ArrowDown)
                .disabled(count == 0)
                .clicked()
            {
                m.logs.jump = true;
                m.logs.follow = true;
            }
            if ui
                .button(s.client_logs_copy_all)
                .outline()
                .small()
                .icon(Icon::Copy)
                .disabled(count == 0)
                .clicked()
            {
                copy(m, ui, &m.logs.text());
            }
            if ui
                .button(s.common_export)
                .outline()
                .small()
                .icon(Icon::Download)
                .tooltip(s.client_logs_export)
                .disabled(count == 0)
                .clicked()
            {
                m.choose_export = true;
                ui.request_repaint();
            }
            if icon_button(ui, Icon::Trash, s.client_logs_clear) && !m.logs.entries.is_empty() {
                m.show(Dialog::Confirm(Confirm::ClearLogs));
            }
        });
    ui.column()
        .fill()
        .gap(0)
        .border(1, t.border)
        .rounded(12)
        .overflow_hidden()
        .bg(t.surface)
        .children(|ui| {
            let rows = m.logs.matching();
            if rows.is_empty() {
                if m.logs.entries.is_empty() {
                    empty(ui, Icon::Terminal, s.client_logs_empty, "");
                } else {
                    empty(ui, Icon::Search, s.client_logs_no_match, "");
                    if ui
                        .button(s.common_clear_search)
                        .outline()
                        .self_center()
                        .clicked()
                    {
                        m.logs.filter.clear();
                        m.logs.level = 0;
                    }
                }
                return;
            }
            ui.row()
                .w_fill()
                .gap(10)
                .px(14)
                .py(9)
                .bg(t.muted)
                .children(|ui| {
                    ui.text(s.client_logs_utc).w(103).text_sm().muted();
                    ui.text(s.client_logs_level).w(61).text_sm().muted();
                    ui.text(s.client_logs_source).w(139).text_sm().muted();
                    eyebrow(ui, s.client_logs_message);
                });
            let mut copied = None;
            let follow = m.logs.follow;
            let area = if m.logs.wrap {
                let list = ui
                    .list(rows.len())
                    .fill()
                    .estimated_row_height(42)
                    .scrollbar_gutter();
                let list = if follow { list.stick_to_end() } else { list };
                list.show(|ui, i| {
                    if log_row(ui, s, rows[i], true) {
                        copied = Some(logs::line(rows[i]));
                    }
                })
            } else {
                let (_, resp) = ui
                    .scroll()
                    .fill()
                    .gap(0)
                    .both_axes()
                    .when(follow, |v| v.stick_to_end())
                    .children_with_response(|ui| {
                        for entry in &rows {
                            if log_row(ui, s, entry, false) {
                                copied = Some(logs::line(entry));
                            }
                        }
                    });
                resp
            };
            if m.logs.jump {
                ui.scroll_to_end(&area);
                m.logs.jump = false;
                m.logs.paused = false;
            } else if let Some(pos) = ui.scroll_metrics(&area) {
                m.logs.paused = follow && pos.max_offset() - pos.offset > 24.0;
                if follow && !m.logs.paused && m.logs.changed {
                    ui.scroll_to_end(&area);
                }
            }
            m.logs.changed = false;
            if let Some(value) = copied {
                copy(m, ui, &value);
            }
        });
}

fn log_row(ui: &mut Ui<'_>, s: &Strings, e: &LogEntry, wrap: bool) -> bool {
    let t = ui.theme();
    ui.row()
        .gap(10)
        .items_start()
        .px(14)
        .py(7)
        .when(wrap, |r| r.w_fill())
        .hover(|style| style.bg(t.muted.alpha(0.5)))
        .children(|ui| {
            ui.text(&e.timestamp).text_sm().mono().w(103).muted();
            ui.column().w(61).children(|ui| {
                let badge = ui.badge(&e.level);
                match e.level.as_str() {
                    "ERROR" => {
                        badge.danger();
                    }
                    "WARN" => {
                        badge.warning();
                    }
                    "INFO" => {
                        badge.primary();
                    }
                    _ => (),
                }
            });
            ui.text(logs::source(&e.target))
                .w(139)
                .text_sm()
                .muted()
                .truncate()
                .tooltip(&e.target);
            // Fit text can still shrink inside a two-axis scroller. Give each
            // unwrapped message room for its longest explicit line.
            let width = if wrap {
                Sizing::FILL
            } else {
                let font = Font::mono(t.font_size_sm);
                let width = e
                    .message
                    .lines()
                    .map(|line| ui.font_system().measure(font, line))
                    .fold(0.0_f32, f32::max);
                Sizing::Fixed(width.ceil())
            };
            ui.text(&e.message).text_sm().mono().selectable().w(width);
            icon_button(ui, Icon::Copy, s.client_logs_copy_row)
        })
}
