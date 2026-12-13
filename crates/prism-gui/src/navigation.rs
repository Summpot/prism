use std::time::Duration;

use crate::i18n::Strings;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    Profiles,
    Traffic,
    Logs,
    Middleware,
    Optimizer,
    Settings,
    Overview,
    Connections,
    Services,
    ServerTraffic,
    Connectors,
    ServerMiddleware,
    Runtime,
    Users,
}

impl Page {
    pub const CLIENT: [Self; 7] = [
        Self::Home,
        Self::Profiles,
        Self::Traffic,
        Self::Logs,
        Self::Middleware,
        Self::Optimizer,
        Self::Settings,
    ];
    pub const ADMIN: [Self; 8] = [
        Self::Overview,
        Self::Connections,
        Self::Services,
        Self::ServerTraffic,
        Self::Connectors,
        Self::ServerMiddleware,
        Self::Runtime,
        Self::Users,
    ];

    pub fn admin(self) -> bool {
        Self::ADMIN.contains(&self)
    }

    pub fn title(self, s: &Strings) -> &'static str {
        match self {
            Self::Home | Self::Overview => s.nav_overview,
            Self::Profiles => s.nav_tunnel_config,
            Self::Traffic => s.nav_traffic,
            Self::Logs => s.nav_logs,
            Self::Middleware | Self::ServerMiddleware => s.nav_middleware,
            Self::Optimizer => s.nav_optimizer,
            Self::Settings => s.nav_settings,
            Self::Connections => s.nav_connections,
            Self::Services => s.nav_services,
            Self::ServerTraffic => s.nav_server_traffic,
            Self::Connectors => s.nav_connector_traffic,
            Self::Runtime => s.nav_runtime,
            Self::Users => s.nav_users,
        }
    }

    pub fn interval(self) -> Option<Duration> {
        Some(Duration::from_secs(match self {
            Self::Overview => 8,
            Self::Connections | Self::ServerTraffic => 3,
            Self::Connectors => 4,
            Self::Services | Self::Runtime | Self::Users => 5,
            _ => return None,
        }))
    }
}

#[derive(Default)]
pub struct Navigation {
    pub current: Page,
    pub client: Page,
    pub server: Option<Page>,
}

impl Navigation {
    pub fn open(&mut self, page: Page) {
        self.current = page;
        if page.admin() {
            self.server = Some(page);
        } else {
            self.client = page;
        }
    }

    pub fn other_workspace(&self) -> Page {
        if self.current.admin() {
            self.client
        } else {
            self.server.unwrap_or(Page::Overview)
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Appearance,
    Startup,
    Updates,
    About,
}
