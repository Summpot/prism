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

Started at `4d5b0d5` on Windows x64, Rust 1.100.1, .NET SDK 11.0.100 targeting net10.0. In the latest 100 commits at that revision the locale files each changed 23 times, Rust admin 16, desktop overview 15 and both the native bridge and combined admin pages 11. The two Rust targets contain the same core module tree. All 198 CLI unit names also appear in the 200 library tests. Both targets stay in the full suite. Switching the CLI to the library would change tracing targets from `prism::prism::…` to `prism_native::prism::…`, including filter behavior. Ten desktop sites constructed the full native patch. Seven pages managed their own refresh timers.

- First `cargo test --locked --workspace --no-default-features` at `RUST_LOG=warn` passed 197/200 library tests. Two required INFO logs and one observed the catalog before LAN publication. Unchanged executables at `RUST_LOG=info` passed 200/200 (library, serial) and 198/198 (CLI, parallel).
- `dotnet test tests/Prism.Tests` covers desktop contracts. The first 12 passed against the original generated bindings.
- `cargo fmt --all -- --check` already reports differences in 32 files. Compare changed files and keep unrelated formatting out of each batch.
- `python tools/check_messages.py` checks locale keys, interpolation and AXAML indexer bindings without a native build.

## Focused checks

- Use `cargo test --locked --test contracts admin::` for HTTP errors and OAuth state. Select `control::` for v1 tags and authorization policy, `cli::` for startup precedence and `storage::` for old redb rows. The tests use loopback, generated temporary databases and a shared session JSON fixture. No real provider is contacted.
- Use `dotnet test tests/Prism.Tests --filter FullyQualifiedName~OptimizerTuningTests` for presets. Select the equivalent test class for bindings, links, patches, navigation, middleware forms, polling or channel choices. The first build generates the native bindings.
- Admin view models live by page in `src/ViewModels/Admin`. Update RPC methods and their wire types together in `src/Services/Admin`. The public namespace and client stay the same. New JSON roots also need `AdminJsonContext.cs`. Splitting its attributes across partial declarations caused duplicate generated hint names.
- Use `ClientConfigChanges.Empty with { ... }` for sparse native updates. A missing value preserves existing state. An empty patch can still change the selected profile.
- Use `tests/contracts/loopback.json` for both native service-index mappings and desktop targets. Catalog updates, session refresh and metrics have separate tests. Overview includes the latest sample after disconnect and retains the historical ratio. Traffic only counts a running session and recomputes the ratio.

## Persistence and concurrency

- `prism/client_config.rs` owns flat form defaults, patch rules and conversions to profile and app settings. The old Rust imports under `admin` and `storage` remain public. Persisted table names and JSON keys did not change.
- In `storage/client.rs` selection, merging and writing happen under one redb write lock. A patch selects before merging. A start inherits the old selection before switching IDs. Even an empty patch materializes a profile. Start retains the submitted token for dialing and uses the existing fallback priorities for persistence. Space-padded IDs retain the legacy second row. Avoid reassembling these steps with individual public writes.
- For a focused run use `cargo test --locked --test contracts storage::` and `cargo test --locked --lib storage::client`. The tests use temporary files and synchronize four writers with a barrier. Against the pre-storage library at `d638111`, first-use device IDs, independent patches and scoped session totals each failed 10/10 runs. At `3b94bef` all eight storage contracts passed 10/10 runs. Selection across two profiles passed before and after. The measurements cover only the schedules exercised by those runs.
- The tests that modify the built-in Minecraft defaults take the same test-only lock. Keep other tests parallel.

## Native boundaries

