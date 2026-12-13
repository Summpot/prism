use cpui::{Bitmap, Ui};
use cpui_icons::IconName as Icon;
use prism_native::prism::{middleware::ConfigFieldType, storage::ClientAppSettings};

use super::shared::*;
use crate::{
    backend::Command,
    extensions::{self, Field},
    i18n::{Language, Strings},
    metrics,
    model::{
        Model,
        dialog::{Confirm, Dialog},
    },
    navigation::{Page, Tab},
    preferences::{Accent, Mode},
    profiles::UpdateChannel,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Preset {
    level: i32,
    adaptive: bool,
    interval: u64,
    threshold: usize,
}

const PRESETS: [Preset; 4] = [
    Preset {
        level: 1,
        adaptive: false,
        interval: 5,
        threshold: 16_384,
    },
    Preset {
        level: 1,
        adaptive: true,
        interval: 10,
        threshold: 32_768,
    },
    Preset {
        level: 3,
        adaptive: true,
        interval: 20,
        threshold: 65_536,
    },
    Preset {
        level: 9,
        adaptive: true,
        interval: 50,
        threshold: 131_072,
    },
];

impl Preset {
    fn read(s: &ClientAppSettings) -> Self {
        Self {
            level: s.optimizer_zstd_level,
            adaptive: s.optimizer_adaptive_flush,
            interval: s.optimizer_flush_interval_ms,
            threshold: s.optimizer_buffer_threshold,
        }
    }

    fn apply(self, s: &mut ClientAppSettings) {
        s.optimizer_enabled = true;
        s.optimizer_zstd_level = self.level;
        s.optimizer_adaptive_flush = self.adaptive;
        s.optimizer_flush_interval_ms = self.interval;
        s.optimizer_buffer_threshold = self.threshold;
    }
}

pub fn optimizer(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    let before = m.profiles.optimizer();
    let pending = m
        .applied_optimizer
        .as_ref()
        .is_some_and(|applied| applied != &before);
    card(ui, |ui| {
        switch(
            ui,
            s.optimizer_enabled_label,
            s.optimizer_enabled_hint,
            &mut m.profiles.settings.optimizer_enabled,
            false,
        );
        ui.separator();
        let cfg = &mut m.profiles.settings;
        let active = PRESETS.iter().position(|p| Preset::read(cfg) == *p);
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            section(ui, Icon::Settings, s.optimizer_presets_title);
            if active.is_none() {
                ui.badge(s.optimizer_custom);
            }
            ui.spacer();
            if ui
                .button(s.optimizer_reset_defaults)
                .ghost()
                .small()
                .icon(Icon::RotateCcw)
                .disabled(active == Some(2) && cfg.optimizer_enabled)
                .clicked()
            {
                PRESETS[2].apply(cfg);
            }
        });
        let labels = [
            s.optimizer_preset_gaming,
            s.optimizer_preset_low_latency,
            s.optimizer_preset_balanced,
            s.optimizer_preset_max_save,
        ];
        ui.grid_cols(4).w_fill().gap(7).children(|ui| {
            for (i, label) in labels.iter().enumerate() {
                let selected = cfg.optimizer_enabled && active == Some(i);
                if ui
                    .button(label)
                    .w_fill()
                    .when(selected, |b| b.primary())
                    .when(!selected, |b| b.outline())
                    .clicked()
                {
                    PRESETS[i].apply(cfg);
                }
            }
        });
        if !cfg.optimizer_enabled {
            description(ui, s.optimizer_disabled_hint);
        }
    });
    card(ui, |ui| {
        section(ui, Icon::Package, s.optimizer_compression_card);
        let c = &mut m.profiles.settings;
        ui.row().w_fill().items_center().gap(14).children(|ui| {
            ui.text(s.optimizer_level_label).font_medium();
            ui.slider(&mut c.optimizer_zstd_level, 1..=19)
                .step(1)
                .w_fill()
                .aria_label(s.optimizer_level_label);
            ui.badge(c.optimizer_zstd_level).primary();
            for n in [1, 3, 5, 9] {
                if ui
                    .button(n)
                    .small()
                    .outline()
                    .aria_label(s.optimizer_quick_choice.replace("{n}", &n.to_string()))
                    .clicked()
                {
                    c.optimizer_zstd_level = n;
                }
            }
        });
        description(ui, s.optimizer_level_hint);
    });
    card(ui, |ui| {
        let c = &mut m.profiles.settings;
        section(ui, Icon::Timer, s.optimizer_lanes);
        switch(
            ui,
            s.optimizer_adaptive_flush_label,
            s.optimizer_adaptive_flush_hint,
            &mut c.optimizer_adaptive_flush,
            false,
        );
        ui.separator();
        setting(
            ui,
            s.optimizer_latency,
            s.optimizer_flush_interval_hint,
            |ui| {
                ui.row().w(290).items_center().gap(10).children(|ui| {
                    ui.slider(&mut c.optimizer_flush_interval_ms, 2..=60)
                        .step(1)
                        .w_fill()
                        .aria_label(s.optimizer_latency);
                    ui.text(format!("{} ms", c.optimizer_flush_interval_ms))
                        .tabular_nums(true)
                        .w(70);
                });
            },
        );
        setting(
            ui,
            s.optimizer_threshold,
            s.optimizer_buffer_threshold_hint,
            |ui| {
                ui.row().w(290).items_center().gap(10).children(|ui| {
                    ui.slider(&mut c.optimizer_buffer_threshold, 4096..=262_144)
                        .step(4096)
                        .w_fill()
                        .aria_label(s.optimizer_threshold);
                    ui.text(metrics::bytes(c.optimizer_buffer_threshold as u64))
                        .tabular_nums(true)
                        .w(70);
                });
            },
        );
    });
    if before != m.profiles.optimizer() {
        m.save_optimizer_soon();
    }
    ui.row()
        .w_fill()
        .gap(10)
        .items_center()
        .flex_wrap()
        .children(|ui| {
            if pending {
                ui.badge(s.optimizer_next).warning();
                if ui
                    .button(s.common_reconnect)
                    .icon(Icon::Refresh)
                    .primary()
                    .small()
                    .clicked()
                {
                    m.connect();
                }
            } else {
                eyebrow(
                    ui,
                    if m.running() {
                        s.optimizer_active
                    } else {
                        s.optimizer_auto
                    },
                );
            }
            ui.spacer();
            if ui
                .button(s.client_traffic_details)
                .ghost()
                .small()
                .icon_end(Icon::ArrowRight)
                .clicked()
            {
                m.navigate(Page::Traffic);
            }
        });
}

