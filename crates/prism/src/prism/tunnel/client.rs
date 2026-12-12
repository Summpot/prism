//! Terminal client sidecar for Prism reverse proxy / tunnel system.
//!
//! Features:
//! - Zero configuration, automatic service catalog synchronization from Server.
//! - Optional Fake LAN multicast broadcaster (`fake_lan.rs`) for Minecraft.
//! - Local L7 ingress listener extracting host from Packet 0 using WASM protocol driver.
//! - PRPX proxy stream bridging with stateful optimizer (`optimizer.rs`).
//! - Exponential backoff reconnect loop on network interruption.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::RwLock;

use crate::prism::config::TunnelClientConfig;
use crate::prism::middleware::{
    HandshakeResult, PollResult, WasmProtocolSession, compile_module_from_wat,
    get_default_middleware_wat,
};
use crate::prism::control::{
    self, ControlChannel, ControlMethod, ControlPayload, ControlRpcError,
};
use crate::prism::net;
use crate::prism::tunnel::fake_lan::{AdvertisedService, FakeLanBroadcaster};
use crate::prism::tunnel::optimizer::{
    OptimizerStats, OptimizerStatsSnapshot, SharedOptimizerStats,
};
use crate::prism::tunnel::protocol::{
    self, FLAG_OPTIMIZER, FLAG_RAW, ProxyStreamKind, RegisterRequest, RegisteredService,
};
use crate::prism::tunnel::transport::{
    QuicDialOptions, TransportDialOptions, TransportSession, WebSocketDialOptions,
};
use serde::{Deserialize, Serialize};

/// A single log entry captured from the client sidecar.
pub type ClientLogEntry = crate::prism::logging::LogEntry;

/// Terminal user sidecar client.
pub struct Client {
    config: TunnelClientConfig,
    middleware_dir: Option<PathBuf>,
    wasm_module: Option<Arc<wasmtime::Module>>,
    wasm_engine: wasmtime::Engine,
    known_services: Arc<RwLock<Vec<RegisteredService>>>,
    broadcaster: Option<Arc<FakeLanBroadcaster>>,
    current_sess: Arc<RwLock<Option<Arc<dyn TransportSession>>>>,
    control: Arc<RwLock<Option<Arc<ControlChannel>>>>,
    dial_timeout: Duration,
    optimizer_stats: SharedOptimizerStats,
    active_transport: Arc<RwLock<Option<String>>>,
}

impl Client {
    /// Creates a new `Client` from [`TunnelClientConfig`].
    pub fn new(config: TunnelClientConfig) -> anyhow::Result<Self> {
        let wasm_engine = crate::prism::middleware::create_wasm_engine()
            .unwrap_or_else(|_| wasmtime::Engine::default());
        let wasm_module = Self::try_compile_middleware(&wasm_engine, &config.middleware, None)?;

        let broadcaster = if config.fake_lan_broadcast {
            Some(Arc::new(FakeLanBroadcaster::new()))
        } else {
            None
        };

        let optimizer_stats = Arc::new(OptimizerStats::new());

        Ok(Self {
            config,
            middleware_dir: None,
            wasm_module,
            wasm_engine,
            known_services: Arc::new(RwLock::new(Vec::new())),
            broadcaster,
            current_sess: Arc::new(RwLock::new(None)),
            control: Arc::new(RwLock::new(None)),
            dial_timeout: Duration::from_secs(5),
            optimizer_stats,
            active_transport: Arc::new(RwLock::new(None)),
        })
    }

    /// Sets the middleware directory used to look up `.wat` files.
    pub fn with_middleware_dir(mut self, dir: PathBuf) -> Self {
        if self.wasm_module.is_none() && self.config.middleware.is_some() {
            if let Ok(Some(module)) =
                Self::try_compile_middleware(&self.wasm_engine, &self.config.middleware, Some(&dir))
            {
                self.wasm_module = Some(module);
            }
        }
        self.middleware_dir = Some(dir);
        self
    }

    /// Sets dial timeout for connecting to tunnel server.
    #[allow(dead_code)]
    pub fn with_dial_timeout(mut self, timeout: Duration) -> Self {
        self.dial_timeout = timeout;
        self
    }

    /// Returns a reference to the active advertised services in the Fake LAN broadcaster, if enabled.
    #[allow(dead_code)]
    pub fn broadcaster(&self) -> Option<&Arc<FakeLanBroadcaster>> {
        self.broadcaster.as_ref()
    }

    /// Returns the currently known active services snapshot.
    pub async fn known_services(&self) -> Vec<RegisteredService> {
        self.known_services.read().await.clone()
    }

    /// Returns a reference to the optimizer stats accumulator.
    #[allow(dead_code)]
    pub fn optimizer_stats(&self) -> &SharedOptimizerStats {
        &self.optimizer_stats
    }

    /// Checks if currently connected to tunnel server.
    pub async fn is_connected(&self) -> bool {
        let current = self.current_sess.read().await;
        current.is_some()
    }

    /// Opens an in-band control stream targeting the server's `$control` service.
    pub async fn open_control_stream(
        &self,
    ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
        let sess = {
            let current = self.current_sess.read().await;
            current
                .as_ref()
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("tunnel client: not connected to server"))?
        };

        let mut stream = sess.open_stream().await?;
        protocol::write_proxy_stream_header_with_flags(
            &mut stream,
            protocol::ProxyStreamKind::Tcp,
            protocol::CONTROL_SERVICE_NAME,
            protocol::FLAG_RAW,
        )
        .await?;

