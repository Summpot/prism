# Prism change guide

Follow the links to the owning modules and their focused checks. Run the examples from the repository root. The paths in the native sections are relative to `crates/prism/src` or its `prism` module.

See the [重构与验证记录](refactoring-report.md) for commit ranges, historical examples and measured comparisons against `4d5b0d5`.

## Paths and owners

| Change | Follow the call, then test the boundary |
| --- | --- |
| [Headless startup and reload](refactoring/runtime.md) | CLI and Docker entrypoint → runtime paths and file config → app supervisor → router, Wasm chains and live TCP parameters. Listener and tunnel topology remains static. |
| [Data plane](refactoring/connections.md) | Proxy listeners → routing or forwarding → local upstream or tunnel manager. Server registration, connector and client share the v1 protocol and transport implementations. Discovery and auto-listen consume the catalog. |
| [Compression](refactoring/middleware.md) | File or desktop preferences → runtime optimizer → negotiated protocol limits → pipeline, lane queues and streams → telemetry. On-wire limits take precedence over tuning. |
| [Management](refactoring/native.md) | HTTP routes and the in-band `$control` dispatcher share admin state. The channel negotiates features and enforces session requirements. HTTP bearer checks, OAuth state consumption and HTTP errors stay at the HTTP boundary. |
| [Desktop](refactoring/desktop.md) | Program and App handle single-instance activation and links. Avalonia pages use NativeClientService for local UniFFI calls and AdminApiClient for remote RPC through the active client. AXAML, generated bindings, JSON source generation and both message catalogs are consumers. |
| [Persistence](refactoring/native.md) | redb tables store profiles, app settings, active ID, counters, middleware overrides and auth state. Legacy JSON profile fallback and public Rust paths are compatibility contracts. |
| [External integrations](refactoring/release.md) | Embedded and on-disk Wasm, the companion agent, ACME/DNS, updater, installers, entrypoint and release workflow also consume paths, names and formats. Keep trust checks and public wire formats stable. |

## Focused checks

- Use `cargo test --locked --test contracts -- admin::` for HTTP errors and OAuth state. Select `control::` for v1 tags and authorization policy, `cli::` for startup precedence and `storage::` for old redb rows. The tests use loopback, generated temporary databases and a shared session JSON fixture. No real provider is contacted.
- Use `dotnet test tests/Prism.Tests --filter FullyQualifiedName~OptimizerTuningTests` for presets. Select the equivalent test class for bindings, links, patches, navigation, middleware forms, polling or channel choices. The first build generates the native bindings.
- Use `ClientConfigChanges.Empty with { ... }` for sparse native updates. A missing value preserves existing state. An empty patch can still change the selected profile.
- Use `tests/contracts/loopback.json` for both native service-index mappings and desktop targets. Catalog updates, session refresh and metrics have separate tests. Overview includes the latest sample after disconnect and retains the historical ratio. Traffic only counts a running session and recomputes the ratio.

## Baseline

Started at `4d5b0d5` on Windows x64, Rust 1.100.1, .NET SDK 11.0.100 targeting net10.0. In the latest 100 commits at that revision the locale files each changed 23 times, Rust admin 16, desktop overview 15 and both the native bridge and combined admin pages 11. The two Rust targets contain the same core module tree. All 198 CLI unit names also appear in the 200 library tests. Both targets stay in the full suite. Switching the CLI to the library would change tracing targets from `prism::prism::…` to `prism_native::prism::…`, including filter behavior. Ten desktop sites constructed the full native patch. Seven pages managed their own refresh timers.

- First `cargo test --locked --workspace --no-default-features` at `RUST_LOG=warn` passed 197/200 library tests. Two required INFO logs and one observed the catalog before LAN publication. Unchanged executables at `RUST_LOG=info` passed 200/200 (library, serial) and 198/198 (CLI, parallel).
- `dotnet test tests/Prism.Tests` covers desktop contracts. The first 12 passed against the original generated bindings.
- `cargo fmt --all -- --check` already reports differences in 32 files. Compare changed files and keep unrelated formatting out of each batch.
- `python tools/check_messages.py` checks locale keys, interpolation and AXAML indexer bindings without a native build.

## Work queue

- Checked · native, desktop, persistence, transport, Wasm, DNS, updater and release boundaries. The linked pages list focused checks. Remaining changes below need decisions before implementation.

- Decisions left open · introducing file-based sidecar handshakes would require a trust and precedence policy. Middleware reset currently tolerates a failed deletion from storage.
- Decisions left open · deleting the last profile can skip saving the new list. Deleting the active profile can select a replacement without persisting removal. Choose the empty-list behavior and the authority for concurrent list replacement before changing these destructive operations.
- Decisions left open · raw TCP currently applies the idle timeout to the whole transfer. The Tokio copy path ignores the configured buffer size. Completing the attached headless client task can end the supervisor. Changing timeout semantics, copy behavior or service lifetime needs product direction.
- Decisions left open · desktop sends `connections.close` but this server has no such v1 method. Blank token patches preserve stored tokens, including the current sign-out request. Overview and traffic use different lifetime ratios. The strict client optimizer schema omits four options accepted by the parser. Changing a wire method, sign-out retention, displayed metric or accepted schema needs a separate decision.
- Compatibility · HTTP and RPC issue OAuth state differently. Local and remote middleware writes have distinct eligibility. Desktop channel selection accepts mixed case while native endpoint selection only treats exact `dev` as preview.

- Decisions left open · a token creation response can include a one-time secret. Decide where a late response belongs if the originating dialog has closed before changing this flow.
