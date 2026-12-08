#!/usr/bin/env bash
# Build tarahi's Arch package (.pkg.tar.zst) FROM the shipped Linux
# tarball with makepkg (#512):
#
#   packaging/arch/build-pkg.sh <tarahi-<version>-linux-<arch>.tar.gz> [<output dir>]
#     → <output dir>/tarahi-<version>-linux-<arch>.pkg.tar.zst   (default output dir: dist)
#
# The gridcraft/craft-common arch-package model: the PKGBUILD's source()
# IS the release tarball and makepkg checks its sha256, so Arch
# packaging cannot drift from the shipped tree. Both x86_64 and aarch64
# packages build on the same x86_64 host — the package wraps the
# prebuilt per-arch tarball, so the target arch is stamped through a
# generated makepkg.conf (CARCH override) rather than a native or
# emulated Arch build host.
#
# CI has no makepkg, so the script re-execs itself inside the pinned
# archlinux:base-devel container (docker or podman); on a real Arch
# host with makepkg it builds directly. Either way makepkg runs as a
# non-root user — it refuses root.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Pinned for release reproducibility (#461 discipline — the same pin
# craft-common's arch-package action carries). Fully qualified so podman
# resolves it too (podman rejects unqualified short names). Bump
# deliberately by re-recording the digest of the current
# archlinux:base-devel tag:
#   docker manifest inspect archlinux:base-devel
# and say why in the PR.
ARCH_IMAGE="docker.io/library/archlinux:base-devel@sha256:949ecb1661609ab7e8f6854ba03efd62792e7a796313738e94b040c095c20d91"

