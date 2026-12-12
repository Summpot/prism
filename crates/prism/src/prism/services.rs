//! Service catalog records shared by registration, authorization and management.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredService {
    pub name: String,
    #[serde(default)]
    pub proto: String, // tcp | udp
    #[serde(default)]
    pub local_addr: String,
    #[serde(default)]
    pub route_only: bool,
    #[serde(default)]
    pub remote_addr: String,
    /// Optional host label for rewrite middlewares when this service is dialed as an upstream
    /// (`tunnel:<service>`). This supports $1, $2... substitutions from route wildcard captures.
    #[serde(default)]
    pub masquerade_host: String,
    #[serde(default)]
    pub middleware: Option<String>,
    #[serde(default)]
    pub optimizer: Option<crate::prism::config::OptimizerConfig>,
}

impl RegisteredService {
    pub(crate) fn optimizer_enabled(&self) -> bool {
        self.optimizer
            .as_ref()
            .is_some_and(|settings| settings.enabled)
    }

    pub fn normalize(mut self) -> Option<Self> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return None;
        }
        self.proto = self.proto.trim().to_ascii_lowercase();
        if self.proto.is_empty() {
            self.proto = "tcp".into();
        }
        self.local_addr = self.local_addr.trim().to_string();
        self.remote_addr = self.remote_addr.trim().to_string();
        self.masquerade_host = self.masquerade_host.trim().to_ascii_lowercase();
        if self.route_only {
            self.remote_addr.clear();
        }
        self.middleware = self
            .middleware
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());
        Some(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceSnapshot {
    pub service: RegisteredService,
    pub client_id: String,
    pub remote: String,
    pub primary: bool,
}
