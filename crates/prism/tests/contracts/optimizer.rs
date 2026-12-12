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
