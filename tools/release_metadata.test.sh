#!/usr/bin/env bash
set -euo pipefail

export GITHUB_SHA=0123456789abcdef
export GITHUB_REF_TYPE=branch GITHUB_REF_NAME=master REQUESTED_CHANNEL=dev

check() {
  local actual
  actual="$(bash tools/release_metadata.sh "$1")"
  if [[ "$actual" != "$2" ]]; then
    printf 'Unexpected %s metadata for %s (%s)\n%s\n' \
      "$1" "$GITHUB_REF_NAME" "$REQUESTED_CHANNEL" "$actual" >&2
    exit 1
  fi
}

dev_build='desktop=0.1.0-dev.0123456
clean=0.1.0
headless=dev-0123456
base=0.1.0'
check build "$dev_build"
check release 'channel=dev
tag_name=dev
release_name=Prism Development Build
prerelease=true
version=0.1.0-dev.0123456'

REQUESTED_CHANNEL=release
check build "$dev_build"
check release 'channel=release
tag_name=release
release_name=Prism Release
prerelease=false
version=0.1.0'

GITHUB_REF_TYPE=tag GITHUB_REF_NAME=v2.3.4-rc.1 REQUESTED_CHANNEL=dev
check build 'desktop=2.3.4-rc.1
clean=2.3.4
headless=v2.3.4-rc.1
base=0.1.0'
check release 'channel=release
tag_name=v2.3.4-rc.1
release_name=Prism v2.3.4-rc.1
prerelease=false
version=2.3.4-rc.1'
