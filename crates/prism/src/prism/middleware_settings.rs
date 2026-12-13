//! Middleware preferences for the local desktop and remote management adapters.

use std::collections::HashMap;

use serde_json::Value;

use super::{
    middleware::{self, MiddlewareConfigSchema, schema::MiddlewareItem},
    middleware_names::config_key,
    storage::StorageEngine,
};

type Values = HashMap<String, Value>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    NotFound(String),
    #[error(transparent)]
    Invalid(#[from] anyhow::Error),
}

fn effective_values(key: &str, schema: Option<&MiddlewareConfigSchema>) -> Values {
    let mut values = schema
        .map(MiddlewareConfigSchema::defaults)
        .unwrap_or_default();
    if let Some(overrides) = middleware::get_dynamic_middleware_config(key) {
        values.extend(overrides);
    }
    values
}

pub fn list() -> anyhow::Result<Vec<MiddlewareItem>> {
    Ok(middleware::schema::builtins()?
        .iter()
        .map(|(name, schema)| MiddlewareItem {
            name: name.clone(),
            effective_config: effective_values(name, schema.as_ref()),
            schema: schema.clone(),
        })
        .collect())
}

/// Restore persisted overrides before creating any middleware sessions.
pub fn restore(storage: &StorageEngine) -> anyhow::Result<()> {
    for (name, values) in storage.load_all_middleware_configs()? {
        middleware::set_dynamic_middleware_config(&name, values);
    }
    Ok(())
}

fn builtin_schema(name: &str, key: &str) -> Result<Option<&'static MiddlewareConfigSchema>, Error> {
    let (_, schema) = middleware::schema::builtins()?
        .iter()
        .find(|(builtin, _)| builtin == config_key(key))
        .ok_or_else(|| Error::NotFound(format!("middleware '{name}' not found")))?;
    Ok(schema.as_ref())
}

pub(crate) fn schema(name: &str) -> Result<MiddlewareConfigSchema, Error> {
    let key = config_key(name);
    let mut schema = builtin_schema(name, key)?
        .cloned()
        .ok_or_else(|| Error::NotFound(format!("middleware '{name}' has no component schema")))?;
    schema.name = key.to_string();
    Ok(schema)
}

pub(crate) fn config(name: &str) -> Result<Values, Error> {
    let key = config_key(name);
    Ok(effective_values(key, builtin_schema(name, key)?))
}

enum Origin {
    Desktop,
    Remote,
}

/// Desktop edits require a built-in. The two remote APIs can edit custom overrides.
pub struct Target<'a> {
    key: &'a str,
    origin: Origin,
}

impl<'a> Target<'a> {
    pub(crate) fn remote(name: &'a str) -> Self {
        Self {
            key: config_key(name),
            origin: Origin::Remote,
        }
    }

    pub fn builtin(name: &'a str) -> Result<Self, Error> {
        let key = config_key(name);
        builtin_schema(name, key)?;
        Ok(Self {
            key,
            origin: Origin::Desktop,
        })
    }

    pub fn save(self, storage: Option<&StorageEngine>, config: &Values) -> anyhow::Result<&'a str> {
        middleware::change_config(self.key, |live| {
            if let Some(store) = storage {
                store.save_middleware_config(self.key, config)?;
            }
            live.set(config);
            Ok(self.key)
        })
    }

    pub fn reset(self, storage: Option<&StorageEngine>) -> anyhow::Result<&'a str> {
        middleware::change_config(self.key, |live| {
            if let Some(store) = storage
                && let Err(error) = store.delete_middleware_config(self.key)
            {
                // HTTP and v1 acknowledge a live reset even if an old override
                // will return on restart. Local edits must report a failed write.
                match self.origin {
                    Origin::Desktop => return Err(error),
                    Origin::Remote => tracing::warn!(%error, "Could not persist middleware reset"),
                }
            }
            live.reset();
            Ok(self.key)
        })
    }
}
