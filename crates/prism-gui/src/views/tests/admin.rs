use cpui_test::{Harness, Role};

use super::{TestApp, capture, connected, setup};
use crate::{
    i18n::{EN, Language},
    model::{Model, dialog::Dialog},
    navigation::Page,
};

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
