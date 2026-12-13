//! Runtime overrides and subscriptions. A publisher may wait for a guest.
//! The pipeline reads overrides while holding that same guest's mutex, so
//! no registry guard may survive a call into a session.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, RwLock, Weak},
};

use serde_json::Value;

use super::{SessionHandle, WasmProtocolSession};
use crate::prism::middleware_names::runtime_key;

type Settings = HashMap<String, Value>;
type Subscriber = Weak<Mutex<WasmProtocolSession>>;

#[derive(Default)]
struct Registry {
    configs: HashMap<String, Settings>,
    subscribers: HashMap<String, Vec<Subscriber>>,
    writers: HashMap<String, Weak<Mutex<()>>>,
}

static LIVE: LazyLock<RwLock<Registry>> = LazyLock::new(Default::default);

impl Registry {
    fn writer(&mut self, name: &str) -> Arc<Mutex<()>> {
        if let Some(writer) = self.writers.get(name).and_then(Weak::upgrade) {
            return writer;
        }
        // Do not retain locks for arbitrary names after the last waiter exits.
        self.writers.retain(|_, lock| lock.strong_count() > 0);
        let writer = Arc::default();
        self.writers
            .insert(name.to_owned(), Arc::downgrade(&writer));
        writer
    }

    fn subscribers(&mut self, name: &str) -> Vec<Subscriber> {
        let Some(list) = self.subscribers.get_mut(name) else {
            return Vec::new();
        };
        list.retain(|session| session.strong_count() > 0);
        list.clone()
    }

    fn register(&mut self, name: String, session: &SessionHandle) {
        let list = self.subscribers.entry(name).or_default();
        list.retain(|session| session.strong_count() > 0);
        list.push(Arc::downgrade(session));
    }
}

fn overrides_enabled(config: &Settings) -> bool {
    match config.get("enabled") {
        Some(Value::Bool(value)) => *value,
        Some(Value::String(value)) => !value.eq_ignore_ascii_case("false"),
        _ => true,
    }
}

/// Disabling a profile's overrides preserves them for editing. Existing
/// sessions return to the schema defaults, and new sessions use built-ins.
pub(crate) fn runtime_config(name: &str) -> Option<Settings> {
    get_dynamic_middleware_config(name).filter(overrides_enabled)
}

fn deliver(subscribers: Vec<Subscriber>, config: &Settings) {
    for subscriber in subscribers {
        if let Some(handle) = subscriber.upgrade()
            && let Ok(mut session) = handle.lock()
        {
            let _ = session.apply_config_map(config);
        }
    }
}

// Serialize writes and their synchronous delivery for one plugin. Readers,
// registration and unrelated plugins never acquire this writer mutex.
pub(crate) fn change_config<R>(name: &str, change: impl FnOnce(LiveConfig<'_>) -> R) -> R {
    let name = runtime_key(name);
    let writer = LIVE.write().unwrap().writer(&name);
    let _guard = writer.lock().unwrap();
    change(LiveConfig(&name))
}

pub(crate) struct LiveConfig<'a>(&'a str);

impl LiveConfig<'_> {
    pub(crate) fn set(&self, config: &Settings) {
        let subscribers = {
            let mut registry = LIVE.write().unwrap();
            registry.configs.insert(self.0.to_owned(), config.clone());
            registry.subscribers(self.0)
        };
        if overrides_enabled(config) {
            deliver(subscribers, config);
        } else {
            self.restore_defaults(subscribers);
        }
    }

    pub(crate) fn reset(&self) {
        let subscribers = {
            let mut registry = LIVE.write().unwrap();
            registry.configs.remove(self.0);
            registry.subscribers(self.0)
        };
        self.restore_defaults(subscribers);
    }

    fn restore_defaults(&self, subscribers: Vec<Subscriber>) {
        if !subscribers.is_empty()
            && let Ok(schemas) = super::schema::builtins()
            && let Some((_, Some(schema))) = schemas.iter().find(|(name, _)| name == self.0)
        {
            deliver(subscribers, &schema.defaults());
        }
    }

    pub(crate) fn broadcast(&self, config: &Settings) {
        let subscribers = LIVE.write().unwrap().subscribers(self.0);
        deliver(subscribers, config);
    }
}

