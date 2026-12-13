# Prism change guide

Start from the [workspace setup](../README.md) for the pinned sibling CPUI checkout. Run the focused examples from the repository root. Native paths are relative to `crates/prism/src/prism`. Desktop paths are relative to `crates/prism-gui/src`. The [重构与验证记录](refactoring-report.md) links the commit ranges, historical measurements and current limits.

## Paths and owners

| Change | Follow the call, then test the boundary |
| --- | --- |
| [Headless startup and reload](refactoring/runtime.md) | CLI or container → file configuration and paths → supervisor → router, Wasm chains and live TCP settings. Topology changes need a restart. |
| [Data plane](refactoring/connections.md) | Proxy listeners → routing or forwarding → local upstream or tunnel manager. Registration, connector and client share v1 and transport implementations. The catalog drives discovery and listeners. |
| [Middleware and compression](refactoring/middleware.md) | File or desktop preferences → effective values → negotiated limits → pipeline, queues and streams → telemetry. Wire limits take precedence. |
| [Management](refactoring/native.md) | HTTP and in-band `$control` share admin state. The channel enforces feature and session checks. HTTP owns bearer checks, OAuth state consumption and HTTP errors. |
| [Desktop](refactoring/desktop.md) | `desktop` acquires the instance. Views use the model. `backend` drives I/O through the native library and `admin_api`. The [migration matrix](desktop.md) maps prior workflows to current pages. |
| [Persistence](refactoring/native.md) | redb stores profiles, app settings, counters, middleware overrides and auth state. The desktop owns window preferences and the one-time legacy profile import. |
| [External integrations](refactoring/release.md) | The updater and packaging share version and platform fixtures. Embedded and on-disk Wasm, the companion, ACME/DNS and container entrypoints also consume paths, names and formats. |

## Focused checks

- `cargo test --locked -p prism_native --test contracts -- explicit_module_dependencies_stay_acyclic v1_method_tags_features_and_session_policy` checks dependency and wire boundaries. Use the narrow filter beside the changed rule in the linked guides.
- `cargo test --locked -p prism-gui --bin prism-gui -- legacy_fallback_imports_once real_tunnel_control_reuses` checks storage and an actual loopback session. Use `PRISM_GUI_WORKDIR` when launching the app for manual checks.
- `python tools/check_messages.py` checks catalog structure, duplicate keys, placeholders and parity. `cargo check --locked -p prism-gui --tests` compiles the generated strings and callers.

## Decisions and work queue

- Implemented in the desktop integration. The Rust desktop replaces the managed project and generated bridge. A successful full-list save persists an empty collection. Signing out clears the selected credential and cached identity. An admin can close a live session only when supported by the peer.
- Retained for compatibility. Remote middleware resets still apply live if deletion fails, with a warning that the stored value could return. Local edits surface that failure. A durable acknowledgement for remote callers needs an explicit contract decision. HTTP and RPC retain different OAuth state handling.
- Product decisions pending. Define trust and precedence before allowing file-based sidecar handshakes. Decide whether raw TCP should time out on inactivity or total duration, how the Tokio copy path should honor configured buffer size and whether an attached headless client may end the supervisor.
- Compatibility decisions pending. The strict client optimizer schema omits four options the parser accepts. A token creation result may arrive after its dialog closes. Decide whether to expand the schema and where to present that one-time secret before changing either contract.
