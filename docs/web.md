# The browser (WASM) build

Tarahi also ships as a browser-ready static site (#511): the same
`dc-ui` application compiled for `wasm32-unknown-unknown` and started
through eframe's web runner (WebGPU where available, WebGL2
otherwise), packaged as `tarahi-web-<version>.zip` on every release.
The GitHub Pages demo of each tag serves the same site.

- **Crate:** `crates/dc-web` (binary `tarahi-web`) — a thin browser
  entry point; everything desktop/browser lives behind the
  `dc-ui::platform` seam.
- **Build (dev):** `trunk build --release` from `crates/dc-web`
  (needs the `wasm32-unknown-unknown` target and trunk; output in
  `dist/web`). `trunk serve` for a dev loop.
- **Package:** `packaging/web/package.sh` → `dist/tarahi-web-<version>.zip`.
- **CI:** a `web` job compiles the package per PR; the release
  workflow builds the zip and deploys the Pages demo on tags.
- **Hosting:** `packaging/web/HOSTING.md` (rides in the zip) — MIME
  type, caching, compression, and any-path/iframe notes.

The platform seam (`crates/dc-ui/src/platform.rs`):

| Desktop | Browser |
|---|---|
| rfd sync dialogs on a worker thread | rfd **async** JS dialogs; the picked file's bytes land over the same channel |
| Save writes the disk path (atomic write) | Save **downloads** the package (web-sys Blob + anchor); the browser's download bar is the save dialog |
| Export writes per-page files | Export downloads them (same `-N` multi-page names, PDF stays merged) |
| `xdg-open`/`open`/`cmd` for links | `window.open` with `noopener,noreferrer` |
| OS theme detection (#52) | Fixed light theme; the Options ▸ General page carries the web note |
| worker threads (parse/export/raster) | in-place on the main thread (the raster pool's inline mode) |
| `std::time::Instant` | `web_time::Instant` (std's panics on wasm32-unknown-unknown) |

## v1 limitations (documented subset, #506/#511)

- **Template-catalog downloads are native-only.** The New gallery's
  online catalog entries (the CDN fetch) do not appear in the web
  build — there is no cache directory to land them in and no fetch
  path in v1. Blank drawings and the embedded stencils work; a
  browser-fetch port is future work.
- **No OS clipboard-image paste.** Paste falls back to the app's
  internal shape clipboard; pasting an image from another
  application is a native-only feature in v1 (the browser clipboard
  image API is a different, async surface).
- **No AutoRecover.** Snapshots need a filesystem; the browser's own
  tab/session recovery is the net.
- **Data import and refresh are native-only.** The recordset readers
  (`dc-data`) have no wasm32 build: Quick Import, Refresh All, and
  Refresh Data… are disabled in the web build (#32 W2.9). Linking a
  recordset a package already carries — Link Data to Shapes,
  Automatically Link — is pure model work and works on an opened
  file; only the readers and the source-naming refresh are missing.
- **No system spell-check dictionary discovery.** The embedded
  dictionaries (en/de/fa) are the whole set.
- **Save writes browser downloads**, not disk paths of your
  choosing; "Save As" downloads under the current name. Recent-files,
  preferences, and the language choice do not persist across reloads
  (no config dir).
- **The CJK Noto faces are not in the web payload** (the #511 font
  decision: Latin + Vazirmatn embedded; the three CJK faces total
  ~35 MB and would multiply the download). CJK document text and the
  zh-Hans/ja/ko UI shells render through fallback and may show
  missing glyphs; a subset or lazy-load is future work.
- **Payload size.** The wasm module embeds the whole built-in
  stencil catalog (~41 MB), fonts, and dictionaries — over a hundred
  MB uncompressed. First loads are heavy; see HOSTING.md.
