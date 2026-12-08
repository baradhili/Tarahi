#!/usr/bin/env bash
# Print the release version a workflow run builds with (#528):
#
#   bash packaging/release-version.sh [<ref name>]  → the version, on stdout
#   bash packaging/release-version.sh --self-test   → table check, non-zero on a miss
#
# release.yml calls this in its linux, windows and macos jobs. The
# version is the tag name without its "v" — vX.Y.Z, or a CI-iteration
# prerelease vX.Y.Z.<letter> — and any other ref runs as "0.1.0", the
# workspace version. That fallback is what lets the weekly dry-run on
# main, or a hand-dispatched one on a branch, build a full set of
# packages.
#
# The whole name is matched, not only its first character. The guard
# this replaces — case "$VER" in [0-9]*) — let "526-arch-pkginfo-check"
# through as a version, and the rpm step rejected it after the whole
# build had run. With no argument the ref name comes from
# GITHUB_REF_NAME. bash 3.2 compatible: the macos runner's /bin/bash.
set -euo pipefail

# What a non-release ref builds as; [workspace.package] in Cargo.toml.
fallback="0.1.0"

release_version() {
  local name="${1#v}"
  if [[ "$name" =~ ^[0-9]+\.[0-9]+\.[0-9]+(\.[A-Za-z])?$ ]]; then
    printf '%s\n' "$name"
  else
    printf '%s\n' "$fallback"
  fi
}

if [[ "${1:-}" == "--self-test" ]]; then
  # check <ref name> <expected version>
  failed=0
  check() {
    local got
    got="$(release_version "$1")"
    if [[ "$got" == "$2" ]]; then
      echo "ok    $1 -> $got"
    else
      echo "FAIL  $1 -> $got, expected $2" >&2
      failed=1
    fi
  }
  check v0.2.22 0.2.22                      # a release tag
  check v0.2.23.a 0.2.23.a                  # a CI-iteration prerelease tag
  check 0.2.17 0.2.17                       # a version-named branch: the older dry-run refs
  check v0.2.0 0.2.0
  check main 0.1.0                          # the weekly dry-run
  check dryrun-526-arch-pkginfo-check 0.1.0
  check 528-release-version-guard 0.1.0     # the regression: a digit first, not a version
  check v0.2 0.1.0
  check v0.2.22-rc1 0.1.0
  check 0.2.23.123 0.1.0
  check 0.2.23.ab 0.1.0
  check "" 0.1.0
  exit "$failed"
fi

release_version "${1:-${GITHUB_REF_NAME:-}}"
