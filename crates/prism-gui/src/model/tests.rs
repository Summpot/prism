use super::*;
use crate::admin_api::{Purpose, Reply};
use crate::backend::Event;
use crate::links::parse_profile;
use prism_native::prism::storage::ClientIdentity;

#[test]
fn quick_yggdrasil_selection_survives_ipv6_import_copy_and_probe() {
    let addr = "[201::1]:7000";
    let uri = "yggdrasil://[201::1]:7000";
    let mut m = Model {
        quick: addr.into(),
        quick_protocol: links::TRANSPORTS
            .iter()
            .position(|(name, _)| *name == "yggdrasil")
            .unwrap(),
        ..Default::default()
    };
    assert_eq!(m.quick_value(), uri);
    let profile = links::import(&m.quick_value()).unwrap().pop().unwrap();
    assert_eq!(links::connection_uri(&profile), uri);
    m.test_address("", &m.quick_value());
    assert!(matches!(
        m.commands.pop(),
        Some(Command::Ping(id, server, protocol))
            if id.is_empty() && server == addr && protocol == "yggdrasil"
    ));
    m.quick = uri.into();
    assert_eq!(m.quick_value(), uri);
    assert!(links::matches_address(&m.quick, addr));
    assert!(!links::matches_address(&m.quick, "[201::2]:7000"));
    m.quick = r#"[{"server_addr":"localhost:7000","transport":"tcp"}]"#.into();
    assert_eq!(m.quick_value(), m.quick);
    assert_eq!(links::import(&m.quick_value()).unwrap()[0].transport, "tcp");
}

fn live() -> Model {
    let mut m = Model {
        visible: true,
        ..Default::default()
    };
    m.profiles
        .upsert(parse_profile("server-one").unwrap(), true)
        .unwrap();
    m.connect();
    assert!(m.running());
    assert!(!m.connected());
    let mut status = m.status.clone();
    status.state = "connected".into();
    m.event(Event::Status(
        m.generation,
        Instant::now(),
        Box::new(status),
    ));
    assert!(m.connected());
    m
}

fn admin(m: &mut Model) {
    let mut access = Access::default();
    access.session.authenticated = true;
    access.session.is_admin = true;
    m.event(Event::Remote {
        ticket: m.account.probe.unwrap(),
        purpose: Purpose::Probe,
        result: Ok(Reply::Access(access)),
    });
}

#[test]
fn stale_auth_and_admin_replies_cannot_migrate_across_servers() {
    let mut m = live();
    m.navigate(Page::Connections);
    admin(&mut m);
    let (pending, page) = m.admin.load.unwrap();
    m.sign_in();
    m.verify_token("secret");
    let ticket = m.account.signing_in.unwrap();
    let new = parse_profile("server-two").unwrap();
    let id = new.id.clone();
    m.profiles.upsert(new, false).unwrap();
    m.confirm(Confirm::Switch(id));
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Token,
        result: Ok(Reply::Credential(
            "secret".into(),
            ClientIdentity::default(),
        )),
    });
    m.event(Event::Remote {
        ticket: pending,
        purpose: Purpose::Load(page),
        result: Ok(Reply::Data(vec![])),
    });
    assert!(!m.verified());
    assert!(m.profiles.active().unwrap().auth_token.is_empty());
    assert!(m.admin.loaded.is_empty());
    assert_eq!(m.status.server_addr, "server-two");
}

#[test]
fn callbacks_wait_for_the_login_dialog_and_duplicate_activations_coalesce() {
    let mut m = live();
    m.sign_in();
    m.github();
    let state = m.account.oauth.as_ref().unwrap().state.clone();
    m.enqueue("prism://server-two");
    m.enqueue("PRISM://server-two");
    m.enqueue(&format!("prism://auth?code=abcdefgh&state={state}"));
    assert_eq!(m.pending_links.len(), 2);
    let ticket = m.account.signing_in.unwrap();
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Login,
        result: Ok(Reply::Browser("https://github.com".into())),
    });
    m.tick(Instant::now());
    assert!(m.account.signing_in.is_some());
    assert_eq!(m.pending_links.len(), 1);
    let ticket = m.account.signing_in.unwrap();
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Exchange,
        result: Ok(Reply::Credential(
            "verified".into(),
            ClientIdentity::default(),
        )),
    });
    assert_eq!(m.profiles.active().unwrap().auth_token, "verified");
    assert!(m.running());
    assert!(!m.connected());
    m.tick(Instant::now());
    assert!(matches!(m.dialog, Some(Dialog::Preview(_))));
}

