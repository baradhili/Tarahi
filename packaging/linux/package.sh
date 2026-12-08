#!/usr/bin/env bash
# Stage the FHS tree the tarahi Linux tarball installs from, and pack it (#512):
#
#   $DIST/tarahi-<version>-linux-<arch>.tar.gz   plain tree (usr/ under a top-level dir)
#
# The tree is gridcraft's staging-root model: one root — usr/bin/tarahi +
# usr/bin/tarahi-cli (the CLI rides every Linux format, like
# gridcraft-cli) —, the desktop entry, the full hicolor set (#424), MIME
# registration for .vsdx/.vstx/.vssx, and the license/doc set from
# collect-licenses.sh — feeding the tarball. The .pkg.tar.zst Arch asset
# packages FROM this tarball (the arch job's generated PKGBUILD), so
# Arch packaging cannot drift from the shipped tree; a future Flatpak
# leg would consume it the same way. The deb/rpm/AppImage keep their own
# builders (cargo-deb, cargo-generate-rpm, linuxdeploy) but share every
# staged file's source under packaging/, so the formats stay in lockstep
# by construction.
#
# The CLI installs as tarahi-cli everywhere (#512 decision): the crate
# builds it as `dc` for development (cargo run -p dc), but the shipped
# name is tarahi-cli — /usr/bin/dc is the classic desk calculator in
# Debian/Ubuntu and Arch, and a tarahi package owning that path would
# conflict with it.
#
# Usage: packaging/linux/package.sh [--skip-build] [--version X.Y.Z]
#
# Needs: cargo (unless --skip-build), tar, install. Optional:
# desktop-file-validate (the desktop-file-utils package) — CI installs it
# and fails the build on an invalid entry, local runs just skip it.
# Override the output directory with DIST=<dir> (default: <root>/dist).
# Build on an old distro (CI: the ubuntu:22.04 release container) so the
# binaries keep the release glibc floor (#261).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DIST="${DIST:-$ROOT/dist}"

SKIP_BUILD=0
VERSION="${TARAHI_VERSION:-}"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --version)
      [[ -n "${2:-}" ]] || { echo "error: --version needs a value" >&2; exit 2; }
      VERSION="$2"
      shift 2
      ;;
    -h | --help) sed -n '2,25p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

# The version lives in exactly one place: [workspace.package] in the root
# Cargo.toml. (awk, not cargo metadata, to keep the script usable before
# any build — same trick gridcraft's packaging/env.sh uses.)
if [[ -z "$VERSION" ]]; then
  VERSION="$(awk '
    /^\[/ { in_pkg = ($0 == "[workspace.package]") ; next }
    in_pkg && $1 == "version" { gsub(/[" ]/, "", $3); print $3; exit }
  ' "$ROOT/Cargo.toml")"
fi
[[ -n "$VERSION" ]] || { echo "error: could not read the workspace version from $ROOT/Cargo.toml" >&2; exit 1; }

ARCH="$(uname -m)"
case "$ARCH" in
  aarch64 | arm64) ARCH=aarch64 ;;
  x86_64) ;;
  *) echo "unsupported architecture $ARCH" >&2; exit 2 ;;
esac
BASENAME="tarahi-$VERSION-linux-$ARCH"

echo "==> Tarahi $VERSION for Linux $ARCH: staging root + $BASENAME.tar.gz"

if [[ "$SKIP_BUILD" = 0 ]]; then
  (cd "$ROOT" && cargo build --release --locked -p dc-ui -p dc)
fi
for bin in tarahi dc; do
  [[ -x "$ROOT/target/release/$bin" ]] || { echo "error: target/release/$bin not built (run without --skip-build)" >&2; exit 1; }
done

WORK="$ROOT/target/linux-package"
STAGE="$WORK/root"
rm -rf "$WORK"

# ---- stage an FHS tree -----------------------------------------------------------------------
install -Dm755 "$ROOT/target/release/tarahi" "$STAGE/usr/bin/tarahi"
# dc ships under the tarahi-cli name (see the header comment).
install -Dm755 "$ROOT/target/release/dc" "$STAGE/usr/bin/tarahi-cli"
install -Dm644 "$ROOT/packaging/tarahi.desktop" "$STAGE/usr/share/applications/tarahi.desktop"
install -Dm644 "$ROOT/packaging/tarahi.mime.xml" "$STAGE/usr/share/mime/packages/tarahi.xml"
# The full hicolor set rides as a tree (#424); the deb/rpm list the same
# files one by one because their asset tables predate the tree.
mkdir -p "$STAGE/usr/share/icons"
cp -R "$ROOT/packaging/icons/hicolor" "$STAGE/usr/share/icons/"
mkdir -p "$STAGE/usr/share/doc/tarahi"
cp "$ROOT/README.md" "$STAGE/usr/share/doc/tarahi/"
bash "$ROOT/packaging/collect-licenses.sh" "$STAGE/usr/share/doc/tarahi"

# CI installs desktop-file-utils and fails here on an invalid entry; a
# local run without it proceeds (the desktop file is the same one the
# deb/rpm/AppImage ship, so it is validated on every release leg anyway).
if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate "$STAGE/usr/share/applications/tarahi.desktop"
fi

# ---- .tar.gz ---------------------------------------------------------------------------------
# A top-level directory named after the asset keeps extraction from
# scattering usr/ into the caller's CWD; unpacked, the tree drops
# straight onto /usr (or anywhere else, prefix-free).
mkdir -p "$WORK/tar/$BASENAME" "$DIST"
cp -R "$STAGE/usr" "$WORK/tar/$BASENAME/"
tar -C "$WORK/tar" -czf "$DIST/$BASENAME.tar.gz" "$BASENAME"
echo "wrote $DIST/$BASENAME.tar.gz"

# The CLI smoke test runs from the staged root, the way the Arch package
# will run it: a tarahi-cli that cannot even print its version has no
# business riding any format (#512 — gridcraft smoke-runs gridcraft-cli
# the same way).
"$STAGE/usr/bin/tarahi-cli" --version
echo "==> done"
ls -lh "$DIST"
