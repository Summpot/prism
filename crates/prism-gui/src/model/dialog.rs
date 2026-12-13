use prism_native::prism::{
    auth::{TokenType, UserRecord, UserRole},
    storage::ClientProfile,
    telemetry::SessionInfo,
    tunnel::manager::ServiceSnapshot,
};

#[derive(Clone)]
pub struct UserEdit {
    pub user: UserRecord,
    pub role: UserRole,
    pub rules: String,
}
impl UserEdit {
    pub fn new(user: UserRecord) -> Self {
        Self {
            role: user.role,
            rules: user.service_rules.join("\n"),
            user,
        }
    }
    pub fn entries(&self) -> Vec<String> {
        self.rules
            .lines()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect()
    }
}

pub struct NewToken {
    pub owner: String,
    pub name: String,
    pub kind: TokenType,
    pub days: u64,
}

impl NewToken {
    pub fn new(owner: String) -> Self {
        Self {
            owner,
            name: String::new(),
            kind: TokenType::Client,
            days: 30,
        }
    }
}

pub struct ProfileEdit {
    pub original: ClientProfile,
    pub draft: ClientProfile,
}

impl ProfileEdit {
    pub fn new(profile: ClientProfile) -> Self {
        Self {
            original: profile.clone(),
            draft: profile,
        }
    }
}

#[derive(Default)]
pub struct SignIn {
    pub token: String,
    pub callback: String,
}

pub enum Confirm {
    Delete(String),
    Switch(String),
    SignOut,
    ClearLogs,
    ClearStats,
    ResetMiddleware(bool),
    DiscardMiddleware(bool, String),
    Reload,
    Close(String),
    Role(UserRecord),
    Revoke(String, String),
}

impl Confirm {
    pub fn requires_admin(&self) -> bool {
        matches!(
            self,
            Self::Role(_)
                | Self::Revoke(..)
                | Self::Close(_)
                | Self::Reload
                | Self::ResetMiddleware(true)
                | Self::DiscardMiddleware(true, _)
        )
    }
}

pub enum Dialog {
    Profile(ProfileEdit),
    Import(String),
    Preview(Vec<ClientProfile>),
    SignIn(SignIn),
    ReviewToken {
        token: String,
        who: Option<String>,
        address: String,
    },
    Confirm(Confirm),
    Edit(UserEdit),
    Create(NewToken),
    Secret(String),
    Connection(SessionInfo),
    Service(ServiceSnapshot),
    Update,
}

impl Dialog {
    pub fn dirty(&self) -> bool {
        match self {
            Self::Profile(edit) => edit.original != edit.draft,
            Self::Edit(edit) => {
                edit.user.role != edit.role || edit.user.service_rules != edit.entries()
            }
            Self::Create(new) => !new.name.trim().is_empty(),
            Self::Import(value) => !value.trim().is_empty(),
            _ => false,
        }
    }

    pub fn needs_tunnel(&self) -> bool {
        matches!(
            self,
            Self::SignIn(_)
                | Self::Edit(_)
                | Self::Create(_)
                | Self::Connection(_)
                | Self::Service(_)
        ) || matches!(self, Self::Confirm(c) if c.requires_admin())
    }
}
