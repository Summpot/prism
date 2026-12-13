use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub(crate) mod optimizer;

use optimizer::{OptimizerStats, OptimizerStatsSnapshot, SharedOptimizerStats};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionInfo {
    pub id: String,
    pub client: String,
    pub host: String,
    pub upstream: String,
    pub started_at_unix_ms: u64,
    #[serde(default)]
    pub raw_bytes: u64,
    #[serde(default)]
    pub wire_bytes: u64,
    #[serde(default)]
    pub uplink_raw_bytes: u64,
    #[serde(default)]
    pub uplink_wire_bytes: u64,
    #[serde(default)]
    pub downlink_raw_bytes: u64,
    #[serde(default)]
    pub downlink_wire_bytes: u64,
}

impl SessionInfo {
    #[allow(dead_code)]
    pub fn new(id: String, client: String, host: String, upstream: String) -> Self {
        Self {
            id,
            client,
            host,
            upstream,
            started_at_unix_ms: now_unix_ms(),
            raw_bytes: 0,
            wire_bytes: 0,
            uplink_raw_bytes: 0,
            uplink_wire_bytes: 0,
            downlink_raw_bytes: 0,
            downlink_wire_bytes: 0,
        }
    }
}

#[derive(Debug, Default)]
pub struct SessionRegistry {
    sessions: DashMap<String, Arc<LiveSession>>,
}

#[derive(Debug)]
struct LiveSession {
    info: SessionInfo,
    stats: Option<SharedOptimizerStats>,
    close: CancellationToken,
}

/// Keep a session visible exactly while its owning transfer is alive.
/// Cancelling a Tokio task drops this guard even when normal cleanup is skipped.
#[must_use = "hold the registration for the lifetime of the transfer"]
pub(crate) struct SessionRegistration {
    registry: SharedSessions,
    session: Arc<LiveSession>,
}

impl SessionRegistration {
    pub(crate) fn stats(&self) -> Option<SharedOptimizerStats> {
        self.session.stats.clone()
    }
}

impl Drop for SessionRegistration {
    fn drop(&mut self) {
        self.registry
            .sessions
            .remove_if(&self.session.info.id, |_, active| {
                Arc::ptr_eq(active, &self.session)
            });
    }
}

/// Keep cancellation and counters attached to the exact transfer that registered
/// them. Dropping the future also releases the row on shutdown or task abort.
pub(crate) async fn run_session<F: Future<Output = anyhow::Result<()>>>(
    registration: Option<SessionRegistration>,
    transfer: impl FnOnce(Option<SharedOptimizerStats>) -> F,
) -> anyhow::Result<()> {
    let Some(registration) = registration else {
        return transfer(None).await;
    };
    tokio::select! {
        biased;
        _ = registration.session.close.cancelled() => Ok(()),
        result = transfer(registration.stats()) => result,
    }
}

impl SessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, s: SessionInfo) {
        self.register(s, None);
    }

    pub fn add_with_stats(&self, s: SessionInfo, stats: SharedOptimizerStats) {
        self.register(s, Some(stats));
    }

    fn register(&self, info: SessionInfo, stats: Option<SharedOptimizerStats>) -> Arc<LiveSession> {
        let row = Arc::new(LiveSession {
            info,
            stats,
            close: CancellationToken::new(),
        });
        self.sessions.insert(row.info.id.clone(), row.clone());
        row
    }

    /// Registers a live session. When `optimizer_enabled`, attaches a dedicated
    /// collector that [`snapshot`](Self::snapshot) merges into the session row.
    pub fn track(
        &self,
        info: SessionInfo,
        optimizer_enabled: bool,
    ) -> Option<SharedOptimizerStats> {
        self.register(info, optimizer_enabled.then(Default::default))
            .stats
            .clone()
    }

    pub(crate) fn track_scoped(
        self: &Arc<Self>,
        info: SessionInfo,
        optimizer_enabled: bool,
    ) -> SessionRegistration {
        SessionRegistration {
            registry: self.clone(),
            session: self.register(info, optimizer_enabled.then(Default::default)),
        }
    }

    /// Signal the owner. Only the owner can confirm that its sockets are gone.
    pub fn close(&self, id: &str) -> bool {
        if let Some(session) = self.sessions.get(id) {
            session.close.cancel();
            true
        } else {
            false
        }
    }

    pub fn remove(&self, id: &str) {
        self.sessions.remove(id);
    }

    pub fn snapshot(&self) -> Vec<SessionInfo> {
        let mut out = Vec::with_capacity(self.sessions.len());
        for s in self.sessions.iter() {
            let mut info = s.info.clone();
            if let Some(stats) = &s.stats {
                let snap = stats.snapshot();
                info.raw_bytes = snap.raw_bytes;
                info.wire_bytes = snap.wire_bytes;
                info.uplink_raw_bytes = snap.uplink.raw_bytes;
                info.uplink_wire_bytes = snap.uplink.wire_bytes;
                info.downlink_raw_bytes = snap.downlink.raw_bytes;
                info.downlink_wire_bytes = snap.downlink.wire_bytes;
            }
            out.push(info);
        }
        out.sort_by_key(|info| info.started_at_unix_ms);
        out
    }
}

