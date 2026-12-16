//! A single owner sequences start/stop and database writes. Network and WASM
//! work runs independently, returning tagged results to the UI thread. No
//! permanent timer runs in an idle or hidden desktop.
use std::{
    path::PathBuf,
    sync::{Arc, mpsc as sync},
    time::{Duration, Instant},
};

use crate::{
    admin_api::{self, Purpose, Reply, Request},
    integration,
    links::{self, Invalid},
    preferences::Preferences,
    profiles::Profiles,
};
use cpui::{Bitmap, Waker};
use prism_native::prism::{
    config::{TunnelClientConfig, YggdrasilConfig},
    control::{ControlRpcError, MiddlewareItem},
    logging,
    middleware_settings::{self, Target},
    storage::{ClientCumulativeStats, ClientProfile, StorageEngine},
    tunnel::{
        client::{Client, ClientStatusSnapshot},
        optimizer::OptimizerStatsSnapshot,
        transport::yggdrasil::{self, YggdrasilNetwork},
    },
    updater::{self, ManifestPlatform, UpdateCheckResponse},
};
use tokio::{
    runtime::Runtime,
    sync::{mpsc, watch},
    task::JoinHandle,
};

pub type Config = std::collections::HashMap<String, serde_json::Value>;

pub enum LocalEdit {
    Load,
    Apply(String, Config),
    Reset(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ping {
    Pending,
    Ok(u128),
    Timeout,
    Failed,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Observe {
    #[default]
    None,
    Traffic,
    Logs,
}

pub enum Command {
    Save(Profiles),
    Preferences(Preferences),
    Start(u64, Box<TunnelClientConfig>),
    Stop,
    Remote {
        run: u64,
        ticket: u64,
        request: Request,
    },
    Local(LocalEdit),
    ResetStats,
    ClearLogs,
    Export(PathBuf, String),
    Import(PathBuf),
    Ping(String, String, String),
    Avatar(String),
    Browser(String),
    Register,
    Autostart(bool, bool),
    Check(u64, String),
    Install(ManifestPlatform, String),
    FinishUpdate(updater::PreparedUpdate),
}

pub enum Event {
    SaveFailed,
    Stopped(u64, Option<String>),
    Status(u64, Instant, Box<ClientStatusSnapshot>),
    Totals(ClientCumulativeStats),
    Remote {
        ticket: u64,
        purpose: Purpose,
        result: admin_api::Result<Reply>,
    },
    Local {
        changed: bool,
        result: Result<Vec<MiddlewareItem>, String>,
    },
    Logs(Vec<logging::LogEntry>),
    Imported(Result<Vec<ClientProfile>, Invalid>),
    Exported(bool),
    Ping(String, String, Ping),
    Avatar(String, Bitmap),
    BrowserFailed,
    Registered {
        ok: bool,
        autostart: bool,
    },
    Autostart(bool, bool, bool),
    Checked(
        u64,
        Result<(UpdateCheckResponse, Option<ManifestPlatform>), String>,
    ),
    Prepared(updater::PreparedUpdate),
    InstallFailed(String),
}

#[derive(Clone)]
struct Port {
    sender: sync::Sender<Event>,
    wake: Waker,
}

impl Port {
    fn send(&self, event: Event) {
        if self.sender.send(event).is_ok() {
            self.wake.wake();
        }
    }
}

pub struct Bridge {
    runtime: Runtime,
    actor: Option<JoinHandle<()>>,
    tx: Option<mpsc::UnboundedSender<Command>>,
    inbox: sync::Receiver<Event>,
    observing: watch::Sender<Observe>,
    deadline: watch::Sender<Option<Instant>>,
}

impl Bridge {
    pub fn new(
        wake: Waker,
        storage: Option<Arc<StorageEngine>>,
        prefs: PathBuf,
    ) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .thread_name("prism-desktop")
            .enable_all()
            .build()?;
        let (sender, inbox) = sync::channel();
        let port = Port { sender, wake };
        let (tx, rx) = mpsc::unbounded_channel();
        let (observing, view) = watch::channel(Observe::None);
        let (deadline, timer) = watch::channel(None);
        runtime.spawn(alarm(timer, port.wake.clone()));
        runtime.spawn(watch_logs(view.clone(), port.clone()));
        let actor = runtime.spawn(run(rx, port, storage, prefs, view));
        Ok(Self {
            runtime,
            actor: Some(actor),
            tx: Some(tx),
            inbox,
            observing,
            deadline,
        })
    }

    pub fn submit(&self, cmd: Command) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.inbox.try_iter()
    }

    pub fn schedule(&self, view: Observe, at: Option<Instant>) {
        if *self.observing.borrow() != view {
            self.observing.send_replace(view);
        }
        if *self.deadline.borrow() != at {
            self.deadline.send_replace(at);
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // Drain accepted saves before closing redb. Dropping a Tokio runtime
        // alone would cancel the final write and leave the listeners running.
        self.tx.take();
        if let Some(actor) = self.actor.take() {
            let _ = self.runtime.block_on(actor);
        }
    }
}

async fn alarm(mut timer: watch::Receiver<Option<Instant>>, wake: Waker) {
    loop {
        let at = *timer.borrow_and_update();
        if let Some(at) = at {
            tokio::select! {
                _=tokio::time::sleep_until(at.into())=>wake.wake(),
                res=timer.changed()=>{if res.is_err(){break;}continue;}
            }
        }
        if timer.changed().await.is_err() {
            break;
        }
    }
}

async fn watch_logs(mut view: watch::Receiver<Observe>, port: Port) {
    loop {
        if *view.borrow_and_update() != Observe::Logs {
            if view.changed().await.is_err() {
                break;
            }
            continue;
        }
        let mut updates = logging::subscribe_logs();
        loop {
            updates.borrow_and_update();
            port.send(Event::Logs(logging::get_recent_logs(1000)));
            tokio::select! {
                res=view.changed()=>{if res.is_err(){return;}break;}
                _=updates.changed()=>tokio::time::sleep(Duration::from_millis(80)).await,
            }
        }
    }
}

/// The backend actor serializes node startup. Probes and the active connection
/// share a node. When the last user exits its peers and listeners stop too.
#[derive(Default)]
struct Networks {
    yggdrasil: std::sync::Weak<YggdrasilNetwork>,
}

impl Networks {
    async fn for_target(
        &mut self,
        prefs: &std::path::Path,
        addr: &str,
        transport: &str,
    ) -> anyhow::Result<Option<Arc<YggdrasilNetwork>>> {
        if yggdrasil::target(addr, transport)?.is_none() {
            return Ok(None);
        }
        if let Some(node) = self.yggdrasil.upgrade() {
            return Ok(Some(node));
        }
        let path = prefs.with_file_name("yggdrasil.toml");
        let data = tokio::fs::read_to_string(&path)
            .await
            .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
        // TOML errors may include the input line, including a peer's password.
        let settings: YggdrasilConfig = toml::from_str(&data)
            .map_err(|_| anyhow::anyhow!("Invalid Yggdrasil settings in {}", path.display()))?;
        let node = YggdrasilNetwork::start(
            &settings,
            path.parent().unwrap_or(std::path::Path::new(".")),
        )
        .await?;
        self.yggdrasil = Arc::downgrade(&node);
        Ok(Some(node))
    }
}

struct Connection {
    id: u64,
    client: Arc<Client>,
    shutdown: watch::Sender<bool>,
    job: JoinHandle<bool>,
}

impl Connection {
    fn start(
        id: u64,
        config: TunnelClientConfig,
        network: Option<Arc<YggdrasilNetwork>>,
        mut view: watch::Receiver<Observe>,
        port: Port,
    ) -> anyhow::Result<Self> {
        let client = Arc::new(Client::new_with_network(config, network)?);
        let (shutdown, rx) = watch::channel(false);
        let active = client.clone();
        let job = tokio::spawn(async move {
            let mut changed = active.subscribe_status();
            // Keep driving the tunnel while taking snapshots. A read lock in
            // status() can otherwise suspend the same future holding its write lock.
            let runner = active.clone();
            let mut run = tokio::spawn(async move { runner.run(rx).await });
            let mut connected = false;
            let result = loop {
                let sample = *view.borrow_and_update() == Observe::Traffic;
                changed.borrow_and_update();
                let mut snapshot = active.status().await;
                let live = snapshot.state == "connected";
                // The native API keeps its last catalog while reconnecting. Those
                // service aliases are closed and cannot be offered for copying.
                if !live {
                    snapshot.known_services.clear();
                }
                connected |= live;
                port.send(Event::Status(id, Instant::now(), Box::new(snapshot)));
                tokio::select! {
                    result=&mut run=>break result,
                    _=changed.changed()=>{},
                    _=view.changed()=>{},
                    _=tokio::time::sleep(Duration::from_secs(1)), if live && sample=>{},
                }
            };
            let result = result.map_err(anyhow::Error::from).and_then(|r| r);
            port.send(Event::Stopped(id, result.err().map(|err| err.to_string())));
            connected
        });
        Ok(Self {
            id,
            client,
            shutdown,
            job,
        })
    }

    async fn stop(self) -> Option<OptimizerStatsSnapshot> {
        self.shutdown.send_replace(true);
        let connected = self.job.await.unwrap_or(false);
        let stats = self.client.optimizer_stats().snapshot();
        (connected || stats.raw_bytes > 0 || stats.wire_bytes > 0).then_some(stats)
    }
}

async fn stop(active: &mut Option<Connection>, db: Option<&StorageEngine>, port: &Port) {
    if let Some(conn) = active.take()
        && let Some(stats) = conn.stop().await
        && let Some(db) = db
    {
        match db.record_session_stats(&stats) {
            Ok(totals) => port.send(Event::Totals(totals)),
            Err(_) => port.send(Event::SaveFailed),
        }
    }
}

fn local(edit: LocalEdit, db: Option<&StorageEngine>) -> anyhow::Result<Vec<MiddlewareItem>> {
    match edit {
        LocalEdit::Load => {}
        LocalEdit::Apply(name, values) => {
            Target::builtin(&name)?.save(db, &values)?;
        }
        LocalEdit::Reset(name) => {
            Target::builtin(&name)?.reset(db)?;
        }
    }
    middleware_settings::list()
}

async fn ping(addr: &str, network: Option<Arc<YggdrasilNetwork>>) -> Ping {
    let Ok((host, port)) = links::endpoint(addr) else {
        return Ping::Failed;
    };
    let start = Instant::now();
    // A cold overlay probe may also need to discover the destination's route.
    let limit = Duration::from_secs(if network.is_some() { 10 } else { 3 });
    let probe = async {
        if let Some(network) = network {
            network.probe(addr.parse()?).await?;
        } else {
            tokio::net::TcpStream::connect((host.as_str(), port.unwrap_or(7000))).await?;
        }
        anyhow::Ok(())
    };
    match tokio::time::timeout(limit, probe).await {
        Ok(Ok(_)) => Ping::Ok(start.elapsed().as_millis().max(1)),
        Ok(Err(_)) => Ping::Failed,
        Err(_) => Ping::Timeout,
    }
}

async fn read_import(path: PathBuf) -> Result<Vec<ClientProfile>, Invalid> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| Invalid::File)?;
    if !file
        .metadata()
        .await
        .is_ok_and(|m| m.is_file() && m.len() <= links::MAX_IMPORT as u64)
    {
        return Err(Invalid::File);
    }
    let mut text = String::new();
    file.take(links::MAX_IMPORT as u64 + 1)
        .read_to_string(&mut text)
        .await
        .map_err(|_| Invalid::File)?;
    links::import(&text)
}

