//! Wasm component schemas and the effective middleware catalog record.

use super::FramePriority;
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
    #[serde(with = "wire_json")]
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
    #[serde(with = "wire_json")]
    pub effective_config: HashMap<String, serde_json::Value>,
}

/// Postcard cannot deserialize `serde_json::Value` (it lacks deserialize_any).
/// Use a length-prefixed JSON blob just for dynamic fields, preserving their
/// native representation in the HTTP API and in storage.
pub(crate) mod wire_json {
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};

    pub fn serialize<T: Serialize, S: Serializer>(value: &T, ser: S) -> Result<S::Ok, S::Error> {
        if ser.is_human_readable() {
            value.serialize(ser)
        } else {
            // Empty maps already worked in v1. Keep their single zero byte.
            let bytes = serde_json::to_vec(value).map_err(serde::ser::Error::custom)?;
            ser.serialize_bytes(if bytes == b"{}" { &[] } else { &bytes })
        }
    }

    pub fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(
        de: D,
    ) -> Result<T, D::Error> {
        if de.is_human_readable() {
            T::deserialize(de)
        } else {
            let bytes = <&[u8]>::deserialize(de)?;
            serde_json::from_slice(if bytes.is_empty() { b"{}" } else { bytes })
                .map_err(serde::de::Error::custom)
        }
    }
}

type Builtin = (String, Option<MiddlewareConfigSchema>);

// Reflect embedded code once. Edits, overrides and subscriptions remain live.
pub(crate) fn builtins() -> anyhow::Result<&'static [Builtin]> {
    use std::sync::LazyLock;
    static SCHEMAS: LazyLock<Result<Vec<Builtin>, String>> = LazyLock::new(|| {
        let engine = Engine::default();
        super::DEFAULT_MIDDLEWARES
            .iter()
            .map(|&(name, wat)| {
                let (_, schema) = compile_module_from_wat(&engine, name, wat.as_bytes())
                    .map_err(|err| err.to_string())?;
                Ok((name.to_owned(), schema))
            })
            .collect()
    });
    SCHEMAS.as_deref().map_err(|err| anyhow::anyhow!("{err}"))
}

impl MiddlewareConfigSchema {
    pub(crate) fn defaults(&self) -> HashMap<String, serde_json::Value> {
        self.fields
            .iter()
            .map(|f| (f.key.clone(), f.default_value.clone()))
            .collect()
    }
}

// The component, panel schema and encoder share the same settings. Kebab-case
// is canonical. Older overrides used underscores.
struct WindowSetting {
    priority: FramePriority,
    key: &'static str,
    alias: &'static str,
    default: u32,
    description: &'static str,
}

const WINDOWS: [WindowSetting; 4] = [
    WindowSetting {
        priority: FramePriority::Urgent,
        key: "window-log-urgent",
        alias: "window_log_urgent",
        default: 14,
        description: "Zstd sliding window log (10-30, 2^N) for Urgent priority packets (Ping/KeepAlive)",
    },
    WindowSetting {
        priority: FramePriority::High,
        key: "window-log-high",
        alias: "window_log_high",
        default: 18,
        description: "Zstd sliding window log (10-30, 2^N) for High priority packets (Movement/Combat)",
    },
    WindowSetting {
        priority: FramePriority::Defer,
        key: "window-log-defer",
        alias: "window_log_defer",
        default: 22,
        description: "Zstd sliding window log (10-30, 2^N) for standard Defer game packets",
    },
    WindowSetting {
        priority: FramePriority::Bulk,
        key: "window-log-bulk",
        alias: "window_log_bulk",
        default: 23,
        description: "Zstd sliding window log (10-30, 2^N) for Bulk packets (Chunk/Light data)",
    },
];

fn u32_default(key: &str) -> u32 {
    // Older components also use the priority names as substrings of custom keys.
    if key.contains("threshold") {
        return 256;
    }
    WINDOWS
        .iter()
        .find(|field| key.contains(field.key.trim_start_matches("window-log-")))
        .map_or(0, |field| field.default)
}

pub(crate) fn configured_windows(
    overrides: Option<&HashMap<String, serde_json::Value>>,
) -> [(FramePriority, u32); WINDOWS.len()] {
    WINDOWS.map(|field| {
        let value = overrides
            .and_then(|values| values.get(field.key).or_else(|| values.get(field.alias)))
            .and_then(serde_json::Value::as_u64)
            .map_or(field.default, |value| value as u32);
        (field.priority, value)
    })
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
                            (ConfigFieldType::U32, serde_json::json!(u32_default(&key)))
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
                        _ => WINDOWS.iter()
                            .find(|field| key == field.key || key == field.alias)
                            .map_or("", |field| field.description),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minecraft_component_window_defaults_match_the_panel_and_encoder() {
        let wat = crate::prism::middleware::get_default_middleware_wat("minecraft").unwrap();
        let source = wat.split_whitespace().collect::<Vec<_>>().join(" ");
        let (_, schema) =
            compile_module_from_wat(&Engine::default(), "minecraft", wat.as_bytes()).unwrap();
        let schema = schema.unwrap();
        for field in WINDOWS {
            let entry = schema
                .fields
                .iter()
                .find(|item| item.key == field.key)
                .unwrap();
            assert_eq!(entry.field_type, ConfigFieldType::U32);
            assert_eq!(entry.default_value, field.default);
            assert_eq!(entry.description, field.description);
            assert!(source.contains(&format!(
                "(global ${} (mut i32) (i32.const {}))",
                field.alias, field.default
            )));
            assert!(source.contains(&format!("(export \"set_{}\")", field.alias)));
        }
        assert_eq!(u32_default("custom_high"), 18);
        assert_eq!(u32_default("bulk_threshold"), 256);
        assert_eq!(u32_default("other"), 0);
    }
}