        Ok(stream)
    }

    /// Ensures an active `$control` control channel exists. If absent or closed,
    /// attempts to re-establish on the current tunnel transport session.
    pub async fn ensure_control_channel(&self) -> Result<Arc<ControlChannel>, ControlRpcError> {
        // Fast path: existing channel is alive and healthy
        {
            let guard = self.control.read().await;
            if let Some(ref ch) = *guard {
                if !ch.is_closed() {
                    return Ok(ch.clone());
                }
            }
        }

        if !self.is_connected().await {
            return Err(ControlRpcError::unavailable("tunnel client: not connected to server"));
        }

        let mut guard = self.control.write().await;
        // Double-check under write lock
        if let Some(ref ch) = *guard {
            if !ch.is_closed() {
                return Ok(ch.clone());
            }
        }

        match self.open_control_stream().await {
            Ok(stream) => match control::connect(stream, control::client_features()).await {
                Ok(ch) => {
                    tracing::info!(
                        features = ch.features(),
                        "tunnel client: $control control channel ready"
                    );
                    let token = self.config.auth_token.trim();
                    if !token.is_empty() && !token.starts_with("***") {
                        match ch
                            .call(control::ControlMethod::Authenticate {
                                token: token.to_string(),
                            })
                            .await
                        {
                            Ok(_) => {
                                tracing::info!("tunnel client: $control authenticated on connect");
                            }
                            Err(err) => {
                                tracing::debug!(
                                    err = %err,
                                    "tunnel client: $control initial authenticate returned error"
                                );
                            }
                        }
                    }
                    *guard = Some(ch.clone());
                    Ok(ch)
                }
                Err(err) => {
                    tracing::warn!(err = %err, "tunnel client: $control handshake failed");
                    *guard = None;
                    Err(ControlRpcError::unavailable(format!("$control handshake failed: {err}")))
                }
            },
            Err(err) => {
                tracing::warn!(err = %err, "tunnel client: failed to open $control stream");
                *guard = None;
                Err(ControlRpcError::unavailable(format!("failed to open $control stream: {err}")))
            }
        }
    }

    /// Active `$control` control channel, if the current tunnel session finished handshake.
    pub async fn control_channel(&self) -> Option<Arc<ControlChannel>> {
        self.ensure_control_channel().await.ok()
    }

    /// RPC over the persistent `$control` control channel with transparent recovery if closed.
    pub async fn control_rpc(&self, method: ControlMethod) -> Result<ControlPayload, ControlRpcError> {
        let ch = self.ensure_control_channel().await?;
        match ch.call(method.clone()).await {
            Ok(res) => Ok(res),
            Err(err)
                if matches!(err.code, crate::prism::control::ControlErrorCode::Unavailable)
                    && err.message.contains("closed") =>
            {
                tracing::debug!("$control channel closed during RPC; attempting transparent re-establishment");
                // Invalidate the closed channel so ensure_control_channel creates a fresh one
                {
                    let mut guard = self.control.write().await;
                    if let Some(ref current) = *guard {
                        if current.is_closed() {
                            *guard = None;
                        }
                    }
                }
                let ch2 = self.ensure_control_channel().await?;
                ch2.call(method).await
            }
            Err(err) => Err(err),
        }
    }

    async fn establish_control(&self) {
        let _ = self.ensure_control_channel().await;
    }

    async fn clear_control(&self) {
        if let Some(ch) = self.control.write().await.take() {
            ch.close();
        }
    }

    /// Returns the active configuration.
    #[allow(dead_code)]
    pub fn config(&self) -> &TunnelClientConfig {
        &self.config
    }

    /// Returns a status snapshot of the client.
    pub async fn status(&self) -> ClientStatusSnapshot {
        let connected = self.is_connected().await;
        let services = self.known_services().await;
        let stats = self.optimizer_stats.snapshot();
        let active_proto = self.active_transport.read().await.clone();
        let display_transport = if connected {
            active_proto
                .clone()
                .unwrap_or_else(|| self.config.transport.clone())
        } else {
            self.config.transport.clone()
        };
        ClientStatusSnapshot {
            running: true,
            state: if connected {
                "connected".to_string()
            } else {
                "connecting".to_string()
            },
            server_addr: self.config.server_addr.clone(),
            transport: display_transport,
            actual_transport: active_proto,
            listen_addr: self.config.listen_addr.clone(),
            fake_lan_broadcast: self.config.fake_lan_broadcast,
            known_services: services,
            stats,
        }
    }

    fn try_compile_middleware(
        engine: &wasmtime::Engine,
        middleware_name: &Option<String>,
        middleware_dir: Option<&Path>,
    ) -> anyhow::Result<Option<Arc<wasmtime::Module>>> {
        let Some(name) = middleware_name else {
            return Ok(None);
        };
        let name = name.trim();
        if name.is_empty() {
            return Ok(None);
        }

        let clean_name = match crate::prism::config::normalize_middleware_ref(name) {
            Ok(n) => n,
            Err(err) => anyhow::bail!("invalid middleware reference: {err}"),
        };
        let name = &clean_name;

        // 1. Lookup in middleware_dir
        if let Some(dir) = middleware_dir {
            let direct = dir.join(name);
            if direct.is_file() {
                let bytes = std::fs::read(&direct)?;
                let (module, _) = compile_module_from_wat(engine, name, &bytes)
                    .map_err(|_| anyhow::anyhow!("failed to compile middleware module '{name}'"))?;
                return Ok(Some(Arc::new(module)));
            }
            let with_ext = dir.join(format!("{name}.wat"));
            if with_ext.is_file() {
                let bytes = std::fs::read(&with_ext)?;
                let (module, _) = compile_module_from_wat(engine, name, &bytes)
                    .map_err(|_| anyhow::anyhow!("failed to compile middleware module '{name}'"))?;
                return Ok(Some(Arc::new(module)));
            }
        }

        // 2. Built-in default middlewares (e.g. "minecraft", "tls_sni")
        if let Some(wat) = get_default_middleware_wat(name) {
            let (module, _) = compile_module_from_wat(engine, name, wat.as_bytes())
                .map_err(|_| anyhow::anyhow!("failed to compile built-in middleware '{name}'"))?;
            return Ok(Some(Arc::new(module)));
        }

        anyhow::bail!("middleware: unable to find or compile middleware module '{name}'")
    }

    /// Runs the terminal client sidecar.
    ///
    /// Binds the local TCP listener for players, runs the Fake LAN broadcaster,
    /// and maintains the tunnel connection to the server with exponential backoff.
    pub async fn run(
        &self,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        if self.config.server_addr.trim().is_empty() {
            anyhow::bail!("tunnel client: server_addr is required");
        }

        // 1. Bind local TCP listener for Minecraft players (primary on configured listen_addr)
        let bind_addr = net::normalize_bind_addr(&self.config.listen_addr);
        let listener = tokio::net::TcpListener::bind(&*bind_addr).await?;
        let local_port = listener.local_addr()?.port();

        // Also bind auxiliary loopback listeners on the same port:
        let mut listeners = vec![listener];

        // Ensure both IPv6 and IPv4 loopback are bound if possible
        if let Ok(l) = tokio::net::TcpListener::bind(format!("[::1]:{local_port}")).await {
            listeners.push(l);
        }
        if let Ok(l) = tokio::net::TcpListener::bind(format!("127.0.0.1:{local_port}")).await {
            listeners.push(l);
        }

        // Priority 1: 127.0.0.2 ..= 127.0.0.255
        for i in 2..=255 {
            let alias_addr = format!("127.0.0.{i}:{local_port}");
            if let Ok(l) = tokio::net::TcpListener::bind(&alias_addr).await {
                listeners.push(l);
            }
        }

        // Priority 2: 127.1.0.0 ..= 127.1.0.255 (within safe 127.1.x~127.7.x range)
        for i in 0..=255 {
            let alias_addr = format!("127.1.0.{i}:{local_port}");
            if let Ok(l) = tokio::net::TcpListener::bind(&alias_addr).await {
                listeners.push(l);
            }
        }

        tracing::info!(
            "Local listener bound to {} (and loopback aliases on port {}), targeting server {} via {}",
            bind_addr,
            local_port,
            self.config.server_addr,
            self.config.transport
        );

        // 2. Start Fake LAN broadcaster background task if enabled
        if let Some(broadcaster) = &self.broadcaster {
            tracing::info!("Minecraft Fake LAN auto-discovery service started");
            let broadcaster_clone = broadcaster.clone();
            let broadcaster_shutdown = shutdown.clone();
            tokio::spawn(async move {
                if let Err(err) = broadcaster_clone.run(broadcaster_shutdown.clone()).await {
                    tracing::warn!(err = %err, "tunnel client: fake lan broadcaster exited with error");
                }
            });
        }

        // 3. Spawn local player ingress accept loop across all bound loopback listeners
        let mut player_loop_handles = Vec::new();
        for l in listeners {
            let current_sess = self.current_sess.clone();
            let known_services = self.known_services.clone();
            let wasm_engine = self.wasm_engine.clone();
            let wasm_module = self.wasm_module.clone();
            let config = self.config.clone();
            let optimizer_stats = self.optimizer_stats.clone();
            let mut player_shutdown = shutdown.clone();

            let h = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = player_shutdown.changed() => {
                            if *player_shutdown.borrow() {
                                break;
                            }
                        }
                        res = l.accept() => {
                            match res {
                                Ok((socket, peer_addr)) => {
                                    let current_sess = current_sess.clone();
                                    let known_services = known_services.clone();
                                    let wasm_engine = wasm_engine.clone();
                                    let wasm_module = wasm_module.clone();
                                    let config = config.clone();
                                    let optimizer_stats = optimizer_stats.clone();

                                    tokio::spawn(async move {
                                        if let Err(err) = handle_player_connection(
                                            socket,
                                            peer_addr,
                                            current_sess,
                                            known_services,
                                            wasm_engine,
                                            wasm_module,
                                            config,
                                            optimizer_stats,
                                        ).await {
                                            tracing::warn!(peer = %peer_addr, err = %err, "tunnel client: player connection error");
                                        }
                                    });
                                }
                                Err(err) => {
                                    tracing::warn!(err = %err, "tunnel client: accept error");
                                    tokio::time::sleep(Duration::from_millis(100)).await;
                                }
                            }
                        }
                    }
                }
            });
            player_loop_handles.push(h);
        }

        // 4. Run reconnect loop connecting to Server
        let mut backoff = Duration::from_secs(1);
        loop {
            if *shutdown.borrow() {
                break;
            }

            tracing::info!(
                "Connecting to tunnel server at {} via {}...",
                self.config.server_addr,
                self.config.transport
            );

            match self.connect_and_sync(local_port, shutdown.clone()).await {
                Ok(()) => {
                    tracing::info!("Tunnel session closed cleanly");
                    break;
                }
                Err(err) => {
                    tracing::warn!(
                        "Disconnected from server {}: {}; reconnecting in {:?}",
                        self.config.server_addr,
                        err,
                        backoff
                    );
                }
            }

            // Disconnected: clear active session, negotiated transport, and broadcaster list
            *self.current_sess.write().await = None;
            self.clear_control().await;
            *self.active_transport.write().await = None;
            if let Some(broadcaster) = &self.broadcaster {
                broadcaster.clear().await;
            }

            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                _ = tokio::time::sleep(backoff) => {}
            }

            backoff = (backoff * 2).min(Duration::from_secs(10));
        }

        for h in player_loop_handles {
            h.abort();
        }
        *self.current_sess.write().await = None;
        self.clear_control().await;
        *self.active_transport.write().await = None;
        if let Some(broadcaster) = &self.broadcaster {
            broadcaster.clear().await;
        }

        Ok(())
    }

    /// Single connection attempt to Server:
    /// Dials transport, registers as "client", and receives dynamic service catalog updates.
    async fn connect_and_sync(
        &self,
        local_port: u16,
        mut shutdown: tokio::sync::watch::Receiver<bool>,
    ) -> anyhow::Result<()> {
        let dial_opts = TransportDialOptions {
            quic: QuicDialOptions {
                server_name: String::new(),
                insecure_skip_verify: false,
                next_protos: vec![],
            },
            websocket: WebSocketDialOptions {
                server_name: self
                    .config
                    .websocket
                    .as_ref()
                    .map(|w| w.server_name.clone())
                    .unwrap_or_default(),
                insecure_skip_verify: self
                    .config
                    .websocket
                    .as_ref()
                    .map(|w| w.insecure_skip_verify)
                    .unwrap_or(false),
            },
            webtransport: crate::prism::tunnel::transport::WebTransportDialOptions {
                server_name: String::new(),
                insecure_skip_verify: false,
            },
        };

        let doh_refs: Vec<&str> = self.config.doh_servers.iter().map(|s| s.as_str()).collect();
        let custom_doh = if doh_refs.is_empty() {
            None
        } else {
            Some(doh_refs.as_slice())
        };
        let candidates = crate::prism::tunnel::negotiator::resolve_candidates(
            &self.config.server_addr,
            Some(&self.config.transport),
            custom_doh,
        )
        .await?;

        let (sess, chosen) = crate::prism::tunnel::negotiator::dial_with_fallback(
            &candidates,
            self.dial_timeout,
            &dial_opts,
        )
        .await?;

        tracing::info!(
            server = %self.config.server_addr,
            protocol = %chosen.protocol,
            port = chosen.port,
            "Connected to server via negotiated protocol"
        );

        // Register as client
        let mut reg = sess.open_stream().await?;
        let req = RegisterRequest {
            client_type: "client".to_string(),
            token: self.config.auth_token.clone(),
            services: Vec::new(),
        };
        protocol::write_register_request(&mut reg, &req).await?;

        // Await initial service catalog update to confirm registration from the server.
        let initial_services = tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    sess.close().await;
                    return Ok(());
                }
                return Ok(());
            }
            res = protocol::read_service_catalog(&mut reg) => {
                match res {
                    Ok(s) => s,
                    Err(err) => {
                        anyhow::bail!(
                            "registration rejected by server (check auth_token or server ACLs) or catalog stream closed: {err}"
                        );
                    }
                }
            }
        };

        // Store active session and negotiated transport for player connections only after registration is accepted
        *self.current_sess.write().await = Some(sess.clone());
        *self.active_transport.write().await = Some(chosen.protocol.clone());
        *self.known_services.write().await = initial_services.clone();
        self.establish_control().await;

        tracing::info!(
            "Connected to server {} ({}), registered sidecar client",
            self.config.server_addr,
            self.config.transport
        );

        let names = initial_services
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        tracing::info!(
            "Received service catalog update: {} services [{}]",
            initial_services.len(),
            if names.is_empty() { "none" } else { &names }
        );

        // Update Fake LAN broadcaster
        if let Some(broadcaster) = &self.broadcaster {
            let mut advertised = Vec::with_capacity(initial_services.len());
            for s in &initial_services {
                advertised.push(AdvertisedService::new(
                    s.name.clone(),
                    local_port,
                    self.config.motd_prefix.clone(),
                ));
            }
            broadcaster.set_services(advertised).await;
        }

        // Catalog sync loop on the register stream for subsequent updates
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        sess.close().await;
                        return Ok(());
                    }
                }
                update = protocol::read_service_catalog(&mut reg) => {
                    let services = match update {
                        Ok(s) => s,
                        Err(err) => {
                            anyhow::bail!("catalog stream closed or failed: {err}");
                        }
                    };

                    let names = services.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ");
                    tracing::info!(
                        "Received service catalog update: {} services [{}]",
                        services.len(),
                        if names.is_empty() { "none" } else { &names }
                    );

                    // Update known services
                    *self.known_services.write().await = services.clone();

                    // Update Fake LAN broadcaster
                    if let Some(broadcaster) = &self.broadcaster {
                        let mut advertised = Vec::with_capacity(services.len());
                        for s in &services {
                            advertised.push(AdvertisedService::new(
                                s.name.clone(),
                                local_port,
                                self.config.motd_prefix.clone(),
                            ));
                        }
                        broadcaster.set_services(advertised).await;
                    }
                }
            }
        }
    }
}

