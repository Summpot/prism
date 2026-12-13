//! A shared editor for both local and remote WebAssembly component schemas.
//! The draft preserves unrecognized keys, and typed fields cannot silently
//! turn into strings when they cross the control channel.
use crate::{backend::Config, i18n::Strings};
use prism_native::prism::{
    control::MiddlewareItem,
    middleware::{ConfigFieldSchema, ConfigFieldType as Type},
};
use serde_json::Value;

#[derive(Default)]
pub struct Editor {
    pub items: Vec<MiddlewareItem>,
    pub name: String,
    pub fields: Vec<Field>,
    pub enabled: bool,
    pub loaded: bool,
    pub pending: bool,
    pub error: Option<String>,
    initial_enabled: bool,
}

pub struct Field {
    pub schema: ConfigFieldSchema,
    pub input: String,
    pub flag: bool,
    initial: Value,
}

pub fn display(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        _ => v.to_string(),
    }
}

fn checked(v: &Value) -> bool {
    v.as_bool()
        .unwrap_or_else(|| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")))
}

impl Field {
    pub fn label<'a>(&'a self, s: &'a Strings) -> (&'a str, &'a str) {
        match self.schema.key.replace('_', "-").as_str() {
            "recompress-threshold" => (s.middleware_recompress, s.middleware_recompress_hint),
            "deflate-level" => (s.middleware_deflate, s.middleware_deflate_hint),
            "discovery-targets" => (s.middleware_discovery, s.middleware_discovery_hint),
            "motd-template" => (s.middleware_motd, s.middleware_motd_hint),
            "window-log-urgent" => (s.middleware_urgent, s.middleware_urgent_hint),
            "window-log-high" => (s.middleware_high, s.middleware_high_hint),
            "window-log-defer" => (s.middleware_defer, s.middleware_defer_hint),
            "window-log-bulk" => (s.middleware_bulk, s.middleware_bulk_hint),
            _ => (&self.schema.label, &self.schema.description),
        }
    }

    pub fn value(&self) -> Option<Value> {
        let raw = self.input.trim();
        let key = self.schema.key.replace('_', "-");
        let v = match self.schema.field_type {
            Type::U8 => Value::from(raw.parse::<u8>().ok()?),
            Type::U16 => Value::from(raw.parse::<u16>().ok()?),
            Type::U32 => Value::from(raw.parse::<u32>().ok()?),
            Type::I32 => Value::from(raw.parse::<i32>().ok()?),
            Type::I64 => Value::from(raw.parse::<i64>().ok()?),
            Type::Bool => Value::from(self.flag),
            Type::String => Value::from(self.input.clone()),
            Type::ListString => Value::from(
                raw.lines()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>(),
            ),
            Type::Unsupported(_) => self.initial.clone(),
        };
        if (key == "deflate-level" && !(1..=9).contains(&v.as_u64()?))
            || (key.starts_with("window-log-") && !(10..=30).contains(&v.as_u64()?))
        {
            return None;
        }
        Some(v)
    }

    pub fn changed(&self) -> bool {
        self.value().as_ref() != Some(&self.initial)
    }
    pub fn modified(&self) -> bool {
        self.value().as_ref() != Some(&self.schema.default_value)
    }
}

impl Editor {
    pub fn replace(&mut self, items: Vec<MiddlewareItem>) {
        self.loaded = true;
        self.pending = false;
        self.error = None;
        self.items = items;
        let id = if self.items.iter().any(|v| v.name == self.name) {
            self.name.clone()
        } else {
            self.items
                .iter()
                .find(|v| v.schema.as_ref().is_some_and(|s| !s.fields.is_empty()))
                .or(self.items.first())
                .map(|v| v.name.clone())
                .unwrap_or_default()
        };
        self.select(&id);
    }

    pub fn select(&mut self, name: &str) {
        self.fields.clear();
        self.name = name.into();
        let Some(item) = self.items.iter().find(|v| v.name == name) else {
            return;
        };
        self.enabled = item.effective_config.get("enabled").is_none_or(checked);
        self.initial_enabled = self.enabled;
        let Some(schema) = &item.schema else {
            return;
        };
        for f in &schema.fields {
            if f.key.eq_ignore_ascii_case("enabled") {
                continue;
            }
            let value = item
                .effective_config
                .get(&f.key)
                .unwrap_or(&f.default_value);
            let mut field = Field {
                schema: f.clone(),
                input: display(value),
                flag: checked(value),
                initial: value.clone(),
            };
            // Legacy profiles could have persisted stringified integers.
            if let Some(normalized) = field.value() {
                field.initial = normalized;
            }
            self.fields.push(field);
        }
    }

    pub fn commit(&mut self, name: &str, values: Config) {
        if let Some(item) = self.items.iter_mut().find(|item| item.name == name) {
            item.effective_config = values;
            if self.name == name {
                self.select(name);
            }
        }
    }

    pub fn dirty(&self) -> bool {
        self.initial_enabled != self.enabled || self.fields.iter().any(Field::changed)
    }

    pub fn config(&self) -> Option<Config> {
        let mut values = self
            .items
            .iter()
            .find(|item| item.name == self.name)?
            .effective_config
            .clone();
        values.insert("enabled".into(), Value::Bool(self.enabled));
        for f in &self.fields {
            values.insert(f.schema.key.clone(), f.value()?);
        }
        Some(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_native::prism::middleware::MiddlewareConfigSchema;
    use serde_json::json;
    #[test]
    fn schema_edits_keep_types_and_unknown_keys() {
        let fields = [
            ("enabled", Type::Bool, json!(true)),
            ("deflate-level", Type::U8, json!(1)),
            ("foo", Type::ListString, json!([])),
            ("bar", Type::I64, json!(0)),
        ]
        .into_iter()
        .map(|(key, field_type, default_value)| ConfigFieldSchema {
            key: key.into(),
            field_type,
            default_value,
            label: key.into(),
            description: String::new(),
        })
        .collect();
        let mut e = Editor::default();
        e.replace(vec![MiddlewareItem {
            name: "test".into(),
            schema: Some(MiddlewareConfigSchema {
                name: "test".into(),
                fields,
            }),
            effective_config: Config::from([
                ("future".into(), json!(42)),
                ("deflate-level".into(), json!("3")),
            ]),
        }]);
        assert_eq!(e.fields.len(), 3);
        assert!(!e.dirty());
        assert!(e.fields[0].modified());
        e.fields[0].input = "10".into();
        assert!(e.config().is_none());
        e.fields[0].input = "5".into();
        e.fields[1].input = "  a  \n\n b".into();
        e.fields[2].input = "-42".into();
        e.enabled = false;
        let values = e.config().unwrap();
        assert_eq!(values["foo"], json!(["a", "b"]));
        assert_eq!(values["bar"], json!(-42));
        assert_eq!(values["deflate-level"], json!(5));
        assert_eq!(values["future"], json!(42));
        assert_eq!(values["enabled"], json!(false));
    }
}
