use cpui_test::Role;

use super::{capture, connected, setup};
use crate::{
    i18n::{EN, Language},
    preferences::Mode,
};

#[test]
fn optimizer_and_middleware_apply_real_schema() {
    let mut h = setup(Language::English, false, 1050, 764);
    connected(&mut h.app.m);
    h.click(Role::Link, EN.nav_optimizer);
    capture(&h, "optimizer");
    h.click(Role::Button, EN.optimizer_preset_gaming);
    h.frame();
    assert_eq!(h.app.m.profiles.settings.optimizer_flush_interval_ms, 5);
    assert!(!h.app.m.profiles.settings.optimizer_adaptive_flush);
    assert!(h.find(Role::Button, EN.common_reconnect).is_some());
    h.click(Role::Button, EN.optimizer_reset_defaults);
    assert_eq!(h.app.m.profiles.settings.optimizer_buffer_threshold, 65536);
    h.click(Role::Link, EN.nav_middleware);
    h.app
        .m
        .local
        .replace(prism_native::prism::middleware_settings::list().unwrap());
    h.frame();
    capture(&h, "middleware");
    assert_eq!(h.app.m.local.fields.len(), 8);
    h.click(Role::Switch, EN.middleware_overrides);
    assert!(!h.app.m.local.enabled);
    h.click(Role::Button, EN.middleware_apply_short);
    assert!(
        matches!(h.app.m.commands.last(),Some(crate::backend::Command::Local(crate::backend::LocalEdit::Apply(name,values)))
        if name=="minecraft" && values["enabled"]==false)
    );
}

#[test]
fn settings_change_theme_and_language_without_restart() {
    let mut h = setup(Language::English, false, 1136, 764);
    h.click(Role::Link, EN.nav_settings);
    capture(&h, "appearance");
    h.click(Role::RadioButton, EN.settings_theme_dark);
    assert_eq!(h.app.m.prefs.theme, Mode::Dark);
    h.click(Role::RadioButton, "简体中文");
    let zh = Language::Chinese.strings();
    assert_eq!(h.app.m.prefs.locale, Language::Chinese);
    h.advance(std::time::Duration::from_secs(1));
    capture(&h, "appearance-zh");
    assert!(h.app.m.prefs.theme == Mode::Dark);
    assert!(h.snapshot().pixels[0] & 0xff < 128);
    h.click(Role::RadioButton, zh.settings_start);
    h.advance(std::time::Duration::from_secs(1));
    capture(&h, "startup-zh");
    h.click(Role::RadioButton, zh.settings_updates);
    h.advance(std::time::Duration::from_millis(300));
    capture(&h, "updates-zh");
    h.click(Role::ComboBox, zh.client_update_channel);
    h.advance(std::time::Duration::from_millis(300));
    capture(&h, "channels-zh");
    h.click(Role::ListBoxOption, zh.client_update_channel_dev);
    h.advance(std::time::Duration::from_millis(300));
    assert_eq!(h.app.m.profiles.settings.update_channel, "dev");
    h.click(Role::Button, zh.client_update_check_btn);
    assert!(h.app.m.update.checking.is_some());
    h.click(Role::RadioButton, zh.settings_about);
    h.advance(std::time::Duration::from_millis(300));
    capture(&h, "about-zh");
}
