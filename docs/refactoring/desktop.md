# Desktop state and activation

[Change guide](../refactoring.md) · [Desktop behavior and migration](../desktop.md)

Paths below are relative to `crates/prism-gui/src`. The CLI and desktop consume the same native Rust library. Build inputs and the CPUI revision are listed in the [README](../../README.md).

## Ownership

| Area | Change here | Boundary to preserve |
| --- | --- | --- |
| Startup and teardown | `desktop.rs`, `integration.rs` and platform modules | Acquire the instance before opening redb. Forward links to the first process. Keep a tray-only process alive only when the tray can restore it. Use `PRISM_GUI_WORKDIR` for an isolated instance. |
| Profiles and links | `profiles.rs`, `links.rs`, `model/dialog.rs` | Select by ID. Keep drafts separate. Review incoming destinations and credentials. Import legacy profiles only on first database creation. Save the complete list and settings together through [storage](native.md). |
| Session and identity | `model/session.rs`, `admin_api.rs` | Reject replies from a different connection or request. Bind OAuth callbacks to the pending state and verify credentials. Reads can recover a session. Mutations must never replay automatically. |
| Work and shutdown | `backend.rs` | A runtime owns tasks, the live client, persistence and shutdown. Watch status and logs. Flush pending writes on exit. Prepare a verified update before stopping a session. |
| Admin pages | `model/console.rs`, `model/tasks.rs`, `views/admin.rs` | Keep filters, selected rows and refresh state scoped to a page. The server enforces roles and features. `extensions.rs` owns typed middleware edits. |
| Monitoring | `logs.rs`, `metrics.rs`, `views/monitoring.rs` | Filter once for display and export. Wrapping changes geometry only. Use the actual service catalog and listener availability for copy actions. |
| Settings | `preferences.rs`, `profiles::UpdateChannel`, `views/settings.rs` | Window preferences live in `desktop_ui.json`. Resolve stored channel IDs case-insensitively without trimming. Unknown IDs fall back to release. The menu and About use one label function. Changing channel invalidates outstanding results. |
| Localization | `build.rs` in the GUI crate, `i18n.rs` and `messages/*.json` at the repository root | Keep keys and placeholders aligned. The generated fields are checked at compile time. |

## Focused checks

Run the following with `cargo test --locked -p prism-gui --bin prism-gui --` followed by the relevant filters. `views/tests.rs` contains shared fixtures. The page-specific cases live under `views/tests/`. Set `PRISM_RENDER_DIR` to an absolute path to capture CPU frames.

| Change | Filters |
| --- | --- |
| Profile persistence | `legacy_fallback_imports_once edits_do_not_leak_credentials bridge_flushes_database_and_prefs` |
| Switching servers and permissions | `stale_auth_and_admin native_console_uses_negotiated real_tunnel_control_reuses` |
| Control wire | `github_discovery_user_edit admin_routes_preserve_scope` |
| Form and schema | `optimizer_and_middleware_apply_real_schema review_shared_settings_and_edit` |
| Logs | `filters_and_export_share_the_same_rows log_search_copy_and_clear` |
| Update selection | `stored_update_channels switching_update_channels settings_change_theme_and_language` |

Use `cargo test --locked -p prism-gui --test activation -- another_process_delivers_deep_links` for cross-process forwarding. On Linux run `xvfb-run -a dbus-run-session -- cargo test --locked -p prism-gui --test linux_desktop -- --ignored silent_launch_tray_activation_and_close_to_tray` in a disposable session. These checks do not install the program, sign a package or exercise a live identity provider.
