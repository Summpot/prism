# Release and packaging

[Change guide](../refactoring.md)

## Versions, updates and signing

- `tools/release_metadata.sh` computes the artifact name components and release metadata. Run `bash tools/release_metadata.test.sh` for branch, manual and tag cases. An untagged manual release keeps the base manifest version even though its filenames include the commit.

- `crates/prism/build.rs` uses PRISM_COMMIT_HASH, then GITHUB_SHA, then the checkout's short revision. A build without any of these uses `unknown`. The build script tracks both variables, the source and available Git HEAD and reflog paths, including linked worktrees.

- `ffi/updates.rs` resolves the requested channel before the stored one. An explicit empty string still wins. Checking does not write. Installing retains the best-effort preflight save. `updater.rs` compares versions and verifies downloads. `tests/contracts/update_platforms.json` is shared with the manifest builder. Select `ffi::updates::tests::`, `updater::tests::` or `node --test --test-name-pattern platform tools/update_manifest.test.cjs`. The native client also recognizes Windows ARM64, outside the current build matrix.
- Asset priority and signature presence belong to `tools/update_manifest.cjs`. Run `node --test --test-name-pattern "fallbacks|missing" tools/update_manifest.test.cjs` for fallback order and missing signatures. Before extraction, 500 generated directory listings with a fixed clock gave byte-identical JSON from both implementations. That comparison did not sign, upload or install a release.

- Only the existing Minisign step receives signing credentials. The platform jobs prepare packages. Neither the local checks below nor the manifest fixtures require a private key.

## Platform packages

- The release workflow selects targets and passes version variables. Keep each set of commands in `packaging/windows/package.ps1`, `packaging/macos/package.sh` or `packaging/linux/package.sh`. The Windows job dot-sources its script. Check the PowerShell parser on Windows, use `bash -n` for each shell script, and run `actionlint .github/workflows/build-release.yml` for orchestration.

- `packaging/linux/AppRun` is copied into the AppImage. Keep it and the container entrypoint LF-terminated on Windows checkouts. Test argument forwarding with a stub in a temporary AppDir. No image build is needed for that check.

- Windows release builds run the managed `Category=Contract` subset with empty selection treated as failure. The application owns native compilation. The test host does not build the same static library a second time.

## Container

- `Dockerfile` stages the workspace manifests and placeholder targets before fetching dependencies. The build layer uses the Rust toolchain file, build script, native sources and embedded middleware. When adding workspace members or compile-time assets, review both COPY stages. Keep the runtime user, entrypoint, ports and workdir unchanged when tuning the build cache.

- Both architecture-specific images and the combined manifest reuse the `backend-metadata` step through a [YAML anchor](https://docs.github.com/en/actions/reference/workflows-and-actions/reusing-workflow-configurations#yaml-anchors-and-aliases). Both jobs need the same image name and tags. The architecture suffix stays in the single-architecture job.