- Keep persisted types in `client_config` and `identity`, service records in `services` and optimizer counters in `telemetry/optimizer`. The old public import paths re-export these definitions for downstream users. There is no scheduled removal. Storage can load these rows without importing HTTP, tunnel sessions or the live authentication manager.
- `client_api` owns local client commands shared by the HTTP panel and UniFFI. `ffi/management` handles outbound HTTP and RPC. `admin` handles inbound HTTP and panel calls. A change to the RPC arguments has consumers in `control/types.rs`, `ffi/management.rs`, the desktop service and `tests/contracts/admin_requests.json`.
- `middleware/schema` reads the component schema. `middleware_settings` builds effective values and persists changes before publishing updates. Select a built-in for desktop edits and a named target for remote edits. Custom overrides can be saved remotely even when schema lookup returns 404. Check with `cargo test --locked --test contracts middleware::`.
- `ControlMethod::feature` and `requires_session` define v1 negotiation and access. The control channel checks them before subscription or dispatch. A protected method needs an admin even without a configured provider. `admin/session.rs` owns HTTP bearer failures, the panel fallback and profile enrichment. Check with `cargo test --locked --lib control::channel::tests::subscriptions_and_panel` and `cargo test --locked --test contracts admin::member_sessions`.
- Control still receives a concrete manager and byte stream from the tunnel. The manager and transport definitions have no dependency on the channel. Replacing the public watch fields with a new trait would affect external implementers.
- Asset priority and signature presence belong to `tools/update_manifest.cjs`. Run `node --test tools/update_manifest.test.cjs` for fallback order and missing signatures. Before extraction, 500 generated directory listings with a fixed clock gave byte-identical JSON from both implementations. That comparison did not sign, upload or install a release.

## Runtime changes

- `config/files.rs` resolves paths and writes first-run defaults. `app/reload.rs` builds all middleware chains before publishing routes, then TCP settings, then the polling schedule. These are still separate publications. A load or chain failure retains the previous state. Static topology changes still require a restart. Run `cargo test --locked --lib app::reload::tests::` for manual requests, polling and failure recovery.
- `AdminState::request_reload` sequences HTTP and RPC requests under the same watch write lock. The consumer may coalesce requests. In a four-writer run the earlier library returned 1,010 distinct numbers for 1,024 requests. The revised case passed ten consecutive runs. Use `cargo test --locked --test contracts reload::`.
- `tunnel/client/controller.rs` serializes attach, restart and stop across controller clones. Status reads stay available while a join is pending. A stop paused during restart returned prematurely in ten out of ten runs with the old implementation and waited in all ten with the new one. `cargo test --locked --lib controller::tests::` also covers optional login. Explicit login and a failed optional login preserve their original results.
- `admin/oauth.rs`, `admin/accounts.rs` and `admin/client.rs` own separate HTTP concerns. Select `admin::oauth`, `accounts::` or `redaction::` on the contracts target. Account role and service rules are changed under one write guard. HTTP redaction leaves stored tokens untouched and handles multibyte strings.
- `config/optimizer.rs` owns defaults and the strict file representation. `tunnel/optimizer/settings.rs` resolves per-direction values. `tunnel/protocol::clamp_window_log` enforces the wire bounds. A file with an omitted window inherits the global value, while a constructed default sets both directions explicitly. Use `cargo test --locked --test contracts optimizer::` for file, wire and schema checks.

## Configuration and external consumers

- `config/routes.rs` handles legacy route aliases. `config/tunnel.rs` handles inherited credentials and transport options. Keep separate raw TLS section names because Serde includes them in type errors. Try `cargo test --locked --lib config::tunnel::tests::` for old files, empty values and malformed sections.
- `config/access.rs` resolves legacy auth and panel settings. Allowing unauthenticated tunnels does not grant panel access. The same login comparison feeds admission and role selection, which remain different policies.
- `tunnel/negotiator.rs` owns the automatic discovery order. A protocol supplied by URL, an explicit configuration, a published record and an empty discovery result still have different alias or fallback rules. Select `negotiator::tests::automatic_order` and `explicit_schemes_and_transport_options` on the library target.
- `config/acme.rs` resolves provider settings. Issuer presets and paths belong to `acme`. `app/certificates.rs` chooses complete endpoint pairs and schedules active renewal. A disabled renewal task used to finish and end the supervisor. With a local certificate the CLI exited after 6.55 s before the fix and stayed alive until the 9 s observation ended afterwards. Check with `cargo test --locked --lib app::certificates::tests::`. No external certificate was issued.
- `ffi/updates.rs` resolves the requested channel before the stored one. An explicit empty string still wins. Checking does not write. Installing retains the best-effort preflight save. `updater.rs` compares versions and verifies downloads. `tests/contracts/update_platforms.json` is shared with the manifest builder. Select `ffi::updates::tests::`, `updater::tests::` or `node --test --test-name-pattern platform tools/update_manifest.test.cjs`. The native client also recognizes Windows ARM64, outside the current build matrix.

