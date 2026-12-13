use cpui_test::Role;

use super::{capture, connected, profiles, setup};
use crate::{
    i18n::{EN, Language},
    links::parse_profile,
    model::dialog::Dialog,
    navigation::Page,
};

#[test]
fn onboarding_and_navigation() {
    let mut h = setup(Language::English, false, 1136, 764);
    capture(&h, "welcome");
    h.click(Role::Button, EN.client_new_profile);
    assert!(matches!(h.app.m.dialog, Some(Dialog::Profile(_))));
    h.app.m.close_dialog();
    h.frame();
    h.click(Role::Link, EN.nav_tunnel_config);
    assert_eq!(h.app.m.page(), Page::Profiles);
    profiles(&mut h.app.m);
    h.frame();
    capture(&h, "profiles");
    h.click(Role::Button, EN.nav_admin);
    assert_eq!(h.app.m.page(), Page::Overview);
    h.click(Role::Button, EN.nav_back);
    assert_eq!(h.app.m.page(), Page::Profiles);
}

#[test]
fn quick_connect_with_keyboard_and_disconnect() {
    let mut h = setup(Language::English, false, 880, 600);
    h.click(Role::TextInput, EN.client_quick);
    h.type_text("quic://server.test:7000?name=Studio");
    h.key(cpui::Key::Enter);
    assert!(h.app.m.running());
    assert_eq!(h.app.m.status.transport, "quic");
    assert!(!h.app.m.connected());
    capture(&h, "connecting");
    h.click(Role::Button, EN.client_disconnect);
    assert!(!h.app.m.running());
    assert_eq!(h.app.m.profiles.items.len(), 1);
    capture(&h, "disconnected");
}

#[test]
fn chinese_in_compact_sidebar() {
    let mut h = setup(Language::Chinese, true, 880, 600);
    capture(&h, "welcome-zh-dark");
    h.click(Role::Button, Language::Chinese.strings().nav_tunnel_config);
    assert_eq!(h.app.m.page(), Page::Profiles);
    profiles(&mut h.app.m);
    h.frame();
    capture(&h, "profiles-zh-dark");
}

#[test]
fn profile_dialog_rejects_invalid_listeners_and_saves_with_keyboard() {
    let mut h = setup(Language::English, false, 932, 610);
    h.click(Role::Button, EN.client_new_profile);
    capture(&h, "new-profile");
    h.click(Role::TextInput, EN.client_relay_address);
    h.type_text("localhost:7000");
    if let Some(Dialog::Profile(p)) = h.app.m.dialog.as_mut() {
        p.draft.listen_addr = "bad".into();
    }
    h.frame();
    h.click(Role::Button, EN.common_save);
    assert_eq!(
        h.app.m.form_error.as_deref(),
        Some(EN.client_listen_invalid)
    );
    if let Some(Dialog::Profile(p)) = h.app.m.dialog.as_mut() {
        p.draft.listen_addr = "127.0.0.1:25577".into();
    }
    h.frame();
    h.click(Role::Button, EN.common_save);
    assert!(h.app.m.dialog.is_none());
    assert_eq!(
        h.app.m.profiles.active().unwrap().server_addr,
        "localhost:7000"
    );
    assert!(!h.app.m.running());
}

#[test]
fn review_shared_settings_and_edit_without_overwriting_a_profile() {
    let mut h = setup(Language::English, false, 1136, 764);
    h.click(Role::Button, EN.common_import);
    capture(&h, "import");
    h.click(Role::MultilineTextInput, EN.client_import_link);
    h.type_text("prism://server.demo?name=Shared&token=untrusted");
    h.click(Role::Button, EN.common_continue);
    capture(&h, "preview");
    assert!(matches!(h.app.m.dialog, Some(Dialog::Preview(_))));
    assert!(h.app.m.profiles.items.is_empty());
    assert!(h.find(Role::Label, "untrusted").is_none());
    h.click(Role::Button, EN.client_import_apply);
    assert_eq!(h.app.m.status.server_addr, "server.demo");
    assert!(h.app.m.running());
    h.click(Role::Button, EN.client_edit_profile);
    h.click(Role::TextInput, EN.client_profile_name);
    h.type_text("2");
    h.key(cpui::Key::Escape);
    assert!(h.app.m.discard);
    h.click(Role::Button, EN.common_discard);
    assert_eq!(h.app.m.profiles.active().unwrap().name, "Shared");
}

#[test]
fn quick_switch_review_never_disconnects_the_existing_tunnel() {
    let mut h = setup(Language::English, false, 1030, 690);
    connected(&mut h.app.m);
    h.frame();
    let current = h.app.m.status.server_addr.clone();
    h.click(Role::Button, EN.home_quick_connect);
    h.click(Role::TextInput, EN.client_quick);
    h.type_text("wss://new.test:443");
    capture(&h, "quick-switch");
    h.key(cpui::Key::Enter);
    assert!(h.app.m.connected());
    assert_eq!(h.app.m.status.server_addr, current);
    assert!(
        matches!(h.app.m.dialog,Some(Dialog::Preview(ref profiles)) if profiles[0].transport=="wss")
    );
    h.click(Role::Button, EN.common_cancel);
    assert!(h.app.m.connected());
    h.click(Role::Button, EN.home_quick_connect);
    h.click(Role::RadioButton, EN.client_lifetime);
    assert!(h.app.m.lifetime);
    h.click(Role::Button, EN.client_reset_stats);
    h.click(Role::Button, EN.common_cancel);
    h.click(Role::Button, EN.client_switch_profile);
    capture(&h, "profile-switch");
}

#[test]
fn large_profile_sets_support_keyboard_search_and_revert() {
    let mut h = setup(Language::English, false, 950, 630);
    for n in 0..80 {
        h.app
            .m
            .profiles
            .upsert(
                parse_profile(&format!("tcp://studio-{n}.test:7000?name=Studio+{n}")).unwrap(),
                false,
            )
            .unwrap();
    }
    h.frame();
    h.click(Role::ComboBox, EN.client_switch_profile);
    h.type_text("studio-47");
    capture(&h, "switch-search");
    h.key(cpui::Key::Enter);
    assert_eq!(h.app.m.profiles.active().unwrap().name, "Studio 47");
    h.click(Role::Button, EN.client_edit_profile);
    h.click(Role::TextInput, EN.client_profile_name);
    h.type_text("Edited");
    h.click(Role::Button, EN.client_revert);
    assert!(matches!(h.app.m.dialog,Some(Dialog::Profile(ref p)) if p.original==p.draft));
    h.click(Role::Button, EN.common_cancel);
    assert!(h.app.m.dialog.is_none());
}
