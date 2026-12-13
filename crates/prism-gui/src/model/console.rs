use cpui::Sort;
use prism_native::prism::{
    auth::{TokenRecord, UserRecord},
    control::{ControlPayload as Payload, ControlRpcError},
    telemetry::SessionInfo,
    tunnel::{manager::ServiceSnapshot, optimizer::OptimizerStatsSnapshot},
};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use crate::{extensions::Editor, navigation::Page};

#[derive(Default)]
pub struct Grid {
    pub filter: String,
    pub sort: Option<Sort>,
}

#[derive(Default)]
pub struct Console {
    pub connections: Vec<SessionInfo>,
    pub services: Vec<ServiceSnapshot>,
    pub users: Vec<UserRecord>,
    pub tokens: Vec<TokenRecord>,
    pub current_token: Option<String>,
    pub revoking_current: bool,
    pub stats: OptimizerStatsSnapshot,
    pub history: crate::metrics::History,
    pub by_service: HashMap<String, OptimizerStatsSnapshot>,
    pub health: bool,
    pub path: String,
    pub seq: Option<u64>,
    pub editor: Editor,
    pub grids: HashMap<Page, Grid>,
    pub token_grid: Grid,
    pub tokens_tab: bool,
    pub primary_only: bool,
    pub loaded: HashSet<Page>,
    pub paused: HashSet<Page>,
    pub error: Option<(Page, ControlRpcError)>,
    pub load: Option<(u64, Page)>,
    pub change: Option<(u64, Page)>,
    pub next: Option<Instant>,
    pub last: Option<Instant>,
}

impl Console {
    /// Keep only the ID of this device's credential. The server may supply
    /// digests for tokens that were pasted manually, without a saved ID.
    pub fn identify_token(&mut self, data: &[Payload], profiles: &crate::profiles::Profiles) {
        self.current_token = None;
        let Some(profile) = profiles.active().filter(|p| !p.auth_token.is_empty()) else {
            return;
        };
        let hash = prism_native::prism::auth::hash_token(&profile.auth_token);
        let saved = profiles.settings.identities.get(&profile.id);
        for payload in data {
            if let Payload::AuthTokens(tokens) = payload {
                self.current_token = tokens
                    .iter()
                    .find(|t| {
                        if t.token_hash.is_empty() {
                            saved.is_some_and(|s| !s.token_id.is_empty() && t.id == s.token_id)
                        } else {
                            t.token_hash == hash
                        }
                    })
                    .map(|t| t.id.clone());
            }
        }
    }

    pub fn populate(&mut self, data: Vec<Payload>) {
        for payload in data {
            match payload {
                Payload::Health { ok } => self.health = ok,
                Payload::ConfigPath { path } => self.path = path,
                Payload::Connections(value) => self.connections = value,
                Payload::TunnelServices(value) => self.services = value,
                Payload::Optimizer { global, services } => {
                    self.stats = global;
                    self.by_service = services;
                }
                Payload::AuthUsers(mut value) => {
                    value.sort_by_cached_key(|u| u.username.to_lowercase());
                    self.users = value;
                }
                Payload::AuthTokens(mut value) => {
                    // Token digests are not a display field.
                    for token in &mut value {
                        token.token_hash.clear();
                    }
                    value.sort_by_key(|t| std::cmp::Reverse(t.created_at_unix_ms));
                    self.tokens = value;
                }
                Payload::Middlewares(items) => self.editor.replace(items),
                _ => (),
            }
        }
    }

    pub fn schedule(&mut self, page: Page) {
        self.next = page.interval().map(|period| Instant::now() + period);
    }

    pub fn grid(&mut self, page: Page) -> &mut Grid {
        if page == Page::Users && self.tokens_tab {
            &mut self.token_grid
        } else {
            self.grids.entry(page).or_default()
        }
    }

    pub fn owner<'a>(&'a self, id: &'a str) -> &'a str {
        self.users
            .iter()
            .find(|u| u.id == id)
            .map_or(id, |u| u.username.as_str())
    }
}
