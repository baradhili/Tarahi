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
#   no usable signing key   ::error::   — the pin can never sign
set -euo pipefail

pin="${1:-$(dirname "$(readlink -f "$0")")/release-signing-key.asc}"
warn_days="${SIGNING_KEY_WARN_DAYS:-30}"
[ -f "$pin" ] || { echo "::error::The pinned release signing key is missing: $pin"; exit 1; }

home="$(mktemp -d)" # mktemp -d is already mode 700, what gpg wants
trap 'rm -rf -- "$home"' EXIT
gpg --homedir "$home" --batch --quiet --import "$pin"

# Colons field 7 of a pub/sub line is the expiry epoch, empty for a
# never-expiring key. The deadline is the LATEST expiry over the keys
# that can themselves sign, mirroring how sign-release.sh resolves the
# secret's newest usable signer (#589 review rounds):
#
#   - only lowercase s in field 12 counts: it is the key's OWN
#     capability — a cert-only primary prints cSC, the uppercase S
#     meaning "usable via a subkey", and must not pass the primary
#     off as a signer;
#   - validity must not be expired, revoked or disabled (field 2),
#     so a revoked-but-future-dated subkey cannot silence the check
#     while sign-release.sh rejects it;
#   - a subkey never outlives its primary: gpg lists a subkey's own
#     expiry unclamped until the primary actually expires, so the
#     effective deadline is the earlier of the two;
#   - no usable signing key at all reports -1 (the pin can never
#     sign, matching sign-release.sh's refusal).
expiry="$(
  gpg --homedir "$home" --batch --with-colons --list-keys \
    | awk -F: '
      BEGIN { INF = 9999999999; prim = INF }
      $1 == "pub" {
        if ($2 !~ /[erd]/ && $12 ~ /s/) {
          e = ($7 == "" ? INF : $7 + 0)
          if (e > max) max = e
        }
        prim = ($7 == "" ? INF : $7 + 0)
      }
      $1 == "sub" {
        if ($2 !~ /[erd]/ && $12 ~ /s/) {
          e = ($7 == "" ? INF : $7 + 0)
          if (prim < e) e = prim
          if (e > max) max = e
        }
      }
      END { print (max == "" ? -1 : (max == INF ? 0 : max)) }
    '
)"
fpr="$(gpg --homedir "$home" --batch --with-colons --list-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
if [ "$expiry" -eq -1 ]; then
  echo "::error::The pinned key $fpr holds no usable signing key — sign-release.sh would fail with \"no secret key that can sign\"."
  exit 1
fi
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
