use std::fs;

use prism_native::prism::{
    config::{OptimizerClientConfig, OptimizerConfig, load_config},
    tunnel::optimizer::{OptimizerConfig as Runtime, TrafficDirection},
};
use serde_json::json;

#[test]
fn file_defaults_keep_global_window_inheritance_and_sparse_client_options() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("optimizer.toml");
    for (overrides, windows) in [
        ("", (23, 23, 23)),
        ("zstd_window_log=21", (21, 21, 21)),
        (
            "zstd_window_log=19\nzstd_window_log_uplink=16\nzstd_window_log_downlink=24",
            (19, 16, 24),
        ),
    ] {
        fs::write(
            &file,
            format!(
                r#"
admin_addr = ":8080"
[tunnel.client]
server_addr = "127.0.0.1:7000"
[tunnel.client.optimizer]
{overrides}
[[tunnel.services]]
name = "demo"
local_addr = "127.0.0.1:7001"
[tunnel.services.optimizer]
{overrides}
"#
            ),
        )
        .unwrap();
        let cfg = load_config(&file).unwrap();
        let client = cfg
            .tunnel
            .client
            .as_ref()
            .unwrap()
            .optimizer
            .as_ref()
            .unwrap();
        let service = cfg.tunnel.services[0].optimizer.as_ref().unwrap();
        assert_eq!(client.flush_interval_ms, None);
        assert_eq!(client.zstd_level, None);
        assert_eq!(service.flush_interval_ms, Some(20));
        assert_eq!(service.zstd_level, Some(3));
        assert_eq!(client.zstd_window_log, Some(windows.0));
        assert_eq!(client.zstd_window_log, service.zstd_window_log);
        assert_eq!(
            client.zstd_window_log_uplink,
            service.zstd_window_log_uplink
        );
        assert_eq!(
            client.zstd_window_log_downlink,
            service.zstd_window_log_downlink
        );
        let a = Runtime::from(client);
        let b = Runtime::from(service);
        assert_eq!(a, b);
        assert!(!a.enabled);
        assert_eq!(a.window_log_for(TrafficDirection::Uplink), windows.1);
        assert_eq!(a.window_log_for(TrafficDirection::Downlink), windows.2);
    }
    let direct = Runtime::default();
    assert_eq!(Runtime::from(&OptimizerClientConfig::default()), direct);
    assert_eq!(Runtime::from(&OptimizerConfig::default()), direct);
    assert_eq!(direct.window_log_for(TrafficDirection::Uplink), 18);
    assert_eq!(direct.window_log_for(TrafficDirection::Downlink), 23);
}

#[test]
fn file_options_stay_strict_while_wire_records_keep_their_serde_shape() {
    assert_eq!(json!(TrafficDirection::default()), "uplink");
    assert_eq!(json!(TrafficDirection::Downlink), "downlink");
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("optimizer.yml");
    for target in [
        "client:\n    server_addr: localhost:7000\n    optimizer:\n      invalid_option: 1",
        "services:\n    - name: web\n      local_addr: localhost:80\n      optimizer:\n        invalid_option: 1",
    ] {
        fs::write(
            &file,
            format!("admin_addr: '127.0.0.1:8080'\ntunnel:\n  {target}\n"),
        )
        .unwrap();
        let error = load_config(&file).unwrap_err();
        assert!(format!("{error:#}").contains("unknown field `invalid_option`"));
    }
    let extra = json!({"enabled":true,"future":1});
    let client: OptimizerClientConfig = serde_json::from_value(extra.clone()).unwrap();
    let service: OptimizerConfig = serde_json::from_value(extra).unwrap();
    assert_eq!(client.zstd_window_log, None);
    assert_eq!(service.zstd_window_log, None);
    assert_eq!(client.zstd_window_log_uplink(), 18);
    assert_eq!(service.zstd_window_log_downlink(), 23);
    assert!(serde_json::from_value::<OptimizerClientConfig>(json!({})).is_err());
    assert!(serde_json::from_value::<OptimizerConfig>(json!({})).is_err());
}

