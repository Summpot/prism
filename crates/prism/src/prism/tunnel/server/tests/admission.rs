use super::{Manager, MockSession, handle_session, protocol};
use crate::prism::auth::{AuthConfig, AuthManager};
use std::sync::Arc;
use tokio::sync::mpsc;

#[tokio::test]
async fn connectors_publish_only_after_admission() -> anyhow::Result<()> {
    let inactive = Arc::new(AuthManager::new(AuthConfig::default(), None));
    let active = Arc::new(AuthManager::new(
        AuthConfig {
            legacy_token: Some("managed".into()),
            ..Default::default()
        },
        None,
    ));

    // The manager checks its own tokens before the exact tunnel token match.
    // The unauthenticated option applies only when no credentials are configured.
    for (manager, configured, presented, allow, admitted) in [
        (None, "", "", false, false),
        (None, " ", "", true, true),
        (None, "shared", "shared", false, true),
        (None, "shared", " shared ", true, false),
        (Some(&inactive), "", "", false, false),
        (Some(&inactive), "", "", true, true),
        (Some(&inactive), "shared", "", true, false),
        (Some(&active), "", "", true, false),
        (Some(&active), "shared", "managed", false, true),
        (Some(&active), "shared", "shared", false, true),
        (Some(&active), "shared", "other", true, false),
    ] {
        let registry = Arc::new(Manager::new());
        let changes = registry.subscribe();
        let (tx, rx) = mpsc::channel(1);
        let session = Arc::new(MockSession::new(rx, None));
        let closed = session.close_tx.subscribe();
        let (mut outbound, inbound) = tokio::io::duplex(4096);
        protocol::write_register_request(
            &mut outbound,
            &protocol::RegisterRequest {
                client_type: "connector".into(),
                token: presented.into(),
                services: Vec::new(),
            },
        )
        .await?;
        tx.send(Box::new(inbound)).await.unwrap();
        drop(tx);
        handle_session(
            registry,
            session,
            configured.into(),
            manager.cloned(),
            None,
            allow,
        )
        .await?;
        assert!(*closed.borrow());
        // An admitted connector registers then disconnects. A rejected one
        // never touches the registry or publishes a change.
        assert_eq!(*changes.borrow(), if admitted { 2 } else { 0 });
    }
    Ok(())
}

#[tokio::test]
async fn sidecar_shared_identity_is_a_member_and_managed_identity_takes_priority() {
    use super::super::access::{Admission, admit};
    use crate::prism::auth::UserRole;

    let auth = Arc::new(AuthManager::new(
        AuthConfig {
            legacy_token: Some("managed".into()),
            ..Default::default()
        },
        None,
    ));
    for (configured, presented, expected) in [
        ("shared", "shared", Some(("client", UserRole::Member))),
        (
            "managed",
            "managed",
            Some(("legacy_admin", UserRole::Admin)),
        ),
        ("shared", "other", None),
    ] {
        let req = protocol::RegisterRequest {
            client_type: "client".into(),
            token: presented.into(),
            services: Vec::new(),
        };
        let Admission::Sidecar(_, identity) =
            admit(req, configured.into(), Some(auth.clone()), false).await
        else {
            panic!("sidecars must be able to authenticate over control");
        };
        assert_eq!(
            identity.as_ref().map(|id| (id.user_id.as_str(), id.role)),
            expected
        );
        if let Some(id) = identity {
            assert_eq!(id.is_admin, id.role == UserRole::Admin);
            assert_eq!(id.service_rules, ["*"]);
        }
    }
}

#[tokio::test]
async fn existing_sidecar_rechecks_live_auth_before_opening_service_streams() -> anyhow::Result<()>
{
    use super::super::access::{Admission, admit};
    use crate::prism::auth::{UserRecord, UserRole};
    use tokio::sync::Mutex;

    let auth = Arc::new(AuthManager::new(AuthConfig::default(), None));
    let req = protocol::RegisterRequest {
        client_type: "client".into(),
        ..Default::default()
    };
    let Admission::Sidecar(access, identity) =
        admit(req, String::new(), Some(auth.clone()), false).await
    else {
        panic!("missing sidecar session");
    };
    let identity = Mutex::new(identity);
    assert!(access.can_dial(&identity, "echo").await);
    auth.upsert_user(UserRecord {
        id: "test".into(),
        username: "test".into(),
        display_name: None,
        avatar_url: None,
        role: UserRole::Member,
        service_rules: vec!["echo".into()],
        created_at_unix_ms: 1,
        last_login_unix_ms: 1,
    })
    .await?;
    assert!(!access.can_dial(&identity, "echo").await);
    Ok(())
}
