# Tarahi brand kit

The project's own artwork, posted by the maintainer in #372 and kept here as the source for app icons and listings (the ArtCraft Launcher catalog entry, for one).

| File | What |
|---|---|
| `tarahi-app-button.svg` | App icon, dark (1024 × 1024) |
| `tarahi-app-button-light.svg` | App icon, light (1024 × 1024) |
| `tarahi-logo.svg` | Wordmark, dark (480 × 190) |
| `tarahi-logo-light.svg` | Wordmark, light (480 × 190) |

The app icons carry a subtle SVG animation; renderers without animation support draw their still frame. Licensed like the project (MIT OR Apache-2.0).

Derived packaging assets (generated from `../tarahi.png`, committed): `../tarahi.ico` — the Windows exe/installer icon — and `../icons/hicolor/` — the Linux desktop size set. Regenerate with ImageMagick: `convert tarahi.png -define icon:auto-resize=256,128,96,64,48,32,24,16 tarahi.ico`, and `convert tarahi.png -resize NxN icons/hicolor/NxN/apps/tarahi.png` per size (#424).
