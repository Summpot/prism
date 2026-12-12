//! Certificate setup and maintenance task lifetimes for the tunnel server.

use std::path::Path;

use tokio::{sync::watch, task::JoinSet};

use super::LOG_TARGET;
use crate::prism::{
    acme::{AcmeCertPaths, AcmeManager, cloudflare::PublishedEndpoint},
    config::{AcmeConfig, TunnelEndpointConfig},
    net, tunnel,
};

pub(super) struct Certificate {
    manager: AcmeManager,
    pub(super) paths: AcmeCertPaths,
}

pub(super) async fn prepare(
    config: Option<&AcmeConfig>,
    workdir: &Path,
    tasks: &mut JoinSet<anyhow::Result<()>>,
    shutdown: watch::Receiver<bool>,
) -> anyhow::Result<Option<Certificate>> {
    let Some(settings) = config.filter(|settings| settings.enabled) else {
        return Ok(None);
    };
    let manager = AcmeManager::new(settings.clone(), workdir);
    let paths = manager.ensure_certificate().await.inspect_err(|err| {
        tracing::error!(target: LOG_TARGET, err = %err, "ACME: failed to ensure certificate");
    })?;

    // Any task completing in this set tells the supervisor to stop the server.
    if manager.renewal_enabled() {
        let worker = manager.clone();
        tasks.spawn(async move {
            worker.run_renewal_loop(shutdown).await;
            Ok(())
        });
    }
    Ok(Some(Certificate { manager, paths }))
}

fn publication(endpoint: &TunnelEndpointConfig) -> Option<PublishedEndpoint> {
    let bind = net::normalize_bind_addr(&endpoint.listen_addr);
    let (_, port) = bind.rsplit_once(':')?;
    let port = port.parse::<u16>().ok().filter(|p| *p != 0)?;
    let (priority, alpn) = tunnel::negotiator::published_protocol(&endpoint.transport);
    Some(PublishedEndpoint {
        priority,
        port,
        alpn,
    })
}

impl Certificate {
    pub(super) fn publish(self, endpoints: &[TunnelEndpointConfig]) {
        let published: Vec<_> = endpoints.iter().filter_map(publication).collect();
        if published.is_empty() {
            return;
        }
        // DNS publication is a one-shot task, outside the supervised set.
        tokio::spawn(async move {
            if let Err(err) = self.manager.sync_svcb_records(&published).await {
                tracing::warn!(target: LOG_TARGET, err = %err, "ACME: failed to sync SVCB records to Cloudflare");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn only_active_renewal_joins_the_supervisor() {
        let dir = tempfile::tempdir().unwrap();
        let cert_path = dir.path().join("cert.pem");
        let rcgen::CertifiedKey { cert, .. } =
            rcgen::generate_simple_self_signed(["local.test".to_string()]).unwrap();
        std::fs::write(&cert_path, cert.pem()).unwrap();
        let mut settings = AcmeConfig {
            enabled: true,
            cert_file: cert_path.to_string_lossy().into_owned(),
            domains: vec!["local.test".to_string()],
            directory_url: "http://127.0.0.1:1".into(),
            auto_renew: false,
            ..Default::default()
        };
        let mut tasks = JoinSet::new();
        let (stop, shutdown) = watch::channel(false);
        let existing = prepare(Some(&settings), dir.path(), &mut tasks, shutdown.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(existing.paths.cert_file, settings.cert_file);
        assert!(
            tasks.is_empty(),
            "an idle maintenance task would stop the supervisor"
        );

        settings.auto_renew = true;
        assert!(
            prepare(Some(&settings), dir.path(), &mut tasks, shutdown)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(tasks.len(), 1);
        stop.send(true).unwrap();
        let joined = tokio::time::timeout(Duration::from_secs(2), tasks.join_next()).await;
        assert!(matches!(joined, Ok(Some(Ok(Ok(()))))), "{joined:?}");
        assert!(tasks.is_empty());
    }

    #[test]
    fn publication_ignores_missing_dynamic_and_invalid_ports() {
        let mut endpoint = TunnelEndpointConfig {
            listen_addr: "[::1]:8443".into(),
            transport: "WSS".into(),
            quic: Default::default(),
            websocket: Default::default(),
        };
        let record = publication(&endpoint).unwrap();
        assert_eq!(
            (record.priority, record.port, record.alpn.as_str()),
            (3, 8443, "http/1.1")
        );
        for address in ["127.0.0.1:0", ":70000", "invalid", "x:abc"] {
            endpoint.listen_addr = address.into();
            assert!(publication(&endpoint).is_none());
        }
    }
}
