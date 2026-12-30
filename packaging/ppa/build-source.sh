#!/usr/bin/env bash
# Build the Launchpad PPA source package for one Ubuntu series, and
# dput it to ppa:baradhili/tarahi (#715). Launchpad PPAs accept only
# signed SOURCE packages — it builds the binaries itself on each
# series' builders — so this converts the release pipeline's binary
# .deb step into a `3.0 (quilt)` source package: orig tarball plus
# debian/, a .dsc and a *_source.changes, GPG-signed with the RELEASE
# signing key (the same secret that signs the release assets).
#
#   bash packaging/ppa/build-source.sh --version 0.2.26 --series stonking
#
# What it does, in order:
#
#   1. resolves the upstream version — the same grammar
#      packaging/release-version.sh owns (vX.Y.Z, or the vX.Y.Z.<letter>
#      CI-iteration prerelease, which becomes X.Y.Z~<letter> so dpkg
#      sorts it before the final) — and the full source version for the
#      series;
#   2. stages a pristine tree with `git archive` (tracked files only:
#      target/, dist/ and other untracked scratch never ride the orig);
#   3. vendors every crates.io dependency into the staged tree and
#      writes .cargo/config.toml redirecting crates.io there — Launchpad
#      builders have no network, so the orig must be self-contained;
#   4. packs tarahi_<upstream>.orig.tar.xz (the staged tree, without
#      debian/ — quilt keeps the packaging in its own tarball) and
#      builds beside it a copy carrying a pristine debian/ whose
#      changelog is rewritten for this version+series. All of that
#      lives and dies inside the staging directory: the checkout's
#      debian/changelog is never mutated (#715's "multi-series changelog
#      updates safely" task — the loop over series cannot dirty tracked
#      git state because it never touches tracked files);
#   5. dpkg-buildpackage -S -sa, then signs .dsc/.changes via debsign
#      through a loopback-pinentry gpg wrapper (the sign-release.sh
#      pattern — CI has no terminal) with the RELEASE signing key —
#      the same GPG_PRIVATE_KEY secret that signs the release assets —
#      pinned against packaging/release-signing-key.asc, and verifies
#      both signatures against that pinned public half alone;
#   6. dputs the .changes to the PPA.
#
# Series: stonking (26.10) only. The choice is empirical, not taste —
# the locked dependency set needs rustc 1.95 (the egui 0.38.1 stack
# declares it; zip 9.10.1 needs 1.89 below that), and:
#
#   noble    (24.04)  cargo 1.75 — cannot even parse the version-4
#                      Cargo.lock the workspace ships (needs >= 1.78)
#   questing (25.10)  rustc 1.85.1 — parses the lock, fails the build
#                      on the dependency MSRVs
#   resolute (26.04)  rustc 1.93.1 — still below the egui stack's 1.95
#                      (FTBFS verified in an ubuntu:resolute container)
#   stonking (26.10)  rustc 1.97.1 — builds (verified end-to-end in an
#                      ubuntu:stonking container)
#
# The cargo >= 1.78 floor is also a Build-Depends in debian/control, so
# an older series fails at dependency resolution with a readable error
# instead of a mid-build lockfile parse failure. When a series' rustc
# catches up (the 27.04/28.04 wave, or a dependency change lowers the
# floor), re-add it here AND to the release.yml ppa matrix.
#
# Version convention (#715's "unique version string" task): every
# upload's version is <upstream>-1~ubuntu<series-version>.N — the
# Ubuntu version numbers (25.10, 26.04) sort correctly where codenames
# would not, the ~ubuntu part leaves room for a plain -1 if the package
# ever enters a distro verbatim, and N bumps for a re-upload after a
# rejected or failed build (--debrevision overrides the whole revision
# when that happens: 0.2.26-1~ubuntu25.10.2 for the second attempt).
#
# Options:
#   --version V       upstream version or tag (v0.2.26, 0.2.26.a, …)
#   --series NAME     Ubuntu codename (stonking)
#   --debrevision R   override the default Debian revision
#   --debian-ref REF  git ref the packaging (debian/) is taken from —
#                     HEAD by default. The re-upload overlay: dispatch
#                     on the tag for the version and the byte-identical
#                     orig, while a post-tag debian/-only fix rides in
#                     from a branch or SHA (the orig excludes debian/,
#                     so its identity is untouched; CodeRabbit round 3
#                     on #718)
#   --no-sign         leave .dsc/.changes unsigned (local dry run)
#   --no-upload       build (and sign) but skip dput
#   --output DIR      where the source package lands (default dist/ppa)
#   --self-test       table-check the version/series logic, build nothing
#
# Environment:
#   GPG_PRIVATE_KEY   the armored RELEASE signing key — the same secret
#                     sign-release.sh signs the release assets with
#                     (#517). Empty behaves like --no-sign plus a
#                     warning, so a tag pushed before the secret exists
#                     still releases (the sign-release.sh rule: never
#                     block a tag on a missing secret). The key's public
#                     half is pinned at packaging/release-signing-key.asc
#                     and must also live on the Launchpad account —
#                     Launchpad rejects uploads signed by a key the
#                     account does not carry.
#   GPG_PASSPHRASE    the key's passphrase, if it has one
#   RELEASE_SIGNING_PUBKEY  override the pin path (the packaging.yml
#                     harness pins throwaway keys there)
#   LAUNCHPAD_PPA     override the default ppa:baradhili/tarahi
#
# The release job runs this per series from a matrix; the uploads are
# independent (one leg failing dput does not take the others down).
set -euo pipefail

