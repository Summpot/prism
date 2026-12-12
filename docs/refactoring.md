# Prism change guide

## Paths and owners

| Change | Follow the call, then test the boundary |
| --- | --- |
| Headless startup and reload | CLI and Docker entrypoint → runtime paths and file config → app supervisor → router, Wasm chains and live TCP parameters. Listener and tunnel topology remains static. |
| Data plane | Proxy listeners → routing or forwarding → local upstream or tunnel manager. Server registration, connector and client share the v1 protocol and transport implementations. Discovery and auto-listen consume the catalog. |
| Compression | File or desktop preferences → runtime optimizer → negotiated protocol limits → pipeline, lane queues and streams → telemetry. On-wire limits take precedence over tuning. |
| Management | HTTP routes and the in-band `$control` dispatcher share admin state. The channel negotiates features and enforces session requirements. HTTP bearer checks, OAuth state consumption and HTTP errors stay at the HTTP boundary. |
| Desktop | Program and App handle single-instance activation and links. Avalonia pages use NativeClientService for local UniFFI calls and AdminApiClient for remote RPC through the active client. AXAML, generated bindings, JSON source generation and both message catalogs are consumers. |
| Persistence | redb tables store profiles, app settings, active ID, counters, middleware overrides and auth state. Legacy JSON profile fallback and public Rust paths are compatibility contracts. |
| External integrations | Embedded and on-disk Wasm, the companion agent, ACME/DNS, updater, installers, entrypoint and release workflow also consume paths, names and formats. Keep trust checks and public wire formats stable. |

## Baseline

Started at `4d5b0d5` on Windows x64, Rust 1.100.1, .NET SDK 11.0.100 targeting net10.0. In the latest 100 commits at that revision the locale files each changed 23 times, Rust admin 16, desktop overview 15 and both the native bridge and combined admin pages 11. The two Rust targets contain the same core module tree. All 198 CLI unit names also appear in the 200 library tests. Both targets stay in the full suite. Switching the CLI to the library would change tracing targets from `prism::prism::…` to `prism_native::prism::…`, including filter behavior. Ten desktop sites manually construct the full native patch. Seven pages manage their own refresh timers.

- First `cargo test --locked --workspace --no-default-features` at `RUST_LOG=warn` passed 197/200 library tests. Two required INFO logs and one observed the catalog before LAN publication. Unchanged executables at `RUST_LOG=info` passed 200/200 (library, serial) and 198/198 (CLI, parallel).
- `dotnet test tests/Prism.Tests` covers desktop contracts. The first 12 passed against the original generated bindings.
- `cargo fmt --all -- --check` already reports differences in 32 files. Compare changed files and keep unrelated formatting out of each batch.
- `python tools/check_messages.py` checks locale keys, interpolation and AXAML indexer bindings without a native build.

## Work queue

- Done · locale contract check in the test job.
- Next · shared client and storage rules, management adapters, configuration and traffic paths, desktop settings and admin page ownership.
- Review separately · desktop sends `connections.close` but this server has no such v1 method. Adding an operation or removing a button needs a product and protocol decision. Preserve existing HTTP versus RPC OAuth state policy and remote versus local middleware write eligibility.