pub fn preferences(m: &mut Model, ui: &mut Ui<'_>, logo: &Bitmap) {
    let s = m.strings();
    ui.segmented(&mut m.settings_tab)
        .w_fill()
        .aria_label(s.settings_title)
        .children(|group| {
            group
                .item(Tab::Appearance, s.settings_style)
                .icon(Icon::Palette);
            group.item(Tab::Startup, s.settings_start).icon(Icon::Power);
            group
                .item(Tab::Updates, s.settings_updates)
                .icon(Icon::Download);
            group.item(Tab::About, s.settings_about).icon(Icon::Info);
        });
    match m.settings_tab {
        Tab::Appearance => appearance(m, ui),
        Tab::Startup => startup(m, ui),
        Tab::Updates => updates(m, ui),
        Tab::About => about(m, ui, logo),
    }
}

fn appearance(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    card(ui, |ui| {
        section(ui, Icon::Palette, s.settings_tab_general);
        setting(ui, s.settings_theme, s.settings_theme_desc, |ui| {
            ui.segmented(&mut m.prefs.theme)
                .aria_label(s.settings_theme)
                .children(|group| {
                    group
                        .item(Mode::System, s.settings_theme_system)
                        .icon(Icon::Monitor);
                    group
                        .item(Mode::Light, s.settings_theme_light)
                        .icon(Icon::Sun);
                    group
                        .item(Mode::Dark, s.settings_theme_dark)
                        .icon(Icon::Moon);
                });
        });
        ui.separator();
        setting(ui, s.settings_language, s.settings_language_desc, |ui| {
            ui.segmented(&mut m.prefs.locale)
                .aria_label(s.settings_language)
                .children(|group| {
                    group.item(Language::English, "English");
                    group.item(Language::Chinese, "简体中文");
                });
        });
        ui.separator();
        setting(ui, s.settings_accent, s.settings_accent_hint, |ui| {
            let options = [
                (Accent::Indigo, s.settings_indigo),
                (Accent::Teal, s.settings_teal),
                (Accent::Amber, s.settings_amber),
                (Accent::Rose, s.settings_rose),
            ];
            ui.row().items_center().gap(9).children(|ui| {
                for (accent, label) in options {
                    let color = cpui::Color::hex(accent.rgb(ui.theme().is_dark()));
                    let theme = ui.theme().with_accent(color);
                    ui.with_theme(theme, |ui| {
                        let selected = m.prefs.accent == accent;
                        if ui
                            .button(label)
                            .primary()
                            .icon(if selected { Icon::Check } else { Icon::Circle })
                            .icon_only()
                            .tooltip(label)
                            .clicked()
                        {
                            m.prefs.accent = accent;
                        }
                    });
                }
            });
        });
        ui.separator();
        switch(
            ui,
            s.settings_compact,
            s.settings_compact_desc,
            &mut m.prefs.compact,
            false,
        );
    });
    card(ui, |ui| {
        section(ui, Icon::WindowRestore, s.settings_window);
        let hint = if m.has_tray {
            s.settings_close_desc
        } else {
            s.settings_no_tray
        };
        let mut close = m.prefs.close_to_tray && m.has_tray;
        if switch(ui, s.settings_close, hint, &mut close, !m.has_tray) {
            m.prefs.close_to_tray = close;
        }
        ui.separator();
        setting(ui, s.settings_quit, s.settings_quit_hint, |ui| {
            if ui
                .button(s.settings_quit)
                .outline()
                .icon(Icon::LogOut)
                .disabled(m.update.installing)
                .clicked()
            {
                m.quit = true;
            }
        });
    });
}

