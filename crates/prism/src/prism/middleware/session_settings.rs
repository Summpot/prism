//! Optional component setters. Only settings and direction accept both
//! void and status-returning exports. Connection state requires void.

use std::collections::HashMap;

use serde_json::Value;
use wasmtime::WasmParams;

use super::{MAX_WASM_MEMORY_BYTES, MiddlewareError, WasmProtocolSession};

const STRING_OFFSET: usize = 131072;

impl WasmProtocolSession {
    /// `from_server = true` means the buffer is origin→client (clientbound).
    pub fn set_flow_direction(&mut self, from_server: bool) {
        self.reset_invocation_budget();
        self.store.data_mut().flow_from_server = from_server;
        self.call_setter("set_direction", (i32::from(from_server),));
    }

    pub fn update_config(&mut self, key: &str, val: &Value) -> Result<(), MiddlewareError> {
        self.reset_invocation_budget();
        self.apply_setting(key, val);
        Ok(())
    }

    pub fn apply_config_map(
        &mut self,
        config: &HashMap<String, Value>,
    ) -> Result<(), MiddlewareError> {
        // All fields in one update share an invocation budget.
        self.reset_invocation_budget();
        for (key, val) in config {
            self.apply_setting(key, val);
        }
        Ok(())
    }

    fn apply_setting(&mut self, key: &str, val: &Value) {
        let name = format!("set_{}", key.replace('-', "_"));
        match val {
            Value::Number(n) => {
                if let Some(value) = n.as_i64()
                    && !self.call_setter(&name, (value as i32,))
                {
                    self.call_setter(&name, (value,));
                }
            }
            Value::Bool(flag) => {
                self.call_setter(&name, (i32::from(*flag),));
            }
            Value::String(text) => {
                let needed = STRING_OFFSET.saturating_add(text.len());
                if needed > MAX_WASM_MEMORY_BYTES {
                    return;
                }
                let size = self.memory.data_size(&self.store);
                if needed > size {
                    let pages = (needed - size).div_ceil(65536);
                    let _ = self.memory.grow(&mut self.store, pages as u64);
                }
                if self
                    .memory
                    .write(&mut self.store, STRING_OFFSET, text.as_bytes())
                    .is_ok()
                {
                    self.call_setter(&name, (STRING_OFFSET as i32, text.len() as i32));
                }
            }
            _ => {}
        }
    }

    // A trap or an error status still counts as a matching signature. Only
    // a missing signature allows a numeric setting to try another width.
    fn call_setter<P: WasmParams + Copy>(&mut self, name: &str, args: P) -> bool {
        if let Ok(func) = self.get_typed_func::<P, ()>(name) {
            let _ = func.call(&mut self.store, args);
        } else if let Ok(func) = self.get_typed_func::<P, i32>(name) {
            let _ = func.call(&mut self.store, args);
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests;
