//! Typed requests on the connected tunnel's multiplexed $control channel.
//! A refresh is one coherent snapshot. Never replay a mutation if a connection
//! closes between sending the request and receiving its response.
use std::sync::Arc;

use prism_native::prism::{
    control::{
        AuthSessionSnapshot, ControlChannel, ControlErrorCode, ControlMethod as Method,
        ControlPayload as Payload, ControlRpcError,
    },
    storage::ClientIdentity,
    tunnel::client::Client,
};
use url::Url;

use crate::navigation::Page;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Probe,
    Load(Page),
    Change(Page),
    Login,
    Exchange,
    Token,
}

pub enum Request {
    Probe,
    Load(Page),
    Change(Page, Method),
    Login(String),
    Exchange { code: String, device_id: String },
    Token(String),
}

impl Request {
    pub fn purpose(&self) -> Purpose {
        match self {
            Self::Probe => Purpose::Probe,
            Self::Load(p) => Purpose::Load(*p),
            Self::Change(p, _) => Purpose::Change(*p),
            Self::Login(_) => Purpose::Login,
            Self::Exchange { .. } => Purpose::Exchange,
            Self::Token(_) => Purpose::Token,
        }
    }
}

#[derive(Clone)]
pub struct Access {
    pub session: AuthSessionSnapshot,
    pub github: bool,
}

impl Default for Access {
    fn default() -> Self {
        Self {
            session: AuthSessionSnapshot::unauthenticated(),
            github: false,
        }
    }
}

impl Access {
    pub fn admin(&self) -> bool {
        self.session.authenticated && self.session.is_admin
    }
    pub fn name(&self) -> &str {
        self.session
            .display_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(self.session.username.as_deref())
            .or(self.session.user_id.as_deref())
            .unwrap_or("—")
    }
}

pub enum Reply {
    Access(Access),
    Data(Vec<Payload>),
    Browser(String),
    Credential(String, ClientIdentity),
}

pub type Result<T> = std::result::Result<T, ControlRpcError>;

fn query(page: Page) -> &'static [Method] {
    use Method::*;
    match page {
        Page::Overview => &[
            Health,
            ConfigPath,
            Connections,
            TunnelServices,
            OptimizerStats,
        ],
        Page::Connections => &[Connections],
        Page::Services | Page::Connectors => &[TunnelServices],
        Page::ServerTraffic => &[OptimizerStats, Connections],
        Page::ServerMiddleware => &[ListMiddlewares],
        Page::Runtime => &[Health, ConfigPath],
        Page::Users => &[AuthUsers, AuthListTokens],
        _ => &[],
    }
}

fn unexpected() -> ControlRpcError {
    ControlRpcError::internal("unexpected control response")
}

pub fn valid_login_url(url: &str, state: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/login/oauth/authorize"
        && !state.is_empty()
        && url
            .query_pairs()
            .filter(|(k, _)| k == "state")
            .map(|(_, v)| v)
            .eq([state])
}

pub async fn send(client: Arc<Client>, request: Request) -> Result<Reply> {
    let channel = client.ensure_control_channel().await?;
    let token = client.config().auth_token.trim();
    let token = (!token.is_empty() && !token.starts_with("***")).then_some(token);
    execute(&channel, token, request).await
}

