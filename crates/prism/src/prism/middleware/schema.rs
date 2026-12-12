//! Wasm component schemas and the effective middleware catalog record.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use wasmtime::{Engine, Module, Store};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFieldType {
    U8,
    U16,
    U32,
    I32,
    I64,
    Bool,
    String,
    ListString,
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigFieldSchema {
    pub key: String,
    pub field_type: ConfigFieldType,
    pub label: String,
    pub description: String,
    pub default_value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct MiddlewareConfigSchema {
    pub name: String,
    pub fields: Vec<ConfigFieldSchema>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MiddlewareItem {
    pub name: String,
    pub schema: Option<MiddlewareConfigSchema>,
    pub effective_config: HashMap<String, serde_json::Value>,
}

pub fn extract_component_schema(
    engine: &Engine,
    name: &str,
    component: &wasmtime::component::Component,
) -> MiddlewareConfigSchema {
    let mut fields = Vec::new();
    let comp_type = component.component_type();
    for (export_name, item) in comp_type.exports(engine) {
        if export_name == "config" {
            if let wasmtime::component::types::ComponentItem::Type(
                wasmtime::component::Type::Record(r),
            ) = item.ty
            {
                for f in r.fields() {
                    let key = f.name.to_string();
                    let (field_type, default_val) = match f.ty {
                        wasmtime::component::Type::U8 => {
                            (ConfigFieldType::U8, serde_json::json!(1))
                        }
                        wasmtime::component::Type::U16 => {
                            (ConfigFieldType::U16, serde_json::json!(0))
                        }
                        wasmtime::component::Type::U32 => {
                            if key.contains("threshold") {
                                (ConfigFieldType::U32, serde_json::json!(256))
                            } else if key.contains("urgent") {
                                (ConfigFieldType::U32, serde_json::json!(14))
                            } else if key.contains("high") {
                                (ConfigFieldType::U32, serde_json::json!(18))
                            } else if key.contains("defer") {
                                (ConfigFieldType::U32, serde_json::json!(22))
                            } else if key.contains("bulk") {
                                (ConfigFieldType::U32, serde_json::json!(23))
                            } else {
                                (ConfigFieldType::U32, serde_json::json!(0))
                            }
                        }
                        wasmtime::component::Type::S32 => {
                            (ConfigFieldType::I32, serde_json::json!(0))
                        }
                        wasmtime::component::Type::S64 => {
                            (ConfigFieldType::I64, serde_json::json!(0))
                        }
                        wasmtime::component::Type::Bool => {
                            (ConfigFieldType::Bool, serde_json::json!(false))
                        }
                        wasmtime::component::Type::String => {
                            if key.contains("targets") {
                                (
                                    ConfigFieldType::String,
                                    serde_json::json!(
                                        "224.0.2.60:4445,255.255.255.255:4445,127.0.0.1:4445"
                                    ),
                                )
                            } else if key.contains("template") {
                                (
                                    ConfigFieldType::String,
                                    serde_json::json!("[MOTD]{prefix}{name}[/MOTD][AD]{port}[/AD]"),
                                )
                            } else {
                                (ConfigFieldType::String, serde_json::json!(""))
                            }
                        }
                        wasmtime::component::Type::List(_) => {
                            (ConfigFieldType::ListString, serde_json::json!([]))
                        }
                        other => (
                            ConfigFieldType::Unsupported(format!("{other:?}")),
                            serde_json::Value::Null,
                        ),
                    };

                    let label = key
                        .replace(['-', '_'], " ")
                        .split_whitespace()
                        .map(|word| {
                            let mut c = word.chars();
                            match c.next() {
                                None => String::new(),
                                Some(ch) => ch.to_uppercase().collect::<String>() + c.as_str(),
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ");

                    let description = match key.as_str() {
                        "recompress-threshold" | "recompress_threshold" => "Uncompressed payload size threshold (in bytes) to trigger Deflate recompression",
                        "deflate-level" | "deflate_level" => "Deflate compression level (1 = fastest/low-latency, 9 = max compression)",
                        "discovery-targets" | "discovery_targets" => "Comma-separated target broadcast/multicast IP:port list",
                        "motd-template" | "motd_template" => "LAN broadcast discovery payload template string",
                        "window-log-urgent" | "window_log_urgent" => "Zstd sliding window log (10-30, 2^N) for Urgent priority packets (Ping/KeepAlive)",
                        "window-log-high" | "window_log_high" => "Zstd sliding window log (10-30, 2^N) for High priority packets (Movement/Combat)",
                        "window-log-defer" | "window_log_defer" => "Zstd sliding window log (10-30, 2^N) for standard Defer game packets",
                        "window-log-bulk" | "window_log_bulk" => "Zstd sliding window log (10-30, 2^N) for Bulk packets (Chunk/Light data)",
                        _ => "",
                    }.to_string();

                    fields.push(ConfigFieldSchema {
                        key,
                        field_type,
                        label,
                        description,
                        default_value: default_val,
                    });
                }
            }
        }
    }

    MiddlewareConfigSchema {
        name: name.to_string(),
        fields,
    }
}

pub fn compile_module_from_wat(
    engine: &Engine,
    name: &str,
    wat_bytes: &[u8],
) -> anyhow::Result<(Module, Option<MiddlewareConfigSchema>)> {
    let is_component = {
        let s = std::str::from_utf8(wat_bytes).unwrap_or("");
        s.lines()
            .map(|l| l.trim())
            .find(|l| !l.is_empty() && !l.starts_with(";;"))
            .map(|l| l.starts_with("(component"))
            .unwrap_or(false)
    };
    if is_component {
        let component = wasmtime::component::Component::new(engine, wat_bytes)
            .map_err(|e| anyhow::anyhow!("compile component '{name}': {e}"))?;
        let schema = extract_component_schema(engine, name, &component);
        let mut store = Store::new(engine, ());
        let linker = wasmtime::component::Linker::new(engine);
        let instance = linker
            .instantiate(&mut store, &component)
            .map_err(|e| anyhow::anyhow!("instantiate component '{name}': {e}"))?;
        let module = instance.get_module(&mut store, "main").ok_or_else(|| {
            anyhow::anyhow!("component '{name}' does not export core module 'main'")
        })?;
        Ok((module, Some(schema)))
    } else {
        let module = Module::new(engine, wat_bytes)
            .map_err(|e| anyhow::anyhow!("compile wat module '{name}': {e}"))?;
        Ok((module, None))
    }
}
