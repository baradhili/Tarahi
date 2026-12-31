# PPA operations — ppa:baradhili/tarahi (#715)

How the Launchpad PPA release path works, and the operational notes for
running it. The user-facing install instructions live in the README's
*Installers* section; this file is for whoever cuts releases and
babysits the PPA.

## What publishes, and when

`release.yml`'s `ppa` job (one matrix leg per Ubuntu series) runs the
whole source-package path on every release pipeline — tags, the weekly
Tuesday dry-run (#461), and manual dispatches — and uploads only on:

- **release tags** (`v*`), after every build leg (linux, windows, macos,
  arch, web) is green, and
- **manual dispatch with `ppa_upload: true`** — for a Launchpad-side
  test publish or a re-upload without cutting a tag. The dispatch is
  PPA-only: the `pages` and `release` jobs are gated off it, so it
  never touches the Pages demo or the published release.

Everything else stops before `dput` (dry-run). If the `GPG_PRIVATE_KEY`
secret is missing, even a tag downgrades to the dry-run with a warning
instead of failing the release — the `sign-release.sh` rule: a tag is
never blocked on a missing secret.

## The pipeline

`packaging/ppa/build-source.sh --version <v> --series <codename>`:

1. resolves the version through `packaging/release-version.sh`'s grammar
   (`vX.Y.Z`, prereleases `vX.Y.Z.<letter>` → `X.Y.Z~<letter>`) — an
   invalid version is an error, never the 0.1.0 fallback;
2. stages the tracked tree via `git archive` (no build scratch rides
   the orig), **without** `debian/` — quilt keeps packaging in its own
   tarball;
3. `cargo vendor`s every dependency (the git `craft-libs` dep included)
   and writes `.cargo/config.toml` so the build resolves entirely from
   `vendor/` — Launchpad builders have no network;
4. packs `tarahi_<upstream>.orig.tar.xz` (~140 MB) and runs
   `dpkg-buildpackage -S -sa` in a copy carrying a regenerated
   `debian/changelog` — the committed changelog is never touched, so
   the matrix loop cannot dirty git state;
5. signs `.dsc` + `.changes` with the **release signing key** — the
   same `GPG_PRIVATE_KEY` secret `sign-release.sh` signs the release
   assets with — through `debsign` (loopback pinentry), pinned against
   `packaging/release-signing-key.asc` and verified against that
   pinned public half alone;
6. `dput`s to `ppa:baradhili/tarahi` (ftp to `ppa.launchpad.net`,
   incoming `~baradhili/tarahi/ubuntu/`).

`debian/` mirrors the cargo-deb binary package file-for-file, so the
PPA's `tarahi` and the GitHub-release `.deb` upgrade into each other.

## Version convention

Every upload is unique: `<upstream>-1~ubuntu<series-version>.N` —
with today's single-series set, `0.2.27-1~ubuntu26.10.1` for stonking
(the first live publish, 2026-12-30).

- Ubuntu **version numbers** (26.10, and the 27.x wave when it joins),
  not codenames, because codenames do not sort — a user upgrading
  between series gets the newer series' build.
- The `~ubuntu…` part sorts *below* a plain `-1`, leaving headroom if
  the package ever enters a distro verbatim.
- **Re-upload after a rejected/failed build** (same upstream version):
  Launchpad rejects a duplicate version in the same series, so bump
  the Debian revision through the workflow's `ppa_debrevision` input
  and run the dispatch **on the tag itself** —
  `gh workflow run release.yml --ref v0.2.27 -f ppa_upload=true
  -f ppa_debrevision='1~ubuntu26.10.2'` — which keeps the real
  upstream version; branch dispatches are refused outright by the job
  (a version-named branch would otherwise publish an untagged snapshot
  under a version it does not own). The dispatch is packaging-only:
  a `ppa_upload` run skips the `pages` and `release` jobs, so a
  re-upload cannot redeploy the old tag's Pages demo or rewrite the
  published release's binaries and checksums (CodeRabbit on #719).
  The orig tarball is built
  reproducibly (sorted names, epoch mtimes, normalized modes, xz with
  the thread count pinned), so a re-upload from the same tag presents
  the byte-identical orig Launchpad may already hold — required,
  because Launchpad rejects a same-named orig with different content.
  A post-**tag** packaging fix rides the re-upload through
  `ppa_debian_ref`: the tag dispatch checks out the tag (keeping the
  version and the orig right), so the fix — committed to a branch —
  is where the script takes `debian/` from:
  `-f ppa_debian_ref=ppa-hotfix-0.2.27`. The overlay must stay
  `debian/`-only: anything outside `debian/` changes the orig and
  needs the next release version, not a revision bump.

## Series

| codename  | Ubuntu | archive rustc | verdict |
| --------- | ------ | ------------- | ------- |
| noble     | 24.04  | cargo 1.75    | excluded — cannot parse the version-4 `Cargo.lock` (needs ≥ 1.78) |
| questing  | 25.10  | 1.85.1        | excluded — below the locked dep set's MSRVs (zip 9.10.1: 1.89; zbus/zvariant: 1.87); FTBFS verified in an `ubuntu:questing` container |
| resolute  | 26.04  | 1.93.1        | excluded — below the egui 0.38.1 stack's MSRV 1.95; FTBFS verified in an `ubuntu:resolute` container, and `--ignore-rust-version` does not rescue it: epaint itself fails E0658 (unstable feature) on 1.93.1 |
| stonking  | 26.10  | 1.97.1        | **the PPA target** |

The floor is empirical, not taste: the locked dependency set needs
rustc 1.95 (the egui 0.38.1 stack declares it), and every exclusion
above was reproduced in a container, not guessed. `debian/control`
carries the hard parse floor as `Build-Depends: cargo (>= 1.78~)` so
an older series fails dependency resolution with a readable error; the
MSRV floor rides in `series_version()`'s rejection messages (an
upload to a too-old series never leaves the ground). Users on older
Ubuntu install the release `.deb`/AppImage (glibc 2.35 floor, #281); the
same artifacts are the Debian-equivalent path — a PPA builds Ubuntu
series only, so no Debian channel exists through Launchpad.

When the 27.04/28.04 wave lands (or a dependency change lowers the
floor): add the codename to the release.yml `ppa` matrix **and** to
`series_version()` in `build-source.sh` — the two lists fail loudly
when they drift. stonking itself drops out at its EOL (July 2027) if
nothing has replaced it.

## One-time setup (done / remaining)

- [x] PPA created and activated: `ppa:baradhili/tarahi`.
- [x] `debian/` source packaging; CI in `release.yml` +
      `packaging.yml` gates.
- [x] Signing: the PPA upload key IS the release signing key
      (`GPG_PRIVATE_KEY`/`GPG_PASSPHRASE`, pinned at
      `packaging/release-signing-key.asc`, #517) — no new secrets to
      provision.
- [x] **Owner:** import `packaging/release-signing-key.asc` (the
      pinned public half of the existing release key) into your
      Launchpad account's PGP keys page — done 2026-12-30 with the
      #721 rotation's key; Launchpad's acceptance of the v0.2.27
      upload is the proof the account carries it. If the key is ever
      rotated again, Launchpad needs the new public half the same day
      the pin is updated.
- [x] First tagged publish → **Published**: `0.2.27-1~ubuntu26.10.1`
      on stonking (release run 52677775030, `ppa (stonking)` green,
      2026-12-30).
- [ ] Acceptance test: clean container/VM matching the series,
      `add-apt-repository`, `apt install tarahi`, run it.

## Failure triage

- **binary build fails with `failed to open file
  vendor/<crate>/Cargo.toml.orig`**: `dh_clean`'s quilt-backup sweep
  deletes every `*.orig` in the tree, and cargo's vendored-source
  layout needs those pristine manifests at build time —
  `debian/rules` carries `override_dh_clean: dh_clean -Xvendor/`
  precisely for this (verified against debhelper 13.14.1: 0 files
  survive without it, all 579 with it). If it comes back, something
  rewrote that override.
- **Launchpad rejects the upload over the orig tarball** (same name,
  different content): do not assume a source change first. The orig is
  reproducible per tag, but the bytes also depend on the build
  environment — an xz update on the runners can recompress an
  unchanged tree differently (the script logs its xz version beside
  the package line; compare it with the accepted upload's log).
  Compare CONTENTS, not listings, before concluding: extract both
  tarballs (`tar -xJf` into two directories) and `diff -r` them — and
  the modes too, because `diff -r` ignores the executable bit (the
  orig preserves it; identical contents at modes 644 and 755 produce
  different archives with no `diff -r` output): also diff the mode
  maps, `find . -printf '%m %p\n' | sort` run at both trees' roots.
  Identical trees mean toolchain drift — and merely noting the new
  baseline fixes nothing by itself: Launchpad still holds the
  same-named orig with the accepted bytes, and a re-dispatch from the
  drifted runner regenerates different ones and stays rejected.
  Reproduce the accepted bytes instead: everything else in the packing
  is pinned (sorted names, epoch mtimes, normalized modes, `xz -T1`),
  so building at the tag's checkout in an environment carrying the
  accepted upload's logged xz version (a container pinned to it)
  yields the byte-identical orig — sign and dput from there
  (`build-source.sh` runs locally with the same GPG env), then note
  the baseline so the next release's orig is cut with it consistently.
  If the old compressor cannot be stood up at all, the escape is the
  next upstream release version: a new orig name never collides with
  the held one. Different trees mean something outside `debian/`
  changed, and that fix belongs in the next release version, not a
  Debian-revision bump (see the version convention above).
- **dput fails with a signature/permission error**: the key is not on
  the Launchpad account, or the secret is the wrong key — the script's
  pre-flight passphrase check catches the second case only.
- **Launchpad build fails at dependency resolution**: a Build-Depends
  drift — check `debian/control` against what the series' archive
  actually ships.
- **Launchpad build fails compiling**: a vendored-crate/toolchain
  mismatch — the series' `rustc` is older than the runner's stable
  (stonking builds with 1.97.1, the release runner with current
  stable); reproduce by building the source package inside
  `podman run -v $PWD:/repo:ro -v /tmp/out:/out ubuntu:<codename> …`
  (that is exactly how the series floors above were measured).
- **Duplicate-version rejection**: see the re-upload bump above.
