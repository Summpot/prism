# Configuration and runtime

[Change guide](../refactoring.md)

## Startup and reload

- The CLI invokes the library. Existing `RUST_LOG=prism::prism=...` directives are translated for the library. Consumers filtering raw target fields should expect `prism_native::prism::…`. Version stamping is covered by the [release guide](release.md).

- `config/files.rs` resolves paths and writes first-run defaults. `app/reload.rs` builds all middleware chains before publishing routes, then TCP settings, then the polling schedule. These are still separate publications. A load or chain failure retains the previous state. Static topology changes still require a restart. Run `cargo test --locked -p prism_native --lib -- app::reload::tests::` for manual requests, polling and failure recovery.
- `AdminState::request_reload` sequences HTTP and RPC requests under the same watch write lock. The consumer may coalesce requests. In a four-writer run the earlier library returned 1,010 distinct numbers for 1,024 requests. The revised case passed ten consecutive runs. Use `cargo test --locked -p prism_native --test contracts -- reload::`.

- `runtime_paths::user_project_dirs` keeps the installed per-user identity for config, application data and legacy profiles. Linux keeps system-wide server paths. Only the legacy JSON store tries the older qualifier. Check the paths with the library filter `defaults_keep_the_installed_config`.

- `config/files.rs` shares the first-run schema and help. The TOML and YAML examples shipped with the project have intentional differences. Generated first-run settings must agree after removing the unique token. Check `config::first_run_creates_distinct` and `config::shipped_examples_require_auth` on the contracts target.

- `config/routes.rs` handles legacy route aliases. `config/tunnel.rs` handles inherited credentials and transport options. Keep separate raw TLS section names because Serde includes them in type errors. Try `cargo test --locked -p prism_native --lib -- config::tunnel::tests::` for old files, empty values and malformed sections.
- `config/access.rs` resolves legacy auth and panel settings. Allowing unauthenticated tunnels does not grant panel access. The same login comparison feeds admission and role selection, which remain different policies.

## Discovery, providers and certificates

- `tunnel/negotiator.rs` owns the automatic discovery order. A protocol supplied by URL, an explicit configuration, a published record and an empty discovery result still have different alias or fallback rules. Select `negotiator::tests::automatic_order` and `explicit_schemes_and_transport_options` on the library target.
- `config/acme.rs` resolves provider settings. Issuer presets and paths belong to `acme`. `app/certificates.rs` chooses complete endpoint pairs and schedules active renewal. A disabled renewal task used to finish and end the supervisor. With a local certificate the CLI exited after 6.55 s before the fix and stayed alive until the 9 s observation ended afterwards. Check with `cargo test --locked -p prism_native --lib -- app::certificates::tests::`. No external certificate was issued.
- `doh.rs` defines record codes and response decoding. ACME and tunnel discovery preserve different fallback conditions. The Cloudflare client selects the first longest zone suffix and shares the record format for create and update. Check `cargo test --locked -p prism_native --lib --test contracts -- cloudflare:: doh_discovery_filters` against loopback fixtures. Delete failures remain best effort.

## Shutdown and publication

- A stop watch is state. `shutdown::wait_for_shutdown` observes an existing stop, ignores false notifications and stops on loss of the owner. Legacy forever-running wrappers keep a sender alive. Test with `cargo test --locked -p prism_native --lib -- proxy_observes_shutdown renewal_observes_shutdown auto_listener_observes_a_stop`. All three timed out against the earlier library and passed five repeated runs after migration.
- Optional control event sources behave differently. A missing or closed source goes quiet after its last unseen change. The event loop ends when the control session drops its reader. Select `only_unseen_changes` and `losing_the_session_receiver` in the library tests.
- `tunnel/manager.rs` changes provider ownership under a single registry lock, then notifies subscribers and waits for the old session to close. The oldest remaining provider keeps priority over a replacement. Before the change, a paused close blocked reads in both registries and four writers produced a version of 636 for 1,024 notifications in one run. All three cases passed ten repeated runs afterwards. Run `cargo test --locked -p prism_native --lib -- tunnel::manager::tests::`.