repo_root="$(cd "$(dirname "$(readlink -f "$0")")/../.." && pwd)"
cd "$repo_root"

# --- version/series resolution ------------------------------------------

# Series → Ubuntu version number. Extend this map and the release.yml
# matrix together — a series here but not there never uploads, and
# vice versa builds with no map entry. Rejections carry their evidence
# (see the series note in the header).
series_version() {
  case "$1" in
    stonking) echo "26.10" ;;
    noble)
      echo "::error::noble (24.04) is not a PPA target: its archive cargo is 1.75 and cannot read the version-4 Cargo.lock the workspace ships (cargo >= 1.78 needed). Target stonking, or commit a version-3 lockfile first (#715)." >&2
      return 1
      ;;
    questing)
      echo "::error::questing (25.10) is not a PPA target: its rustc 1.85.1 is below the locked dependency set's MSRV (zip 9.10.1 needs 1.89, the zbus/zvariant stack 1.87; verified FTBFS in an ubuntu:questing container) (#715)." >&2
      return 1
      ;;
    resolute)
      echo "::error::resolute (26.04) is not a PPA target: its rustc 1.93.1 is below the egui 0.38.1 stack's declared MSRV 1.95 (FTBFS verified in an ubuntu:resolute container). Target stonking (26.10, rustc 1.97.1) until the LTS toolchain catches up (#715)." >&2
      return 1
      ;;
    *)
      echo "::error::unknown Ubuntu series '$1' — add it to series_version() in packaging/ppa/build-source.sh and the release.yml ppa matrix together (#715)." >&2
      return 1
      ;;
  esac
}