#[test]
fn sign_out_is_durable_and_clears_history_for_the_live_session_only() {
    let mut m = live();
    m.profiles
        .credential("token".into(), Some(ClientIdentity::default()));
    m.totals.sessions_count = 4;
    m.confirm(Confirm::SignOut);
    assert!(m.profiles.settings.identities.is_empty());
    assert!(m.profiles.active().unwrap().auth_token.is_empty());
    assert_eq!(m.totals.sessions_count, 4);
    assert!(!m.running());
    assert!(
        m.commands
            .iter()
            .any(|c| matches!(c,Command::Save(p) if p.active().unwrap().auth_token.is_empty()))
    );
}

#[test]
fn no_idle_wakeups_or_admin_polls_in_tray() {
    let mut m = Model::default();
    m.startup(true);
    assert!(m.schedule() == (Observe::None, None));
    let mut m = live();
    admin(&mut m);
    m.navigate(Page::Users);
    let (ticket, page) = m.admin.load.unwrap();
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Load(page),
        result: Ok(Reply::Data(vec![])),
    });
    let deadline = m.schedule().1.unwrap();
    m.visibility(false);
    m.tick(deadline);
    assert!(m.admin.load.is_none());
    assert!(m.schedule() == (Observe::None, None));
    m.visibility(true);
    assert!(m.admin.load.is_some());
}

#[test]
fn switching_update_channels_invalidates_late_results() {
    let mut m = Model::default();
    m.check_update();
    let ticket = m.update.checking.unwrap();
    m.set_channel(crate::profiles::UpdateChannel::Dev);
    m.event(Event::Checked(ticket, Err("late".into())));
    assert!(m.update.error.is_none());
    assert_eq!(m.profiles.settings.update_channel, "dev");
    assert!(
        m.commands
            .iter()
            .any(|c| matches!(c, Command::Save(p) if p.settings.update_channel == "dev"))
    );
    m.check_update();
    assert!(matches!(m.commands.last(), Some(Command::Check(_, id)) if id == "dev"));
}

#[test]
fn switching_workspaces_keeps_routes_and_filters_independent() {
    let mut m = Model::default();
    m.navigate(Page::Logs);
    m.navigate(m.nav.other_workspace());
    m.navigate(Page::Services);
    m.admin.grid(Page::Services).filter = "one".into();
    m.navigate(m.nav.other_workspace());
    assert_eq!(m.page(), Page::Logs);
    m.navigate(m.nav.other_workspace());
    assert_eq!(m.page(), Page::Services);
    assert_eq!(m.admin.grid(Page::Services).filter, "one");
    assert!(m.admin.grid(Page::Connections).filter.is_empty());
}

#[test]
fn token_link_guides_a_new_user_without_saving_a_credential_before_verification() {
    let mut m = Model::default();
    let link = "prism://auth/callback?token=incoming&username=Pat";
    m.enqueue(link);
    m.tick(Instant::now());
    m.connect_for_callback("bad input");
    assert!(m.form_error.is_some());
    assert!(m.profiles.active().is_none());
    m.connect_for_callback("tcp://relay.test:7000");
    assert!(matches!(m.dialog,Some(Dialog::ReviewToken{ref token,..}) if token=="incoming"));
    assert!(m.profiles.active().unwrap().auth_token.is_empty());
    assert!(m.running());
    assert!(
        m.commands
            .iter()
            .any(|c| matches!(c,Command::Start(_,cfg) if cfg.auth_token.is_empty()))
    );
    m.verify_token("incoming");
    assert!(m.account.signing_in.is_none());
    m.status.state = "connected".into();
    m.verify_token("incoming");
    let ticket = m.account.signing_in.unwrap();
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Token,
        result: Err(ControlRpcError::unauthorized("invalid")),
    });
    assert!(m.profiles.active().unwrap().auth_token.is_empty());
    assert!(m.form_error.is_some());
}

#[test]
fn coalesce_os_events_without_losing_distinct_tokens_or_future_clicks() {
    let mut m = Model::default();
    let link = "prism://auth?token=One";
    m.enqueue(link);
    m.enqueue(link);
    m.enqueue("prism://auth?token=one");
    assert_eq!(m.pending_links.len(), 2);
    m.tick(Instant::now());
    m.close_dialog();
    m.seen[0].1 -= Duration::from_secs(3);
    m.enqueue(link);
    assert_eq!(m.pending_links.len(), 2);
}

