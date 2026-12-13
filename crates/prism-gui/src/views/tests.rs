use cpui::{App, Bitmap, Ui};
use cpui_test::{Harness, Role, Setup};

use super::show;
use crate::{
    desktop::icon,
    i18n::{EN, Language},
    links::parse_profile,
    model::{Model, dialog::Dialog},
    navigation::Page,
    preferences::{Mode, Preferences},
    profiles::Profiles,
};

struct TestApp {
    m: Model,
    logo: Bitmap,
}
impl App for TestApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        show(&mut self.m, ui, &self.logo);
    }
}

fn setup(lang: Language, dark: bool, w: i32, h: i32) -> Harness<TestApp> {
    let prefs = Preferences {
        locale: lang,
        theme: if dark { Mode::Dark } else { Mode::Light },
        ..Default::default()
    };
    let (light, night) = prefs.themes();
    let mut m = Model::new(prefs, Profiles::default(), Default::default(), false);
    m.visible = true;
    m.has_tray = true;
    let mut fonts = cpui_test::fonts();
    if lang == Language::Chinese {
        fonts.ui.push(cpui::FontSpec::Name(
            if cfg!(windows) {
                "Microsoft YaHei"
            } else if cfg!(target_os = "macos") {
                "PingFang SC"
            } else {
                "Noto Sans CJK SC"
            }
            .into(),
        ));
    }
    Harness::with(
        Setup::new()
            .size(w, h)
            .fonts(fonts)
            .theme(if dark { night } else { light }),
        TestApp { m, logo: icon() },
    )
}

/// Pass PRISM_RENDER_DIR to save the exact CPU framebuffer for visual review.
fn capture(h: &Harness<TestApp>, name: &str) {
    let image = h.snapshot();
    assert!(image.pixels.iter().any(|&v| v != image.pixels[0]));
    if let Some(dir) = std::env::var_os("PRISM_RENDER_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pixels = image
            .pixels
            .iter()
            .flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
            .collect::<Vec<_>>();
        std::fs::write(
            dir.join(format!("{name}.png")),
            cpui_render::png::encode(image.width, image.height, &pixels),
        )
        .unwrap();
    }
}

fn profiles(m: &mut Model) {
    for addr in [
        "quic://relay.example.org:7000?name=Tokyo",
        "tcp://play.example.com?name=Studio",
        "wss://home.example.net?name=Home",
    ] {
        m.profiles
            .upsert(parse_profile(addr).unwrap(), false)
            .unwrap();
    }
}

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

fn connected(m: &mut Model) {
    use prism_native::prism::tunnel::{
        optimizer::{DirectionStatsSnapshot, Quantiles},
        protocol::RegisteredService,
    };
    use std::time::{Duration, Instant};
    profiles(m);
    m.connect();
    m.status.state = "connected".into();
    m.status.actual_transport = Some("quic".into());
    m.since = Some(Instant::now() - Duration::from_secs(864));
    m.account.ready = true;
    m.account.access.github = true;
    let session = &mut m.account.access.session;
    session.authenticated = true;
    session.username = Some("Mira".into());
    session.user_id = Some("u-01".into());
    session.is_admin = true;
    for (i, name) in ["workshop", "survival", "family"].into_iter().enumerate() {
        m.status.known_services.push(RegisteredService {
            name: name.into(),
            proto: "tcp".into(),
            local_addr: format!("10.0.0.{i}:25565"),
            remote_addr: format!("{name}.example.net"),
            middleware: Some("minecraft".into()),
            ..Default::default()
        });
    }
    let data = &mut m.status.stats;
    let lat = Quantiles {
        p50_us: 90,
        p90_us: 153,
        p99_us: 701,
        max_us: 1345,
    };
    data.uplink = DirectionStatsSnapshot {
        batches: 109,
        batching_delay: lat,
        compression_time: lat,
        ..Default::default()
    };
    data.downlink = DirectionStatsSnapshot {
        batches: 345,
        batching_delay: lat,
        compression_time: lat,
        ..Default::default()
    };
    data.link_rate_bps = 82_000_000.;
    data.link_rate_measured = true;
    data.urgent_batches = 152;
    data.timer_batches = 40;
    data.threshold_batches = 205;
    data.explicit_batches = 4;
    let t = Instant::now() - Duration::from_secs(60);
    for i in 0..=60 {
        let phase = i as f64;
        data.uplink.wire_bytes += (50_000.0 + 43_000.0 * (phase / 2.8).sin()) as u64;
        data.downlink.wire_bytes +=
            (230_000.0 + 134_000.0 * (phase / 3.1).cos() + 60_000. * (phase / 1.1).sin()) as u64;
        data.wire_bytes = data.uplink.wire_bytes + data.downlink.wire_bytes;
        m.history.sample(t + Duration::from_secs(i), data);
        if i % 3 == 0 {
            m.admin
                .history
                .record(t + Duration::from_secs(i), data, Duration::from_secs(7));
        }
    }
    data.uplink.raw_bytes = data.uplink.wire_bytes * 3;
    data.downlink.raw_bytes = data.downlink.wire_bytes * 4;
    data.raw_bytes = data.uplink.raw_bytes + data.downlink.raw_bytes;
    data.saved_bytes = data.raw_bytes - data.wire_bytes;
    m.totals.raw_bytes = 384_000_000;
    m.totals.wire_bytes = 207_000_000;
    m.totals.sessions_count = 20;
    m.totals.last_session_at = 1_810_458_220_222;
}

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