# Upstream version from a raw tag-or-version string. The grammar is
# release-version.sh's; its 0.1.0 fallback is a rejection here — a
# release upload must never silently package the fallback version.
upstream_version() {
  local got
  got="$(bash packaging/release-version.sh "v${1#v}")"
  if [ "$got" = "0.1.0" ] && [ "${1#v}" != "0.1.0" ]; then
    echo "::error::'$1' is not a release version (vX.Y.Z or vX.Y.Z.<letter>, the release-version.sh grammar) — refusing to package the 0.1.0 fallback (#715)." >&2
    return 1
  fi
  # The CI-iteration prerelease becomes X.Y.Z~<letter> — the same
  # tilde mapping release.yml applies so dpkg sorts a prerelease
  # before the final release.
  printf '%s' "$got" | sed -E 's/^([0-9]+\.[0-9]+\.[0-9]+)\.([A-Za-z0-9]+)$/\1~\2/'
}

# --- self-test -----------------------------------------------------------

if [ "${1:-}" = "--self-test" ]; then
  failed=0
  check() { # check <label> <got> <expected>
    if [ "$2" = "$3" ]; then echo "ok    $1 -> $2"
    else echo "FAIL  $1 -> $2, expected $3" >&2; failed=1; fi
  }
  check "release tag"        "$(upstream_version v0.2.26)"   "0.2.26"
  check "bare version"       "$(upstream_version 0.2.26)"    "0.2.26"
  check "prerelease tilde"   "$(upstream_version v0.2.26.a)" "0.2.26~a"
  check "stonking maps"      "$(series_version stonking)"    "26.10"
  if upstream_version v0.2.26a >/dev/null 2>&1; then
    echo "FAIL  v0.2.26a (dotless letter) should be rejected" >&2; failed=1
  else echo "ok    v0.2.26a (dotless letter) rejected"; fi
  if series_version noble >/dev/null 2>&1; then
    echo "FAIL  noble should be rejected (cargo 1.75 < lockfile v4)" >&2; failed=1
  else echo "ok    noble rejected"; fi
  if series_version questing >/dev/null 2>&1; then
    echo "FAIL  questing should be rejected (rustc 1.85.1 < dep MSRVs)" >&2; failed=1
  else echo "ok    questing rejected"; fi
  if series_version resolute >/dev/null 2>&1; then
    echo "FAIL  resolute should be rejected (rustc 1.93.1 < egui stack MSRV 1.95)" >&2; failed=1
  else echo "ok    resolute rejected"; fi
  if series_version wily >/dev/null 2>&1; then
    echo "FAIL  unknown series should be rejected" >&2; failed=1
  else echo "ok    unknown series rejected"; fi
  exit "$failed"
fi

# --- argument parsing ----------------------------------------------------

version="" series="" debrevision="" debian_ref="HEAD" sign=yes upload=yes
output="dist/ppa"
while [ $# -gt 0 ]; do
  case "$1" in
    --version)     version="${2:?}"; shift 2 ;;
    --series)      series="${2:?}"; shift 2 ;;
    --debrevision) debrevision="${2:?}"; shift 2 ;;
    --debian-ref)  debian_ref="${2:?}"; shift 2 ;;
    --no-sign)     sign=no; shift ;;
    --no-upload)   upload=no; shift ;;
    --output)      output="${2:?}"; shift 2 ;;
    *) echo "::error::unknown option '$1' (see the header of packaging/ppa/build-source.sh)" >&2; exit 2 ;;
  esac
done
[ -n "$version" ] || { echo "::error::--version is required" >&2; exit 2; }
[ -n "$series" ]  || { echo "::error::--series is required" >&2; exit 2; }

up="$(upstream_version "$version")"
# The tag this version came from, for the changelog's release-notes
# link (the upstream form with ~ is not a tag name).
rawtag="v${version#v}"
sv="$(series_version "$series")"
# Default Debian revision: 1~ubuntu<series-version>.1 (see the version
# convention note in the header).
rev="${debrevision:-1~ubuntu${sv}.1}"
full="${up}-${rev}"

key="${GPG_PRIVATE_KEY:-}"
pass="${GPG_PASSPHRASE:-}"
ppa="${LAUNCHPAD_PPA:-baradhili/tarahi}"
if [ -z "$key" ]; then
  echo "::warning::GPG_PRIVATE_KEY is empty — building the source package UNSIGNED and not uploading. The same secret signs the release assets (sign-release.sh); it signs PPA uploads too once its public half is on the Launchpad account (see docs/ppa.md, #715)."
  sign=no upload=no
fi
if [ "$upload" = yes ] && [ "$sign" = no ]; then
  echo "::error::an unsigned source package cannot be dput (the PPA rejects unsigned uploads) — refusing to upload." >&2
  upload=no
