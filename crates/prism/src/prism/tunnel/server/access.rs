//! Tunnel admission and service access. A sidecar can sign in later through
//! the control stream. A connector must be admitted before publication.

use std::sync::Arc;

use tokio::sync::Mutex;

use crate::prism::auth::{AuthIdentity, AuthManager, UserRole, constant_time_eq_str};
use crate::prism::tunnel::{
    manager::Manager,
    protocol::{RegisterRequest, RegisteredService},
};

pub(super) enum Admission {
    Sidecar(AccessPolicy, Option<AuthIdentity>),
    Connector(Vec<RegisteredService>),
    Rejected(&'static str),
}

#[derive(Clone)]
pub(super) struct AccessPolicy {
    auth: Option<Arc<AuthManager>>,
    shared_token_configured: bool,
    allow_unauthenticated: bool,
}

// Consume both tokens at registration. Neither catalog broadcasts nor data
// streams need the credentials once the initial identity is known.
pub(super) async fn admit(
    request: RegisterRequest,
    shared_token: String,
    auth: Option<Arc<AuthManager>>,
    allow_unauthenticated: bool,
) -> Admission {
    let sidecar = request.is_client();
    let identity = match auth.as_deref() {
        Some(manager) if !sidecar || !request.token.trim().is_empty() => {
            manager.verify_token(&request.token).await
        }
        _ => None,
    };
    let access = AccessPolicy {
        auth,
        shared_token_configured: !shared_token.trim().is_empty(),
        allow_unauthenticated,
    };
    let shared_match = identity.is_none()
        && access.shared_token_configured
        && constant_time_eq_str(&request.token, &shared_token);

    if sidecar {
        let identity = identity.or_else(|| {
            shared_match.then(|| AuthIdentity {
                user_id: "client".into(),
                username: "Tunnel Client".into(),
                role: UserRole::Member,
                service_rules: vec!["*".into()],
                is_admin: false,
            })
        });
        return Admission::Sidecar(access, identity);
    }

    if identity.is_none() && !shared_match {
        if access.auth_configured().await {
            return Admission::Rejected("tunnel: bad token for connector");
        }
        if !allow_unauthenticated {
            return Admission::Rejected("tunnel: unauthenticated connector rejected");
        }
    }
    Admission::Connector(request.services)
}

impl AccessPolicy {
    // Users and tokens can change during a live session.
    async fn auth_configured(&self) -> bool {
        self.shared_token_configured
            || match &self.auth {
                Some(manager) => manager.is_auth_enabled().await,
                None => false,
            }
    }

    pub(super) async fn catalog(
        &self,
        services: &Manager,
        identity: Option<&AuthIdentity>,
    ) -> Vec<RegisteredService> {
        let configured = self.auth_configured().await;
        if let (Some(manager), Some(id)) = (&self.auth, identity) {
            return manager.filter_services(id, &services.active_services().await);
        }
        if identity.is_some() || (!configured && self.allow_unauthenticated) {
            return services.active_services().await;
        }
        Vec::new()
    }

    // Preserve the independent data-stream policy. Control requests are checked
    // by the control channel and never enter this path.
    pub(super) async fn can_dial(
        &self,
        identity: &Mutex<Option<AuthIdentity>>,
        service_name: &str,
    ) -> bool {
        if !self.auth_configured().await || self.allow_unauthenticated {
            return true;
        }
        let Some(id) = identity.lock().await.clone() else {
            tracing::warn!(
                target: super::LOG_TARGET,
                service = %service_name,
                "tunnel: unauthenticated client stream blocked (login required)"
            );
            return false;
        };
        if let Some(manager) = &self.auth
            && !manager.can_access_service(&id, service_name)
        {
            tracing::warn!(
                target: super::LOG_TARGET,
                user = %id.username,
                service = %service_name,
                "tunnel: unauthorized client stream blocked by ACL"
            );
            return false;
        }
        true
    }
}
