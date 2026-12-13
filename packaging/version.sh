#!/usr/bin/env bash
# The embedded version, GUI assets and manifest must agree. Keep CLI download
# filenames stable for consumers that use the tag or dev-<commit> suffix.
set -euo pipefail

base=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)
if [[ "${GITHUB_REF_TYPE:-}" == tag ]]; then
  version="${GITHUB_REF_NAME#v}"
  channel=release
  tag="$GITHUB_REF_NAME"
  title="Prism $tag"
elif [[ "${CHANNEL:-dev}" == release ]]; then
  version="$base"
  channel=release
  tag=release
  title="Prism Release"
else
  version="$base-dev.${GITHUB_SHA:0:7}"
  channel=dev
  tag=dev
  title="Prism Development Build"
fi
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$ ]]; then
  echo 'Expected a semantic version for the Prism release.' >&2
  exit 1
fi

case "${1:-version}" in
  version) printf '%s\n' "$version" ;;
  build)
    if [[ "${GITHUB_REF_TYPE:-}" == tag ]]; then
      cli="$GITHUB_REF_NAME"
    else
      cli="dev-${GITHUB_SHA:0:7}"
      [[ "$cli" =~ ^dev-[a-fA-F0-9]{7}$ ]] || exit 1
    fi
    printf 'PRISM_VERSION=%s\nCLI_ASSET_VERSION=%s\n' "$version" "$cli"
    ;;
  release)
    prerelease=false
    if [[ "$channel" == dev ]]; then prerelease=true; fi
    printf 'channel=%s\ntag_name=%s\nrelease_name=%s\nprerelease=%s\nversion=%s\n' \
      "$channel" "$tag" "$title" "$prerelease" "$version"
    ;;
  *)
    echo "Usage: $0 [version|build|release]" >&2
    exit 2
    ;;
esac
