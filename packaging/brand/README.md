# Tarahi brand kit

The project's own artwork, posted by the maintainer in #372 and kept here as the source for app icons and listings (the ArtCraft Launcher catalog entry, for one).

| File | What |
|---|---|
| `tarahi-app-button.svg` | App icon, dark (1024 × 1024) |
| `tarahi-app-button-light.svg` | App icon, light (1024 × 1024) |
| `tarahi-logo.svg` | Wordmark, dark (480 × 190) |
| `tarahi-logo-light.svg` | Wordmark, light (480 × 190) |

The app icons carry a subtle SVG animation; renderers without animation support draw their still frame. Licensed like the project (MIT OR Apache-2.0).

Derived packaging assets (committed, all downstream of the dark app-button SVG; commands run from the repo root): `packaging/tarahi.png` — the 512px raster every platform derives from (`rsvg-convert -w 512 -h 512 packaging/brand/tarahi-app-button.svg -o packaging/tarahi.png`; it replaced a pre-brand placeholder that was not kit artwork, #424) — `packaging/tarahi.ico` (`convert packaging/tarahi.png -define icon:auto-resize=256,128,96,64,48,32,24,16 packaging/tarahi.ico`) and `packaging/icons/hicolor/` (`convert packaging/tarahi.png -resize NxN packaging/icons/hicolor/NxN/apps/tarahi.png` per size). The macOS icns renders from the same `packaging/tarahi.png` in CI.
