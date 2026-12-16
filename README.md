# Prism

High-performance, lightweight L4 reverse proxy and multiplexed tunneling engine written in Rust.

Prism combines the speed and memory safety of Rust with a WebAssembly-powered routing pipeline and modern multiplexed reverse tunneling. It routes arbitrary TCP/UDP traffic dynamically, exposes private services across firewalls without public IPs, and provides centralized management through an administrative REST API and cross-platform desktop GUI.

---

## Key Features

- **Dynamic L4 Reverse Proxy**: Multi-port TCP/UDP listeners with routing based on application handshakes via WebAssembly middlewares (e.g. Minecraft handshake, TLS SNI).
- **Wildcard & Regex Routing**: Route matching with capture group substitution (`$1`, `$2`), load balancing (`round-robin`, `random`, `sequential`), and HAProxy PROXY protocol v2 support.
- **Multiplexed Reverse Tunneling**: Expose internal services to public edge nodes using frp-like reverse tunnels over **QUIC, WebTransport (HTTP/3), WebSocket (WS/WSS), KCP, TCP, UDP, or [Yggdrasil](docs/yggdrasil.md)**.
- **Stream Optimizer**: Continuous real-time Zstandard (zstd) stream compression with adaptive batching, sliding window configuration, and shared dictionary support.
- **Local Service Discovery**: Automatic mDNS advertisement (`*.prism.local`) and Minecraft LAN multicast broadcast reflection (`224.0.2.60:4445`) for zero-config client connections.
- **Automated TLS & DNS**: Built-in ACME (RFC 8555 / Let's Encrypt / ZeroSSL) with Cloudflare DNS-01 challenge and automatic RFC 9460 HTTPS/SVCB record publication.
- **Managed Clustering**: Deploy as `standalone`, `management` (control plane), or `worker` (edge agent) with real-time config synchronization.
- **Native desktop and admin console**. A Rust client built with CPUI shares the tunnel engine with the CLI. It supports GitHub OAuth, access tokens, `prism://` links and remote administration over the in-band `$control` channel.

---

## Quick Start

### Docker Compose

Run Prism as a lightweight headless container:

```yaml
services:
  prism:
    image: ghcr.io/summpot/prism:latest
    # To build locally, initialize the Git submodule first.
    # build: .
    restart: unless-stopped
    environment:
      PRISM_CONFIG: /etc/prism/prism.toml
    volumes:
      - ./prism.toml:/etc/prism/prism.toml:ro
      - prism-data:/var/lib/prism
    ports:
      - "8080:8080" # Admin API
      - "7000:7000" # Tunnel endpoint
      - "25565:25565" # Public proxy listener
volumes:
  prism-data:
```

### Pre-built binaries

Download the package for your platform from [Prism releases](https://github.com/SummPot/Prism/releases). The headless **`prism`** binary runs servers and connectors. The **`prism-gui`** binary opens the desktop client. Desktop binaries use the release version and target triple. Headless downloads keep the existing tag or `dev-<commit>` in the filename.

```sh
./prism --config prism.toml
./prism-gui
```

### Connect from the desktop

1. Enter a server address in **Overview** and press Enter. For a custom listener, transport, token or Minecraft LAN broadcast setting, choose **New profile**.
2. Choose **Sign in** if the relay requires a token or GitHub. The browser can return directly to Prism. If it does not, paste the callback link or code into the open sign-in dialog.
3. Copy a discovered service’s local address into the game or application. **Traffic** and **Logs** help diagnose the connection.
4. Open **Admin console** to manage the same relay. The console checks the connected identity and prompts for administrator access when needed. It does not need a separate management URL.

Use **Copy share link** for a credential-free link such as `prism://relay.example.org:7000?name=Studio&transport=tcp`. **Import** previews links, clipboard text and JSON files. On supported desktops, opening a link brings the running instance forward. The tray menu can show or hide the window, connect, disconnect or quit. Configure startup, close-to-tray, appearance, language and updates in **Settings**.

See the [desktop guide and migration matrix](docs/desktop.md) for data locations, protocol registration, update behavior, supported inputs and a map of the client and admin views.

---

## Configuration

Prism supports **TOML** and **YAML** configuration (`prism.toml`, `prism.yaml`). Configuration files are validated against the schema defined in [`prism.schema.json`](./prism.schema.json).

### 1. Reverse Proxy with WASM Host Routing

Route connections on port `25565` to different backend servers based on the incoming hostname:

```toml
admin_addr = "127.0.0.1:8080"
buffer_size = 32768
upstream_dial_timeout_ms = 5000

# Proxy listener
[[listeners]]
listen_addr = ":25565"
protocol = "tcp"

# Hostname routing table
[[routes]]
host = "mc.example.com"
upstream = "127.0.0.1:25566"
middlewares = ["minecraft"]

[[routes]]
host = "*.play.example.com"
upstreams = ["10.0.0.10:25565", "10.0.0.11:25565"]
strategy = "round-robin"
middlewares = ["minecraft"]

# TLS SNI routing example
[[routes]]
host = "secure.example.com"
upstream = "127.0.0.1:8443"
middlewares = ["tls_sni"]
```

### 2. Reverse Tunnel (Exposing Private Services)

#### Edge Server (`prism-server.toml`)

Listen for incoming tunnel connections over QUIC and TCP, and auto-expose registered service ports:

```toml
admin_addr = "127.0.0.1:8080"

[tunnel]
auth_token = "your-secret-token"
auto_listen_services = true

[[tunnel.endpoints]]
listen_addr = ":7000"
transport = "tcp"

[[tunnel.endpoints]]
listen_addr = ":7001"
transport = "quic"
```

> **Note:** To expose the admin server on all network interfaces (e.g. `admin_addr = "0.0.0.0:8080"`), you must explicitly set `admin_allow_remote = true` and configure an admin credential (`panel_token`, `legacy_token`, or GitHub OAuth).

#### Private Host / Connector (`prism-connector.toml`)

Connect out to the edge server and publish local services:

```toml
[tunnel.connector]
server_addr = "relay.example.com:7001"
transport = "quic"
auth_token = "your-secret-token"

[[tunnel.services]]
name = "minecraft-srv"
proto = "tcp"
local_addr = "127.0.0.1:25565"
remote_addr = ":25565" # Public port exposed on edge server

# Optional continuous zstd stream compression
[tunnel.services.optimizer]
enabled = true
adaptive_flush = true
```

#### Yggdrasil

Set `transport = "yggdrasil"` and configure a local node under `[tunnel.yggdrasil]`.
A single node serves all local endpoints, the connector and the terminal client.
Prism uses a userspace TCP stack and requires no TUN device or host route.
Follow the [two-process example](docs/yggdrasil.md) to create identities, set up
peer links and dial a virtual `[IPv6]:port`. This transport is built into both
binaries. It requires explicit selection.

### 3. Admin API & Authentication

Prism includes an administrative management API. You can secure access using a static bearer token (`panel_token`) or GitHub OAuth.

#### Admin API with Token (`prism.toml`)

```toml
admin_addr = "127.0.0.1:8080"

[auth]
panel_token = "your-admin-panel-secret"
```

#### Admin API with GitHub OAuth

```toml
admin_addr = "127.0.0.1:8080"

[auth.github]
enabled = true
client_id = "your-github-client-id"
client_secret = "your-github-client-secret"
redirect_uri = "http://127.0.0.1:8080/auth/github/callback"
admin_users = ["your-github-username"]
```

---

## CLI & Environment Variables

| Flag                      | Env Var                | Default                    | Description                                                                                                  |
| :------------------------ | :--------------------- | :------------------------- | :----------------------------------------------------------------------------------------------------------- |
| `--config <PATH>`         | `PRISM_CONFIG`         | Auto-detected              | Path to `.toml` / `.yaml` config file. Auto-searches CWD then OS default (`/etc/prism/prism.toml` on Linux). |
| `--workdir <PATH>`        | `PRISM_WORKDIR`        | `/var/lib/prism` (Linux)   | Runtime working directory for state, certs, and redb database.                                                   |
| `--middleware-dir <PATH>` | `PRISM_MIDDLEWARE_DIR` | `<config_dir>/middlewares` | Directory containing `.wat` / `.wasm` middleware files.                                                      |

---

## WebAssembly Middlewares & Companion Agent

- **WASM Middlewares**: Middleware modules (located in `middlewares/` or `<config_dir>/middlewares/`) run inside sandboxed Wasmtime runtimes to parse initial protocol handshakes (`Parse` phase) and optionally rewrite headers (`Rewrite` phase). Standard modules include `minecraft.wat` and `tls_sni.wat`.
- **Minecraft Java Companion Agent**: `agent/prism-agent.jar` is a zero-dependency Java Agent that transparently captures the server's RSA keypair in Minecraft online mode and pushes it to Prism, allowing secure protocol interception and routing.

---

## Building from source

Install [Rust via rustup](https://rustup.rs/), Git and a native C/C++ build toolchain. The repository selects stable Rust with Clippy and rustfmt. Use the MSVC toolchain and Windows SDK on Windows, or Xcode command line tools on macOS. On Debian or Ubuntu, install `build-essential cmake pkg-config libwayland-dev libxkbcommon-dev libfontconfig1-dev`. For portable binaries, install the [desktop runtime libraries](packaging/linux/debian-runtime.txt) as well. The desktop uses the system fonts, so install a CJK font such as `fonts-noto-cjk` for Chinese.

Clone Prism with `git clone --recurse-submodules https://github.com/Summpot/prism.git`. In an existing checkout, run the first command below after pulling to sync the pinned [yggdrasil-rs](thirdparty/yggdrasil-rs) submodule. Cargo also resolves the desktop manifest, so put [CPUI](https://github.com/DEEIX-AI/cpui) next to the Prism checkout at the revision used by [release CI](.github/workflows/build-release.yml).

```sh
git submodule update --init --recursive
git clone https://github.com/DEEIX-AI/cpui.git ../cpui
git -C ../cpui checkout "$(sed -n 's/^  CPUI_REV: //p' .github/workflows/build-release.yml)"
cargo run --locked -p prism-gui
```

Build both release executables in `target/release/` or choose a single package.

```sh
cargo build --locked --release --workspace --bins
cargo build --locked --release -p prism_native --bin prism --no-default-features
cargo build --locked --release -p prism-gui
```

After initializing the submodule, run `docker build -t prism .` or `docker compose build`. The [Dockerfile](Dockerfile) builds the headless package without CPUI.

The [packaging scripts](packaging/) bundle the desktop on Windows, Linux and macOS. Run these checks from the workspace root. The [change guide](docs/refactoring.md) lists the owning modules, focused tests and compatibility decisions.

```sh
python3 tools/check_messages.py
cargo check --locked -p prism-gui --tests
cargo test --locked -p prism-gui --bin prism-gui -- legacy_fallback_imports_once chinese_in_compact_sidebar
cargo test --locked -p prism_native --test contracts -- desktop_profile_patch management_parameters_round_trip
node --test --test-name-pattern "signed packages|installers never|unsigned archive" packaging/manifest.test.mjs
```

The CPUI tests render without a desktop session. Set `PRISM_RENDER_DIR` to an absolute path to save the test frames as PNG files. To launch a separate development instance, set `PRISM_GUI_WORKDIR` to a scratch directory. This also skips protocol registration, login item changes and automatic update checks.

---

## License

The [workspace manifest](Cargo.toml) declares the MIT license.
