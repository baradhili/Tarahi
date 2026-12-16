#!/usr/bin/env bash
# Warn when the pinned release signing key is near expiry (#517).
#
#   bash packaging/check-signing-key-expiry.sh [<pin.asc>]
#
# signing-key.yml runs this weekly and on PRs that touch the pin; the
# pin is the committed public half (packaging/release-signing-key.asc),
# so no secrets are involved — the public key carries its own expiry.
# An expired key fails the release job's signing step on tag day ("no
# secret key that can sign") with zero lead time; this check is that
# lead time. Rotating is a two-part change in one PR: the new
# GPG_PRIVATE_KEY secret, and this file (sign-release.sh refuses keys
# the pin does not carry).
#
#   never expires           silent
#   more than a month left  silent (an info line in the log)
#   a month or less         ::warning:: — rotate now
#   expired                 ::error::   — releases cannot sign
set -euo pipefail

pin="${1:-$(dirname "$(readlink -f "$0")")/release-signing-key.asc}"
warn_days="${SIGNING_KEY_WARN_DAYS:-30}"
[ -f "$pin" ] || { echo "::error::The pinned release signing key is missing: $pin"; exit 1; }

home="$(mktemp -d)" # mktemp -d is already mode 700, what gpg wants
trap 'rm -rf -- "$home"' EXIT
gpg --homedir "$home" --batch --quiet --import "$pin"

# Colons field 7 of a pub/sub line is the expiry epoch, empty for a
# never-expiring key. Only sign-capable keys (field 12 carrying
# s[ign]) count — an expired encryption subkey cannot stop a release
# from signing — and the LATEST such expiry governs: sign-release.sh
# resolves the secret's newest usable signing key, so the chain lives
# as long as any sign-capable key in the pin does, and dies only when
# the last one expires (#589 review).
expiry="$(
  gpg --homedir "$home" --batch --with-colons --list-keys \
    | awk -F: '($1 == "pub" || $1 == "sub") && $12 ~ /[sS]/ && $7 != "" { if ($7 + 0 > e) e = $7 + 0 } END { print e + 0 }'
)"
fpr="$(gpg --homedir "$home" --batch --with-colons --list-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
if [ "$expiry" -eq 0 ]; then
  echo "The release signing key $fpr never expires."
  exit 0
fi

now="$(date +%s)"
days=$(( (expiry - now) / 86400 ))
datestr="$(date -u -d "@$expiry" +%Y-%m-%d)"
# Compare the timestamps, not the floored day count: a key with under a
# day left floors to days=0 but has not expired, and must warn rather
# than fail (#589 review).
if [ "$expiry" -le "$now" ]; then
  echo "::error::The release signing key $fpr expired $datestr — releases cannot sign until it is rotated (new GPG_PRIVATE_KEY secret + updated $pin, in one PR)."
  exit 1
elif [ "$days" -le "$warn_days" ]; then
  echo "::warning::The release signing key $fpr expires $datestr (${days}d left) — rotate it (new GPG_PRIVATE_KEY secret + updated $pin, in one PR)."
else
  echo "The release signing key $fpr expires $datestr (${days}d left)."
fi