async fn avatar(http: &reqwest::Client, url: &str) -> Option<Bitmap> {
    const LIMIT: usize = 2 * 1024 * 1024;
    let mut url = url::Url::parse(url).ok()?;
    if url.scheme() != "https" || url.host_str() != Some("avatars.githubusercontent.com") {
        return None;
    }
    url.query_pairs_mut().append_pair("s", "96");
    let mut response = http
        .get(url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if buf.len() + chunk.len() > LIMIT {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    Bitmap::from_png(&buf)
        .or_else(|_| Bitmap::from_jpeg(&buf))
        .or_else(|_| Bitmap::from_webp(&buf))
        .ok()
}

async fn run(
    mut rx: mpsc::UnboundedReceiver<Command>,
    out: Port,
    db: Option<Arc<StorageEngine>>,
    prefs: PathBuf,
    view: watch::Receiver<Observe>,
) {
    let mut active: Option<Connection> = None;
    let mut networks = Networks::default();
    let http = reqwest::Client::new();
    while let Some(command) = rx.recv().await {
        let port = out.clone();
        match command {
            Command::Start(id, config) => {
                let network = networks
                    .for_target(&prefs, &config.server_addr, &config.transport)
                    .await;
                stop(&mut active, db.as_deref(), &port).await;
                match network
                    .and_then(|net| Connection::start(id, *config, net, view.clone(), port.clone()))
                {
                    Ok(conn) => active = Some(conn),
                    Err(err) => port.send(Event::Stopped(id, Some(err.to_string()))),
                }
            }
            Command::Stop => stop(&mut active, db.as_deref(), &port).await,
            Command::Save(profiles) => {
                if let Some(db) = db.as_ref()
                    && db
                        .save_client_state(&profiles.items, &profiles.settings)
                        .is_err()
                {
                    port.send(Event::SaveFailed);
                }
            }
            Command::Preferences(settings) => {
                if settings.save(&prefs).is_err() {
                    port.send(Event::SaveFailed);
                }
            }
            Command::Remote {
                run,
                ticket,
                request,
            } => {
                let purpose = request.purpose();
                let client = active
                    .as_ref()
                    .filter(|c| c.id == run)
                    .map(|c| c.client.clone());
                tokio::spawn(async move {
                    let result = match client {
                        Some(client) => admin_api::send(client, request).await,
                        None => Err(ControlRpcError::unavailable("no current tunnel")),
                    };
                    port.send(Event::Remote {
                        ticket,
                        purpose,
                        result,
                    });
                });
            }
            Command::Local(edit) => {
                let changed = !matches!(edit, LocalEdit::Load);
                let db = db.clone();
                tokio::task::spawn_blocking(move || {
                    port.send(Event::Local {
                        changed,
                        result: local(edit, db.as_deref()).map_err(|err| err.to_string()),
                    })
                });
            }
            Command::ResetStats => {
                if let Some(db) = &db
                    && db.reset_cumulative_stats().is_err()
                {
                    port.send(Event::SaveFailed);
                } else {
                    port.send(Event::Totals(ClientCumulativeStats::default()));
                }
            }
            Command::ClearLogs => logging::clear_recent_logs(),
            Command::Import(path) => {
                tokio::spawn(async move {
                    port.send(Event::Imported(read_import(path).await));
                });
            }
            Command::Export(path, body) => {
                tokio::spawn(async move {
                    port.send(Event::Exported(tokio::fs::write(path, body).await.is_ok()));
                });
            }
            Command::Ping(id, addr, transport) => {
                let network = networks.for_target(&prefs, &addr, &transport).await;
                tokio::spawn(async move {
                    let result = match network {
                        Ok(network) => ping(&addr, network).await,
                        Err(err) => {
                            tracing::warn!(%err, "Cannot start the network for a latency test");
                            Ping::Failed
                        }
                    };
                    port.send(Event::Ping(id, addr, result));
                });
            }
            Command::Avatar(url) => {
                let http = http.clone();
                tokio::spawn(async move {
                    if let Some(bitmap) = avatar(&http, &url).await {
                        port.send(Event::Avatar(url, bitmap));
                    }
                });
            }
            Command::Browser(url) => {
                tokio::task::spawn_blocking(move || {
                    if integration::browse(&url).is_err() {
                        port.send(Event::BrowserFailed);
                    }
                });
            }
            Command::Register => {
                tokio::task::spawn_blocking(move || {
                    let ok = integration::protocol().is_ok();
                    let autostart = integration::autostart();
                    port.send(Event::Registered { ok, autostart });
                });
            }
            Command::Autostart(on, silent) => {
                tokio::task::spawn_blocking(move || {
                    port.send(Event::Autostart(
                        on,
                        silent,
                        integration::set_autostart(on, silent).is_ok(),
                    ));
                });
            }
            Command::Check(ticket, channel) => {
                let http = http.clone();
                tokio::spawn(async move {
                    let result = tokio::time::timeout(
                        Duration::from_secs(25),
                        updater::check_update(&http, &channel, prism_native::VERSION),
                    )
                    .await
                    .map_err(|err| err.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()))
                    .map(|(check, artifact)| (check, artifact.map(|(_, platform)| platform)));
                    port.send(Event::Checked(ticket, result));
                });
            }
            Command::Install(platform, version) => {
                let http = http.clone();
                tokio::spawn(async move {
                    let result = updater::prepare_update(
                        &http,
                        updater::DEFAULT_PUBKEY,
                        &platform,
                        &version,
                    )
                    .await;
                    port.send(match result {
                        Ok(prepared) => Event::Prepared(prepared),
                        Err(err) => Event::InstallFailed(err.to_string()),
                    });
                });
            }
            Command::FinishUpdate(prepared) => {
                stop(&mut active, db.as_deref(), &port).await;
                if let Err(err) = prepared.install() {
                    port.send(Event::InstallFailed(err.to_string()));
                }
            }
        }
    }
    stop(&mut active, db.as_deref(), &out).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn desktop_peering_is_lazy_and_shared_only_while_in_use() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let prefs = dir.path().join("desktop_ui.json");
        let settings = dir.path().join("yggdrasil.toml");
        let mut networks = Networks::default();
        let addr = "[201::1]:7000";
        std::fs::write(&settings, "peers = 'tcp://127.0.0.1:9001?password=secret'")?;
        assert!(networks.for_target(&prefs, addr, "tcp").await?.is_none());
        let err = networks
            .for_target(&prefs, addr, "yggdrasil")
            .await
            .unwrap_err();
        assert!(!format!("{err:#}").contains("secret"));

        std::fs::write(
            &settings,
            "listen = ['tcp://127.0.0.1:0']\nprivate_key_path = 'desktop.key'",
        )?;
        let probe = networks
            .for_target(&prefs, addr, "yggdrasil")
            .await?
            .unwrap();
        let connection = networks
            .for_target(&prefs, &format!("yggdrasil://{addr}"), "auto")
            .await?
            .unwrap();
        assert!(Arc::ptr_eq(&probe, &connection));
        assert!(dir.path().join("desktop.key").is_file());
        let node = Arc::downgrade(&probe);
        drop(probe);
        assert!(node.upgrade().is_some());
        drop(connection);
        assert!(node.upgrade().is_none());
        Ok(())
    }

    #[tokio::test]
    async fn latency_test_and_import_checks_use_real_local_io() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        assert!(matches!(
            ping(&listener.local_addr().unwrap().to_string(), None).await,
            Ping::Ok(_)
        ));
        assert_eq!(ping("", None).await, Ping::Failed);
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "prism://test.local").unwrap();
        assert_eq!(read_import(file.path().into()).await.unwrap().len(), 1);
        file.as_file()
            .set_len(links::MAX_IMPORT as u64 + 1)
            .unwrap();
        assert_eq!(
            read_import(file.path().into()).await.unwrap_err(),
            Invalid::File
        );
    }

    #[test]
    fn bridge_flushes_database_and_prefs_before_exit() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("desktop_ui.json");
        let db = Arc::new(StorageEngine::open(&dir.path().join("test.redb")).unwrap());
        let bridge = Bridge::new(Waker::new(|| {}), Some(db.clone()), prefs.clone()).unwrap();
        let mut data = Profiles::default();
        data.upsert(links::parse_profile("foo").unwrap(), true)
            .unwrap();
        bridge.submit(Command::Save(data));
        bridge.submit(Command::Preferences(Preferences {
            collapsed: true,
            ..Default::default()
        }));
        drop(bridge);
        assert_eq!(db.load_profiles().unwrap()[0].name, "foo");
        assert!(Preferences::load(&prefs).collapsed);
    }
}

#[cfg(test)]
mod lifecycle;
