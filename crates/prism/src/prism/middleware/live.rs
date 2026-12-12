//! Runtime overrides and subscriptions. A publisher may wait for a guest.
//! The pipeline reads overrides while holding that same guest's mutex, so
//! no registry guard may survive a call into a session.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex, RwLock, Weak},
};

use serde_json::Value;

use super::{SessionHandle, WasmProtocolSession};

type Settings = HashMap<String, Value>;
type Subscriber = Weak<Mutex<WasmProtocolSession>>;

#[derive(Default)]
struct Registry {
    configs: HashMap<String, Settings>,
    subscribers: HashMap<String, Vec<Subscriber>>,
    writers: HashMap<String, Weak<Mutex<()>>>,
}

static LIVE: LazyLock<RwLock<Registry>> = LazyLock::new(Default::default);

// The runtime key folds ASCII case. File extension handling belongs to callers.
fn key(name: &str) -> String {
    name.trim().to_ascii_lowercase()
}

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
    let name = key(name);
    let writer = LIVE.write().unwrap().writer(&name);
    let _guard = writer.lock().unwrap();
    change(LiveConfig(&name))
}

pub(crate) struct LiveConfig<'a>(&'a str);

impl LiveConfig<'_> {
    pub(crate) fn set(&self, config: Settings) {
        let subscribers = {
            let mut registry = LIVE.write().unwrap();
            registry.configs.insert(self.0.to_owned(), config.clone());
            registry.subscribers(self.0)
        };
        deliver(subscribers, &config);
    }

    pub(crate) fn reset(&self) {
        LIVE.write().unwrap().configs.remove(self.0);
    }

    pub(crate) fn broadcast(&self, config: &Settings) {
        let subscribers = LIVE.write().unwrap().subscribers(self.0);
        deliver(subscribers, config);
    }
}

pub fn set_dynamic_middleware_config(name: &str, config: HashMap<String, Value>) {
    change_config(name, |live| live.set(config));
}

pub fn get_dynamic_middleware_config(name: &str) -> Option<HashMap<String, Value>> {
    LIVE.read().unwrap().configs.get(&key(name)).cloned()
}

pub fn reset_dynamic_middleware_config(name: &str) {
    change_config(name, |live| live.reset());
}

pub fn get_all_dynamic_middleware_configs() -> HashMap<String, HashMap<String, Value>> {
    LIVE.read().unwrap().configs.clone()
}

pub fn register_active_session(name: &str, session: &SessionHandle) {
    LIVE.write().unwrap().register(key(name), session);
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
        let name = key(name);
        let mut registry = LIVE.write().unwrap();
        let current = registry.configs.get(&name).cloned();
        registry.register(name, &handle);
        current
    };
    if let Some(config) = config {
        let _ = session.apply_config_map(&config);
    }
    drop(session);
    handle
}
