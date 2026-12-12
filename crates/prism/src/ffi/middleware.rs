use super::{MiddlewareConfigField, MiddlewareConfigSchema, MiddlewareItem, value_string};
use crate::prism::middleware::{ConfigFieldSchema, ConfigFieldType, schema};

impl MiddlewareItem {
    pub(super) fn from_native(item: schema::MiddlewareItem) -> Self {
        Self {
            name: item.name,
            schema: item.schema.map(|schema| MiddlewareConfigSchema {
                fields: schema
                    .fields
                    .into_iter()
                    .map(MiddlewareConfigField::from_native)
                    .collect(),
            }),
            effective_config: item
                .effective_config
                .into_iter()
                .map(|(k, v)| (k, value_string(v)))
                .collect(),
        }
    }
}

impl MiddlewareConfigField {
    fn from_native(field: ConfigFieldSchema) -> Self {
        let field_type = match field.field_type {
            ConfigFieldType::U8 => "u8".into(),
            ConfigFieldType::U16 => "u16".into(),
            ConfigFieldType::U32 => "u32".into(),
            ConfigFieldType::I32 => "i32".into(),
            ConfigFieldType::I64 => "i64".into(),
            ConfigFieldType::Bool => "bool".into(),
            ConfigFieldType::String => "string".into(),
            ConfigFieldType::ListString => "list_string".into(),
            ConfigFieldType::Unsupported(name) => format!("unsupported:{name}"),
        };
        Self {
            key: field.key,
            label: field.label,
            field_type,
            default_value: value_string(field.default_value),
            description: field.description,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_field_types_match_the_json_schema_and_unknown_types_stay_tagged() {
        use ConfigFieldType::*;
        for kind in [
            U8,
            U16,
            U32,
            I32,
            I64,
            Bool,
            String,
            ListString,
            Unsupported("opaque".into()),
        ] {
            let expected = match &kind {
                Unsupported(_) => "unsupported:opaque".to_owned(),
                _ => serde_json::to_value(&kind)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned(),
            };
            let projected = MiddlewareConfigField::from_native(ConfigFieldSchema {
                key: "example".into(),
                label: "Example".into(),
                description: Default::default(),
                default_value: serde_json::json!(["value"]),
                field_type: kind,
            });
            assert_eq!(projected.field_type, expected);
            assert_eq!(projected.default_value, r#"["value"]"#);
        }
    }
}
