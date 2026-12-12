use super::LOG_TARGET;
use crate::prism::{
    config,
    middleware::{self, MiddlewareProvider},
    proxy, router, telemetry,
};
use anyhow::Context;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{RwLock, watch};

/// The initial topology is immutable. Only the routing table, TCP settings and
/// polling schedule are replaced when a configuration is reloaded.
pub(super) struct ConfigReloader {
    config_path: PathBuf,
    initial: Arc<config::Config>,
    middleware_dir: PathBuf,
    schedule: config::ReloadConfig,
    pub(super) router: Arc<router::Router>,
    pub(super) tcp_runtime: Arc<RwLock<proxy::TcpRuntimeConfig>>,
}

impl ConfigReloader {
    pub(super) fn new(
        path: &Path,
        initial: Arc<config::Config>,
        middleware_dir: &Path,
    ) -> anyhow::Result<Self> {
        let routes = build_routes_with_middlewares(&initial, middleware_dir)?;
        Ok(Self {
            config_path: path.to_path_buf(),
            middleware_dir: middleware_dir.to_path_buf(),
            schedule: initial.reload.clone(),
            router: Arc::new(router::Router::new(routes)),
            tcp_runtime: Arc::new(RwLock::new(tcp_settings(&initial))),
            initial,
        })
    }

    pub(super) async fn run(
        mut self,
        mut manual: watch::Receiver<telemetry::ReloadSignal>,
        mut shutdown: watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let mut last_sig = file_sig(&self.config_path).ok();
        loop {
            let interval = self.schedule.poll_interval.max(Duration::from_millis(200));
            let observed = tokio::select! {
                result = shutdown.changed() => {
                    if result.is_err() || *shutdown.borrow() { break; }
                    continue;
                }
                Ok(()) = manual.changed() => None,
                _ = tokio::time::sleep(interval), if self.schedule.enabled => {
                    let Ok(sig) = file_sig(&self.config_path) else { continue };
                    if Some(sig) == last_sig { continue; }
                    Some(sig)
                }
            };
            self.apply().await;
            // A write during a polled reload should be picked up next time.
            // Manual requests always refresh the signature after the attempt.
            last_sig = observed.or_else(|| file_sig(&self.config_path).ok());
        }
        Ok(())
    }

    async fn apply(&mut self) {
        let config_path = &self.config_path;
        let middleware_dir = &self.middleware_dir;
        let cfg = match config::load_config(config_path) {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!(target: LOG_TARGET, path=%config_path.display(), err=%err, "reload: config load failed");
                return;
            }
        };

        if let Err(err) = middleware::materialize_default_middlewares(middleware_dir) {
            tracing::warn!(target: LOG_TARGET,
                middleware_dir = %middleware_dir.display(),
                err = %err,
                "reload: failed to materialize default middlewares"
            );
        }

        let restart_reasons = config::restart_required_reasons(&self.initial, &cfg);
        if !restart_reasons.is_empty() {
            tracing::warn!(target: LOG_TARGET, reasons = ?restart_reasons, "reload: restart required for static topology changes");
        }
        let routes = match build_routes_with_middlewares(&cfg, middleware_dir) {
            Ok(routes) => routes,
            Err(err) => {
                tracing::warn!(target: LOG_TARGET, err=%err, "reload: hot-apply failed");
                return;
            }
        };
        self.router.update(routes);
        *self.tcp_runtime.write().await = tcp_settings(&cfg);
        self.schedule = cfg.reload;
        tracing::info!(target: LOG_TARGET, "reload: applied");
    }
}

fn tcp_settings(cfg: &config::Config) -> proxy::TcpRuntimeConfig {
    proxy::TcpRuntimeConfig {
        max_header_bytes: cfg.max_header_bytes,
        handshake_timeout: cfg.timeouts.handshake_timeout,
        idle_timeout: cfg.timeouts.idle_timeout,
        upstream_dial_timeout: cfg.upstream_dial_timeout,
        buffer_size: cfg.buffer_size,
        proxy_protocol_v2: cfg.proxy_protocol_v2,
    }
}

fn build_routes_with_middlewares(
    cfg: &config::Config,
    middleware_dir: &Path,
) -> anyhow::Result<Vec<(config::RouteConfig, middleware::SharedMiddlewareChain)>> {
    let provider = middleware::FsWasmMiddlewareProvider::new(middleware_dir.to_path_buf());
    let mut out = Vec::with_capacity(cfg.routes.len());
    for (i, r) in cfg.routes.iter().enumerate() {
        let chain = provider
            .chain(&r.middlewares)
            .with_context(|| format!("route[{}] build middleware chain", i))?;
        out.push((r.clone(), chain));
    }
    Ok(out)
}

