//! Name rules shared by middleware consumers without depending on a Wasm engine.
//! Strict configuration references (no extensions) belong to config.

/// Persisted overrides and live subscriptions must address the same entry.
/// A literal extension and hyphens are significant here.
pub(crate) fn runtime_key(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

/// Legacy file lookups can refer to a bare module or a .wat file.
/// Blank input is optional in a stream and an error for an explicit lookup.
pub(crate) fn local_name(name: &str) -> anyhow::Result<Option<&str>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        anyhow::bail!("invalid middleware name: {name}");
    }
    Ok(Some(name))
}

pub(crate) fn wat_stem(name: &str) -> &str {
    name.strip_suffix(".wat").unwrap_or(name)
}

/// Management and built-in lookups strip the exact suffix before trimming.
pub(crate) fn config_key(name: &str) -> &str {
    wat_stem(name).trim()
}
