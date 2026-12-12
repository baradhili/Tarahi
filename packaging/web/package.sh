#!/usr/bin/env bash
# Build the browser version and zip it:  $DIST/tarahi-web-<version>.zip
#
# Usage: packaging/web/package.sh [--skip-build]
#
# Needs: trunk (cargo install trunk --version 0.21.14 --locked) and
# the wasm32-unknown-unknown target. The zip holds a self-contained
# static site in tarahi-web-<version>/ that works from any URL path
# and inside an <iframe>. Hosting notes: packaging/web/HOSTING.md.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
DIST="$ROOT/dist/web"

# The version grammar lives in packaging/release-version.sh (#528):
# a tag's vX.Y.Z[.<letter>], or 0.1.0 for any other ref. CI exports
# TARAHI_VERSION; a local run resolves it the same way.
VERSION="${TARAHI_VERSION:-$(bash "$ROOT/packaging/release-version.sh")}"

if [[ "${1:-}" != "--skip-build" ]]; then
  command -v trunk >/dev/null || { echo "error: trunk not found (cargo install trunk --version 0.21.14 --locked)" >&2; exit 1; }
  [[ -f "$ROOT/crates/dc-web/index.html" ]] || { echo "error: crates/dc-web/index.html missing (the web app isn't set up yet)" >&2; exit 1; }
  # --dist/--public-url here, so the output doesn't depend on Trunk.toml
  # (which should agree: public_url = "./").
  (cd "$ROOT/crates/dc-web" && trunk build --release --dist "$DIST" --public-url ./)
fi

[[ -f "$DIST/index.html" ]] || { echo "error: $DIST/index.html missing; run without --skip-build" >&2; exit 1; }
# Paths must be relative so the site works under any prefix
# (public_url = "./" in Trunk.toml).
if grep -Eq '(src|href)="/[^/]' "$DIST/index.html"; then
  echo "error: $DIST/index.html has root-absolute URLs; it would break when served from a sub-path" >&2
  exit 1
fi

NAME="tarahi-web-$VERSION"
WORK="$ROOT/target/web-package"
rm -rf "$WORK"
mkdir -p "$WORK/$NAME"
cp -R "$DIST/." "$WORK/$NAME/"
# Sample server configs (MIME type, caching, compression); harmless
# where unused. HOSTING.md rides along for the deployer.
cp "$HERE/_headers" "$HERE/.htaccess" "$WORK/$NAME/"
cp "$HERE/HOSTING.md" "$WORK/$NAME/"
rm -f "$ROOT/dist/$NAME.zip"
(cd "$WORK" && zip -qr9 "$ROOT/dist/$NAME.zip" "$NAME")
echo "wrote dist/$NAME.zip"
ls -lh "$ROOT/dist/$NAME.zip"