/// Maps a 0-based service index to a loopback IPv4 address:
/// - index 0 -> 127.0.0.1
/// - index 1..=254 -> 127.0.0.2 ..= 127.0.0.255 (priority range)
/// - index 255.. -> 127.1.x.x ..= 127.7.x.x (safe range up to 127.7.x, higher may have OS issues)
#[allow(dead_code)]
pub fn loopback_ip_for_service_index(index: usize) -> Option<std::net::Ipv4Addr> {
    if index <= 254 {
        Some(std::net::Ipv4Addr::new(127, 0, 0, (index + 1) as u8))
    } else {
        let offset = index - 255;
        let b = 1 + (offset / 65536);
        if b > 7 {
            return None;
        }
        let rem = offset % 65536;
        let c = (rem / 256) as u8;
        let d = (rem % 256) as u8;
        Some(std::net::Ipv4Addr::new(127, b as u8, c, d))
    }
}

/// Decodes an IPv4 loopback address to a 0-based service index:
/// - 127.0.0.1 -> index 0
/// - 127.0.0.2 ..= 127.0.0.255 -> index 1 ..= 254
/// - 127.1.x.x ..= 127.7.x.x -> index 255..
/// Addresses outside this range (e.g. 127.8.x.x or higher) return None.
pub fn service_index_for_loopback_ip(ip: std::net::Ipv4Addr) -> Option<usize> {
    if !ip.is_loopback() {
        return None;
    }
    let octets = ip.octets();
    if octets[0] != 127 {
        return None;
    }
    if octets[1] == 0 && octets[2] == 0 {
        let d = octets[3] as usize;
        if d >= 1 {
            return Some(d - 1);
        }
        return None;
    }
    if (1..=7).contains(&octets[1]) {
        let b = octets[1] as usize;
        let c = octets[2] as usize;
        let d = octets[3] as usize;
        let offset = (b - 1) * 65536 + c * 256 + d;
        return Some(255 + offset);
    }
    None
}

