# Release and packaging

[Change guide](../refactoring.md) · [Build prerequisites](../../README.md)

## Versions and updates

- `packaging/version.sh` reads the workspace version. Its `build` output stamps both binaries via `PRISM_VERSION` and keeps CLI filenames on their existing tag or `dev-<commit>` suffix. Its `release` output supplies channel, tag, display name and manifest version. Check `bash packaging/version.test.sh`.
- `crates/prism/build.rs` resolves the commit from `PRISM_COMMIT_HASH`, `GITHUB_SHA` or the checkout, including a linked worktree. The fallback is `unknown`. The desktop uses the same library version as the CLI.
- `packaging/manifest.mjs` accepts the expected filename and a nonempty signature file for each platform. A portable executable cannot stand in for an installer. Both languages use `tests/contracts/update_platforms.json`. Run `node --test --test-name-pattern "signed packages|installers never|unsigned archive" packaging/manifest.test.mjs`.
- `updater.rs` checks the version, channel and platform keys. `updater/install.rs` validates the asset and stages only verified bytes. The desktop requests preparation before stopping a session. The advertised URL must match the current platform, CPU and package type before download. Automatic Windows updates use NSIS. MSI and the portable ZIP remain separate downloads. Test with `cargo test --locked -p prism_native --lib -- platform_keys_match signed_assets_must_match selects_only_a_package only_verified_bytes release_channel_compares dev_version_prefers`. Fixture checks do not install a release.
- Only the Minisign step in `.github/workflows/build-release.yml` receives signing credentials. Keep the release and image jobs gated off pull requests. The two Rust jobs check out the same sibling CPUI revision. Tests, binaries and images use the Git submodule at `thirdparty/yggdrasil-rs`. Push changes to the upstream repository before updating the pinned commit in Prism.

## Platform packaging

| Platform | Owner | Local check |
| --- | --- | --- |
| Windows x64 | `packaging/windows/package.ps1` invokes NSIS and optionally WiX 3, then creates the portable ZIP. | Check the setup and MSI payload names, shortcut and quoted `prism://` command. No installer execution is needed. |
| Linux GNU x64 and ARM64 | `packaging/linux/package.sh`, `AppRun` and `debian-runtime.txt` | Compare the extracted binary and launcher with their inputs. Validate the desktop entry. Use the isolated [tray check](desktop.md) for X11 and D-Bus. |
| macOS x64 and ARM64 | `packaging/macos/package.sh` and `Info.plist` | Check the bundle executable, version, protocol and archive name. A macOS host is required for actual packaging and launch. |

Use `actionlint .github/workflows/build-release.yml` for orchestration and `bash -n` on each shell script. Keep `AppRun` and the container entrypoint LF-terminated. The two Linux musl jobs build just the headless executable.

## Container

Run `git submodule update --init --recursive` before building locally. The `Dockerfile` copies the Yggdrasil workspace manifest and crates from the submodule and restricts the Prism workspace to the headless member before fetching dependencies. Cargo prunes unused desktop entries from the copied lockfile in that layer. The build uses `--locked`. Check both COPY stages when changing workspace members, build scripts, embedded middleware or the toolchain. Both architecture jobs and the combined manifest reuse the same `backend-metadata` step. Only the separate images get architecture suffixes.
