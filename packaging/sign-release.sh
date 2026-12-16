#!/usr/bin/env bash
# Sign a release directory and write its SHA256SUMS.txt (#517):
#
#   GPG_PRIVATE_KEY=<ascii-armored secret key> [GPG_PASSPHRASE=<its
#   passphrase>] bash packaging/sign-release.sh DIR
#
# release.yml's release job calls this after the launcher-named copies,
# with the repo's GPG_PRIVATE_KEY / GPG_PASSPHRASE secrets. The key may
# be passphrase-protected — signing runs through loopback pinentry, CI
# has no terminal — and a single sign-capable primary is enough; a
# dedicated signing subkey (an export-secret-subkeys bundle with a stub
# primary) works too. This is the gridcraft / craft-common chain (their
# import-signing-key action and sign-linux.sh) reimplemented for
# Tarahi's all-detached model: no embedded rpm/deb signatures, so
# nothing beyond gpg itself is needed.
#
# The repo pins the signing key's public half in
# packaging/release-signing-key.asc (RELEASE_SIGNING_PUBKEY overrides
# the path — the packaging.yml harness pins throwaway keys there). The
# secret must sign with an identity that pinned key carries: a rotated
# or wrongly pasted GPG_PRIVATE_KEY fails the pin check instead of
# shipping signatures the repo's own published key cannot verify.
#
# What lands in DIR:
#
#   <asset>.asc             armored detached signature, one per asset
#   release-signing-key.asc the public half of the signing key
#   SHA256SUMS.txt          every file in DIR except itself and its .asc
#   SHA256SUMS.txt.asc      the sums' own detached signature
#
# Assets are signed before the checksums are computed, so the sums
# cover the signatures and the key as well (the gridcraft ordering):
# every downloadable file but the checksums themselves is then either
# checksummed or is one. The ArtCraft Launcher (#372) looks assets up
# by exact name in SHA256SUMS.txt, so the extra .asc entries are
# invisible to it.
#
# Every signature is verified before the script returns, against a
# keyring holding ONLY the pinned public key — never the private
# signing keyring.
#
# An empty GPG_PRIVATE_KEY signs nothing and writes bare SHA256SUMS.txt
# — the pre-#517 unsigned behavior, with a warning — so a tag pushed
# before the secret exists still releases (this is defense-in-depth
# parity, not a launcher requirement).
set -euo pipefail

dir="${1:?usage: sign-release.sh DIR}"
key="${GPG_PRIVATE_KEY:-}"
pass="${GPG_PASSPHRASE:-}"
pin="${RELEASE_SIGNING_PUBKEY:-$(dirname "$(readlink -f "$0")")/release-signing-key.asc}"
# Canonicalize the pin before the cd below: a caller may pass a
# relative override (the packaging.yml harness passes pin-a.asc from
# the workspace root), and the pin check runs from inside DIR (#589
# review — the harness's positive cases died on "missing pin" and its
# negative ones passed for that wrong reason).
pin="$(readlink -f "$pin")"
cd "$dir"
rm -f SHA256SUMS.txt SHA256SUMS.txt.asc

# The sums are written OUTSIDE the hashed directory and moved in: a
# pipeline's two sides expand in parallel subshells, so a `tee` inside
# the globbed directory could race the `*` expansion and hash the
# partial file (#589 review; the pre-#517 inline step wrote ../ for the
# same reason). They cover every asset, every .asc and the key — never
# themselves or their own .asc, which lands after this.
write_sums() {
  sha256sum -- * >../SHA256SUMS.txt
  mv ../SHA256SUMS.txt SHA256SUMS.txt
  cat SHA256SUMS.txt
}

if [ -z "$key" ]; then
  echo "::warning::GPG_PRIVATE_KEY is empty, so the assets and SHA256SUMS.txt are published unsigned."
  write_sums
  exit 0
fi

if [ ! -f "$pin" ]; then
  echo "::error::The pinned release signing key is missing: $pin"
  exit 1
