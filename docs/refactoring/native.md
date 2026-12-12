# Native contracts and storage

[Change guide](../refactoring.md)

## Client configuration and redb

- `prism/client_config.rs` owns flat form defaults, patch rules and conversions to profile and app settings. The old Rust imports under `admin` and `storage` remain public. Persisted table names and JSON keys did not change.
- In `storage/client.rs` selection, merging and writing happen under one redb write lock. A patch selects before merging. A start inherits the old selection before switching IDs. Even an empty patch materializes a profile. Start retains the submitted token for dialing and uses the existing fallback priorities for persistence. Space-padded IDs retain the legacy second row. Avoid reassembling these steps with individual public writes.

- `ClientSelection` matches the embedded profile ID in table order. The first valid row wins without a selected ID. An explicit ID that has no match uses defaults. A direct key lookup does not implement this rule for old rows. Complete saves skip profile decoding. Patches read until the first match. Only a full snapshot needs the list. Select `storage::active_selection_uses_the_first_matching` on the contracts target.

- For a focused run use `cargo test --locked --test contracts -- storage::` and `cargo test --locked --lib -- storage::client`. The tests use temporary files and synchronize four writers with a barrier. Against the pre-storage library at `d638111`, first-use device IDs, independent patches and scoped session totals each failed 10/10 runs. At `3b94bef` all eight storage contracts passed 10/10 runs. Selection across two profiles passed before and after. The measurements cover only the schedules exercised by those runs.
- The tests that modify the built-in Minecraft defaults take the same test-only lock. Keep other tests parallel.

## Public records and UniFFI

- Keep persisted types in `client_config` and `identity`, service records in `services` and optimizer counters in `telemetry/optimizer`. The old public import paths re-export these definitions for downstream users. There is no scheduled removal. Storage can load these rows without importing HTTP, tunnel sessions or the live authentication manager.
- `client_api` owns local client commands shared by the HTTP panel and UniFFI. `ffi/management` handles outbound HTTP and RPC. `admin` handles inbound HTTP and panel calls. A change to the RPC arguments has consumers in `control/types.rs`, `ffi/management.rs`, the desktop service and `tests/contracts/admin_requests.json`.
- `client_config::form_fields!` owns the 23 ordered fields of native and UniFFI state and patch records. The wire byte count is `u64`. Both expiry fields are single options. Test order and isolated changes with `cargo test --locked --test contracts -- profiles::flat_state_and_patch`. Defaults, persistence and the meaning of a patch remain explicit.
- `PrismClientSession` implements the commands. `default_session!` forwards the global exports. Leave async lookup inside the selected runtime. `NativeApiContractTests` checks all 21 pairs of generated C# signatures. `InitClient` and `OpenExternalUrl` are global. `Workdir` belongs to an instance.
- `cargo test --locked --test contracts -- dependencies::explicit_module` checks explicit Rust paths and grouped imports, skipping test modules. Treat the tunnel submodules as separate owners. The original source reports `auth → storage → admin → auth`. The check does not expand macros, resolve every alias or model dynamic calls. It uses the existing locked version of syn as a development dependency.

## Management and access

- `ControlMethod::feature` and `requires_session` define v1 negotiation and access. The control channel checks them before subscription or dispatch. A protected method needs an admin even without a configured provider. `admin/session.rs` owns HTTP bearer failures, the panel fallback and profile enrichment. Check with `cargo test --locked --lib -- control::channel::tests::subscriptions_and_panel` and `cargo test --locked --test contracts -- admin::member_sessions`.
- Control still receives a concrete manager and byte stream from the tunnel. The manager and transport definitions have no dependency on the channel. Replacing the public watch fields with a new trait would affect external implementers.
- `admin/oauth.rs`, `admin/accounts.rs` and `admin/client.rs` own separate HTTP concerns. Select `admin::oauth`, `accounts::` or `redaction::` on the contracts target. Account role and service rules are changed under one write guard. HTTP redaction leaves stored tokens untouched and handles multibyte strings.
- `auth/tokens.rs` issues and verifies credentials. Rotation keys on owner and nonempty trimmed device ID across token types. Initial last use is zero for the legacy admin API and creation time for sessions. Check with `cargo test --locked --lib -- issuance_preserves_legacy test_device_token_rotation test_legacy_token_fallback`.
- `control/channel/pending.rs` owns request IDs, replies and the shutdown watch. Cancelling an unanswered call previously leaked a slot, and closing during a stalled write left senders blocked. The five cancellation, close, wrap and late response cases passed ten repeated runs. Use `cargo test --locked --lib -- cancelling_control_calls control_close_releases late_responses wrapping_request_ids`.
- `tunnel/client/rpc.rs` serializes handshake and authentication. Normal requests release the lock before dispatch. The controller still owns explicit reauthentication and retry delays. `cargo test --locked --lib -- test_client_e2e_in_band_control_rpc optional_auth_` checks eight simultaneous replacement requests and masked credentials.
