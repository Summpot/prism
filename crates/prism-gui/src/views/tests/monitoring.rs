use cpui_test::Role;

use super::{capture, connected, setup};
use crate::{
    i18n::{EN, Language},
    model::dialog::Dialog,
    navigation::Page,
};

#[test]
fn service_addresses_and_traffic_chart() {
    let mut h = setup(Language::English, false, 1136, 800);
    connected(&mut h.app.m);
    h.frame();
    capture(&h, "live");
    assert!(h.find(Role::Button, "127.0.0.2").is_some());
    h.click(Role::Button, EN.client_traffic_details);
    assert_eq!(h.app.m.page(), Page::Traffic);
    h.frame();
    capture(&h, "traffic");
    h.scroll_at((610., 650.), 0., 520.);
    h.advance(std::time::Duration::from_millis(300));
    capture(&h, "traffic-end");
}

#[test]
fn log_search_copy_and_clear_are_scoped_to_the_right_entries() {
    use prism_native::prism::logging::LogEntry;
    let mut h = setup(Language::English, true, 960, 670);
    h.app.m.navigate(Page::Logs);
    h.app.m.logs.entries=(0..1000).map(|i|LogEntry{
        timestamp:format!("14:05:{:02}.123",i%60),level:if i%3==0{"WARN"}else{"INFO"}.into(),
        target:"prism::tunnel::client".into(),message:format!("Tunnel session {i} · waiting for a service announcement from relay.example.org:7000"),
    }).collect();
    h.frame();
    h.advance(std::time::Duration::from_millis(300));
    capture(&h, "logs");
    h.click(Role::TextInput, EN.client_logs_filter);
    h.type_text("SESSION 995");
    assert_eq!(h.app.m.logs.matching().len(), 1);
    h.click(Role::Button, EN.client_logs_copy_all);
    assert!(h.app.m.logs.text().contains("session 995"));
    h.click(Role::Button, EN.client_logs_clear);
    assert!(matches!(h.app.m.dialog, Some(Dialog::Confirm(_))));
    h.click(Role::Button, EN.common_cancel);
    assert_eq!(h.app.m.logs.entries.len(), 1000);
}