fi

tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
home="$tmp/gnupg"
verify_home="$tmp/verify"
mkdir -m 700 "$home" "$verify_home"

printf '%s\n' "$key" | gpg --homedir "$home" --batch --quiet --import

# The newest secret key or subkey that can sign — the one gpg itself
# picks for --local-user: a sec/ssb line that is not expired, revoked
# or disabled (field 2) whose capabilities (field 12) include s[ign],
# followed by its fpr line. An export-secret-subkeys bundle lists its
# stub primary as `sec#`, which fails the $1 comparison and leaves the
# live signing subkey to be picked.
fpr="$(
  gpg --homedir "$home" --batch --with-colons --list-secret-keys \
    | awk -F: '$1 == "sec" || $1 == "ssb" { usable = ($2 !~ /[erd]/ && ($12 ~ /s/ || $12 ~ /S/)) } $1 == "fpr" && usable { f = $10 } END { print f }'
)"
if [ -z "$fpr" ]; then
  echo "::error::GPG_PRIVATE_KEY holds no secret key that can sign."
  exit 1
fi

# The pinned public key goes into the verify home first: every later
# check — pin match and signature verification — trusts only it.
gpg --homedir "$verify_home" --batch --quiet --import "$pin"
if ! gpg --homedir "$verify_home" --batch --with-colons --list-keys \
    | awk -F: -v want="$fpr" '$1 == "fpr" && $10 == want { found = 1 } END { exit !found }'; then
  echo "::error::The signing key does not match the pinned public key $pin — update it (and release-signing-key.asc on the release) when rotating GPG_PRIVATE_KEY."
  exit 1
fi

# Loopback with the (possibly empty) passphrase covers both protected
# and bare keys; a protected key the passphrase does not unlock fails
# here, before anything is signed.
if ! printf 'check' | gpg --homedir "$home" --batch --pinentry-mode loopback \
    --passphrase "$pass" --local-user "$fpr" --detach-sign -o /dev/null 2>/dev/null; then
  echo "::error::The signing key cannot sign — GPG_PASSPHRASE does not unlock GPG_PRIVATE_KEY (or the key cannot sign)."
  exit 1
fi

# The published key asset is the signing key's own block, exported from
# the secret side; the pin check above guarantees it is one the pinned
# key carries. gpgv reads binary keyrings, not armor, hence the export.
gpg --homedir "$home" --batch --armor --export "$fpr" >release-signing-key.asc
gpgv_keyring="$verify_home/trusted.gpg"
gpg --homedir "$verify_home" --batch --export >"$gpgv_keyring"
check() {
  gpgv --quiet --keyring "$gpgv_keyring" "$@" 2>/dev/null \
    || { echo "::error::bad signature: $1" >&2; exit 1; }
}

sign_one() {
  local f="$1"
  gpg --homedir "$home" --batch --yes --pinentry-mode loopback \
    --passphrase "$pass" --local-user "$fpr" --armor --detach-sign -o "$f.asc" "$f"
  check "$f.asc" "$f"
}

for f in *; do
  case "$f" in
    SHA256SUMS.txt | *.asc) ;;
    *)
      if [ -f "$f" ]; then sign_one "$f"; fi
      ;;
  esac
done

# The sums are written OUTSIDE the hashed directory and moved in: a
# pipeline's two sides expand in parallel subshells, so a `tee` inside
# the globbed directory could race the `*` expansion and hash the
# partial file (#589 review; the pre-#517 inline step wrote ../ for the
# same reason). They cover every asset, every .asc and the key — never
# themselves or their own .asc, which lands after this.
write_sums() {
  sha256sum -- * >../SHA256SUMS.txt
  mv ../SHA256SUMS.txt SHA256SUMS.txt
  cat SHA256SUMS.txt
}
write_sums
sign_one SHA256SUMS.txt

echo "Signed the release assets and SHA256SUMS.txt with $fpr"
