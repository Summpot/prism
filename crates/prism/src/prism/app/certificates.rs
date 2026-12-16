//! Certificate setup and maintenance task lifetimes for the tunnel server.

use std::path::Path;

use tokio::{sync::watch, task::JoinSet};

use super::LOG_TARGET;
use crate::prism::{
    acme::{AcmeCertPaths, AcmeManager, cloudflare::PublishedEndpoint},
    config::{AcmeConfig, TunnelEndpointConfig},
    net, tunnel,
    tunnel::server::{QuicServerOptions, WebSocketServerOptions, WebTransportServerOptions},
};

pub(super) struct Certificate {
    manager: AcmeManager,
    paths: AcmeCertPaths,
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

// WebTransport shares QUIC's pair. An explicit use_acme=true still needs
// actual managed files, otherwise the configured pair remains in effect.
pub(super) fn endpoint_tls(
    endpoint: &TunnelEndpointConfig,
    certificate: Option<&Certificate>,
) -> (
    QuicServerOptions,
    WebSocketServerOptions,
    WebTransportServerOptions,
) {
    let pair = |use_acme: bool, cert: &str, key: &str| {
        if let Some(active) = certificate.filter(|_| use_acme) {
            (
                active.paths.cert_file.clone(),
                active.paths.key_file.clone(),
            )
        } else {
            (cert.to_owned(), key.to_owned())
        }
    };
    let quic = &endpoint.quic;
    let ws = &endpoint.websocket;
    let (cert_file, key_file) = pair(
        quic.should_use_acme(certificate.is_some()),
        &quic.cert_file,
        &quic.key_file,
    );
    let (ws_cert, ws_key) = pair(
        ws.should_use_acme(certificate.is_some()),
        &ws.cert_file,
        &ws.key_file,
    );
    (
        QuicServerOptions {
            cert_file: cert_file.clone(),
            key_file: key_file.clone(),
        },
        WebSocketServerOptions {
            cert_file: ws_cert,
            key_file: ws_key,
        },
        WebTransportServerOptions {
            cert_file,
            key_file,
        },
    )
}

fn publication(endpoint: &TunnelEndpointConfig) -> Option<PublishedEndpoint> {
    if endpoint.transport.eq_ignore_ascii_case("yggdrasil") {
        return None;
    }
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
    fn endpoint_chooses_complete_pairs_per_protocol() {
        let mut endpoint = TunnelEndpointConfig {
            listen_addr: ":7000".into(),
            transport: "wt".into(),
            quic: Default::default(),
            websocket: Default::default(),
        };
        endpoint.quic.cert_file = "quic.pem".into();
        endpoint.quic.key_file = "quic.key".into();
        endpoint.quic.use_acme = Some(true);
        endpoint.websocket.cert_file = "ws.pem".into();
        endpoint.websocket.key_file = "ws.key".into();
        let managed = Certificate {
            manager: AcmeManager::new(AcmeConfig::default(), Path::new(".")),
            paths: AcmeCertPaths {
                cert_file: "managed.pem".into(),
                key_file: "managed.key".into(),
            },
        };

        let (quic, ws, wt) = endpoint_tls(&endpoint, None);
        assert_eq!(
            (quic.cert_file.as_str(), quic.key_file.as_str()),
            ("quic.pem", "quic.key")
        );
        assert_eq!(ws.cert_file, "ws.pem");
        assert_eq!(wt.key_file, "quic.key");

        let (quic, ws, wt) = endpoint_tls(&endpoint, Some(&managed));
        assert_eq!(
            (quic.cert_file.as_str(), quic.key_file.as_str()),
            ("managed.pem", "managed.key")
        );
        assert_eq!((wt.cert_file, wt.key_file), (quic.cert_file, quic.key_file));
        assert_eq!(
            (ws.cert_file.as_str(), ws.key_file.as_str()),
            ("ws.pem", "ws.key")
        );

        endpoint.websocket.cert_file.clear();
        endpoint.quic.use_acme = Some(false);
        let (quic, ws, _) = endpoint_tls(&endpoint, Some(&managed));
        assert_eq!(quic.cert_file, "quic.pem");
        assert_eq!(
            (ws.cert_file.as_str(), ws.key_file.as_str()),
            ("managed.pem", "managed.key")
        );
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
        endpoint.transport = "Yggdrasil".into();
        assert!(publication(&endpoint).is_none());
        endpoint.transport = "tcp".into();
        for address in ["127.0.0.1:0", ":70000", "invalid", "x:abc"] {
            endpoint.listen_addr = address.into();
            assert!(publication(&endpoint).is_none());
        }
    }
}