async fn execute(ch: &ControlChannel, token: Option<&str>, request: Request) -> Result<Reply> {
    let reauth = || async {
        let token = token.ok_or_else(|| ControlRpcError::unauthorized("no saved token"))?;
        ch.call(Method::Authenticate {
            token: token.into(),
        })
        .await
    };
    match request {
        Request::Probe => {
            let Payload::AuthSession(mut session) = ch.call(Method::AuthSession).await? else {
                return Err(unexpected());
            };
            if !session.authenticated
                && token.is_some()
                && reauth().await.is_ok()
                && let Payload::AuthSession(verified) = ch.call(Method::AuthSession).await?
            {
                session = verified;
            }
            // Older servers may expose sessions without OAuth discovery.
            let github = matches!(ch.call(Method::AuthProviders).await,
                Ok(Payload::AuthProviders{github_enabled:true,mode,providers,..}) if mode!="token" && (providers.is_empty() || providers.iter().any(|p|p=="github")));
            Ok(Reply::Access(Access { session, github }))
        }
        Request::Load(page) => {
            let methods = query(page);
            if methods.is_empty() {
                return Err(ControlRpcError::bad_request("not an admin page"));
            }
            let mut out = Vec::with_capacity(methods.len());
            let mut retried = false;
            for method in methods {
                match ch.call(method.clone()).await {
                    Err(e)
                        if !retried
                            && token.is_some()
                            && matches!(
                                e.code,
                                ControlErrorCode::Unauthorized | ControlErrorCode::Forbidden
                            ) =>
                    {
                        reauth().await?;
                        retried = true;
                        out.push(ch.call(method.clone()).await?);
                    }
                    result => out.push(result?),
                }
            }
            Ok(Reply::Data(out))
        }
        Request::Change(_, method) => Ok(Reply::Data(vec![ch.call(method).await?])),
        Request::Login(state) => {
            let Payload::AuthGithubLogin { url } = ch
                .call(Method::AuthGithubLogin {
                    state: Some(state.clone()),
                })
                .await?
            else {
                return Err(unexpected());
            };
            if !valid_login_url(&url, &state) {
                return Err(ControlRpcError::bad_request("invalid authorization URL"));
            }
            Ok(Reply::Browser(url))
        }
        Request::Exchange { code, device_id } => {
            let Payload::AuthGithubExchange {
                token,
                user,
                token_id,
                expires_at_unix_ms,
            } = ch
                .call(Method::AuthGithubExchange {
                    code,
                    device_id: Some(device_id),
                })
                .await?
            else {
                return Err(unexpected());
            };
            if token.trim().is_empty() {
                return Err(unexpected());
            }
            Ok(Reply::Credential(
                token,
                ClientIdentity {
                    token_id,
                    token_type: "github".into(),
                    user_id: user.id,
                    username: user.username,
                    expires_at: expires_at_unix_ms,
                },
            ))
        }
        Request::Token(token) => {
            let Payload::AuthSession(session) = ch
                .call(Method::Authenticate {
                    token: token.clone(),
                })
                .await?
            else {
                return Err(unexpected());
            };
            if !session.authenticated {
                return Err(ControlRpcError::unauthorized("token rejected"));
            }
            Ok(Reply::Credential(
                token,
                ClientIdentity {
                    token_type: "token".into(),
                    user_id: session.user_id.unwrap_or_default(),
                    username: session.username.unwrap_or_default(),
                    ..Default::default()
                },
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_browser_target_is_bound_to_the_request() {
        let good =
            "https://github.com/login/oauth/authorize?client_id=foo&scope=read:user&state=xyz";
        assert!(valid_login_url(good, "xyz"));
        assert!(!valid_login_url(good, "old"));
        for bad in [
            good.replace("github.com", "github.com.example"),
            good.replace("https", "http"),
            format!("{good}&state=xyz"),
            good.replace("github.com", "github.com@fake.local"),
        ] {
            assert!(!valid_login_url(&bad, "xyz"));
        }
    }

    #[test]
    fn each_console_route_has_a_unique_read_plan() {
        for page in Page::CLIENT {
            assert!(query(page).is_empty());
        }
        for page in Page::ADMIN {
            let methods = query(page);
            assert!(!methods.is_empty());
            for (i, m) in methods.iter().enumerate() {
                assert!(!methods[..i].contains(m));
            }
        }
    }

    #[tokio::test]
    async fn github_discovery_user_edit_and_token_lifecycle_on_the_control_wire() {
        use prism_native::prism::{
            admin::{AdminAuth, AdminState},
            auth::{AuthConfig, AuthManager, TokenType, UserRecord, UserRole},
            control,
            telemetry::ReloadSignal,
        };
        let cfg: AuthConfig = serde_json::from_value(serde_json::json!({
            "mode":"hybrid","github":{"enabled":true,"client_id":"desktop-test",
                "redirect_uri":"prism://auth/github/callback"}
        }))
        .unwrap();
        let manager = Arc::new(AuthManager::new(cfg, None));
        manager
            .upsert_user(UserRecord {
                id: "mira".into(),
                username: "Mira".into(),
                display_name: None,
                avatar_url: None,
                role: UserRole::Member,
                service_rules: vec!["*".into()],
                created_at_unix_ms: 1,
                last_login_unix_ms: 2,
            })
            .await
            .unwrap();
        let (reload_tx, _rx) = tokio::sync::watch::channel(ReloadSignal::new());
        let handler = Arc::new(AdminState {
            sessions: Arc::default(),
            optimizer: Arc::default(),
            config_path: "prism.toml".into(),
            reload_tx,
            auth: AdminAuth {
                panel_token: Some("admin".into()),
            },
            tunnel: None,
            client: None,
            auth_manager: Some(manager.clone()),
            storage: None,
        });
        let (a, b) = tokio::io::duplex(65536);
        tokio::spawn(control::serve(Box::new(b), handler, None));
        let ch = control::connect(Box::new(a), control::client_features())
            .await
            .unwrap();
        assert!(
            matches!(execute(&ch,None,Request::Probe).await,Ok(Reply::Access(a)) if a.github && !a.admin())
        );
        let state = prism_native::prism::auth::generate_random_state();
        let Reply::Browser(url) = execute(&ch, None, Request::Login(state.clone()))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(valid_login_url(&url, &state));
        assert!(manager.verify_and_consume_oauth_state(&state).await);
        let users = |method| Request::Change(Page::Users, method);
        let update = Method::PutAuthUser {
            user_id: "mira".into(),
            role: UserRole::Member,
            service_rules: vec!["studio-*".into()],
        };
        assert!(
            matches!(execute(&ch,Some("admin"),users(update.clone())).await,Err(e) if e.code==ControlErrorCode::Unauthorized)
        );
        // Refresh can reauthenticate, but a rejected mutation must not be replayed.
        execute(&ch, Some("admin"), Request::Load(Page::Users))
            .await
            .unwrap();
        execute(&ch, None, users(update)).await.unwrap();
        let Reply::Data(created) = execute(
            &ch,
            None,
            users(Method::AuthCreateToken {
                user_id: "mira".into(),
                name: "Workstation".into(),
                token_type: TokenType::Client,
                expires_in_days: Some(7),
            }),
        )
        .await
        .unwrap() else {
            panic!()
        };
        let [Payload::AuthCreateToken { raw_token, token }] = created.as_slice() else {
            panic!()
        };
        let identity = manager.verify_token(raw_token).await.unwrap();
        assert!(!identity.is_admin);
        assert_eq!(identity.service_rules, ["studio-*"]);
        assert_eq!(
            token.expires_at_unix_ms,
            Some(token.created_at_unix_ms + 7 * 86_400_000)
        );
        let Reply::Data(items) = execute(&ch, None, Request::Load(Page::Users))
            .await
            .unwrap()
        else {
            panic!()
        };
        let mut view = crate::model::Console::default();
        view.populate(items);
        assert_eq!(view.owner(&token.user_id), "Mira");
        assert_eq!(view.tokens.len(), 1);
        assert!(view.tokens[0].token_hash.is_empty());
        let revoke = Method::AuthRevokeToken {
            token_id: token.id.clone(),
        };
        assert!(
            matches!(execute(&ch,None,users(revoke)).await,Ok(Reply::Data(v)) if matches!(v.as_slice(),[Payload::AuthRevokeToken{revoked:true}]))
        );
        assert!(manager.verify_token(raw_token).await.is_none());
        assert!(manager.list_tokens(None).await.is_empty());
    }

    #[tokio::test]
    async fn native_console_uses_negotiated_control_and_recovers_a_session() {
        use prism_native::prism::{
            admin::{AdminAuth, AdminState},
            control,
            telemetry::ReloadSignal,
        };
        let (reload_tx, mut reload_rx) = tokio::sync::watch::channel(ReloadSignal::new());
        let handler = Arc::new(AdminState {
            sessions: Arc::default(),
            optimizer: Arc::default(),
            config_path: "prism.toml".into(),
            reload_tx,
            auth: AdminAuth {
                panel_token: Some("admin".into()),
            },
            tunnel: None,
            client: None,
            auth_manager: None,
            storage: None,
        });
        let (a, b) = tokio::io::duplex(65536);
        tokio::spawn(control::serve(Box::new(b), handler, None));
        let ch = control::connect(Box::new(a), control::client_features())
            .await
            .unwrap();
        assert!(
            matches!(execute(&ch,None,Request::Probe).await,Ok(Reply::Access(a)) if !a.admin())
        );
        assert!(
            matches!(execute(&ch,None,Request::Load(Page::Runtime)).await,
            Err(e) if e.code==ControlErrorCode::Unauthorized)
        );
        assert!(
            execute(&ch, None, Request::Token("incorrect".into()))
                .await
                .is_err()
        );
        assert!(
            matches!(execute(&ch,Some("admin"),Request::Load(Page::Overview)).await,Ok(Reply::Data(data)) if data.len()==5)
        );
        assert!(matches!(execute(&ch,None,Request::Probe).await,Ok(Reply::Access(a)) if a.admin()));
        assert!(
            matches!(execute(&ch,None,Request::Change(Page::Runtime,Method::Reload)).await,Ok(Reply::Data(data)) if matches!(data[0],Payload::Reload{..}))
        );
        assert!(reload_rx.has_changed().unwrap());
        reload_rx.borrow_and_update();
        assert!(
            matches!(execute(&ch,None,Request::Token("admin".into())).await,Ok(Reply::Credential(t,_)) if t=="admin")
        );
    }
}
