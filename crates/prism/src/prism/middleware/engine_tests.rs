use super::{HostEnv, WASM_INVOCATION_FUEL, WasmProtocolSession, create_wasm_engine};
use std::time::{Duration, Instant};
use wasmtime::{Instance, Module, ResourceLimiter, Store, StoreLimitsBuilder, Trap};

#[test]
fn a_live_session_still_receives_epoch_interrupts_and_resets_fuel() {
    let mut session = WasmProtocolSession::from_wat(
        r#"(module (memory (export "memory") 1) (func (export "check")))"#,
    )
    .unwrap();
    let check = session.get_typed_func::<(), ()>("check").unwrap();
    session.store_mut().set_epoch_deadline(1);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match check.call(session.store_mut(), ()) {
            Ok(()) => {
                assert!(
                    Instant::now() < deadline,
                    "engine did not advance the epoch"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                assert_eq!(err.downcast_ref::<Trap>(), Some(&Trap::Interrupt));
                break;
            }
        }
    }
    session.store_mut().set_fuel(0).unwrap();
    session.reset_invocation_budget();
    assert_eq!(session.store().get_fuel().unwrap(), WASM_INVOCATION_FUEL);
    check.call(session.store_mut(), ()).unwrap();
}

#[test]
fn cloned_and_default_hosts_enforce_the_same_memory_budget() {
    let engine = create_wasm_engine().unwrap();
    let custom = HostEnv {
        limits: StoreLimitsBuilder::new().build(),
        ..HostEnv::default()
    };
    let guest = Module::new(&engine, r#"(module (memory (export "memory") 1))"#).unwrap();
    let second = Module::new(&engine, "(module)").unwrap();
    for env in [HostEnv::default(), custom.clone()] {
        assert_eq!(env.limits.memories(), 1);
        assert_eq!(env.limits.instances(), 1);
        let mut store = Store::new(&engine, env);
        store.limiter(|env| &mut env.limits);
        let instance = Instance::new(&mut store, &guest, &[]).unwrap();
        let memory = instance.get_memory(&mut store, "memory").unwrap();
        // A single memory, maximum 32 MiB. Reject growth without allocating it.
        assert!(memory.grow(&mut store, 512).is_err());
        assert_eq!(memory.grow(&mut store, 1).unwrap(), 1);
        assert!(Instance::new(&mut store, &second, &[]).is_err());
    }
}

#[test]
fn epoch_ticker_does_not_keep_an_unused_engine_alive() {
    let engine = create_wasm_engine().unwrap();
    let weak = engine.weak();
    let other = engine.clone();
    drop(engine);
    assert!(weak.upgrade().is_some());
    drop(other);

    // The ticker may still own a short-lived handle while advancing an epoch.
    let deadline = Instant::now() + Duration::from_secs(2);
    while weak.upgrade().is_some() {
        assert!(
            Instant::now() < deadline,
            "ticker retained the last engine handle"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