## Shutdown and publication

- A stop watch is state. `shutdown::wait_for_shutdown` observes an existing stop, ignores false notifications and stops on loss of the owner. Legacy forever-running wrappers keep a sender alive. Test with `cargo test --locked --lib proxy_observes_shutdown renewal_observes_shutdown auto_listener_observes_a_stop`. All three timed out against the earlier library and passed five repeated runs after migration.
- Optional control event sources behave differently. A missing or closed source goes quiet after its last unseen change. The event loop ends when the control session drops its reader. Select `only_unseen_changes` and `losing_the_session_receiver` in the library tests.
- `tunnel/manager.rs` changes provider ownership under a single registry lock, then notifies subscribers and waits for the old session to close. The oldest remaining provider keeps priority over a replacement. Before the change, a paused close blocked reads in both registries and four writers produced a version of 636 for 1,024 notifications in one run. All three cases passed ten repeated runs afterwards. Run `cargo test --locked --lib tunnel::manager::tests::`.

## Live connections and datagrams

- The client publishes its active session, actual transport and catalog together. `tunnel/client/ingress.rs` retains just the compiled middleware, client-side optimizer preferences, connection snapshot and metrics. The settings token is not copied into each listener. After disconnect the status page keeps the last catalog while LAN announcements clear. Use `cargo test --locked --lib test_client_e2e_proxy_stream_and_optimizer local_ingress_prefers`.
- `SessionRegistry::track_scoped` attaches a registration to the transfer. Explicit public registry calls remain available. A loopback transfer cancelled after its first byte used to leave a row. Test with `cargo test --locked --lib cancelling_a_live_transfer scoped_registrations_share`.
- `proxy/udp.rs` owns the queued direct and tunnel peers. Eviction closes a queue and drains accepted packets. The two old queue tests timed out even after the sender went away. A separate duplex test consumed a partial reply before sending local data and lost the reply. `tunnel/connector.rs` now releases the local socket on tunnel EOF. The proxy still uses a fixed receive buffer and the connector can grow its buffer up to the wire limit. Run `cargo test --locked --lib direct_udp_drains tunnel_udp_drains outgoing_traffic_cannot_discard udp_connector_releases`.
- `net::udp_peer_entry` enforces the same per-listener peer limit introduced for both paths in `41c7732`. Existing peers still work at capacity. Queued forwarding and pinned auto-listeners keep distinct idle defaults of 30 and 60 seconds. Check with `cargo test --locked --lib udp_peer_limit_rejects idle_udp_eviction udp_listener_reuses`.
- In `tunnel/autolisten`, reconciliation compares the requested endpoint and its handler parameters. Dropping a pinned UDP flow stops its reader even when the parent listener is aborted. Use `cargo test --locked --lib reconcile_keeps_equivalent pinned_udp_flows_end`.
- `proxy/transfer.rs` owns TCP session registration, header and captured bytes after dialing. Four loopback cases for fixed and routed transfers with and without PROXY v2 passed before and after extraction. Run `cargo test --locked --lib fixed_and_routed_transfers rewrite_uses_the_dialed`.
- `RegisteredService::optimizer_enabled` decides which services opt in. `OptimizerConfig::for_stream` takes service tuning first. A client may override the dictionary and set a common window that affects downlink. A local comparison against the previous calculation matched for 1,440 inputs. Run `cargo test --locked --lib service_optimization_preserves stream_uses_service_tuning`.
- `auth/tokens.rs` issues and verifies credentials. Rotation keys on owner and nonempty trimmed device ID across token types. Initial last use is zero for the legacy admin API and creation time for sessions. Check with `cargo test --locked --lib issuance_preserves_legacy test_device_token_rotation test_legacy_token_fallback`.

