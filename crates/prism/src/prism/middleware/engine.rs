//! Lifetime of the Wasmtime clock and per-session resource limits.

use super::{HostEnv, MAX_WASM_MEMORY_BYTES, WASM_EPOCH_DEADLINE_TICKS, WASM_INVOCATION_FUEL};
use std::time::Duration;
use wasmtime::{Engine, Store, StoreLimits, StoreLimitsBuilder};

/// Create a Wasmtime Engine configured with fuel metering and epoch interruption.
pub fn create_wasm_engine() -> anyhow::Result<Engine> {
    let mut config = wasmtime::Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    let engine = Engine::new(&config)?;
    let weak = engine.weak();
    std::thread::Builder::new()
        .name("prism-wasm-epoch-ticker".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(50));
                // Never hold an engine across the sleep. The last store or
                // module can disappear during reload or a client restart.
                let Some(engine) = weak.upgrade() else { break };
                engine.increment_epoch();
            }
        })
        .ok();
    Ok(engine)
}

pub(super) fn limits() -> StoreLimits {
    StoreLimitsBuilder::new()
        .memory_size(MAX_WASM_MEMORY_BYTES)
        .instances(1)
        .memories(1)
        .build()
}

pub(super) fn reset_budget(store: &mut Store<HostEnv>) {
    let _ = store.set_fuel(WASM_INVOCATION_FUEL);
    store.set_epoch_deadline(WASM_EPOCH_DEADLINE_TICKS);
}