/// Matches a requested host against known active services.
pub fn match_target_service(
    known: &[RegisteredService],
    host: Option<&str>,
) -> Option<RegisteredService> {
    if known.is_empty() {
        return None;
    }

    if let Some(host) = host {
        let raw = host.trim().trim_end_matches('.');
        let clean_host = if raw.starts_with('[') {
            if let Some(end) = raw.find(']') {
                raw[1..end].to_ascii_lowercase()
            } else {
                raw.to_ascii_lowercase()
            }
        } else if let Some((h, _)) = raw.rsplit_once(':') {
            if !h.contains(':') {
                h.to_ascii_lowercase()
            } else {
                raw.to_ascii_lowercase()
            }
        } else {
            raw.to_ascii_lowercase()
        };

        if !clean_host.is_empty() {
            // 1. Exact match with service name
            if let Some(svc) = known
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(&clean_host))
            {
                return Some(svc.clone());
            }

            // 2. Exact match with masquerade_host
            if let Some(svc) = known.iter().find(|s| {
                !s.masquerade_host.is_empty() && s.masquerade_host.eq_ignore_ascii_case(&clean_host)
            }) {
                return Some(svc.clone());
            }

            // 3. Loopback IP matching:
            // - IPv4: 127.0.0.1 -> 1st service, 127.0.0.2..=255 -> 2nd..255th, 127.1.x~127.7.x -> 256th..
            // - IPv6: ::1 or [::1] -> 1st service
            if let Ok(ip) = clean_host.parse::<std::net::IpAddr>() {
                match ip {
                    std::net::IpAddr::V4(v4) => {
                        if let Some(idx) = service_index_for_loopback_ip(v4) {
                            if idx < known.len() {
                                return Some(known[idx].clone());
                            }
                        }
                    }
                    std::net::IpAddr::V6(v6) => {
                        if v6.is_loopback() && !known.is_empty() {
                            return Some(known[0].clone());
                        }
                    }
                }
            } else {
                // 4. Subdomain prefix match (e.g. "survival.prism.local" -> "survival")
                if let Some((sub, _)) = clean_host.split_once('.') {
                    if let Some(svc) = known.iter().find(|s| s.name.eq_ignore_ascii_case(sub)) {
                        return Some(svc.clone());
                    }
                }
            }
        }
    }

    // 5. Default to first active service if only 1 service is registered
    if known.len() == 1 {
        return Some(known[0].clone());
    }

    None
}

async fn handle_player_connection(
    mut player_socket: tokio::net::TcpStream,
    peer_addr: std::net::SocketAddr,
    current_sess: Arc<RwLock<Option<Arc<dyn TransportSession>>>>,
    known_services: Arc<RwLock<Vec<RegisteredService>>>,
    wasm_engine: wasmtime::Engine,
    wasm_module: Option<Arc<wasmtime::Module>>,
    config: TunnelClientConfig,
    optimizer_stats: SharedOptimizerStats,
) -> anyhow::Result<()> {
    crate::prism::net::set_nodelay(&player_socket);
    tracing::info!(peer = %peer_addr, "Incoming player connection from {peer_addr}");

    // 1. Determine target service from handshake Packet 0 or default
    let (target_service, initial_bytes) = if let Some(module) = &wasm_module {
        let mut session = WasmProtocolSession::new(&wasm_engine, module)?;
        let mut buf = Vec::new();
        let mut temp = [0u8; 4096];

        let host = loop {
            let n = tokio::time::timeout(Duration::from_secs(5), player_socket.read(&mut temp))
                .await
                .map_err(|_| anyhow::anyhow!("timeout waiting for player handshake"))??;

            if n == 0 {
                anyhow::bail!("player disconnected before handshake");
            }
            buf.extend_from_slice(&temp[..n]);

            match session.poll(&buf)? {
                PollResult::Handshake(HandshakeResult::NeedMoreData) => {
                    if buf.len() > 64 * 1024 {
                        anyhow::bail!("handshake packet exceeded 64KB");
                    }
                    continue;
                }
                PollResult::Handshake(HandshakeResult::RouteMatch { host, rewrite }) => {
                    let initial = rewrite.unwrap_or(buf);
                    break (host, initial);
                }
                PollResult::Handshake(HandshakeResult::NoMatch) => {
                    anyhow::bail!("handshake did not match protocol");
                }
                PollResult::Stream(_) => {
                    anyhow::bail!("unexpected stream state during handshake");
                }
            }
        };

        let local_ip = player_socket.local_addr().ok().map(|a| a.ip().to_string());
        let known = known_services.read().await.clone();
        let matched = match_target_service(&known, host.0.as_deref())
            .or_else(|| match_target_service(&known, local_ip.as_deref()));
        let Some(svc) = matched else {
            anyhow::bail!(
                "no matching service found for host: {:?} (local: {:?})",
                host.0,
                local_ip
            );
        };
        (svc, host.1)
    } else {
        let local_ip = player_socket.local_addr().ok().map(|a| a.ip().to_string());
        let known = known_services.read().await.clone();
        let matched = match_target_service(&known, local_ip.as_deref())
            .or_else(|| match_target_service(&known, None));
        let Some(svc) = matched else {
            anyhow::bail!("no active services available to route player");
        };
        (svc, Vec::new())
    };

    tracing::info!(
        peer = %peer_addr,
        service = %target_service.name,
        "Player {peer_addr} routed to service '{}'",
        target_service.name
    );

    // 2. Obtain active tunnel transport session
    let sess = {
        let guard = current_sess.read().await;
        match guard.as_ref() {
            Some(s) => s.clone(),
            None => anyhow::bail!("tunnel client is not currently connected to server"),
        }
    };

    // 3. Open PRPX stream on transport session
    let mut prpx_stream = sess.open_stream().await?;

    let use_optimizer = config.optimizer.as_ref().map_or(false, |t| t.enabled)
        || target_service
            .optimizer
            .as_ref()
            .map_or(false, |t| t.enabled);

    let flags = if use_optimizer {
        FLAG_OPTIMIZER
    } else {
        FLAG_RAW
    };

    protocol::write_proxy_stream_header_with_flags(
        &mut prpx_stream,
        ProxyStreamKind::Tcp,
        &target_service.name,
        flags,
    )
    .await?;

    tracing::debug!(
        peer = %peer_addr,
        service = %target_service.name,
        optimizer = use_optimizer,
        "tunnel client: bridged to PRPX stream"
    );

    // 4. Bridge player socket <-> PRPX stream
    if use_optimizer {
        crate::prism::net::set_nodelay(&player_socket);
        let mut opt_cfg = target_service
            .optimizer
            .as_ref()
            .map(crate::prism::tunnel::optimizer::OptimizerConfig::from)
            .unwrap_or_else(|| {
                config
                    .optimizer
                    .as_ref()
                    .map(crate::prism::tunnel::optimizer::OptimizerConfig::from)
                    .unwrap_or(crate::prism::tunnel::optimizer::OptimizerConfig {
                        enabled: true,
                        ..Default::default()
                    })
            });
        opt_cfg.enabled = true;
        if let Some(client_opt) = config.optimizer.as_ref() {
            if let Some(w) = client_opt.zstd_window_log {
                opt_cfg.zstd_window_log = w;
                opt_cfg.zstd_window_log_downlink = w;
            }
            if let Some(ref path) = client_opt.zstd_dictionary {
                opt_cfg.dictionary = crate::prism::tunnel::optimizer::resolve_dictionary(
                    Some(path),
                    "",
                );
            }
        }
        let mw_name = config
            .middleware
            .clone()
            .or_else(|| target_service.middleware.clone());
        return crate::prism::tunnel::optimizer::pipeline::run_player_facing(
            prpx_stream,
            player_socket,
            opt_cfg,
            mw_name,
            None,
            vec![optimizer_stats.clone()],
            initial_bytes,
            Duration::ZERO,
            target_service.name.clone(),
            crate::prism::tunnel::optimizer::pipeline::ParamsRole::Opener,
        )
        .await;

    } else {
        if !initial_bytes.is_empty() {
            prpx_stream.write_all(&initial_bytes).await?;
        }
        let _ = tokio::io::copy_bidirectional(&mut player_socket, &mut prpx_stream).await;
    }

    Ok(())
}

