#!/usr/bin/env bash
set -euo pipefail

export GITHUB_SHA=0123456789abcdef
export GITHUB_REF_TYPE=branch GITHUB_REF_NAME=master CHANNEL=dev
base=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml)

check_release() {
  local version=$1 cli=$2 channel=$3 tag=$4 title=$5 prerelease=$6
  [[ "$(bash packaging/version.sh)" == "$version" ]]
  [[ "$(bash packaging/version.sh build)" == "PRISM_VERSION=$version
CLI_ASSET_VERSION=$cli" ]]
  [[ "$(bash packaging/version.sh release)" == "channel=$channel
tag_name=$tag
release_name=$title
prerelease=$prerelease
version=$version" ]]
}

check_release "$base-dev.0123456" dev-0123456 dev dev "Prism Development Build" true
CHANNEL=release
check_release "$base" dev-0123456 release release "Prism Release" false
GITHUB_REF_TYPE=tag GITHUB_REF_NAME=v2.3.4-rc.1 CHANNEL=dev
check_release 2.3.4-rc.1 v2.3.4-rc.1 release v2.3.4-rc.1 "Prism v2.3.4-rc.1" false

for bad in v1 v1.2.3- v1.2.3-a..b v1.2.3/other $'v1.2.3\nBAD=true'; do
  if GITHUB_REF_NAME="$bad" bash packaging/version.sh release 2>/dev/null; then
    echo 'Accepted an invalid release tag' >&2
    exit 1
  fi
done