fi

echo "source package: tarahi ${full} for ${series} (Ubuntu ${sv})"
# The compressor version rides the log next to the package line: an
# orig that changed with an unchanged tree is a toolchain drift, and
# this is the first thing to check (CodeRabbit round 3 on #718).
xz --version | head -1

# --- staging ---------------------------------------------------------------

work="$(mktemp -d -t tarahi-ppa-XXXXXX)"
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/stage" "$work/build" "$output"

# Tracked files only (git archive), minus debian/ — quilt's orig must
# not contain the packaging; dpkg-source would refuse to overlap it
# with the debian tarball. The tree lands under the <package>-<version>
# directory dpkg expects the orig tarball to carry at its root.
srcdir="$work/stage/tarahi-$up"
mkdir -p "$srcdir"
git archive HEAD -- . ':(exclude)debian' | tar -x -C "$srcdir"

# Vendor every crates.io dependency into the staged tree. cargo vendor
# prints the exact source-replacement config; capture it verbatim so
# measure and build can never disagree about where crates come from.
mkdir -p "$srcdir/.cargo"
( cd "$srcdir" && cargo vendor --locked vendor >"$work/vendor-config.toml" )
# The vendored config is complete; drop the leading explanation lines
# cargo adds around the TOML it prints (keep only the [source.*] part).
sed -n '/^\[source/,$p' "$work/vendor-config.toml" > "$srcdir/.cargo/config.toml"

# The orig tarball: the staged tree (vendored, without debian/), built
# REPRODUCIBLY — sorted names, epoch mtimes, numeric root ownership,
# xz -T1 (the thread count is pinned: xz's own default flipped from
# one thread to automatic multi-threading across versions, and the two
# encoders produce different bytes — a runner's xz update must not
# change the orig of an unchanged tree; CodeRabbit round 3 on #718),
# and permissions normalized to canonical modes so the runner's umask
# cannot leak into vendored file modes — go-w alone was not enough: a
# umask 077 run creates 0600 files where 022 creates 0644, and X keeps
# executables executable while giving directories their search bit
# (local CodeRabbit review on #718).
# The same commit plus the same lockfile must yield byte-identical
# bytes forever: a Debian-revision re-upload
# after a failed Launchpad binary build must present the SAME orig
# Launchpad already accepted — it rejects a same-named orig with
# different content (CodeRabbit round 2 on #718). It lands in the build
# tree's PARENT — where dpkg-source requires it for '3.0 (quilt)' —
# and rides the final copy-out into $output (the .changes references
# it; dput uploads it).
chmod -R u+rwX,go+rX,go-w "$srcdir"
tar -C "$work/stage" --sort=name --mtime="@0" --owner=0 --group=0 \
  --numeric-owner --use-compress-program='xz -T1' \
  -cf "$work/build/tarahi_${up}.orig.tar.xz" "tarahi-$up"

# The build tree: the same content plus a pristine debian/ (taken from
# --debian-ref, HEAD by default — the overlay that lets a post-tag
# packaging fix ride a tag dispatch) whose changelog carries this
# upload's entry. The committed changelog is never touched — the
# staged copy is the whole of the per-series mutation.
#
# Resolve --debian-ref first: SHAs, tags and remote-tracking refs work
# as-is, but a bare BRANCH name does not — a tag checkout (what the
# re-upload dispatch uses) holds the fix branch only as
# refs/remotes/origin/<name>, and git never prepends origin/ itself
# (local CodeRabbit review on #718).
if ! git rev-parse --verify --quiet "$debian_ref^{commit}" >/dev/null \
  && git rev-parse --verify --quiet "refs/remotes/origin/$debian_ref" >/dev/null; then
  debian_ref="refs/remotes/origin/$debian_ref"
fi
git rev-parse --verify --quiet "$debian_ref^{commit}" >/dev/null \
  || { echo "::error::--debian-ref '$debian_ref' resolves to no commit (tried as-is and as refs/remotes/origin/$debian_ref)" >&2; exit 1; }
