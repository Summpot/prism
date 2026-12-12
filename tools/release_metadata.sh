#!/usr/bin/env bash
# Print GitHub file commands only. The workflow chooses the output file.
set -euo pipefail

base=0.1.0
if [[ "${GITHUB_REF_TYPE:-}" == tag ]]; then
  # Desktop packages omit the tag prefix. Headless downloads keep the tag.
  desktop="${GITHUB_REF_NAME#v}"
  headless="$GITHUB_REF_NAME"
else
  short="${GITHUB_SHA:0:7}"
  desktop="$base-dev.$short"
  headless="dev-$short"
fi

case "${1:-}" in
  build)
    printf 'desktop=%s\nclean=%s\nheadless=%s\nbase=%s\n' \
      "$desktop" "${desktop%%-*}" "$headless" "$base"
    ;;
  release)
    version="$desktop"
    if [[ "${GITHUB_REF_TYPE:-}" == tag ]]; then
      channel=release
      tag="$GITHUB_REF_NAME"
      name="Prism $tag"
    elif [[ "${REQUESTED_CHANNEL:-}" == release ]]; then
      # An untagged manual release keeps its historical manifest version,
      # while its downloadable files still contain the commit.
      channel=release
      tag=release
      name="Prism Release"
      version="$base"
    else
      channel=dev
      tag=dev
      name="Prism Development Build"
    fi
    prerelease=false
    if [[ "$channel" == dev ]]; then prerelease=true; fi
    printf 'channel=%s\ntag_name=%s\nrelease_name=%s\nprerelease=%s\nversion=%s\n' \
      "$channel" "$tag" "$name" "$prerelease" "$version"
    ;;
  *)
    echo "Usage: $0 build|release" >&2
    exit 2
    ;;
esac