## Calls and execution limits

- `control/channel/pending.rs` owns request IDs, replies and the shutdown watch. Cancelling an unanswered call previously leaked a slot, and closing during a stalled write left senders blocked. The five cancellation, close, wrap and late response cases passed ten repeated runs. Use `cargo test --locked --lib cancelling_control_calls control_close_releases late_responses wrapping_request_ids`.
- `tunnel/client/rpc.rs` serializes handshake and authentication. Normal requests release the lock before dispatch. The controller still owns explicit reauthentication and retry delays. `cargo test --locked --lib test_client_e2e_in_band_control_rpc optional_auth_` checks eight simultaneous replacement requests and masked credentials.
- `middleware/engine.rs` budgets one instance and one memory per Wasm store. The 50 ms ticker now holds a weak engine reference between ticks. Previously the final engine stayed alive after its owner dropped. `cargo test --locked --lib epoch_ticker a_live_session_still cloned_and_default_hosts` checks release, actual interrupts, fuel reset and the memory limit. The original fallback for engine initialization failure remains unchanged.
- `middleware/compression.rs` preserves all six compression import names. Encoding requires space. Decoding may grow linear memory within the established limits. Zero capacity has different meanings in these two cases. Select `compression_hosts_preserve host_deflate_compress host_lz4_compress` in the library tests.
- `tunnel/optimizer/writer.rs` owns framing, partial writes and byte counts. AsyncWrite accounts for each poll separately. The explicit frame API measures the whole drain. `cargo test --locked --lib both_writer_paths_ test_writer_records_link_drain test_lane_compressors lane_contexts_inherit` exercises these boundaries. A separate local old/new comparison matched 192 mixed streams byte for byte across window, level, threshold, control and dictionary changes.

## Work queue

- Done · desktop patch and preset ownership, polling, routes, management client and middleware boundaries. Original library tests now pass at WARN with per-test INFO capture and a bounded wait for both catalog and LAN publication. Legacy rows and v1 control behavior are pinned.
- Done · build-only dependencies, client configuration ownership, atomic storage updates, catalog and session refresh boundaries.
- Done · native record dependencies, HTTP and UniFFI client operations, remote management, middleware updates, session policy and manifest generation.
- Done · account changes, HTTP redaction, first-run settings, reload ownership, tunnel lifecycle and optimizer defaults.
- Done · update selection, transport options, certificate startup, cancellation and provider ownership.
- Done · connection snapshots, TCP and UDP lifetime, per-stream optimizer overrides and token issuance.
- Done · control cancellation, config fixtures, Wasm host limits, codec imports and shared writer state.
- Next · desktop profile and activation ownership, remaining review and interface comparisons.
- Decisions left open · deleting the last profile can skip saving the new list. Deleting the active profile can select a replacement without persisting removal. Choose the empty-list behavior and the authority for concurrent list replacement before changing these destructive operations.
- Decisions left open · raw TCP currently applies the idle timeout to the whole transfer. The Tokio copy path ignores the configured buffer size. Completing the attached headless client task can end the supervisor. Changing timeout semantics, copy behavior or service lifetime needs product direction.
- Decisions left open · desktop sends `connections.close` but this server has no such v1 method. Blank token patches preserve stored tokens, including the current sign-out request. Overview and traffic use different lifetime ratios. The strict client optimizer schema omits four options accepted by the parser. Changing a wire method, sign-out retention, displayed metric or accepted schema needs a separate decision.
- Compatibility · HTTP and RPC issue OAuth state differently. Local and remote middleware writes have distinct eligibility. Desktop channel selection accepts mixed case while native endpoint selection only treats exact `dev` as preview.
