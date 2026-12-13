# Native contracts and storage

[Change guide](../refactoring.md)

## Client configuration and redb

- `prism/client_config.rs` owns flat form defaults, patch rules and conversions to profile and app settings. The old Rust imports under `admin` and `storage` remain public. Existing table names and JSON keys are preserved. Empty identity maps are omitted.
- In `storage/client.rs` selection, merging and writing happen under one redb write lock. A patch selects before merging. A start inherits the old selection before switching IDs. Even an empty patch materializes a profile. Start retains the submitted token for dialing and uses the existing fallback priorities for persistence. Space-padded IDs retain the legacy second row. Avoid reassembling these steps with individual public writes.

- `ClientSelection` matches the embedded profile ID in table order. The first valid row wins without a selected ID. An explicit ID that has no match uses defaults. A direct key lookup does not implement this rule for old rows. Complete saves skip profile decoding. Patches read until the first match. Only a full snapshot needs the list. Select `storage::active_selection_uses_the_first_matching` on the contracts target.

- For a focused run use `cargo test --locked -p prism_native --test contracts -- storage::` and `cargo test --locked -p prism_native --lib -- storage::client`. The tests use temporary files and synchronize four writers with a barrier. Against the pre-storage library at `d638111`, first-use device IDs, independent patches and scoped session totals each failed 10/10 runs. At `3b94bef` all eight storage contracts passed 10/10 runs. Selection across two profiles passed before and after. The measurements cover only the schedules exercised by those runs.
- The tests that modify the built-in Minecraft defaults take the same test-only lock. Keep other tests parallel.

- The desktop uses `load_client_state` and `save_client_state` for the whole list and settings in one transaction. An empty list means deletion. Reject unreadable rows and key/ID mismatches before a replacement can drop data. `ClientIdentity` contains display data only. Editing a server or signing out clears the obsolete credential and identity. The sparse panel patch still preserves masked tokens. Check `desktop_snapshot_is_atomic desktop_editor_rejects_partial desktop_profile_patch` on the contracts target.

## Public records and commands

- Keep persisted types in `client_config` and `identity`, service records in `services` and optimizer counters in `telemetry/optimizer`. Existing Rust paths re-export their definitions. Storage loads the rows without importing HTTP, tunnel sessions or the live authentication manager.
- `client_api` owns the HTTP panel's local lifecycle and sparse updates. `client_config::form_fields!` declares ordered fields for flat state and patch records. Check `cargo test --locked -p prism_native --test contracts -- flat_state_and_patch partial_patches_preserve_tokens`. The desktop writes a complete snapshot through storage and uses the tunnel library directly.
- `control/types.rs` owns typed operations and argument conversion. The desktop builds requests in `prism-gui/src/admin_api.rs`. Check the cases in `tests/contracts/admin_requests.json` with `cargo test --locked -p prism_native --test contracts -- management_parameters_round_trip v1_method_tags_features_and_session_policy`. Any new enum variant can require downstream Rust callers to extend exhaustive matches.
- `cargo test --locked -p prism_native --test contracts -- explicit_module_dependencies_stay_acyclic` checks explicit Rust paths and grouped imports, excluding test modules. Treat the tunnel submodules as separate owners. The original source reports `auth → storage → admin → auth`. The check does not expand macros, resolve every alias or model dynamic calls.

## Management and access

- `ControlMethod::feature` and `requires_session` define v1 negotiation and access. The control channel checks them before subscription or dispatch. A protected method needs an admin even without a configured provider. `admin/session.rs` owns HTTP bearer failures, the panel fallback and profile enrichment. Check with `cargo test --locked -p prism_native --lib -- control::channel::tests::subscriptions_and_panel` and `cargo test --locked -p prism_native --test contracts -- admin::member_sessions`.
- `connections.close` is method index 22. It requires an admin and the negotiated `FEATURE_CLOSE_CONNECTION` bit. Existing request and response indices are stable. Check `closing_connection_requires_admin_and_drops_stream` and `close_before_poll_and_reused_ids` on the library target.
- Control still receives a concrete manager and byte stream from the tunnel. The manager and transport definitions have no dependency on the channel. Replacing the public watch fields with a new trait would affect external implementers.
- `admin/oauth.rs`, `admin/accounts.rs` and `admin/client.rs` own separate HTTP concerns. Select `admin::oauth`, `accounts::` or `redaction::` on the contracts target. Account role and service rules are changed under one write guard. HTTP redaction leaves stored tokens untouched and handles multibyte strings.
- `auth/tokens.rs` issues and verifies credentials. Rotation keys on owner and nonempty trimmed device ID across token types. Initial last use is zero for the legacy admin API and creation time for sessions. Check with `cargo test --locked -p prism_native --lib -- issuance_preserves_legacy test_device_token_rotation test_legacy_token_fallback`.
- `control/channel/pending.rs` owns request IDs, replies and the shutdown watch. Cancelling an unanswered call previously leaked a slot, and closing during a stalled write left senders blocked. The five cancellation, close, wrap and late response cases passed ten repeated runs. Use `cargo test --locked -p prism_native --lib -- cancelling_control_calls control_close_releases late_responses wrapping_request_ids`.
- `tunnel/client/rpc.rs` serializes handshake and authentication. Normal requests release the lock before dispatch. The controller still owns explicit reauthentication and retry delays. `cargo test --locked -p prism_native --lib -- test_client_e2e_in_band_control_rpc optional_auth_` checks eight simultaneous replacement requests and masked credentials.