fn file_sig(path: &Path) -> anyhow::Result<(u64, u64)> {
    let meta = std::fs::metadata(path)?;
    let len = meta.len();
    let m = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    Ok((m, len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use std::fs;
    use tempfile::{TempDir, tempdir};

    const INITIAL: &str = r#"
admin_addr = "127.0.0.1:8080"
[reload]
enabled = false
[[routes]]
host = "old.test"
upstream = "127.0.0.1:8081"
middlewares = ["tls_sni"]
"#;
    const NEXT: &str = r#"
admin_addr = "127.0.0.1:9090"
max_header_bytes = 4097
buffer_size = 8193
upstream_dial_timeout_ms = 1501
proxy_protocol_v2 = true
[timeouts]
handshake_timeout_ms = 1701
idle_timeout_ms = 1901
[reload]
enabled = true
poll_interval_ms = 350
[[routes]]
host = "new.test"
upstream = "127.0.0.1:9091"
middlewares = ["tls_sni"]
"#;

    fn setup(text: &str) -> (TempDir, ConfigReloader) {
        let dir = tempdir().unwrap();
        let path = dir.path().join("prism.toml");
        fs::write(&path, text).unwrap();
        let middleware_dir = dir.path().join("middlewares");
        middleware::materialize_default_middlewares(&middleware_dir).unwrap();
        let cfg = config::load_config(&path).unwrap();
        let reloader = ConfigReloader::new(&path, Arc::new(cfg), &middleware_dir).unwrap();
        (dir, reloader)
    }

    #[tokio::test]
    async fn invalid_file_or_second_chain_retains_live_state() {
        let (_dir, mut live) = setup(INITIAL);
        let broken_chain = format!(
            "{NEXT}{}",
            r#"
[[routes]]
host = "broken.test"
upstream = "127.0.0.1:9092"
middlewares = ["missing"]
"#
        );
        for text in ["bad = [", &broken_chain] {
            fs::write(&live.config_path, text).unwrap();
            live.apply().await;
            assert!(live.router.resolve("new.test").is_none());
            assert_eq!(
                live.router.resolve("old.test").unwrap().upstreams,
                ["127.0.0.1:8081"]
            );
            assert_eq!(live.schedule, live.initial.reload);
            let tcp = live.tcp_runtime.read().await;
            assert_eq!(tcp.buffer_size, 32 * 1024);
            assert!(!tcp.proxy_protocol_v2);
        }

        fs::write(&live.config_path, NEXT).unwrap();
        live.apply().await;
        assert!(live.router.resolve("old.test").is_none());
        assert_eq!(
            live.router.resolve("new.test").unwrap().upstreams,
            ["127.0.0.1:9091"]
        );
        assert_eq!(live.initial.admin_addr, "127.0.0.1:8080");
        assert!(live.schedule.enabled);
        assert_eq!(live.schedule.poll_interval, Duration::from_millis(350));
        let tcp = live.tcp_runtime.read().await;
        assert_eq!(tcp.max_header_bytes, 4097);
        assert_eq!(tcp.buffer_size, 8193);
        assert_eq!(tcp.upstream_dial_timeout, Duration::from_millis(1501));
        assert_eq!(tcp.handshake_timeout, Duration::from_millis(1701));
        assert_eq!(tcp.idle_timeout, Duration::from_millis(1901));
        assert!(tcp.proxy_protocol_v2);
    }

    #[tokio::test]
    async fn manual_reload_works_with_polling_disabled_and_shutdown_stops_it() {
        let (_dir, live) = setup(INITIAL);
        let path = live.config_path.clone();
        let router = live.router.clone();
        let (request, manual) = watch::channel(telemetry::ReloadSignal::new());
        let (stop, shutdown) = watch::channel(false);
        let task = live.run(manual, shutdown);
        tokio::pin!(task);
        assert!(task.as_mut().now_or_never().is_none());
        fs::write(&path, NEXT).unwrap();
        request.send(telemetry::ReloadSignal { seq: 1 }).unwrap();
        assert!(task.as_mut().now_or_never().is_none());
        assert!(router.resolve("new.test").is_some());
        stop.send(true).unwrap();
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn poll_detects_a_changed_file_even_after_manual_channel_closes() {
        let (_dir, live) = setup(NEXT);
        let path = live.config_path.clone();
        let router = live.router.clone();
        let (request, manual) = watch::channel(telemetry::ReloadSignal::new());
        let (stop, shutdown) = watch::channel(false);
        let task = live.run(manual, shutdown);
        tokio::pin!(task);
        assert!(task.as_mut().now_or_never().is_none());
        drop(request);
        fs::write(&path, INITIAL).unwrap();
        let wait = async {
            while router.resolve("old.test").is_none() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop.send(true).unwrap();
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            let (result, ()) = tokio::join!(task, wait);
            result.unwrap();
        })
        .await
        .expect("poll or shutdown timed out");
    }
}