/// Status snapshot for the terminal client sidecar.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClientStatusSnapshot {
    pub running: bool,
    pub state: String,
    pub server_addr: String,
    pub transport: String,
    #[serde(default)]
    pub actual_transport: Option<String>,
    pub listen_addr: String,
    pub fake_lan_broadcast: bool,
    pub known_services: Vec<RegisteredService>,
    pub stats: OptimizerStatsSnapshot,
}

impl Default for ClientStatusSnapshot {
    fn default() -> Self {
        Self {
            running: false,
            state: "idle".to_string(),
            server_addr: String::new(),
            transport: "quic".to_string(),
            actual_transport: None,
            listen_addr: "127.0.0.1:25565".to_string(),
            fake_lan_broadcast: true,
            known_services: Vec::new(),
            stats: OptimizerStatsSnapshot::default(),
        }
    }
}

fn spawn_on_runtime<F>(fut: F) -> tokio::task::JoinHandle<F::Output>
where
    F: Future<Output = ()> + Send + 'static,
{
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => handle.spawn(fut),
        Err(_) => {
            static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
            RUNTIME
                .get_or_init(|| {
                    tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .thread_name("prism-client")
                        .build()
                        .expect("failed to create prism client tokio runtime")
                })
                .handle()
                .spawn(fut)
        }
    }
}

struct ActiveClientInstance {
    client: Arc<Client>,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    join: Option<tokio::task::JoinHandle<()>>,
}

/// Dynamic lifecycle controller for terminal client sidecar.
#[derive(Clone, Default)]
pub struct ClientController {
    active: Arc<RwLock<Option<ActiveClientInstance>>>,
    middleware_dir: Option<PathBuf>,
}

impl ClientController {
    /// Creates a new client controller.
    pub fn new(middleware_dir: Option<PathBuf>) -> Self {
        Self {
            active: Arc::new(RwLock::new(None)),
            middleware_dir,
        }
    }

    /// Attaches an already running Client instance.
    pub async fn attach(&self, client: Arc<Client>, shutdown_tx: tokio::sync::watch::Sender<bool>) {
        *self.active.write().await = Some(ActiveClientInstance {
            client,
            shutdown_tx,
            join: None,
        });
    }

    /// Starts or restarts the client sidecar with the given configuration.
    pub async fn start(&self, config: TunnelClientConfig) -> anyhow::Result<()> {
        self.stop().await;

        tracing::info!(
            "Starting client sidecar connecting to {}",
            config.server_addr
        );

        let mut client = Client::new(config)?;
        if let Some(ref dir) = self.middleware_dir {
            client = client.with_middleware_dir(dir.clone());
        }
        let client = Arc::new(client);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);

        let c = client.clone();
        let join = spawn_on_runtime(async move {
            if let Err(err) = c.run(shutdown_rx).await {
                tracing::warn!(err = %err, "tunnel client: run exited with error");
            }
        });

        *self.active.write().await = Some(ActiveClientInstance {
            client,
            shutdown_tx,
            join: Some(join),
        });

