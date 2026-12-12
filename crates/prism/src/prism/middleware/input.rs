//! Input areas in a protocol session's exported memory.

use super::{MAX_WASM_MEMORY_BYTES, MiddlewareError, WASM_INPUT_OFFSET, WasmProtocolSession};

const PAGE: usize = 64 * 1024;

pub(super) enum Input {
    ModuleData,
    SessionData,
    Setting,
    Poll,
}

impl WasmProtocolSession {
    /// Grow within the store limit, then copy and return the guest ABI arguments.
    /// A guest or the opposite direction may reuse the area between polls.
    pub(super) fn write_input(
        &mut self,
        area: Input,
        bytes: &[u8],
    ) -> Result<(i32, i32), MiddlewareError> {
        let len = bytes.len();
        let (offset, needed, label) = match area {
            Input::ModuleData => (0, len.max(4 * PAGE), "set_data"),
            Input::SessionData => (
                WASM_INPUT_OFFSET,
                len.saturating_add(WASM_INPUT_OFFSET + 64),
                "set_session_data",
            ),
            Input::Setting => (2 * PAGE, len.saturating_add(2 * PAGE), "setting"),
            Input::Poll => (
                WASM_INPUT_OFFSET,
                len.saturating_add(WASM_INPUT_OFFSET + PAGE),
                "buf",
            ),
        };
        if needed > MAX_WASM_MEMORY_BYTES {
            return Err(MiddlewareError::Fatal(match area {
                Input::Poll => format!(
                    "wasm memory limit exceeded: needed {needed} bytes > {MAX_WASM_MEMORY_BYTES}"
                ),
                _ => "wasm memory limit exceeded".into(),
            }));
        }
        let size = self.memory.data_size(&self.store);
        if needed > size {
            let pages = (needed - size).div_ceil(PAGE);
            self.memory
                .grow(&mut self.store, pages as u64)
                .map_err(|e| MiddlewareError::Fatal(format!("wasm memory grow failed: {e}")))?;
        }
        self.memory
            .write(&mut self.store, offset, bytes)
            .map_err(|e| MiddlewareError::Fatal(format!("wasm write {label} failed: {e}")))?;
        Ok((offset as i32, len as i32))
    }

    pub fn set_session_data(&mut self, data: &[u8]) -> Result<i32, MiddlewareError> {
        self.reset_invocation_budget();
        let Ok(func) = self.get_typed_func::<(i32, i32), i32>("set_session_data") else {
            return Ok(-1);
        };
        let args = self.write_input(Input::SessionData, data)?;
        func.call(&mut self.store, args).map_err(|e| {
            MiddlewareError::Fatal(format!("wasm set_session_data call failed: {e:#}"))
        })
    }

    pub fn set_data(&mut self, data: &[u8]) -> Result<i32, MiddlewareError> {
        self.reset_invocation_budget();
        let Some(func) = self.set_data_fn.clone() else {
            return Err(MiddlewareError::Fatal(
                "wasm module missing 'set_data' export".into(),
            ));
        };
        let args = self.write_input(Input::ModuleData, data)?;
        func.call(&mut self.store, args)
            .map_err(|e| MiddlewareError::Fatal(format!("wasm set_data call failed: {e:#}")))
    }
}
