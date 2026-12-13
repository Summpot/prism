//! Discovery is an optional ABI. The address list and text template use
//! the same export signature, but only the former has an empty-list result.

use super::{MiddlewareError, WasmProtocolSession, get_default_middleware_wat};

/// Render discovery payload string from template with placeholder substitutions.
pub fn render_payload(template: &str, motd_prefix: &str, service_name: &str, port: u16) -> String {
    template
        .replace("{motd_prefix}", motd_prefix)
        .replace("{prefix}", motd_prefix)
        .replace("{service_name}", service_name)
        .replace("{name}", service_name)
        .replace("{service}", service_name)
        .replace("{port}", &port.to_string())
}

fn split_targets(text: &str) -> Vec<String> {
    text.split([',', '\n', ';'])
        .map(str::trim)
        .filter(|target| !target.is_empty())
        .map(str::to_owned)
        .collect()
}

impl WasmProtocolSession {
    /// Query discovery targets, preserving the distinction between no export
    /// and an explicit empty list.
    pub fn discovery_targets(&mut self) -> Result<Option<Vec<String>>, MiddlewareError> {
        Ok(self
            .discovery_text("discovery_targets")?
            .map(|text| split_targets(&text)))
    }

    /// Query the raw discovery template without trimming or expanding it.
    pub fn discovery_template(&mut self) -> Result<Option<String>, MiddlewareError> {
        Ok(self
            .discovery_text("discovery_template")?
            .filter(|text| !text.is_empty()))
    }

    fn discovery_text(&mut self, export: &str) -> Result<Option<String>, MiddlewareError> {
        let Ok(func) = self.get_typed_func::<(i32, i32), i32>(export) else {
            return Ok(None);
        };
        let ptr = 65536;
        let len = func
            .call(&mut self.store, (ptr, 1024))
            .map_err(|e| MiddlewareError::Fatal(format!("wasm {export} call failed: {e}")))?;
        if len <= 0 {
            return Ok(Some(String::new()));
        }
        let bytes = self.discovery_output(ptr as usize, len as usize, export)?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|e| MiddlewareError::Fatal(format!("invalid utf-8 {export}: {e}")))
    }

    // Check the range in the guest's bounded memory before copying the result.
    fn discovery_output(
        &self,
        offset: usize,
        len: usize,
        label: &str,
    ) -> Result<Vec<u8>, MiddlewareError> {
        self.memory
            .data(&self.store)
            .get(offset..)
            .and_then(|tail| tail.get(..len))
            .map(<[u8]>::to_vec)
            .ok_or_else(|| {
                MiddlewareError::Fatal(format!(
                    "wasm read {label} failed: out of bounds memory access"
                ))
            })
    }

    /// Generates discovery payload using the WASM module's `build_discovery_payload` export.
    pub fn build_discovery_payload(
        &mut self,
        name: &str,
        port: u16,
        prefix: &str,
    ) -> Result<Option<Vec<u8>>, MiddlewareError> {
        let func = match self
            .instance
            .get_typed_func::<(i32, i32, i32, i32, i32, i32, i32), i32>(
                &mut self.store,
                "build_discovery_payload",
            ) {
            Ok(f) => f,
            Err(_) => return Ok(None),
        };

        let name_bytes = name.as_bytes();
        let prefix_bytes = prefix.as_bytes();

        let name_ptr = 0i32;
        let name_len = name_bytes.len() as i32;
        let prefix_ptr = name_len;
        let prefix_len = prefix_bytes.len() as i32;

        let out_ptr = 4096i32;
        let out_max_len = 8192i32;

        if !name_bytes.is_empty() {
            self.memory
                .write(&mut self.store, name_ptr as usize, name_bytes)
                .map_err(|e| MiddlewareError::Fatal(format!("wasm write name failed: {e}")))?;
        }
        if !prefix_bytes.is_empty() {
            self.memory
                .write(&mut self.store, prefix_ptr as usize, prefix_bytes)
                .map_err(|e| MiddlewareError::Fatal(format!("wasm write prefix failed: {e}")))?;
        }

        let res = func
            .call(
                &mut self.store,
                (
                    name_ptr,
                    name_len,
                    port as i32,
                    prefix_ptr,
                    prefix_len,
                    out_ptr,
                    out_max_len,
                ),
            )
            .map_err(|e| {
                MiddlewareError::Fatal(format!("wasm build_discovery_payload call failed: {e}"))
            })?;

        if res < 0 {
            return Err(MiddlewareError::Fatal(
                "wasm build_discovery_payload returned error".into(),
            ));
        }

        Ok(Some(self.discovery_output(
            out_ptr as usize,
            res as usize,
            "discovery payload",
        )?))
    }
}

fn default_session() -> Option<WasmProtocolSession> {
    WasmProtocolSession::from_wat(get_default_middleware_wat("minecraft")?).ok()
}

/// Queries discovery target addresses from the default protocol driver ("minecraft").
pub fn get_default_discovery_targets() -> Vec<String> {
    if let Some(config) = super::runtime_config("minecraft")
        && let Some(targets) = config.get("discovery-targets").and_then(|v| v.as_str())
    {
        return split_targets(targets);
    }
    default_session()
        .and_then(|mut session| session.discovery_targets().ok().flatten())
        .unwrap_or_default()
}

/// Builds discovery payload using the default protocol driver ("minecraft").
pub fn build_default_discovery_payload(name: &str, port: u16, prefix: &str) -> Option<String> {
    if let Some(config) = super::runtime_config("minecraft")
        && let Some(template) = config.get("motd-template").and_then(|v| v.as_str())
    {
        return Some(render_payload(template, prefix, name, port));
    }
    let bytes = default_session()?
        .build_discovery_payload(name, port, prefix)
        .ok()??;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests;