fn startup(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    card(ui, |ui| {
        section(ui, Icon::Power, s.settings_tab_connection);
        if switch(
            ui,
            s.client_auto_connect,
            s.client_auto_connect_hint,
            &mut m.profiles.settings.auto_connect,
            false,
        ) {
            m.save();
        }
        ui.separator();
        let mut on = m.profiles.settings.autostart;
        let mut silent = m.profiles.settings.silent_autostart;
        let disabled = m.startup_pending || m.isolated;
        if switch(
            ui,
            s.client_autostart,
            s.client_autostart_hint,
            &mut on,
            disabled,
        ) {
            m.set_autostart(on, silent);
        }
        let hint = if m.has_tray {
            s.client_silent_autostart_hint
        } else {
            s.settings_silent_missing
        };
        if switch(
            ui,
            s.client_silent_autostart,
            hint,
            &mut silent,
            disabled || !on,
        ) {
            m.set_autostart(on, silent);
        }
        if m.isolated {
            ui.alert(s.settings_isolated);
        }
    });
    card(ui, |ui| {
        section(ui, Icon::Link, s.settings_os_integration);
        setting(ui, s.settings_protocol, s.settings_protocol_desc, |ui| {
            ui.row().items_center().gap(9).children(|ui| {
                if m.registered == Some(true) {
                    ui.badge(s.settings_registered).success();
                }
                if ui
                    .button(s.settings_register)
                    .outline()
                    .icon(Icon::Refresh)
                    .disabled(m.isolated || m.registered.is_none())
                    .clicked()
                {
                    m.register();
                }
            });
        });
        ui.separator();
        setting(
            ui,
            s.settings_profiles_link_title,
            s.settings_profiles_link_desc,
            |ui| {
                if ui
                    .button(s.nav_tunnel_config)
                    .outline()
                    .icon_end(Icon::ArrowRight)
                    .clicked()
                {
                    m.navigate(Page::Profiles);
                }
            },
        );
    });
}

fn channel_label(s: &Strings, channel: UpdateChannel) -> &'static str {
    match channel {
        UpdateChannel::Release => s.client_update_channel_release,
        UpdateChannel::Dev => s.client_update_channel_dev,
    }
}