#[test]
fn a_failed_mutation_does_not_strand_a_new_route_in_loading() {
    use prism_native::prism::control::ControlMethod;
    let mut m = live();
    m.navigate(Page::Runtime);
    admin(&mut m);
    m.change(ControlMethod::Reload);
    let (ticket, page) = m.admin.change.unwrap();
    m.navigate(Page::Connections);
    assert!(m.admin.load.is_none());
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Change(page),
        result: Err(ControlRpcError::internal("reload failed")),
    });
    assert!(matches!(m.admin.load, Some((_, Page::Connections))));
    assert!(m.banner.is_some());
}

#[test]
fn a_transient_probe_failure_keeps_a_draft_and_confirmed_access_loss_clears_it() {
    use super::dialog::NewToken;
    let mut m = live();
    m.navigate(Page::Users);
    admin(&mut m);
    m.show(Dialog::Create(NewToken::new("user".into())));
    m.probe();
    let ticket = m.account.probe.unwrap();
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Probe,
        result: Err(ControlRpcError::unavailable("timeout")),
    });
    assert!(!m.verified());
    assert!(matches!(m.dialog, Some(Dialog::Create(_))));
    m.probe();
    admin(&mut m);
    assert!(m.verified());
    assert!(matches!(m.dialog, Some(Dialog::Create(_))));
    m.probe();
    m.event(Event::Remote {
        ticket: m.account.probe.unwrap(),
        purpose: Purpose::Probe,
        result: Ok(Reply::Access(Access::default())),
    });
    assert!(m.dialog.is_none());
    assert!(!m.verified());
    assert!(m.admin.load.is_none());
}

#[test]
fn an_in_flight_refresh_does_not_erase_middleware_edits() {
    use prism_native::prism::control::ControlPayload;
    let mut m = live();
    m.navigate(Page::ServerMiddleware);
    admin(&mut m);
    let (ticket, page) = m.admin.load.unwrap();
    m.admin
        .editor
        .replace(prism_native::prism::middleware_settings::list().unwrap());
    m.admin.editor.enabled = !m.admin.editor.enabled;
    assert!(m.admin.editor.dirty());
    m.event(Event::Remote {
        ticket,
        purpose: Purpose::Load(page),
        result: Ok(Reply::Data(vec![ControlPayload::Middlewares(vec![])])),
    });
    assert!(m.admin.editor.dirty());
    assert!(!m.admin.editor.items.is_empty());
    m.refresh();
    assert!(m.admin.load.is_none());
}

#[test]
fn only_successfully_revoking_the_active_token_signs_out() {
    use prism_native::prism::control::ControlPayload;
    for (target, revoked) in [("another", true), ("active", false), ("active", true)] {
        let mut m = live();
        m.profiles.credential("secret".into(), None);
        m.navigate(Page::Users);
        admin(&mut m);
        let (ticket, page) = m.admin.load.unwrap();
        let record = serde_json::from_value(serde_json::json!({
            "id":"active","name":"This PC","token_hash":prism_native::prism::auth::hash_token("secret"),
            "user_id":"u","token_type":prism_native::prism::auth::TokenType::Client,
            "created_at_unix_ms":1, "last_used_unix_ms":1
        })).unwrap();
        m.event(Event::Remote {
            ticket,
            purpose: Purpose::Load(page),
            result: Ok(Reply::Data(vec![ControlPayload::AuthTokens(vec![record])])),
        });
        assert_eq!(m.admin.current_token.as_deref(), Some("active"));
        assert!(m.admin.tokens[0].token_hash.is_empty());
        m.confirm(Confirm::Revoke(target.into(), "token".into()));
        let (ticket, page) = m.admin.change.unwrap();
        m.event(Event::Remote {
            ticket,
            purpose: Purpose::Change(page),
            result: Ok(Reply::Data(vec![ControlPayload::AuthRevokeToken {
                revoked,
            }])),
        });
        let signed_out = target == "active" && revoked;
        assert_eq!(
            m.profiles.active().unwrap().auth_token.is_empty(),
            signed_out
        );
        assert_eq!(!m.connected(), signed_out);
    }
}