cp -a "$srcdir" "$work/build/tarahi-$up"
git archive "$debian_ref" -- debian | tar -x -C "$work/build/tarahi-$up"
# An overlay ref that predates this packaging carries no debian/ at all —
# dpkg-buildpackage would die far from the cause, so say it here.
test -d "$work/build/tarahi-$up/debian" \
  || { echo "::error::--debian-ref '$debian_ref' carries no debian/ directory — an overlay branch must descend from a release that shipped this packaging." >&2; exit 1; }
{
  echo "tarahi (${full}) ${series}; urgency=medium"
  echo
  if [ "$up" = "0.1.0" ]; then
    echo "  * CI source-package build of a non-release ref (version 0.1.0"
    echo "    fallback, the release-version.sh grammar) — not published."
  else
    echo "  * New upstream release ${up}. Release notes:"
    echo "    https://github.com/baradhili/Tarahi/releases/tag/${rawtag}"
  fi
  echo
  echo " -- bret watson <666900+baradhili@users.noreply.github.com>  $(date -R)"
} > "$work/build/tarahi-$up/debian/changelog"

# --- source build ----------------------------------------------------------

# -S source only; -sa forces the orig+debian tarballs into the upload
# (Launchpad has nothing cached); -us -uc skips dpkg-buildpackage's own
# signing — debsign below signs both files through a wrapper we control
# (loopback pinentry; CI has no terminal). -d skips the Build-Depends
# check: the runner builds no binaries, so rustc/cargo being absent is
# fine — Launchpad's builders run the real check.
( cd "$work/build/tarahi-$up" && dpkg-buildpackage -S -sa -us -uc -d )

changes="$work/build/tarahi_${full}_source.changes"
dsc="$work/build/tarahi_${full}.dsc"
[ -f "$changes" ] && [ -f "$dsc" ] || { echo "::error::dpkg-buildpackage produced no source package" >&2; exit 1; }

# --- signing ---------------------------------------------------------------