/// Registry of global and per-service optimization statistics.
#[derive(Debug, Default)]
pub struct OptimizerStatsRegistry {
    global: SharedOptimizerStats,
    services: DashMap<String, SharedOptimizerStats>,
}

impl OptimizerStatsRegistry {
    pub fn new() -> Self {
        Self {
            global: Arc::new(OptimizerStats::new()),
            services: DashMap::new(),
        }
    }

    pub fn global(&self) -> SharedOptimizerStats {
        self.global.clone()
    }

    pub fn service(&self, name: &str) -> SharedOptimizerStats {
        let key = name.trim().to_ascii_lowercase();
        self.services
            .entry(key)
            .or_insert_with(|| Arc::new(OptimizerStats::new()))
            .clone()
    }

    /// Collectors attached to one optimized stream: optional per-session, then
    /// per-service, then global. All share the same live counters.
    pub fn collectors(
        &self,
        service: &str,
        session: Option<SharedOptimizerStats>,
    ) -> Vec<SharedOptimizerStats> {
        let mut out = Vec::with_capacity(3);
        if let Some(stats) = session {
            out.push(stats);
        }
        out.push(self.service(service));
        out.push(self.global());
        out
    }

    pub fn snapshot(
        &self,
    ) -> (
        OptimizerStatsSnapshot,
        HashMap<String, OptimizerStatsSnapshot>,
    ) {
        let global_snap = self.global.snapshot();
        let mut services_snap = HashMap::with_capacity(self.services.len());
        for entry in self.services.iter() {
            services_snap.insert(entry.key().clone(), entry.value().snapshot());
        }
        (global_snap, services_snap)
    }
}

pub type SharedOptimizerRegistry = Arc<OptimizerStatsRegistry>;

/// Builds the stats collectors for an optimized stream when the registry may
/// be absent (tests, or a host that only wants per-session counters).
pub fn optimizer_collectors(
    registry: Option<&SharedOptimizerRegistry>,
    service: &str,
    session: Option<SharedOptimizerStats>,
) -> Vec<SharedOptimizerStats> {
    match registry {
        Some(reg) => reg.collectors(service, session),
        None => session.into_iter().collect(),
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn new_session_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("s{n}")
}

#[derive(Debug, Default, Clone)]
pub struct ReloadSignal {
    // Monotonic counter; increment indicates a reload request.
    pub seq: u64,
}

impl ReloadSignal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next(&mut self) {
        self.seq = self.seq.wrapping_add(1);
    }
}

pub type SharedSessions = Arc<SessionRegistry>;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn close_before_poll_and_reused_ids_cannot_affect_the_next_transfer() {
        let sessions = Arc::new(SessionRegistry::new());
        let info = || SessionInfo::new("same".into(), String::new(), String::new(), String::new());
        let old = sessions.track_scoped(info(), false);
        assert!(sessions.close("same"));
        let new = sessions.track_scoped(info(), false);
        run_session(Some(old), |_| async { panic!("already cancelled") })
            .await
            .unwrap();
        assert_eq!(sessions.snapshot().len(), 1);
        let mut ran = false;
        run_session(Some(new), |_| async {
            ran = true;
            Ok(())
        })
        .await
        .unwrap();
        assert!(ran);
        assert!(!sessions.close("same"));
    }

    #[test]
    fn scoped_registrations_share_counters_and_only_remove_their_own_row() {
        let sessions = Arc::new(SessionRegistry::new());
        let info =
            |id: &str| SessionInfo::new(id.into(), String::new(), String::new(), String::new());
        let raw = sessions.track_scoped(info("raw"), false);
        assert!(raw.stats().is_none());
        let optimized = sessions.track_scoped(info("optimized"), true);
        let collector = optimized.stats().unwrap();
        collector.add_raw_bytes(81);
        collector.add_wire_bytes(30);

        let rows = sessions.snapshot();
        assert_eq!(rows.len(), 2);
        let row = rows.iter().find(|s| s.id == "optimized").unwrap();
        assert_eq!((row.raw_bytes, row.wire_bytes), (81, 30));
        drop(optimized);
        let remaining = sessions.snapshot();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "raw");
        drop(raw);
        assert!(sessions.snapshot().is_empty());
    }
}