fn updates(m: &mut Model, ui: &mut Ui<'_>) {
    let s = m.strings();
    card(ui, |ui| {
        section(ui, Icon::Download, s.settings_tab_updates);
        let mut channel = UpdateChannel::from_stored(&m.profiles.settings.update_channel);
        let options = UpdateChannel::ALL.map(|value| (value, channel_label(s, value)));
        let hint = match channel {
            UpdateChannel::Dev => s.settings_channel_preview,
            UpdateChannel::Release => s.settings_update_channel_desc,
        };
        if setting(ui, s.client_update_channel, hint, |ui| {
            ui.select(&mut channel, &options)
                .aria_label(s.client_update_channel)
                .disabled(m.update.installing)
                .changed()
        }) {
            m.set_channel(channel);
        }
        ui.separator();
        if switch(
            ui,
            s.client_update_auto_check,
            s.client_update_auto_check_hint,
            &mut m.profiles.settings.auto_check_update,
            false,
        ) {
            m.save();
        }
    });
    card(ui, |ui| {
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            section(ui, Icon::Package, s.settings_app_version);
            ui.badge(prism_native::VERSION);
            ui.spacer();
            if ui
                .button(s.client_update_check_btn)
                .icon(Icon::Refresh)
                .outline()
                .loading(m.update.checking.is_some())
                .disabled(m.update.installing)
                .clicked()
            {
                m.check_update();
            }
        });
        if let Some(err) = &m.update.error {
            ui.alert(s.settings_update_error).danger();
            ui.text(err).text_sm().muted().selectable().w_fill();
            if ui
                .button(s.settings_latest)
                .link()
                .icon(Icon::ExternalLink)
                .clicked()
            {
                m.commands.push(Command::Browser(
                    "https://github.com/Summpot/prism/releases".into(),
                ));
            }
        } else if m.update.checking.is_some() {
            description(ui, s.client_update_checking);
        } else if m.update.installing {
            busy(ui, s.client_update_installing);
        } else if let Some(check) = &m.update.check {
            if check.available {
                let label = s
                    .client_update_found
                    .replace("{version}", check.version.as_deref().unwrap_or_default());
                setting(ui, &label, "", |ui| {
                    if ui
                        .button(s.client_update_install_btn)
                        .primary()
                        .icon(Icon::Download)
                        .clicked()
                    {
                        m.show(Dialog::Update);
                    }
                });
            } else {
                ui.alert(
                    s.client_update_up_to_date
                        .replace("{version}", &check.current_version),
                )
                .success();
            }
        }
    });
}

fn about(m: &mut Model, ui: &mut Ui<'_>, logo: &Bitmap) {
    let s = m.strings();
    card(ui, |ui| {
        ui.row().w_fill().gap(14).items_center().children(|ui| {
            ui.image(logo).size(52, 52);
            ui.column().gap(4).children(|ui| {
                ui.heading("Prism");
                ui.text(format!("v{}", prism_native::VERSION)).muted();
            });
            ui.spacer();
            if ui
                .button(s.settings_docs)
                .outline()
                .icon_end(Icon::ExternalLink)
                .clicked()
            {
                m.commands
                    .push(Command::Browser("https://github.com/Summpot/prism".into()));
            }
        });
        ui.separator();
        pair(
            ui,
            s.settings_platform,
            format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH),
        );
        pair(
            ui,
            s.client_update_channel,
            channel_label(
                s,
                UpdateChannel::from_stored(&m.profiles.settings.update_channel),
            ),
        );
    });
    card(ui, |ui| {
        section(ui, Icon::Laptop, s.settings_device);
        description(ui, s.settings_device_id_desc);
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.text(&m.profiles.settings.device_id)
                .mono()
                .w_fill()
                .selectable();
            if icon_button(ui, Icon::Copy, s.common_copy) {
                ui.copy_text(&m.profiles.settings.device_id);
                m.toast(s.settings_device_id_copied);
            }
        });
        if let Some(profile) = m.profiles.active()
            && let Some(identity) = m.profiles.settings.identities.get(&profile.id)
        {
            ui.separator();
            pair(ui, s.client_saved_account, &identity.username);
            if let Some(exp) = identity.expires_at {
                pair(ui, s.settings_until, metrics::date(exp, s.common_never));
            }
        }
    });
}