if [ "$sign" = yes ]; then
  home="$work/gnupg"; verify="$work/verify"
  mkdir -m 700 "$home" "$verify"
  printf '%s\n' "$key" | gpg --homedir "$home" --batch --quiet --import

  # The newest secret key or subkey that can sign — the sign-release.sh
  # pick: a sec/ssb line that is not expired/revoked/disabled whose
  # capabilities include s[ign], followed by its fpr line. An
  # export-secret-subkeys bundle lists its stub primary as `sec#`,
  # which fails the $2 comparison and leaves the live subkey to be
  # picked.
  fpr="$(
    gpg --homedir "$home" --batch --with-colons --list-secret-keys \
      | awk -F: '$1 == "sec" || $1 == "ssb" { usable = ($2 !~ /[erd]/ && ($12 ~ /s/ || $12 ~ /S/)) } $1 == "fpr" && usable { f = $10 } END { print f }'
  )"
  [ -n "$fpr" ] || { echo "::error::GPG_PRIVATE_KEY holds no secret key that can sign." >&2; exit 1; }

  # The pin: packaging/release-signing-key.asc — the same public half
  # the release assets pin to (#517), because the PPA upload key IS the
  # release key. The secret must sign with an identity that pinned key
  # carries: a rotated or wrongly pasted GPG_PRIVATE_KEY fails here
  # instead of shipping uploads the repo's own published key cannot
  # verify (the sign-release.sh rule; RELEASE_SIGNING_PUBKEY overrides
  # the path for the packaging.yml harness's throwaway keys).
  pin="${RELEASE_SIGNING_PUBKEY:-$(dirname "$(readlink -f "$0")")/../release-signing-key.asc}"
  pin="$(readlink -f "$pin")"
  if [ ! -f "$pin" ]; then
    echo "::error::The pinned release signing key is missing: $pin" >&2
    exit 1
  fi
  gpg --homedir "$verify" --batch --quiet --import "$pin"
  if ! gpg --homedir "$verify" --batch --with-colons --list-keys \
      | awk -F: -v want="$fpr" '$1 == "fpr" && $10 == want { found = 1 } END { exit !found }'; then
    echo "::error::The signing key does not match the pinned public key $pin — update it (and release-signing-key.asc on the release) when rotating GPG_PRIVATE_KEY." >&2
    exit 1
  fi

  # Loopback covers protected and bare keys alike; a passphrase that
  # does not unlock the key fails here, before anything is signed.
  if ! printf 'check' | gpg --homedir "$home" --batch --pinentry-mode loopback \
      --passphrase "$pass" --local-user "$fpr" --detach-sign -o /dev/null 2>/dev/null; then
    echo "::error::the signing key cannot sign — GPG_PASSPHRASE does not unlock GPG_PRIVATE_KEY (or the key cannot sign)." >&2
    exit 1
  fi

  # debsign -p replaces the gpg it calls; the wrapper adds the loopback
  # passphrase while GNUPGHOME (exported below) scopes every call to
  # the freshly imported key. The passphrase rides the ENVIRONMENT,
  # never quoting baked into the wrapper file: the wrapper runs under
  # #!/bin/sh (dash on Ubuntu), and bash's printf %q quotes e.g. a tab
  # as $'…', which dash parses differently than this script (bash) and
  # the preflight above did — debsign would then sign with a different
  # string than the one that unlocked the key and fail. "$var" inside
  # double quotes is the one quoting every POSIX shell agrees on
  # (CodeRabbit on #719).
  wrapper="$work/gpg-wrapper"
  {
    echo '#!/bin/sh'
    echo 'exec gpg --batch --yes --pinentry-mode loopback --passphrase "$PPA_SIGN_PASSPHRASE" "$@"'
  } > "$wrapper"
  chmod 700 "$wrapper"
  export GNUPGHOME="$home"
  export PPA_SIGN_PASSPHRASE="$pass"
  debsign -k"$fpr" -p"$wrapper" "$changes"
  unset PPA_SIGN_PASSPHRASE

  # Verify what was signed against the PINNED public key alone — the
  # verify home was seeded with it above and nothing else (the
  # sign-release.sh rule: never verify against the private keyring).
  gpg --homedir "$verify" --batch --verify "$dsc" </dev/null
  gpg --homedir "$verify" --batch --verify "$changes" </dev/null
  echo "signed tarahi_${full} with $fpr"
fi

mv "$changes" "$dsc" "$output/"
# Everything else dpkg-buildpackage left beside them — the debian
# tarball, and a .buildinfo when dpkg is new enough to write one into
# the .changes' Files list (dput would fail on the missing reference).
for f in "$work/build"/tarahi_*; do
  if [ -f "$f" ]; then mv "$f" "$output/"; fi
done
echo "source package in $output:"
ls -la "$output"

# --- upload ------------------------------------------------------------------

if [ "$upload" = yes ]; then
  # dput's stock [ppa] section cannot address a named PPA directly, so
  # write an explicit one (the Launchpad PPA upload how-to's shape:
  # ftp to ppa.launchpad.net, incoming ~<user>/<ppa>/ubuntu/, anonymous
  # login, no unsigned uploads). HOME is scoped to the staging tree so
  # dput's upload-marker files land there too, never in a real HOME.
  user="${ppa%%/*}"; name="${ppa#*/}"
  cat > "$work/dput.cf" <<EOF
[tarahi-ppa]
fqdn = ppa.launchpad.net
method = ftp
incoming = ~${user}/${name}/ubuntu/
login = anonymous
allow_unsigned_uploads = 0
EOF
  mkdir -p "$work/home"
  HOME="$work/home" dput -c "$work/dput.cf" tarahi-ppa "$output/tarahi_${full}_source.changes"
  echo "uploaded tarahi_${full} to ppa:${ppa} (${series}) — watch https://launchpad.net/~${user}/+archive/ubuntu/${name}/ for the build"
fi