usage() { sed -n '2,18p' "$0"; exit "${1:-0}"; }
[[ $# -ge 1 && $# -le 2 ]] || usage 2
case "${1:-}" in -h | --help) usage 0 ;; esac

tarball="$1"
out_dir="${2:-dist}"
[[ -f "$tarball" ]] || { echo "error: tarball not found: $tarball" >&2; exit 1; }

# ---- re-exec into the container when makepkg is missing (the CI path) ------------------------
if [[ "${TARAHI_ARCH_BUILD_INNER:-0}" != 1 ]] && ! command -v makepkg >/dev/null; then
  CONTAINER_CLI="$(command -v docker || command -v podman || true)"
  [[ -n "$CONTAINER_CLI" ]] || {
    echo "::error::neither makepkg nor a container runtime (docker/podman) was found to build the Arch package" >&2
    exit 1
  }
  mkdir -p "$out_dir"
  exec "$CONTAINER_CLI" run --rm \
    --tmpfs /tmp \
    -e TARAHI_ARCH_BUILD_INNER=1 \
    -v "$(pwd):/workspace" \
    -v "$(cd "$HERE/../.." && pwd)/packaging:/packaging:ro" \
    -w /workspace \
    "$ARCH_IMAGE" \
    bash "/packaging/arch/build-pkg.sh" "$tarball" "$out_dir"
fi

# ---- makepkg refuses root: run the build as an unprivileged builder --------------------------
run_as() {
  # $1 = script to run. As root (the container path), a builder user is
  # created and the script runs under runuser with a writable HOME; a
  # local non-root makepkg host runs it as-is.
  if [[ "$(id -u)" -eq 0 ]]; then
    id -u builder &>/dev/null || useradd -m -s /bin/bash builder
    chown -R builder "$work"
    runuser -u builder -- env HOME=/home/builder bash "$1"
  else
    bash "$1"
  fi
}

# ---- derive everything from the tarball name -------------------------------------------------
# The name is the single input: version, arch and the source basename
# all come from it, so the generated PKGBUILD cannot disagree with the
# asset it wraps.
name="$(basename "$tarball")"
if [[ "$name" =~ ^tarahi-([0-9]+\.[0-9]+\.[0-9]+[A-Za-z0-9.]*)-linux-(x86_64|aarch64)\.tar\.gz$ ]]; then
  version="${BASH_REMATCH[1]}"
  arch="${BASH_REMATCH[2]}"
else
  echo "error: tarball name does not match tarahi-<version>-linux-<arch>.tar.gz: $name" >&2
  exit 1
fi
# pkgver uses the tilde form: vX.Y.Z.<letter> prerelease tags become
# X.Y.Z~<letter>, which pacman's vercmp sorts before X.Y.Z — the same
# package-version convention the deb/rpm release steps apply.
pkgver="$version"
if [[ "$pkgver" =~ ^([0-9]+\.[0-9]+\.[0-9]+)\.([A-Za-z0-9]+)$ ]]; then
  pkgver="${BASH_REMATCH[1]}~${BASH_REMATCH[2]}"
fi
# Everything substituted into the PKGBUILD is validated against a safe
# grammar first — makepkg sources it as bash.
[[ "$pkgver" =~ ^[A-Za-z0-9._+~]+$ ]] || { echo "error: invalid pkgver derived from tarball name: $pkgver" >&2; exit 1; }
sha256="$(sha256sum "$tarball" | cut -d' ' -f1)"
[[ "$sha256" =~ ^[a-f0-9]{64}$ ]] || { echo "error: could not hash $tarball" >&2; exit 1; }

work="$(mktemp -d /tmp/tarahi-arch.XXXXXX)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/build"
cp "$tarball" "$work/build/$name"

# CARCH/CHOST pin the target arch regardless of the build host — this
# is what lets one x86_64 container stamp aarch64 into .PKGINFO. The
# package itself has nothing host-arch-specific in it (no compiling).
cat > "$work/makepkg.conf" <<EOF
if [[ -f /etc/makepkg.conf ]]; then
  source /etc/makepkg.conf
fi
CARCH=$(printf '%q' "$arch")
CHOST=$(printf '%q' "${arch}-unknown-linux-gnu")
PKGEXT='.pkg.tar.zst'
COMPRESSZST=(zstd -c -T0 --ultra -20 -)
EOF

sed -e "s|@VERSION@|$version|g" \
  -e "s|@PKGVER@|$pkgver|g" \
  -e "s|@ARCH@|$arch|g" \
  -e "s|@TARBALL@|$name|g" \
  -e "s|@SHA256@|$sha256|g" \
  "$HERE/PKGBUILD.in" > "$work/build/PKGBUILD"
# pkgrel is the template's to set (pkgrel=1 in PKGBUILD.in), so it is
# read back from the generated PKGBUILD: the banner and the metadata
# check below carry exactly what makepkg was handed.
pkgrel="$(sed -n 's/^pkgrel=//p' "$work/build/PKGBUILD")"

# ---- build and verify ------------------------------------------------------------------------
echo "==> building tarahi $pkgver-$pkgrel for $arch from $name"
cat > "$work/run-makepkg.sh" <<EOF
set -euo pipefail
cd "$work/build"
makepkg --config "$work/makepkg.conf" --nodeps --clean --force
EOF
run_as "$work/run-makepkg.sh"

shopt -s nullglob
built=("$work/build"/*.pkg.tar.zst)
shopt -u nullglob
[[ ${#built[@]} -eq 1 ]] || { echo "::error::expected exactly one built package, found ${#built[@]}" >&2; exit 1; }
pkg_file="${built[0]}"

# Verify the metadata says what we claim: right package, right version,
# right arch — the one field a CARCH override could silently get wrong.
# makepkg writes pkgver as the FULL version, "<pkgver>-<pkgrel>"
# (write_pkginfo hands it get_full_version), so the expected line
# carries pkgrel: the bare "pkgver = <pkgver>" this used to look for
# matches nothing and blocked the v0.2.22 release (#526).
for field in "pkgname = tarahi" "pkgver = $pkgver-$pkgrel" "arch = $arch"; do
  bsdtar -xOf "$pkg_file" .PKGINFO | grep -qxF "$field" || {
    echo "::error::package metadata is missing '$field'" >&2
    exit 1
  }
done
# And the payload is the tarball's tree: both binaries present (the
# CLI under its shipped tarahi-cli name).
for path in usr/bin/tarahi usr/bin/tarahi-cli usr/share/applications/tarahi.desktop; do
  bsdtar -tf "$pkg_file" | grep -qxF "$path" || {
    echo "::error::package does not contain $path" >&2
    exit 1
  }
done

mkdir -p "$out_dir"
cp -f "$pkg_file" "$out_dir/tarahi-$version-linux-$arch.pkg.tar.zst"
# The copy may land root-owned through the container path; the runner's
# upload step only needs to read it.
chmod 0644 "$out_dir/tarahi-$version-linux-$arch.pkg.tar.zst"
echo "==> wrote $out_dir/tarahi-$version-linux-$arch.pkg.tar.zst"