        Ok(())
    }

    /// Stops the currently running client sidecar, if any.
    pub async fn stop(&self) {
        let instance = {
            let mut guard = self.active.write().await;
            guard.take()
        };
        if let Some(instance) = instance {
            let _ = instance.shutdown_tx.send(true);
            if let Some(join) = instance.join {
                if tokio::time::timeout(Duration::from_secs(3), join)
                    .await
                    .is_err()
                {
                    tracing::warn!("tunnel client: stop timed out waiting for sidecar exit");
                }
            }
            tracing::info!("Client sidecar stopped");
        }
    }

    /// Returns a real-time status snapshot of the client.
    pub async fn status(&self) -> ClientStatusSnapshot {
        let guard = self.active.read().await;
        if let Some(instance) = guard.as_ref() {
            instance.client.status().await
        } else {
            ClientStatusSnapshot::default()
        }
    }

    /// Returns true if a client instance is actively running.
    #[allow(dead_code)]
    pub async fn is_running(&self) -> bool {
        self.active.read().await.is_some()
    }

    /// Returns recent logs up to `limit`.
    pub async fn logs(&self, limit: usize) -> Vec<ClientLogEntry> {
        crate::prism::logging::get_recent_logs(limit)
    }

    /// Clears all stored logs.
    pub async fn clear_logs(&self) {
        crate::prism::logging::clear_recent_logs();
    }

    /// Appends a log entry directly.
    #[allow(dead_code)]
    pub async fn add_log(&self, level: &str, target: &str, message: &str) {
        crate::prism::logging::append_log_entry(
            level.to_string(),
            target.to_string(),
            message.to_string(),
        );
    }

    /// Opens an in-band control stream to the connected tunnel server.
    #[allow(dead_code)]
    pub async fn open_control_stream(
        &self,
    ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
        let guard = self.active.read().await;
        let client = match guard.as_ref() {
            Some(inst) => inst.client.clone(),
            None => anyhow::bail!("client sidecar is not running"),
        };
        client.open_control_stream().await
    }

    /// RPC to the connected server's `$control` control channel.
    pub async fn control_rpc(
        &self,
        method: ControlMethod,
        token: Option<&str>,
    ) -> Result<ControlPayload, ControlRpcError> {
        let mut last_err = ControlRpcError::unavailable("client sidecar is not running");
        for attempt in 0..10 {
            let client = {
                let guard = self.active.read().await;
                match guard.as_ref() {
                    Some(inst) => inst.client.clone(),
                    None => {
                        return Err(ControlRpcError::unavailable("client sidecar is not running"));
                    }
                }
            };
            match Self::call_with_optional_auth(&client, method.clone(), token).await {
                Ok(res) => return Ok(res),
                Err(err) => {
                    let retryable = matches!(
                        err.code,
                        crate::prism::control::ControlErrorCode::Unavailable
                    ) && (err.message.contains("not connected")
                        || err.message.contains("not running")
                        || err.message.contains("closed"));
                    last_err = err;
                    if !retryable || attempt == 9 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
        tracing::warn!(
            err = %last_err,
            "tunnel client: $control RPC failed"
        );
        Err(last_err)
    }

    async fn call_with_optional_auth(
        client: &Client,
        method: ControlMethod,
        token: Option<&str>,
    ) -> Result<ControlPayload, ControlRpcError> {
        let valid_token = token
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.starts_with("***"));

        if matches!(method, ControlMethod::Authenticate { .. }) {
            return client.control_rpc(method).await;
        }

        match client.control_rpc(method.clone()).await {
            Ok(ControlPayload::AuthSession(ref s)) if !s.authenticated => {
                if let Some(token) = valid_token {
                    let auth_res = client
                        .control_rpc(ControlMethod::Authenticate {
                            token: token.to_string(),
                        })
                        .await;
                    if auth_res.is_ok() {
                        return client.control_rpc(method).await;
                    }
                }
                Ok(ControlPayload::AuthSession(s.clone()))
            }
            Ok(res) => Ok(res),
            Err(err)
                if matches!(
                    err.code,
                    crate::prism::control::ControlErrorCode::Unauthorized
                        | crate::prism::control::ControlErrorCode::Forbidden
                ) =>
            {
                // If unauthorized or forbidden and caller supplied a valid token, try authenticating once and retrying.
                if let Some(token) = valid_token {
                    let auth_res = client
                        .control_rpc(ControlMethod::Authenticate {
                            token: token.to_string(),
                        })
                        .await;
                    if auth_res.is_ok() {
                        return client.control_rpc(method).await;
                    }
                }
                Err(err)
            }
            Err(err) => Err(err),
        }
    }

    /// Subscribe to `$control` events from the current control channel, if any.
    pub async fn control_events(&self) -> Option<tokio::sync::broadcast::Receiver<control::ControlEvent>> {
        let guard = self.active.read().await;
        let ch = match guard.as_ref() {
            Some(inst) => inst.client.control_channel().await,
            None => None,
        };
        ch.map(|c| c.subscribe_events())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_match_target_service_rules() {
        let services = vec![
            RegisteredService {
                name: "survival".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25565".into(),
                route_only: false,
                remote_addr: "".into(),
                masquerade_host: "mc.prism.gg".into(),
                middleware: None,
                optimizer: None,
            },
            RegisteredService {
                name: "creative".into(),
                proto: "tcp".into(),
                local_addr: "127.0.0.1:25566".into(),
                route_only: false,
                remote_addr: "".into(),
                masquerade_host: "".into(),
                middleware: None,
                optimizer: None,
            },
        ];

        // 1. Direct name match
        let s = match_target_service(&services, Some("survival")).unwrap();
        assert_eq!(s.name, "survival");

        let s = match_target_service(&services, Some("SURVIVAL:25565")).unwrap();
        assert_eq!(s.name, "survival");

        // 2. Masquerade host match
        let s = match_target_service(&services, Some("mc.prism.gg")).unwrap();
        assert_eq!(s.name, "survival");

        // 3. Subdomain match
        let s = match_target_service(&services, Some("creative.prism.local")).unwrap();
        assert_eq!(s.name, "creative");

        // 4. Loopback IP matching: 127.0.0.1 -> index 0, 127.0.0.2 -> index 1
        let s = match_target_service(&services, Some("127.0.0.1")).unwrap();
        assert_eq!(s.name, "survival");
        let s = match_target_service(&services, Some("127.0.0.1:25565")).unwrap();
        assert_eq!(s.name, "survival");

        let s = match_target_service(&services, Some("127.0.0.2")).unwrap();
        assert_eq!(s.name, "creative");
        let s = match_target_service(&services, Some("127.0.0.2:25565")).unwrap();
        assert_eq!(s.name, "creative");

        // IPv6 loopback matching -> index 0 (survival)
        let s = match_target_service(&services, Some("::1")).unwrap();
        assert_eq!(s.name, "survival");
        let s = match_target_service(&services, Some("[::1]")).unwrap();
        assert_eq!(s.name, "survival");
        let s = match_target_service(&services, Some("[::1]:25565")).unwrap();
        assert_eq!(s.name, "survival");

        // 127.0.0.3 out of bounds for 2 services -> None
        assert!(match_target_service(&services, Some("127.0.0.3")).is_none());

        // 5. Unknown host with multiple services -> None
        assert!(match_target_service(&services, Some("unknown.host.com")).is_none());
        assert!(match_target_service(&services, None).is_none());

        // 6. Single service -> defaults even if host is None or unknown
        let single = vec![services[0].clone()];
        let s = match_target_service(&single, None).unwrap();
        assert_eq!(s.name, "survival");

        let s = match_target_service(&single, Some("127.0.0.1:25565")).unwrap();
        assert_eq!(s.name, "survival");
    }

    #[test]
    fn test_loopback_service_index_mapping() {
        use std::net::Ipv4Addr;

        // 127.0.0.1 -> index 0
        assert_eq!(
            loopback_ip_for_service_index(0).unwrap(),
            Ipv4Addr::new(127, 0, 0, 1)
        );
        assert_eq!(
            service_index_for_loopback_ip(Ipv4Addr::new(127, 0, 0, 1)),
            Some(0)
        );

        // 127.0.0.2 -> index 1
        assert_eq!(
            loopback_ip_for_service_index(1).unwrap(),
            Ipv4Addr::new(127, 0, 0, 2)
        );
        assert_eq!(
            service_index_for_loopback_ip(Ipv4Addr::new(127, 0, 0, 2)),
            Some(1)
        );

        // 127.0.0.255 -> index 254
        assert_eq!(
            loopback_ip_for_service_index(254).unwrap(),
            Ipv4Addr::new(127, 0, 0, 255)
        );
        assert_eq!(
            service_index_for_loopback_ip(Ipv4Addr::new(127, 0, 0, 255)),
            Some(254)
        );

        // 127.1.0.0 -> index 255
        assert_eq!(
            loopback_ip_for_service_index(255).unwrap(),
            Ipv4Addr::new(127, 1, 0, 0)
        );
        assert_eq!(
            service_index_for_loopback_ip(Ipv4Addr::new(127, 1, 0, 0)),
            Some(255)
        );

        // Roundtrip for higher indices up to 127.7.x
        let ip = loopback_ip_for_service_index(1000).unwrap();
        assert_eq!(service_index_for_loopback_ip(ip), Some(1000));

        // Outside safe range: 127.8.0.1 should not match any service index
        assert_eq!(
            service_index_for_loopback_ip(Ipv4Addr::new(127, 8, 0, 1)),
            None
        );
        assert_eq!(
            service_index_for_loopback_ip(Ipv4Addr::new(192, 168, 1, 1)),
            None
        );
    }

    #[test]
    fn test_client_middleware_compilation() {
        let cfg = TunnelClientConfig {
            server_addr: "127.0.0.1:7000".into(),
            transport: "tcp".into(),
            auth_token: "test-token".into(),
            listen_addr: "127.0.0.1:25565".into(),
            middleware: Some("minecraft".into()),
            fake_lan_broadcast: true,
            motd_prefix: "[Prism] ".into(),
            optimizer: None,
            websocket: None,
            doh_servers: Vec::new(),
        };

        let client = Client::new(cfg).expect("should initialize and compile builtin middleware");
        assert!(client.wasm_module.is_some());
        assert!(client.broadcaster.is_some());
    }

    #[tokio::test]
    async fn test_client_e2e_proxy_stream_and_optimizer() {
        use crate::prism::config::OptimizerClientConfig;
        use crate::prism::tunnel::manager::Manager;
        use crate::prism::tunnel::server::{QuicServerOptions, Server, ServerOptions};

        // 1. Start echo backend server
        let backend_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_listener.local_addr().unwrap().to_string();

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = backend_listener.accept().await {
                tokio::spawn(async move {
                    let (mut rd, mut wr) = socket.split();
                    let _ = tokio::io::copy(&mut rd, &mut wr).await;
                });
            }
        });

        // 2. Start tunnel server
        let server_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server_listener.local_addr().unwrap().to_string();
        drop(server_listener); // free for Server

        let mgr = Arc::new(Manager::new());
        let server = Server::new(ServerOptions {
            listen_addr: server_addr.clone(),
            transport: "tcp".into(),
            auth_token: "secret".into(),
            allow_unauthenticated: false,
            quic: QuicServerOptions {
                cert_file: "".into(),
                key_file: "".into(),
            },
            websocket: Default::default(),
            webtransport: Default::default(),
            manager: mgr.clone(),
            auth_manager: None,
            control: None,
        })
        .unwrap();

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let srv_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = server.listen_and_serve(srv_shutdown).await;
        });

        tokio::time::sleep(Duration::from_millis(50)).await;

        // 3. Start Connector registering service "mc-echo"
        let connector = crate::prism::tunnel::connector::Connector::new(
            crate::prism::tunnel::connector::ConnectorOptions {
                server_addr: server_addr.clone(),
                transport: "tcp".into(),
                auth_token: "secret".into(),
                services: vec![RegisteredService {
                    name: "mc-echo".into(),
                    proto: "tcp".into(),
                    local_addr: backend_addr,
                    route_only: false,
                    remote_addr: "".into(),
                    masquerade_host: "".into(),
                    middleware: None,
                    optimizer: None,
                }],
                dial_timeout: Duration::from_secs(2),
                quic: crate::prism::tunnel::connector::QuicConnectorOptions {
                    server_name: "".into(),
                    insecure_skip_verify: true,
                },
                websocket: Default::default(),
                middleware_dir: None,
                optimizer: None,
                sessions: None,
                doh_servers: Vec::new(),
            },
        )
        .unwrap();

        let conn_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = connector.run(conn_shutdown).await;
        });

        tokio::time::sleep(Duration::from_millis(100)).await;

        // 4. Start Client with optimizer enabled
        let client_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client_listen_addr = client_listener.local_addr().unwrap().to_string();
        drop(client_listener); // free for Client

        let client = Client::new(TunnelClientConfig {
            server_addr: server_addr.clone(),
            transport: "tcp".into(),
            auth_token: "secret".into(),
            listen_addr: client_listen_addr.clone(),
            middleware: None,
            fake_lan_broadcast: true,
            motd_prefix: "[Prism] ".into(),
            optimizer: Some(OptimizerClientConfig {
                enabled: true,
                zstd_window_log: Some(23),
                ..Default::default()
            }),
            websocket: None,
            doh_servers: Vec::new(),
        })
        .unwrap();

        let client_arc = Arc::new(client);
        let client_shutdown = shutdown_rx.clone();
        let c_clone = client_arc.clone();
        tokio::spawn(async move {
            let _ = c_clone.run(client_shutdown).await;
        });

        // Control negotiation runs between catalog receipt and LAN publication.
        let broadcaster = client_arc.broadcaster().expect("broadcaster enabled");
        let svcs = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let services = broadcaster.services().await;
                if !client_arc.known_services().await.is_empty() && !services.is_empty() {
                    break services;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("timed out waiting for catalog and LAN publication");
        assert_eq!(svcs.len(), 1);
        assert_eq!(svcs[0].name, "mc-echo");

        // 5. Connect as Player to Client's listen_addr
        let mut player = tokio::net::TcpStream::connect(&client_listen_addr)
            .await
            .expect("player should connect to client listen_addr");

        // Send data
        let message = b"Hello from Minecraft Player via Prism optimized tunnel!";
        player.write_all(message).await.unwrap();

        let mut received = vec![0u8; message.len()];
        player.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, message);

        let snap = client_arc.optimizer_stats().snapshot();
        assert!(
            snap.raw_bytes > 0,
            "client sidecar optimizer should record raw_bytes, got {snap:?}"
        );
        assert!(
            snap.wire_bytes > 0,
            "client sidecar optimizer should record wire_bytes, got {snap:?}"
        );

        // Shutdown everything
        shutdown_tx.send(true).unwrap();
    }

    #[tokio::test]
    async fn test_client_controller_lifecycle() {
        let _log_guard = crate::prism::logging::TEST_LOG_MUTEX.lock().await;
        let _capture = crate::prism::logging::capture_info_logs();
        let controller = ClientController::new(None);
        let status = controller.status().await;
        assert!(!status.running);
        assert_eq!(status.state, "idle");
        assert!(!controller.is_running().await);

        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);

        let cfg = TunnelClientConfig {
            server_addr: "127.0.0.1:9999".into(),
            transport: "tcp".into(),
            auth_token: "tok".into(),
            listen_addr: format!("127.0.0.1:{port}"),
            middleware: None,
            fake_lan_broadcast: false,
            motd_prefix: "".into(),
            optimizer: None,
            websocket: None,
            doh_servers: Vec::new(),
        };

        controller.start(cfg.clone()).await.unwrap();
        assert!(controller.is_running().await);

        let status = controller.status().await;
        assert!(status.running);
        assert_eq!(status.server_addr, "127.0.0.1:9999");
        assert_eq!(status.transport, "tcp");

        controller.stop().await;
        assert!(!controller.is_running().await);

        controller.start(cfg).await.unwrap();
        assert!(controller.is_running().await);
        controller.stop().await;
        assert!(!controller.is_running().await);

        let logs = controller.logs(100).await;
        assert!(!logs.is_empty());
        assert!(logs.iter().any(|l| l.message.contains("client sidecar")));

        controller.clear_logs().await;
        let remaining = controller.logs(100).await;
        assert!(
            !remaining
                .iter()
                .any(|l| l.message.contains("client sidecar")),
            "logs before clear should not be present"
        );
    }

    #[tokio::test]
    async fn test_client_e2e_auto_adopt_service_optimizer() {
        use crate::prism::config::OptimizerConfig;
        use crate::prism::tunnel::manager::Manager;
        use crate::prism::tunnel::server::{QuicServerOptions, Server, ServerOptions};

        // 1. Backend server
        let backend_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend_listener.local_addr().unwrap().to_string();

        tokio::spawn(async move {
            while let Ok((mut socket, _)) = backend_listener.accept().await {
                tokio::spawn(async move {
                    let (mut rd, mut wr) = socket.split();
                    let _ = tokio::io::copy(&mut rd, &mut wr).await;
                });
            }
        });

        // 2. Tunnel server
        let server_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server_listener.local_addr().unwrap().to_string();
        drop(server_listener);

        let mgr = Arc::new(Manager::new());
        let server = Server::new(ServerOptions {
            listen_addr: server_addr.clone(),
            transport: "tcp".into(),
            auth_token: "secret".into(),
            allow_unauthenticated: false,
            quic: QuicServerOptions {
                cert_file: "".into(),
                key_file: "".into(),
            },
            websocket: Default::default(),
            webtransport: Default::default(),
            manager: mgr.clone(),
            auth_manager: None,
            control: None,
        })
        .unwrap();

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let srv_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = server.listen_and_serve(srv_shutdown).await;
        });

        tokio::time::sleep(Duration::from_millis(50)).await;

        // 3. Connector registers service with optimizer ENABLED
        let connector = crate::prism::tunnel::connector::Connector::new(
            crate::prism::tunnel::connector::ConnectorOptions {
                server_addr: server_addr.clone(),
                transport: "tcp".into(),
                auth_token: "secret".into(),
                services: vec![RegisteredService {
                    name: "mc-opt".into(),
                    proto: "tcp".into(),
                    local_addr: backend_addr,
                    route_only: false,
                    remote_addr: "".into(),
                    masquerade_host: "".into(),
                    middleware: None,
                    optimizer: Some(OptimizerConfig {
                        enabled: true,
                        flush_interval_ms: Some(20),
                        zstd_window_log: Some(23),
                        zstd_level: Some(3),
                        ..Default::default()
                    }),
                }],
                dial_timeout: Duration::from_secs(2),
                quic: crate::prism::tunnel::connector::QuicConnectorOptions {
                    server_name: "".into(),
                    insecure_skip_verify: true,
                },
                websocket: Default::default(),
                middleware_dir: None,
                optimizer: None,
                sessions: None,
                doh_servers: Vec::new(),
            },
        )
        .unwrap();

        let conn_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = connector.run(conn_shutdown).await;
        });

        tokio::time::sleep(Duration::from_millis(100)).await;

        // 4. Client starts with optimizer NONE (as in desktop UI client)
        let client_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client_listen_addr = client_listener.local_addr().unwrap().to_string();
        drop(client_listener);

        let client = Client::new(TunnelClientConfig {
            server_addr: server_addr.clone(),
            transport: "tcp".into(),
            auth_token: "secret".into(),
            listen_addr: client_listen_addr.clone(),
            middleware: None,
            fake_lan_broadcast: true,
            motd_prefix: "[Prism] ".into(),
            optimizer: None, // None! Must auto-adopt from service catalog
            websocket: None,
            doh_servers: Vec::new(),
        })
        .unwrap();

        let client_arc = Arc::new(client);
        let client_shutdown = shutdown_rx.clone();
        let c_clone = client_arc.clone();
        tokio::spawn(async move {
            let _ = c_clone.run(client_shutdown).await;
        });

        // Wait for client to connect and receive catalog
        let mut waited = 0;
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            waited += 50;
            if client_arc.is_connected().await {
                let svcs = client_arc.known_services().await;
                if svcs.iter().any(|s| s.name == "mc-opt") {
                    break;
                }
            }
            if waited > 8000 {
                panic!("timed out waiting for client to connect and receive catalog");
            }
        }

        // 5. Connect as Player to Client's listen_addr
        let mut player = tokio::net::TcpStream::connect(&client_listen_addr)
            .await
            .expect("player should connect to client listen_addr");

        // Send data
        let message = b"Hello from Minecraft Player via auto-adopted optimized tunnel!";
        player.write_all(message).await.unwrap();

        let mut received = vec![0u8; message.len()];
        player.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, message);

        let snap = client_arc.optimizer_stats().snapshot();
        assert!(
            snap.raw_bytes > 0,
            "auto-adopted optimizer should record raw_bytes, got {snap:?}"
        );
        assert!(
            snap.wire_bytes > 0,
            "auto-adopted optimizer should record wire_bytes, got {snap:?}"
        );
        assert!(
            snap.uplink.raw_bytes > 0 || snap.downlink.raw_bytes > 0,
            "auto-adopted optimizer should record directional bytes, got {snap:?}"
        );

        // Shutdown everything
        shutdown_tx.send(true).unwrap();
    }

    struct MockControlSession {
        open_tx: tokio::sync::Mutex<
            tokio::sync::mpsc::Sender<crate::prism::tunnel::transport::BoxedStream>,
        >,
    }

    #[async_trait::async_trait]
    impl crate::prism::tunnel::transport::TransportSession for MockControlSession {
        async fn open_stream(
            &self,
        ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
            let (client_side, server_side) = tokio::io::duplex(4096);
            self.open_tx
                .lock()
                .await
                .send(Box::new(server_side))
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(Box::new(client_side))
        }

        async fn accept_stream(
            &self,
        ) -> anyhow::Result<crate::prism::tunnel::transport::BoxedStream> {
            Err(anyhow::anyhow!("not implemented"))
        }

        async fn close(&self) {}
        fn remote_addr(&self) -> Option<std::net::SocketAddr> {
            None
        }
        fn local_addr(&self) -> Option<std::net::SocketAddr> {
            None
        }
    }

    #[tokio::test]
    async fn test_client_open_control_stream() {
        use tokio::sync::mpsc;

        let (server_open_tx, mut server_open_rx) = mpsc::channel(16);
        let mock_sess = Arc::new(MockControlSession {
            open_tx: tokio::sync::Mutex::new(server_open_tx),
        });

        let client = Client::new(TunnelClientConfig {
            server_addr: "127.0.0.1:12345".into(),
            transport: "tcp".into(),
            auth_token: "".into(),
            listen_addr: "127.0.0.1:0".into(),
            middleware: None,
            fake_lan_broadcast: false,
            motd_prefix: "".into(),
            optimizer: None,
            websocket: None,
            doh_servers: Vec::new(),
        })
        .unwrap();

        // Inject active session
        *client.current_sess.write().await = Some(mock_sess);

        // Spawn task to read from server side of opened stream
        let reader = tokio::spawn(async move {
            let mut st = server_open_rx.recv().await.expect("stream opened");
            let (kind, svc, flags) = protocol::read_proxy_stream_header_with_flags(&mut st)
                .await
                .expect("header read");
            assert_eq!(kind, protocol::ProxyStreamKind::Tcp);
            assert_eq!(svc, protocol::CONTROL_SERVICE_NAME);
            assert_eq!(flags, protocol::FLAG_RAW);
        });

        let _control_stream = client
            .open_control_stream()
            .await
            .expect("open_control_stream success");
        reader.await.expect("reader passed");
    }

    struct HealthControl;

    #[async_trait::async_trait]
    impl crate::prism::control::ControlHandler for HealthControl {
        fn features(&self) -> u64 {
            crate::prism::control::FEATURE_RPC
        }
        fn auth_enabled(&self) -> bool {
            false
        }
        fn event_watches(&self) -> crate::prism::control::ControlEventWatches {
            crate::prism::control::ControlEventWatches::default()
        }
        async fn authenticate(
            &self,
            _token: &str,
        ) -> Result<crate::prism::auth::AuthIdentity, crate::prism::control::ControlRpcError> {
            Err(crate::prism::control::ControlRpcError::unauthorized("unused"))
        }
        async fn dispatch(
            &self,
            method: crate::prism::control::ControlMethod,
            _ctx: &crate::prism::control::ControlCallContext,
        ) -> Result<crate::prism::control::ControlPayload, crate::prism::control::ControlRpcError>
        {
            match method {
                crate::prism::control::ControlMethod::Health => {
                    Ok(crate::prism::control::ControlPayload::Health { ok: true })
                }
                _ => Err(crate::prism::control::ControlRpcError::not_found("unhandled")),
            }
        }
    }

    #[tokio::test]
    async fn test_client_e2e_in_band_control_rpc() {
        use crate::prism::tunnel::manager::Manager;
        use crate::prism::tunnel::server::{QuicServerOptions, Server, ServerOptions};

        let server_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server_listener.local_addr().unwrap().to_string();
        drop(server_listener);

        let mgr = Arc::new(Manager::new());
        let control: Arc<dyn crate::prism::control::ControlHandler> = Arc::new(HealthControl);
        let server = Server::new(ServerOptions {
            listen_addr: server_addr.clone(),
            transport: "tcp".into(),
            auth_token: "secret".into(),
            allow_unauthenticated: false,
            quic: QuicServerOptions::default(),
            websocket: Default::default(),
            webtransport: Default::default(),
            manager: mgr.clone(),
            auth_manager: None,
            control: Some(control),
        })
        .unwrap();

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let srv_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = server.listen_and_serve(srv_shutdown).await;
        });

        let client_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client_listen_addr = client_listener.local_addr().unwrap().to_string();
        drop(client_listener);

        let client = Arc::new(
            Client::new(TunnelClientConfig {
                server_addr: server_addr.clone(),
                transport: "tcp".into(),
                auth_token: "secret".into(),
                listen_addr: client_listen_addr,
                middleware: None,
                fake_lan_broadcast: false,
                motd_prefix: "".into(),
                optimizer: None,
                websocket: None,
                doh_servers: Vec::new(),
            })
            .unwrap(),
        );

        let c_clone = client.clone();
        let client_shutdown = shutdown_rx.clone();
        tokio::spawn(async move {
            let _ = c_clone.run(client_shutdown).await;
        });

        let mut connected = false;
        for _ in 0..160 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if client.status().await.state == "connected" {
                connected = true;
                break;
            }
        }
        assert!(connected, "client should be connected");

        let mut payload = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Ok(p) = client.control_rpc(ControlMethod::Health).await {
                payload = Some(p);
                break;
            }
        }
        assert_eq!(
            payload,
            Some(ControlPayload::Health { ok: true }),
            "in-band $control RPC health"
        );

        // Simulate a closed/dropped control channel stream
        if let Some(ch) = client.control.write().await.as_ref() {
            ch.close();
        }
        assert!(client.control.read().await.as_ref().unwrap().is_closed());

        // The next control_rpc call must transparently self-heal and succeed!
        let recovered = client.control_rpc(ControlMethod::Health).await.unwrap();
        assert_eq!(
            recovered,
            ControlPayload::Health { ok: true },
            "should recover seamlessly after control channel was closed"
        );

        shutdown_tx.send(true).unwrap();
    }
}