fn console(m: &mut Model) {
    use prism_native::prism::{
        auth::{TokenRecord, TokenType, UserRecord, UserRole},
        control::ControlPayload as Payload,
        telemetry::SessionInfo,
        tunnel::manager::ServiceSnapshot,
    };
    connected(m);
    let now = 1_792_441_693_000;
    let mut session = SessionInfo::new(
        "sess-f81ad5".into(),
        "10.0.0.3:57775".into(),
        "play.example.net".into(),
        "127.0.0.1:25565".into(),
    );
    session.raw_bytes = 8_281_148;
    session.wire_bytes = 4_812_927;
    session.downlink_raw_bytes = session.raw_bytes - 100;
    session.downlink_wire_bytes = session.wire_bytes - 30;
    session.uplink_raw_bytes = 100;
    session.uplink_wire_bytes = 30;
    session.started_at_unix_ms -= 1_234_000;
    let mut services = m
        .status
        .known_services
        .iter()
        .enumerate()
        .map(|(i, v)| ServiceSnapshot {
            service: v.clone(),
            primary: i != 1,
            client_id: if i == 2 {
                String::new()
            } else {
                "connector-west".into()
            },
            remote: "10.0.0.1:55387".into(),
        })
        .collect::<Vec<_>>();
    services[1].service.route_only = true;
    let user = UserRecord {
        id: "u-01".into(),
        username: "Mira".into(),
        display_name: Some("Mira".into()),
        avatar_url: None,
        role: UserRole::Admin,
        service_rules: vec!["*".into()],
        created_at_unix_ms: now,
        last_login_unix_ms: now + 86000,
    };
    let other = UserRecord {
        id: "u-02".into(),
        username: "Kei".into(),
        role: UserRole::Member,
        service_rules: vec!["workshop".into(), "demo-*".into()],
        ..user.clone()
    };
    let token = TokenRecord {
        id: "tok-65b7".into(),
        user_id: "u-02".into(),
        token_hash: "should-never-render".into(),
        token_type: TokenType::Connector,
        name: "Studio".into(),
        device_id: None,
        service_rules: None,
        created_at_unix_ms: now,
        expires_at_unix_ms: None,
        last_used_unix_ms: 0,
    };
    m.admin.populate(vec![
        Payload::Health { ok: true },
        Payload::ConfigPath {
            path: "/etc/prism/prism.toml".into(),
        },
        Payload::Optimizer {
            global: m.status.stats.clone(),
            services: [("workshop".into(), m.status.stats.clone())].into(),
        },
        Payload::Connections(vec![session]),
        Payload::TunnelServices(services),
        Payload::Middlewares(prism_native::prism::middleware_settings::list().unwrap()),
        Payload::AuthUsers(vec![user, other]),
        Payload::AuthTokens(vec![token]),
    ]);
    m.admin.loaded.extend(Page::ADMIN);
    m.navigate(Page::Overview);
    m.admin.load = None;
}

fn admin_page(h: &mut Harness<TestApp>, page: Page) {
    h.app.m.navigate(page);
    h.app.m.admin.load = None;
    h.frame();
}

#[test]
fn admin_disconnected_member_and_sign_in() {
    let mut h = setup(Language::English, false, 1040, 705);
    h.click(Role::Button, EN.nav_admin);
    capture(&h, "gate-new");
    h.click(Role::TextInput, EN.client_quick);
    h.type_text("localhost:7000");
    h.key(cpui::Key::Enter);
    assert!(h.app.m.running());
    assert_eq!(h.app.m.page(), Page::Overview);
    h.app.m.status.state = "connected".into();
    h.app.m.account.ready = true;
    h.app.m.account.access.session.authenticated = true;
    h.app.m.account.access.session.username = Some("Kei".into());
    h.app.m.account.access.github = true;
    h.frame();
    capture(&h, "gate-member");
    assert!(h.find(Role::Button, EN.admin_reload).is_none());
    h.click(Role::Button, EN.client_reauth);
    capture(&h, "login");
    h.click(Role::Button, EN.client_github_login);
    assert!(h.app.m.account.oauth.is_some());
    assert!(h.app.m.account.signing_in.is_some());
}

