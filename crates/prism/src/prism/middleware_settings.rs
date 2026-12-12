//! Middleware preferences for the local desktop and remote management adapters.

use std::collections::HashMap;

use serde_json::Value;
use wasmtime::Engine;

use super::{
    middleware::{self, MiddlewareConfigSchema, schema::MiddlewareItem},
    middleware_names::config_key,
    storage::StorageEngine,
};

type Values = HashMap<String, Value>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("{0}")]
    NotFound(String),
    #[error(transparent)]
    Invalid(#[from] anyhow::Error),
}

fn schema_for(
    engine: &Engine,
    key: &str,
    wat: &str,
) -> anyhow::Result<Option<MiddlewareConfigSchema>> {
    let (_, schema) = middleware::compile_module_from_wat(engine, key, wat.as_bytes())?;
    Ok(schema)
}

fn defaults(schema: &MiddlewareConfigSchema) -> Values {
    schema
        .fields
        .iter()
        .map(|f| (f.key.clone(), f.default_value.clone()))
        .collect()
}

fn effective_values(key: &str, schema: Option<&MiddlewareConfigSchema>) -> Values {
    let mut values = schema.map(defaults).unwrap_or_default();
    if let Some(overrides) = middleware::get_dynamic_middleware_config(key) {
        values.extend(overrides);
    }
    values
}

pub(crate) fn list() -> anyhow::Result<Vec<MiddlewareItem>> {
    let engine = Engine::default();
    middleware::DEFAULT_MIDDLEWARES
        .iter()
        .map(|&(name, wat)| {
            let schema = schema_for(&engine, name, wat)?;
            Ok(MiddlewareItem {
                name: name.into(),
                effective_config: effective_values(name, schema.as_ref()),
                schema,
            })
        })
        .collect()
}

fn builtin_wat(name: &str, key: &str) -> Result<&'static str, Error> {
    middleware::get_default_middleware_wat(key)
        .ok_or_else(|| Error::NotFound(format!("middleware '{name}' not found")))
}

fn lookup(name: &str) -> Result<(&str, Option<MiddlewareConfigSchema>), Error> {
    let key = config_key(name);
    let wat = builtin_wat(name, key)?;
    Ok((key, schema_for(&Engine::default(), key, wat)?))
}

pub(crate) fn schema(name: &str) -> Result<MiddlewareConfigSchema, Error> {
    let (_, schema) = lookup(name)?;
    schema.ok_or_else(|| Error::NotFound(format!("middleware '{name}' has no component schema")))
}

pub(crate) fn config(name: &str) -> Result<Values, Error> {
    let (key, schema) = lookup(name)?;
    Ok(effective_values(key, schema.as_ref()))
}

/// Desktop edits require a built-in. The two remote APIs can edit custom overrides.
pub(crate) struct Target<'a> {
    key: &'a str,
}

impl<'a> Target<'a> {
    pub(crate) fn named(name: &'a str) -> Self {
        Self {
            key: config_key(name),
        }
    }

    pub(crate) fn builtin(name: &'a str) -> Result<Self, Error> {
        let target = Self::named(name);
        builtin_wat(name, target.key)?;
        Ok(target)
    }

    pub(crate) fn save(
        self,
        storage: Option<&StorageEngine>,
        config: &Values,
    ) -> anyhow::Result<&'a str> {
        middleware::change_config(self.key, |live| {
            if let Some(store) = storage {
                store.save_middleware_config(self.key, config)?;
            }
            live.set(config);
            Ok(self.key)
        })
    }

    pub(crate) fn reset(self, storage: Option<&StorageEngine>) -> &'a str {
        middleware::change_config(self.key, |live| {
            if let Some(store) = storage {
                let _ = store.delete_middleware_config(self.key);
            }
            live.reset();
            if let Some(wat) = middleware::get_default_middleware_wat(self.key)
                && let Ok(Some(schema)) = schema_for(&Engine::default(), self.key, wat)
            {
                live.broadcast(&defaults(&schema));
            }
            self.key
        })
    }
}
