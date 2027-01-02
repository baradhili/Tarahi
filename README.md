# Tarahi

[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square)](LICENSE-MIT)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-orange?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![CI](https://img.shields.io/github/actions/workflow/status/baradhili/Tarahi/ci.yml?style=flat-square&label=CI)](https://github.com/baradhili/Tarahi/actions/workflows/ci.yml)
[![RE tooling: morluto/rea](https://img.shields.io/badge/RE_tooling-morluto/rea-555555?style=flat-square)](https://github.com/morluto/rea)
[![Sponsor](https://img.shields.io/badge/Sponsor-%E2%9D%A4-ea4aaa?style=flat-square&logo=githubsponsors&logoColor=ea4aaa)](https://github.com/sponsors/baradhili)

A Linux/Windows/MacOS-native reimplementation of the Visio 2016 drawing experience in Rust: read and write `.vsdx`/`.vstx`/`.vssx` packages losslessly, render
them to SVG/PNG/PDF, edit them through an undoable command layer, and work in
a native desktop GUI with the Visio shell (ribbon, stencils, ShapeSheet).

**Try it in the browser:** <https://baradhili.github.io/Tarahi/>

Built clean-room: from recorded file-format and application-behavior
observations. No Microsoft code, content, or assets.

## Current screenshot

![Screenshot.png](Screenshot.png)

## Helping

It's sort of usable! How can you help?

1. Create issues — it gives me and my agent a way to track what could be fixed.
2. Close issues — there are plenty now and I only have so much token quota.
3. Create PRs — awesome! — but keep them on a narrow feature (no 10000-line
   PRs please) and make sure they are at least checked by CodeRabbit, or
   better Greptile.
4. Spread the word!

## Languages

The UI ships in fourteen languages — switch in Options ▸ Language. The
first run follows the POSIX locale (`LC_ALL` / `LC_MESSAGES` / `LANG`);
with none set it starts in English:

English (the reference catalog) · Deutsch · Español · Français ·
Português (Brasil) · Português (Portugal) · Русский · Türkçe · Bahasa
Melayu · 简体中文 · 日本語 · 한국語 · فارسی (RTL) · العربية (RTL)

The machine-authored catalogs carry a standing not-yet-natively-reviewed
caveat (#282). Persian drawing terminology was clarified in #732 by
[@kashkolitranslations-creator](https://github.com/kashkolitranslations-creator)
(PersianBridge AI) — thank you!

## Workspace

- **`crates/vsdx`** — the VSDX-family format library: OPC package access,
  XML parsing into a typed document model, master/stylesheet inheritance
  (`F='Inh'`, row-cell and per-section inheritance), a ShapeSheet formula
  evaluator subset, and lossless writing (canonical-XML round-trip).
- **`crates/dc`** — the CLI: `render` (SVG/PNG/PDF backends with themes,
  gradients, Bézier/arc geometry, images, wrapped text, connector
  arrowheads), `info` / `inspect`, `roundtrip` (re-write + verify), and
  `edit` (undoable cell/text/shape edits).
- **`crates/dc-core`** — the editing core: `Command` trait, undo/redo
  history, scope addressing (`page:1/shape:5`), shape/page/layer/connect
  edits, stencil-master import, crash-safe saves.
- **`crates/dc-data`** — the data-linking layer: CSV/JSON/SQLite
  recordset readers and the authoring half that renders a recordset
  into its package parts (`recordsets.xml` + the ADO snapshot cache)
  for embedding (#32 W2.1/W2.2).
- **`crates/dc-ui`** — the native desktop GUI (egui/eframe): Visio-2016
  shell with ribbon/QAT/status bar and per-tab fidelity, backstage
  New/Open/Export, canvas with rulers/grid/zoom, the Shapes pane (multiple
  open stencils, pane-wide search, Quick Shapes, a built-in catalog of
  Visio-derived stencils, offline starter templates), drag-to-page
  placement, selection / resize / 1D-endpoint handles with live drag
  previews, double-click text editing, context menus (including master
  Actions), ShapeSheet inspector, the Data tab (Quick Import, Link
  Data to Shapes, Automatically Link, Refresh Data… over the External
  Data window — #32 W2.8/W2.9, desktop only: the web build carries no
  readers #511), fourteen UI languages including RTL Persian and
  Arabic, off-thread progressive rasterization, and headless kittest
  pixel/
  interaction tests.
- **`third_party/craft-ui`** — vendored egui widget library (see its
  README for provenance).

## Build & test

```sh
cargo build --workspace
cargo test --workspace
```

## Usage

```sh
# Inspect and render a drawing (output format from the extension)
cargo run -p dc -- info    path/to/file.vsdx
cargo run -p dc -- render  path/to/file.vsdx -o out.svg   # or .png / .pdf
cargo run -p dc -- render  path/to/file.vssx -o sheet.svg --masters

# Lossless round-trip with verification
cargo run -p dc -- roundtrip path/to/file.vsdx -o out.vsdx --verify

# Undoable edits through the command layer
cargo run -p dc -- edit path/to/file.vsdx -o out.vsdx \
    --cell page:0/shape:1 LineWeight 0.02 --text page:0/shape:1 "label"

# Data linking (#32): the recordset lifecycle — import a source as a
# snapshot recordset, link rows onto shapes by key, refresh from the
# changed source (each writes its own output; inputs are untouched)
cargo run -p dc -- data import steps.csv -o with-data.vsdx --base drawing.vsdx
cargo run -p dc -- data link with-data.vsdx -o linked.vsdx --match Step_ID
cargo run -p dc -- data refresh linked.vsdx -o refreshed.vsdx --source steps.csv
#                                                               (--overwrite-all
# replaces locally-edited bindings; the default reconcile mode flags
# them RefreshConflict and keeps them)

# Native GUI
cargo run -p dc-ui -- path/to/file.vsdx
```

## GUI tests

Headless via egui_kittest (snapshots in `crates/dc-ui/tests/snapshots/`,
regenerate with `UPDATE_SNAPSHOTS=1`):

```sh
cargo test -p dc-ui --test shell
cargo test -p dc-ui --test interactions
```

## Browser build

The same GUI ships as a browser-ready static site (#511): `tarahi-web-<version>.zip`
on every release plus a GitHub Pages demo at <https://baradhili.github.io/Tarahi/>,
built from `crates/dc-web` with trunk
(WASM, WebGPU with a WebGL2 fallback). See [docs/web.md](docs/web.md) for the
build, the hosting notes, and the documented v1 limitations of the web build.

## Installers

Release tags (`v*`) build GPG-signed installers through GitHub Actions
(`.github/workflows/release.yml`, #517): a Windows NSIS installer (+ portable zip), a
universal macOS dmg plus a macOS CLI zip (`tarahi-cli-…-macos-universal.zip`,
carrying the universal `tarahi-cli` binary — the dmg holds only the .app
bundle), and Linux deb / rpm / AppImage packages for x86_64 and aarch64 (the
arm64 packages build natively on GitHub's ARM runners inside the same
glibc-2.35 container as x64 — #296), a plain-tree Linux tarball
(`packaging/linux/package.sh`, one FHS staging root with the GUI, the
`tarahi-cli` CLI, the desktop entry, MIME registration and the license set),
and an Arch `.pkg.tar.zst` per arch that makepkg builds FROM that tarball
(`packaging/arch/` — the package can never drift from the shipped tree). The
CLI ships under the `tarahi-cli` name in every format — the crate still builds
it as `dc` for development (`cargo run -p dc`); the shipped name avoids the
`/usr/bin/dc` desk-calculator conflict on Debian and Arch. Push a tag
to cut a release:

```sh
git tag v0.2.25 && git push origin v0.2.25
```

Packaging metadata lives in the `dc-ui` manifest (`[package.metadata.deb]`,
`[package.metadata.generate-rpm]`), `packaging/installer.nsi` for the NSIS installer, and
`packaging/` for the desktop entry, icons, and macOS Info.plist.

**Ubuntu PPA (#715):** the same release pipeline also publishes signed Debian
source packages to [ppa:baradhili/tarahi](https://launchpad.net/~baradhili/+archive/ubuntu/tarahi)
(`debian/` + `packaging/ppa/build-source.sh`), which Launchpad builds for
**Ubuntu 26.10 (stonking), amd64 and arm64**. The series set is a toolchain
floor, not a choice: the locked dependencies need rustc 1.95 (the egui 0.38.1
stack), which only stonking's archive rustc 1.97.1 clears — noble's cargo
1.75 cannot even parse the version-4 Cargo.lock, and questing (1.85.1) and
resolute (1.93.1) fail the build, each verified in containers. On older
Ubuntu, use the release .deb/AppImage, which run on 22.04+. The PPA is
Ubuntu-only by construction — Launchpad builds Ubuntu series, never Debian —
so the Debian-equivalent path is that same release .deb/AppImage (glibc 2.35
floor: Debian 12+, #281). Install with apt:

```sh
sudo add-apt-repository ppa:baradhili/tarahi
sudo apt update && sudo apt install tarahi
```

The PPA package and the GitHub-release `.deb` are the same `tarahi` package
with the same file set, so they upgrade into each other; `apt upgrade` picks
up new PPA releases after `apt update`. Ops notes — signing secrets, the
series matrix, re-upload versioning — live in
[docs/ppa.md](docs/ppa.md).

**Linux compatibility floor (by design, #281):** the whole Linux job builds
inside an `ubuntu:22.04` container, so the Linux artifacts run on **glibc 2.35
or newer — Ubuntu 22.04+, Debian 12+, Fedora 36+** (the oldest still-supported
Ubuntu LTS). The AppImage is therefore intentionally *not* "self-contained" in
the C-library sense every glibc-based AppImage shares: glibc itself comes from
the host (bundling it is the known-broken path for AppImages); the dlopen'd
X11/dbus client libraries ARE bundled — but the Wayland client libraries
deliberately are NOT (#292): they must match the host's Mesa EGL driver, which
is always loaded from the host, and a bundled older copy shadows the host's and
crashes startup on current-Mesa Wayland sessions. Every Wayland-session host
ships libwayland anyway, and an X11-only host simply falls back to X11. The
release enforces the floor at build time (`GLIBC_FLOOR=2.35` symbol check) and
will fail loudly if the base ever drifts. The AppImage also embeds
AppImageUpdate metadata and ships a `.zsync` sidecar (#281), so `AppImageUpdate`
can delta-update it against the latest stable release.

## Commit conventions

Conventional Commits, enforced by [cargo-commitlint] through the tracked
`commit-msg` hook in `.githooks/` (rules in `commitlint.toml`). One-time
setup per clone:

```sh
cargo install cargo-commitlint --version 2.1.0 --locked
git config core.hooksPath .githooks
```

Bypass a single commit with `COMMITLINT_SKIP=1`.

## Roadmap

### M1–M5 — shipped

M1–M4 (read VSDX, render to SVG, lossless write/round-trip, editing core)
shipped before the first public release. M5 — the GUI — shipped as v0.1.0
and has deepened through the 0.2.x waves (v0.2.27 current):

- **Canvas & editing** — selection/resize/1D-endpoint handles with live
  drag previews, WYSIWYG text editing with measured word-wrap, freeform
  geometry drawing (#132), Change Shape (#131), full-screen presentation
  mode (#130), bounded pan with keyboard-accessible scrollbars (#286 #287).
- **Shell fidelity** — per-tab ribbon sweep against Visio reference
  screenshots (#252), backstage New/Open/Export, offline starter templates
  with a New-page section (#111), fourteen UI languages including RTL
  Persian and Arabic and CJK with vendored fonts (#282).
- **Data linking** — the recordset lifecycle end to end (#32): the
  `dc data import/link/refresh` CLI (W2.1–W2.7), the External Data
  window with per-recordset sources and keyed-diff refreshes (W2.8),
  and the Data tab's Quick Import (one undoable batch into the open
  package), Link Data to Shapes, Automatically Link, and the Refresh
  Data… chooser (W2.9, #604) — one undo step per batch, unmatched
  shapes reported, never guessed.
- **Shapes pane** — multiple open stencils, pane-wide search, Quick
  Shapes, and the built-in Visio-derived stencil catalog (#87) with
  master import on first placement.
- **Performance** — render-on-miss texture cache, parsed-tree reuse,
  off-thread rasterization, per-shape canvas layers; device-density-aware
  strokes that keep thin lines visible zoomed-out (#355) with the
  follow-up costs measured and ruled on harness data (#124 family).
- **Robustness** — Open and Repair (#361): a `dc validate`/repair pass
  over damaged packages (broken zips, dangling rels, contested
  content-type declarations — #481) with the follow-up hardening wave.
- **Everywhere else** — ShapeSheet inspector, connector line-hop routing
  and snap/glue advanced (#390 family, #183), WASM browser build + Pages
  demo (#511), GPG-signed cross-platform installers
  (NSIS/dmg/deb/rpm/AppImage/Arch, #517), and PDF export beside SVG/PNG.

Still open in M5: native tables (#135, re-landing as ten focused waves),
the template gallery's save-as-`.vstx` remainder (#111), snap/glue
indicators, and routing depth (#431 lane packing, #563 direction masks).

### M6 — Ecosystem

- Data linking (`dc-data`): the core loop — import, link, refresh,
  and the Data-tab surfaces — landed through #604; the remainders are
  the exchange layer (multi-recordset merge, the Excel-first Custom
  Import wizard, #605), Data Graphics (#116), and modeled data
  connections (W3.3, `connections.xml` still rides unmodeled).
- Validation rules; automatic diagram layout (#134) and org-chart
  layout (`layout` crate — cleanroom analog of `@Visgrf` concepts).
- Export beyond SVG/PNG/PDF: interactive HTML (#127), PowerPoint
  (#128); competitor-format import — draw.io, Gliffy, Lucidchart (#126).
- Document version history and restore (#133); LaTeX math typesetting
  in shape text (#129). From the 2026-10-27 competitive review of
  ConceptDraw, draw.io, Lucidchart, SmartDraw, EdrawMax, OmniGraffle,
  Creately and ProcessOn (URS-1219…1228 in the VeeTrace pack).
- Legacy `.vsd` reader: OLE compound + `VisioDocument` stream reversal
  — needs deeper RE (the `CDMConvert*` inventory in VISLIB marks the
  migration seams to study).

### M7 — VBA / `.vsdm` macro execution (planned)

- **`.vsdm` package support**: recognize/round-trip `.vsdm` losslessly
  (`vbaProject.bin` carried as a verbatim unmodeled part — the existing
  writer already preserves unknown parts; needs content-type/signature
  awareness and the macro-flag document settings).

- **VBA project reader**: OLE compound parse of `vbaProject.bin` + MS-OVBA decompression → macro inventory (module list, names) shown in a Developer-tab macro dialog.

- **VBA interpreter subset**: cleanroom execution of the practical macro subset (the same subset strategy as the ShapeSheet formula evaluator), driven against the M8 automation object model below.

- **Macro security model** (URS-194): enable/disable per document, trust prompts, `.vsdx` (macro-free) vs `.vsdm` save distinction.

### M8 — Real Visio add-in hosting (planned, spike-gated)

Goal: run real Visio add-ins, not reimplement them. First target:
`Sample/graphvisio` — GraphVizio, a 2014 x86 Windows MSI Visio add-in
for Graphviz layout (untracked sample, like all of `Sample/`).

- **Feasibility spike (gate)**: extract the MSI, identify the add-in binary type (COM DLL / VSL / .NET) and enumerate the Visio object model surface it touches (deep RE: REA + Ghidra on the extracted binary; add to the deep-RE queue).

- **Automation object model**: a cleanroom `Application`/`Document`/ `Page`/`Shape` facade over `dc-core` (the surface COM add-ins automate) — designed with M7 step 3 so macros and add-ins share it.

- **Host/loader**: whichever of (a) a Win32 COM emulation host that can load and service the real DLL on Linux, or (b) a Wine-side host with a bridge to the native core, the spike shows to be viable. If neither is viable, fall back to a compatibility plugin API (M9) plus per-addin reimplementation guides — decided at the gate, not before.

### M9 — Plugin system + diagram-language imports (nice-to-have)

  Plugins, not core (owner direction 2026-10-16). Rides on the M8
  automation facade or a lighter native plugin API if M8 lands after it.

- Plugin architecture: out-of-tree diagram sources, shape mappers, and command packs with a stable API over `dc-core`.

- Language import-renderers with **configurable shape mapping** (bind language node/edge types to masters/stencil shapes): **d2**, **Graphviz DOT** (synergy: GraphVizio is a Graphviz add-in —
  its public behavior is a useful oracle), and **Mermaid**.

## License

MIT OR Apache-2.0 (see `LICENSE-MIT` / `LICENSE-APACHE`). GUI icons are
the vendored Pictogrammers Material Design Icons set (Apache-2.0), in
`crates/dc-ui/assets/icons/` with their license and provenance notes.

[cargo-commitlint]: https://crates.io/crates/cargo-commitlint
