use crate::{i18n::Strings, model::Model};
use cpui::{Color, Ui};
use cpui_icons::IconName as Icon;

pub fn card<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let theme = ui.theme();
    let compact = theme.control_height < 32.0;
    ui.column()
        .w_fill()
        .bg(theme.surface)
        .border(1, theme.border)
        .rounded(13)
        .p(if compact { 14 } else { 18 })
        .gap(if compact { 9 } else { 13 })
        .children(f)
}

pub fn tile(ui: &mut Ui<'_>, icon: Icon, tint: Color, size: i32) {
    ui.column()
        .size(size, size)
        .rounded((size / 4).max(7))
        .center()
        .bg(tint.alpha(0.11))
        .children(|ui| {
            ui.icon(icon).size(size / 2 + 2).text_color(tint);
        });
}

pub fn icon_button(ui: &mut Ui<'_>, icon: Icon, label: &str) -> bool {
    ui.button(label)
        .icon(icon)
        .icon_only()
        .small()
        .ghost()
        .tooltip(label)
        .clicked()
}

pub fn eyebrow(ui: &mut Ui<'_>, label: &str) {
    ui.text(label).text_sm().muted().font_medium().truncate();
}

pub fn section(ui: &mut Ui<'_>, icon: Icon, label: &str) {
    let color = ui.theme().accent;
    ui.row().gap(8).items_center().children(|ui| {
        ui.icon(icon).size(17).text_color(color);
        ui.text(label).font_semibold().text_size(15);
    });
}

pub fn description(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).muted().text_sm().w_fill();
}

pub fn field(ui: &mut Ui<'_>, label: &str, content: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(6).children(|ui| {
        ui.text(label).text_sm().font_medium();
        content(ui);
    });
}

pub fn setting<R>(
    ui: &mut Ui<'_>,
    label: &str,
    hint: &str,
    control: impl FnOnce(&mut Ui<'_>) -> R,
) -> R {
    ui.row().w_fill().gap(24).items_center().children(|ui| {
        ui.column().w_fill().gap(3).children(|ui| {
            ui.text(label).font_medium().w_fill();
            if !hint.is_empty() {
                description(ui, hint);
            }
        });
        control(ui)
    })
}

pub fn switch(ui: &mut Ui<'_>, label: &str, hint: &str, value: &mut bool, disabled: bool) -> bool {
    setting(ui, label, hint, |ui| {
        ui.switch(value, "")
            .aria_label(label)
            .disabled(disabled)
            .changed()
    })
}

pub fn stat(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display, color: Option<Color>) {
    let fg = color.unwrap_or(ui.theme().foreground);
    ui.column().w_fill().gap(5).children(|ui| {
        eyebrow(ui, label);
        ui.text(value)
            .text_size(21)
            .font_semibold()
            .tabular_nums(true)
            .text_color(fg)
            .truncate();
    });
}

pub fn pair(ui: &mut Ui<'_>, label: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).items_start().children(|ui| {
        ui.text(label).w(145).muted().text_sm();
        ui.text(value).w_fill().selectable().tabular_nums(true);
    });
}

pub fn copy(m: &mut Model, ui: &mut Ui<'_>, value: &str) {
    ui.copy_text(value);
    m.toast(m.strings().common_copied);
}

pub fn search(ui: &mut Ui<'_>, filter: &mut String, hint: &str) -> bool {
    ui.text_input(filter)
        .w_fill()
        .icon(Icon::Search)
        .clearable()
        .placeholder(hint)
        .aria_label(hint)
        .changed()
}

pub fn status(m: &Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    if m.connected() {
        ui.badge(s.common_online).success().icon(Icon::Wifi);
    } else if m.running() {
        ui.badge(s.client_connecting).warning().icon(Icon::Sync);
    } else {
        ui.badge(s.common_offline).icon(Icon::WifiOff);
    }
}

pub fn empty(ui: &mut Ui<'_>, icon: Icon, title: &str, hint: &str) {
    let c = ui.theme().muted_foreground;
    ui.column()
        .w_fill()
        .items_center()
        .gap(8)
        .py(17)
        .children(|ui| {
            tile(ui, icon, c, 36);
            ui.text(title).font_semibold();
            if !hint.is_empty() {
                ui.text(hint).muted().text_sm().line_clamp(3);
            }
        });
}

pub fn busy(ui: &mut Ui<'_>, label: &str) {
    ui.row()
        .w_fill()
        .items_center()
        .justify_center()
        .py(20)
        .gap(10)
        .children(|ui| {
            ui.spinner().size(17);
            ui.text(label).muted();
        });
}

pub fn banner(m: &mut Model, ui: &mut Ui<'_>, padding: i32) {
    let Some(err) = m.banner.as_ref() else {
        return;
    };
    let s = m.strings();
    let mut retry = None;
    let mut close = false;
    let danger = ui.theme().danger;
    ui.column().w_fill().px(padding).pb(12).children(|ui| {
        ui.row()
            .w_fill()
            .p(12)
            .gap(10)
            .rounded(10)
            .items_center()
            .bg(danger.alpha(0.08))
            .children(|ui| {
                ui.icon(Icon::Alert).text_color(danger);
                ui.column().w_fill().gap(3).children(|ui| {
                    ui.text(&err.title).font_medium().w_fill();
                    if let Some(message) = &err.details {
                        ui.text(message)
                            .text_sm()
                            .muted()
                            .line_clamp(2)
                            .selectable();
                    }
                });
                if err.retry.is_some() && ui.button(s.common_retry).outline().small().clicked() {
                    retry = err.retry;
                }
                close = icon_button(ui, Icon::Close, s.common_dismiss);
            });
    });
    if close {
        m.banner = None;
    }
    if let Some(action) = retry {
        m.retry(action);
    }
}

pub fn empty_filter(ui: &mut Ui<'_>, s: &Strings, filter: &mut String, default: &str) {
    if filter.is_empty() {
        empty(ui, Icon::Inbox, default, "");
    } else {
        empty(ui, Icon::Search, s.common_no_match, "");
        if ui
            .button(s.common_clear_search)
            .ghost()
            .icon(Icon::Close)
            .clicked()
        {
            filter.clear();
        }
    }
}

pub fn table_height(rows: usize, row: i32, ui: &Ui<'_>) -> f32 {
    let height = row as f32;
    let visible = ((ui.window_size().1 - 240.0) / height).floor().max(4.0);
    ((rows + 1) as f32).min(visible) * height + 3.0
}