#[test]
fn admin_routes_preserve_scope_and_pause_refresh() {
    let mut h = setup(Language::English, false, 1136, 800);
    console(&mut h.app.m);
    h.frame();
    capture(&h, "admin");
    h.click(Role::Switch, EN.admin_auto);
    assert!(h.app.m.admin.paused.contains(&Page::Overview));
    h.click(Role::Link, EN.nav_connections);
    assert_eq!(h.app.m.page(), Page::Connections);
    assert!(!h.app.m.admin.paused.contains(&Page::Connections));
    h.app.m.admin.load = None;
    h.frame();
    capture(&h, "connections");
    h.click(Role::Button, EN.admin_session_details);
    assert!(matches!(h.app.m.dialog, Some(Dialog::Connection(_))));
    capture(&h, "session");
    h.click(Role::Button, EN.common_done);
    h.click(Role::Button, EN.admin_disconnect);
    assert!(
        matches!(h.app.m.dialog,Some(Dialog::Confirm(crate::model::dialog::Confirm::Close(ref id))) if id=="sess-f81ad5")
    );
    h.click(Role::Button, EN.common_cancel);
    admin_page(&mut h, Page::Connectors);
    capture(&h, "connectors");
    h.click(Role::Button, EN.admin_view_services);
    assert_eq!(h.app.m.page(), Page::Services);
    assert_eq!(h.app.m.admin.grid(Page::Services).filter, "connector-west");
    h.app.m.admin.load = None;
    h.frame();
    capture(&h, "services");
    h.click(Role::Switch, EN.admin_primary_only);
    h.click(Role::Button, EN.admin_service_details);
    assert!(matches!(h.app.m.dialog,Some(Dialog::Service(ref v)) if v.primary));
    capture(&h, "service");
    h.click(Role::Button, EN.common_done);
    for (route, name) in [
        (Page::ServerTraffic, "server-traffic"),
        (Page::ServerMiddleware, "server-middleware"),
        (Page::Runtime, "runtime"),
    ] {
        admin_page(&mut h, route);
        capture(&h, name);
    }
    h.click(Role::Button, EN.admin_reload);
    h.click(Role::Button, EN.admin_reload);
    assert!(h.app.m.admin_busy());
}

#[test]
fn admin_edit_and_generate_for_an_unfiltered_owner() {
    let mut h = setup(Language::English, true, 1040, 680);
    console(&mut h.app.m);
    admin_page(&mut h, Page::Users);
    capture(&h, "users");
    h.click(Role::TextInput, EN.users_search_users);
    h.type_text("demo-*");
    h.click(Role::Button, EN.admin_users_edit_title);
    assert!(matches!(h.app.m.dialog,Some(Dialog::Edit(ref u)) if u.user.id=="u-02"));
    capture(&h, "edit-user");
    h.click(Role::Button, EN.common_cancel);
    h.click(Role::Button, EN.users_generate_token);
    assert!(matches!(h.app.m.dialog,Some(Dialog::Create(ref d)) if d.owner=="u-01"));
    capture(&h, "create-token");
    h.click(Role::TextInput, EN.users_token_name);
    h.type_text("Travel laptop");
    h.click(Role::Button, EN.users_token_generate);
    assert!(
        matches!(h.app.m.commands.last(),Some(crate::backend::Command::Remote{
        request:crate::admin_api::Request::Change(Page::Users,prism_native::prism::control::ControlMethod::AuthCreateToken{user_id,name,..}),..
    }) if user_id=="u-01" && name=="Travel laptop")
    );
}

#[test]
fn admin_chinese_token_revoke_and_secret_dismissal() {
    let s = Language::Chinese.strings();
    let mut h = setup(Language::Chinese, true, 880, 600);
    console(&mut h.app.m);
    admin_page(&mut h, Page::Users);
    h.click(
        Role::RadioButton,
        &s.users_tab_tokens.replace("{count}", "1"),
    );
    assert!(h.app.m.admin.tokens[0].token_hash.is_empty());
    capture(&h, "tokens-zh");
    h.click(Role::Button, s.users_revoke);
    capture(&h, "revoke-zh");
    h.click(Role::Button, s.common_cancel);
    h.app.m.show(Dialog::Secret("one-time-example".into()));
    h.frame();
    h.key(cpui::Key::Escape);
    assert!(matches!(h.app.m.dialog, Some(Dialog::Secret(_))));
    h.click(Role::Button, s.common_copy);
    h.click(Role::Button, s.common_done);
    assert!(h.app.m.dialog.is_none());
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
