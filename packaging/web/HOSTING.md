# Hosting Tarahi for the web

`tarahi-web-<version>.zip` (from the GitHub release, or
`packaging/web/package.sh`) holds a static site in
`tarahi-web-<version>/`:

| File | What it is |
|---|---|
| `index.html` | The page. It loads everything through relative URLs. |
| `tarahi-web-<hash>.js` | wasm-bindgen glue (generated, ES module) |
| `tarahi-web-<hash>_bg.wasm` | The app |
| `_headers`, `.htaccess` | Sample header rules for Netlify and Apache (`_headers` is Cloudflare-Pages-shaped too — see the size note below) |

There is no server-side code. Upload the folder's contents anywhere
that serves static files.

## Payload size

The wasm module is large (over a hundred MB uncompressed): it embeds
the whole built-in stencil catalog (~41 MB of repackaged `.vssx`
masters), the Latin + Vazirmatn fonts, and the embedded spell-check
dictionaries — the same assets the desktop binary carries. The three
CJK Noto faces are NOT in the web payload (a #511 decision; see
`docs/web.md`). Compression helps the code but not the already-packed
stencils, so expect a first load on the order of tens of MB over the
wire even with gzip/Brotli on. Serve it somewhere with generous
caching (below) — the hashed asset names make that safe.

**Cloudflare Pages cannot serve this package as-is**: it caps each
asset at 25 MiB and the wasm module is far over that (compression
does not lift an upload cap). Netlify, GitHub Pages, and any
plain static host without a per-asset cap work; on Cloudflare,
serve the oversized `.wasm` from R2 (or another origin) and the
rest of the site from Pages.

## Any path works

All URLs in `index.html` are relative (`public_url = "./"` in
`crates/dc-web/Trunk.toml`), so the site works at a domain root
(`https://example.com/`), under a prefix
(`https://example.com/tools/tarahi/`) and from a CDN bucket. The
GitHub Pages demo relies on this (it serves from the repository's
Pages subpath). The asset names carry a content hash, so they can be
cached forever; only `index.html` needs revalidation. The site also
runs inside an `<iframe>`.

## Required server settings

- **MIME type:** serve `.wasm` as `application/wasm`. Browsers refuse
  to stream-compile it under any other type, and the app then loads
  slowly or not at all. Serve `.js` as `text/javascript`. Most hosts
  already do both; the sample `_headers`/`.htaccess` files carry it
  for the ones that don't.
- **Compression:** turn on gzip or Brotli for `.wasm`, `.js` and
  `.html`. The code half of the module compresses well; the embedded
  stencil packages are already deflated and stay roughly their size.
- **COOP/COEP:** not required — the app needs no cross-origin
  isolation (no multi-threading, no SharedArrayBuffer).

## Browser support

WebGPU where available, with a WebGL2 fallback through wgpu. A browser
with neither (or with WebGPU disabled behind a flag and WebGL2 turned
off) shows the startup failure note on the loading overlay. `?webgl`
in the URL forces the WebGL2 backend — the same escape hatch the
desktop build's `TARAHI_RENDERER=glow` environment variable gives.

## Limitations

The browser build is a documented subset of the desktop app — see
`docs/web.md` in the repository for the list (template-catalog
downloads, OS clipboard-image paste, AutoRecover, and OS theme
detection are native-only in v1; Save writes browser downloads, not
disk paths of your choosing).