pub fn middleware(m: &mut Model, ui: &mut Ui<'_>, remote: bool) {
    let s = m.strings();
    let busy_server = remote && (m.admin_busy() || m.admin.load.is_some());
    let editor = m.editor(remote);
    let pending = editor.pending || busy_server;
    if let Some(error) = &editor.error {
        let error = error.clone();
        card(ui, |ui| {
            ui.alert(s.middleware_error).danger();
            ui.text(error).selectable().text_sm().muted().w_fill();
            if ui.button(s.common_retry).outline().clicked() {
                m.load_local();
            }
        });
        if !m.local.loaded {
            return;
        }
    }
    if !m.editor(remote).loaded {
        busy(ui, s.common_loading);
        return;
    }
    if m.editor(remote).items.is_empty() {
        empty(ui, Icon::Modules, s.middleware_no_components, "");
        return;
    }
    card(ui, |ui| {
        let editor = m.editor_mut(remote);
        let choices = editor
            .items
            .iter()
            .map(|item| (item.name.clone(), item.name.clone()))
            .collect::<Vec<_>>();
        let mut selected = editor.name.clone();
        let dirty = editor.dirty();
        let changed = setting(
            ui,
            if remote {
                s.admin_server
            } else {
                s.home_client
            },
            if remote {
                s.middleware_scope_server
            } else {
                s.middleware_scope_local
            },
            |ui| {
                ui.select(&mut selected, &choices)
                    .w(200)
                    .aria_label(s.middleware_selector)
                    .disabled(pending)
                    .changed()
            },
        );
        ui.separator();
        switch(
            ui,
            s.middleware_overrides,
            s.middleware_overrides_hint,
            &mut editor.enabled,
            pending,
        );
        if changed {
            if dirty {
                m.show(Dialog::Confirm(Confirm::DiscardMiddleware(
                    remote, selected,
                )));
            } else {
                m.editor_mut(remote).select(&selected);
            }
        }
    });
    card(ui, |ui| {
        let editor = m.editor_mut(remote);
        let count = editor.fields.len();
        let invalid = editor.fields.iter().any(|f| f.value().is_none());
        let dirty = editor.dirty();
        let mut apply = false;
        let mut reset = false;
        ui.row()
            .w_fill()
            .gap(9)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                section(ui, Icon::Modules, &editor.name);
                let label = if count == 1 {
                    s.middleware_field
                } else {
                    s.middleware_fields
                };
                ui.badge(label.replace("{count}", &count.to_string()));
                if dirty {
                    ui.badge(s.middleware_unsaved).warning();
                }
                ui.spacer();
                reset = ui
                    .button(s.middleware_reset_defaults)
                    .small()
                    .outline()
                    .icon(Icon::RotateCcw)
                    .disabled(pending)
                    .clicked();
                apply = ui
                    .button(s.middleware_apply_short)
                    .small()
                    .primary()
                    .icon(Icon::Check)
                    .disabled(invalid || !dirty || pending)
                    .clicked();
            });
        if invalid {
            ui.alert(s.middleware_validation).warning();
        }
        if count == 0 {
            empty(ui, Icon::Braces, s.middleware_no_schema_generic, "");
        } else {
            description(ui, s.middleware_live_hint);
            for f in &mut editor.fields {
                ui.separator();
                ui.key(f.schema.key.clone(), |ui| {
                    editor_field(ui, s, f, pending || !editor.enabled)
                });
            }
        }
        if apply {
            m.edit_middleware(remote, false);
        }
        if reset {
            m.show(Dialog::Confirm(Confirm::ResetMiddleware(remote)));
        }
    });
}

fn editor_field(ui: &mut Ui<'_>, s: &Strings, f: &mut Field, disabled: bool) {
    let (label, hint) = f.label(s);
    let (label, hint) = (label.to_owned(), hint.to_owned());
    let initial = extensions::display(&f.schema.default_value);
    let default = s.middleware_default.replace("{value}", &initial);
    let edited = f.modified();
    let invalid = f.value().is_none();
    let danger = ui.theme().danger;
    let is_long = matches!(
        f.schema.field_type,
        ConfigFieldType::String | ConfigFieldType::ListString
    );
    ui.row().w_fill().gap(18).items_center().children(|ui| {
        ui.column().w_fill().gap(4).children(|ui| {
            ui.row()
                .w_fill()
                .gap(6)
                .items_center()
                .flex_wrap()
                .children(|ui| {
                    ui.text(&label).font_medium();
                    if edited {
                        ui.badge(s.middleware_modified).primary();
                    }
                    if !is_long {
                        ui.text(&default).text_sm().muted();
                    }
                });
            if !hint.is_empty() {
                description(ui, &hint);
            }
        });
        let width = if is_long { 310 } else { 136 };
        ui.column().w(width).gap(4).items_end().children(|ui| {
            match &f.schema.field_type {
                ConfigFieldType::Bool => {
                    ui.switch(&mut f.flag, "")
                        .aria_label(&label)
                        .disabled(disabled);
                }
                ConfigFieldType::Unsupported(_) => {
                    ui.text(&f.input)
                        .text_sm()
                        .muted()
                        .truncate()
                        .tooltip(s.middleware_unsupported);
                }
                ConfigFieldType::ListString => {
                    ui.textarea(&mut f.input)
                        .w_fill()
                        .h(92)
                        .aria_label(&label)
                        .disabled(disabled);
                }
                _ => {
                    ui.text_input(&mut f.input)
                        .w_fill()
                        .aria_label(&label)
                        .disabled(disabled)
                        .tooltip(&default);
                }
            }
            if invalid {
                ui.text(
                    s.middleware_field_error
                        .replace("{type}", &format!("{:?}", f.schema.field_type)),
                )
                .text_sm()
                .text_color(danger);
            }
            if is_long && !initial.is_empty() {
                ui.text(&default)
                    .text_sm()
                    .muted()
                    .truncate()
                    .tooltip(&default);
            }
        });
    });
}