pub fn set_dynamic_middleware_config(name: &str, config: HashMap<String, Value>) {
    change_config(name, |live| live.set(&config));
}

pub fn get_dynamic_middleware_config(name: &str) -> Option<HashMap<String, Value>> {
    LIVE.read()
        .unwrap()
        .configs
        .get(&runtime_key(name))
        .cloned()
}

pub fn reset_dynamic_middleware_config(name: &str) {
    change_config(name, |live| live.reset());
}

pub fn get_all_dynamic_middleware_configs() -> HashMap<String, HashMap<String, Value>> {
    LIVE.read().unwrap().configs.clone()
}

pub fn register_active_session(name: &str, session: &SessionHandle) {
    LIVE.write().unwrap().register(runtime_key(name), session);
}

pub fn broadcast_session_config_update(name: &str, config: &HashMap<String, Value>) {
    change_config(name, |live| live.broadcast(config));
}

// Subscribe and take the initial snapshot together. A concurrent change either
// appears in that snapshot or delivers to the newly registered guest afterward.
pub(super) fn shared_session(name: &str, session: WasmProtocolSession) -> SessionHandle {
    let handle = Arc::new(Mutex::new(session));
    let mut session = handle.lock().unwrap();
    let config = {
        let name = runtime_key(name);
        let mut registry = LIVE.write().unwrap();
        let current = registry.configs.get(&name).cloned();
        registry.register(name, &handle);
        current
    };
    if let Some(config) = config.filter(overrides_enabled) {
        let _ = session.apply_config_map(&config);
    }
    drop(session);
    handle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prism::{middleware_settings::Target, storage::StorageEngine};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn disabled_values_are_preserved_but_not_used_for_sessions() {
        let name = "runtime-config-test";
        let mut saved = HashMap::new();
        saved.insert("enabled".into(), serde_json::json!("false"));
        saved.insert("level".into(), serde_json::json!(2));
        set_dynamic_middleware_config(name, saved.clone());
        assert_eq!(get_dynamic_middleware_config(name), Some(saved.clone()));
        assert_eq!(runtime_config(name), None);
        saved.insert("enabled".into(), serde_json::json!(true));
        set_dynamic_middleware_config(name, saved.clone());
        assert_eq!(runtime_config(name), Some(saved));
        reset_dynamic_middleware_config(name);
        assert_eq!(runtime_config(name), None);
    }

    #[test]
    fn persistence_and_publication_follow_the_same_named_writer() {
        const NAME: &str = "ordered-config-test";
        let root = tempfile::tempdir().unwrap();
        let store = StorageEngine::open(&root.path().join("settings.redb")).unwrap();
        let values = Settings::from([("value".into(), serde_json::json!(11))]);

        for reset in [false, true] {
            let before = get_dynamic_middleware_config(NAME);
            let during = thread::scope(|threads| {
                let (pending, persisted) = change_config(NAME, |_| {
                    let pending = threads.spawn(|| {
                        let target = Target::remote("Ordered-Config-Test.wat");
                        if reset {
                            target.reset(Some(&store)).unwrap();
                        } else {
                            target.save(Some(&store), &values).unwrap();
                        }
                    });
                    // Observe the queued writer without relying on any sleeps.
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while LIVE.read().unwrap().writers[NAME].strong_count() < 2 {
                        assert!(Instant::now() < deadline, "second writer never queued");
                        thread::yield_now();
                    }
                    (pending, store.load_middleware_config(NAME).unwrap())
                });
                pending.join().unwrap();
                persisted
            });
            assert_eq!(during, before);
            let expected = (!reset).then(|| values.clone());
            assert_eq!(store.load_middleware_config(NAME).unwrap(), expected);
            assert_eq!(get_dynamic_middleware_config(NAME), expected);
        }
    }
}