#[test]
fn optimizer_schema_defaults_and_window_bounds_match_the_runtime() {
    use prism_native::prism::tunnel::protocol::{
        MAX_OPTIMIZER_WINDOW_LOG, MIN_OPTIMIZER_WINDOW_LOG,
    };
    let source = include_str!("../../../../prism.schema.json");
    let schema = serde_json::from_str::<serde_json::Value>(source).unwrap();
    for (name, record) in [
        ("optimizer", json!(OptimizerConfig::default())),
        ("optimizerClient", json!(OptimizerClientConfig::default())),
    ] {
        let definition = &schema["$defs"][name];
        assert_eq!(definition["additionalProperties"], false);
        let properties = definition["properties"].as_object().unwrap();
        for (key, field) in properties {
            assert!(record.get(key).is_some(), "{name}.{key}");
            if let Some(expected) = field.get("default") {
                assert_eq!(&record[key], expected, "{name}.{key}");
            }
            if key.starts_with("zstd_window_log") {
                assert_eq!(field["minimum"], MIN_OPTIMIZER_WINDOW_LOG);
                assert_eq!(field["maximum"], MAX_OPTIMIZER_WINDOW_LOG);
            }
        }
        for key in record.as_object().unwrap().keys() {
            // These client fields predate schema support. Remove each exception when
            // the corresponding setting is approved for the strict file schema.
            if name == "optimizerClient"
                && matches!(
                    key.as_str(),
                    "zstd_level" | "flush_interval_ms" | "adaptive_flush" | "buffer_threshold"
                )
            {
                continue;
            }
            assert!(properties.contains_key(key), "undocumented {name}.{key}");
        }
    }
}

#[tokio::test]
async fn stream_trains_once_reuses_cache_and_prefers_explicit_dictionary() {
    use prism_native::prism::tunnel::{
        optimizer::{
            DecompressorConfig, OptimizedReader, TRAINER_MIN_SAMPLES, cached_trained_dictionary,
            pipeline::{LocalRole, ParamsRole, PipelineOptions, run},
        },
        protocol::{OptimizerStreamParams, exchange_optimizer_params_acceptor},
    };
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    const SERVICE: &str = "contract-dict-training";
    let key = format!("{SERVICE}:up");
    assert!(cached_trained_dictionary(&key).is_none());

    tokio::time::timeout(Duration::from_secs(10), async {
        for configured in [None, None, Some(vec![b'x'; 512])] {
            let before = cached_trained_dictionary(&key);
            let expected = configured.as_deref().or(before.as_deref());
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut sender = TcpStream::connect(listener.local_addr().unwrap())
                .await
                .unwrap();
            sender.set_nodelay(true).unwrap();
            let (local, _) = listener.accept().await.unwrap();
            let (tunnel, mut peer) = tokio::io::duplex(128 * 1024);
            let options = PipelineOptions {
                optimizer: Runtime {
                    enabled: true,
                    buffer_threshold_uplink: 1,
                    adaptive_flush: false,
                    dictionary: configured.clone(),
                    ..Default::default()
                },
                middleware: None,
                middleware_dir: None,
                stats: vec![],
                local_role: LocalRole::Player,
                params_role: ParamsRole::Opener,
                initial_bytes: Vec::new(),
                idle_timeout: Duration::ZERO,
                service_name: SERVICE.into(),
            };
            let pipeline = tokio::spawn(run(Box::new(tunnel), local, options));
            let negotiated = exchange_optimizer_params_acceptor(
                &mut peer,
                &OptimizerStreamParams {
                    encode_window_log: 23,
                    decode_window_log: 23,
                    dict_id: 0,
                    dictionary: None,
                },
            )
            .await
            .unwrap();
            assert_eq!(negotiated.dictionary.as_deref(), expected);
            let mut reader = OptimizedReader::new(
                peer,
                DecompressorConfig {
                    window_log: negotiated.encode_window_log as u32,
                    dictionary: negotiated.dictionary,
                    ..Default::default()
                },
            )
            .unwrap();

            // Wait for each chunk so TCP coalescing cannot hide the training boundary.
            let mut data = [b'x'; 1024];
            let mut received = [0; 1024];
            for index in 0..TRAINER_MIN_SAMPLES + 8 {
                data[..4].copy_from_slice(&(index as u32).to_le_bytes());
                sender.write_all(&data).await.unwrap();
                reader.read_exact(&mut received).await.unwrap();
                assert_eq!(received, data);
            }
            let cached = cached_trained_dictionary(&key).expect("trained during transfer");
            sender.shutdown().await.unwrap();
            pipeline.await.unwrap().unwrap();
            if let Some(before) = before {
                assert!(std::sync::Arc::ptr_eq(&cached, &before));
            }
            assert!(std::sync::Arc::ptr_eq(
                &cached,
                &cached_trained_dictionary(&key).unwrap()
            ));
        }
    })
    .await
    .expect("dictionary exchange stalled");
}
