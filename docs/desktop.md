# Prism desktop

Run `cargo run --locked -p prism-gui` after following the [workspace setup](../README.md). The separate `prism` executable runs the headless service. Both use the same Rust tunnel and storage code.

## Connect and switch servers

Enter a host, a host and port, a bracketed IPv6 address or a share link in Overview. Automatic negotiation is the default. To choose a transport, select WebTransport, QUIC, TCP, KCP/UDP, WebSocket, WSS or [Yggdrasil](yggdrasil.md#desktop). Profiles also lets you configure a listener, credentials and Minecraft LAN discovery. A running tunnel stays on its original server until you confirm a switch.

Yggdrasil requires local peering settings in `yggdrasil.toml` beside `desktop_ui.json`. Enter a bracketed Yggdrasil node address with a virtual port. The latency test uses the same node. Peers, passwords and identity files stay outside the profile and the share link.

Import accepts pasted text, the clipboard and files. You can supply one link per line, a JSON profile or an array of profiles. The import limit is 1 MiB and 500 profiles. Review the destination and any supplied credentials before accepting. For example, `prism://relay.example.org:7000?name=Studio&transport=tcp&listen=127.0.0.1%3A25565&fake_lan=0` disables LAN broadcasts. Copy share link omits credentials. Reimporting the same link reuses its profile. Changing the server clears the old saved credential unless you explicitly supplied a different one.

The admin console uses the current tunnel. Sign in with GitHub or a token, or continue as a guest when permitted. If the browser does not return to Prism, paste the callback URL or code into the same sign-in dialog. An automatic code callback must match the pending OAuth state. A legacy token callback requires confirmation and server verification. Returning to the other workspace restores its previous page.

## Migration matrix

The first column identifies the previous views, dialogs and services. The destinations are in [the desktop crate](../crates/prism-gui/src/). Client and server operations share presentation components while keeping separate data, permissions and pending edits.

| Previous surface | Current destination and behavior |
| --- | --- |
| MainWindow, NavigationService | The collapsible sidebar groups client and admin pages. Each workspace remembers its page. Connection and account state remain visible across routes. |
| ClientOverview | Overview combines quick connect, paste and clear, profile selection, connect, cancel, disconnect, actual transport, uptime, identity, sign-in and sign-out. Copy server or discovered service addresses. Inspect protocol, mapping, masquerade host and listener availability. |
| ClientProfiles | Profiles supports search, sort, create, edit, revert, delete, latency test, select, connect, import preview and sharing. Unsaved edits and destructive actions have explicit confirmation. |
| ClientTraffic, SparklineControl | Overview and Traffic share session and lifetime counters, reset, raw and wire bytes, savings and live Canvas charts. Traffic expands both directions, latency percentiles and maximums, compression and batch triggers. |
| ClientLogs | Logs provides severity and text filters, timestamp, target, message, wrapping, follow, jump to bottom, copy, export and clear. |
| ClientMiddleware | Middleware lists modules and descriptions, enabled state, typed fields, effective configuration, validation, save, reset and unsaved changes. |
| ClientOptimizer | Optimizer provides enablement, four presets, custom Zstandard level, adaptive flush, interval, buffer threshold, reset, reconnect and a shortcut to Traffic. |
| Settings | Appearance covers English, Simplified Chinese, system, light, dark, accent and density. Startup covers launch at login, silent start, automatic connection and tray behavior. Updates covers automatic checks, release and development channels, release notes and installation. About shows version, architecture, device ID with copy and the project link. LAN discovery belongs to the profile. |
| AdminReady, EmptyState, ErrorBanner | Disconnected pages offer connection controls in place. Verification, login, insufficient privileges, loading, no records, no matches and errors have distinct states and recovery actions. |
| AdminOverview | Console Overview shows health, endpoint, configuration path, counts, savings and a service preview with drill-downs and reload feedback. |
| AdminConnections | Connections shows identifiers, clients, hosts, upstreams, duration, raw and wire totals, optimizer details and confirmed disconnection. Older relays without negotiated close support report that limitation. |
| AdminTunnelServices | Tunnel services includes primary-only filtering, protocol, client, role, route, local and remote addresses, masquerade and details. |
| AdminTraffic | Server traffic includes live sessions, throughput history, aggregate savings, directional batching percentiles and connector drill-down. |
| AdminConnectors | Connectors groups services by client, including unattached entries, counts, role, remote endpoint and routes. |
| AdminMiddleware | Server middleware uses the same editor as the client through remote control requests. Refresh protects drafts. |
| AdminRuntime | Runtime reports health and the configuration path. Confirm reload and inspect the resulting sequence or error. |
| AdminUsers, CreateTokenDialog, EditUserDialog | Users and tokens includes session details, searchable and sortable lists, role changes, service rules, token owner, type, expiry, one-time copy, last use and confirmed revocation. Revoking the active credential signs out the profile on success. |
| Client services and remote commands | Typed Rust requests use the in-band `$control` channel. Read requests can reauthenticate once. Mutations are never automatically replayed. Refresh and pause apply to the current page. |
| App, Program, DesktopService, PrismLinkService | A single instance receives forwarded arguments and browser callbacks. The tray shows or hides the window, toggles the tunnel and quits. Windows uses per-user registration, Linux uses XDG and macOS uses the application bundle and native URL events. |
| Updater | Settings checks GitHub release manifests. Prism verifies the downloaded asset with Minisign before stopping the tunnel for installation. Windows in-app updates use the setup executable. MSI and portable ZIP files are separate downloads. Package-managed installations may require updating through the package manager. |

## Data and testing

The desktop reuses `prism.redb` for profiles, settings, device identity, lifetime statistics and middleware. Windows and macOS use the Prism project’s local data directory. Linux reuses a writable existing database in `/var/lib/prism`, otherwise it uses the user’s XDG data directory under `prism`. On first database creation, the legacy `profiles.json` can be imported once. Keep backups private because profiles can contain credentials. If the store cannot be read, the app warns that changes are temporary.

The user configuration directory contains `prism/desktop_ui.json` for language, theme, accent, density, sidebar, window size and close behavior. Set `PRISM_GUI_WORKDIR` to an isolated directory for development. This changes the instance ID and avoids changing protocol registration and login items.

The [module guide](refactoring/desktop.md) lists focused checks for profiles, the control channel, single-instance activation and the headless CPUI harness. Set `PRISM_RENDER_DIR` to an absolute path to save rendered frames. On Linux, run the separate tray test in a disposable session with `xvfb-run -a dbus-run-session -- cargo test --locked -p prism-gui --test linux_desktop -- --ignored silent_launch_tray_activation_and_close_to_tray`.
