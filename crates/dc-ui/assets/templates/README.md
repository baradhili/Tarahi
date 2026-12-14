# Authored offline starter templates (GitHub #111, step S3)

Synthetic `.vstx` starter templates embedded as the app's offline
starter set (`crates/dc-ui/src/templates.rs`'s `STARTERS` table is
the registry; its integrity test catches invalid, unparseable, or
unrenderable assets and duplicate display names — generator drift is
caught by regenerating, not by that test).

**Provenance:** every file is Tarahi-authored output of the generator
(`cargo run -p dc --example gen-starter`, from this workspace) — the
pages, text, connectors, and arrangement are ours (cleanroom policy),
and the embedded masters are the already-vendored built-in stencil
bytes (`../stencils/`, the 2026-10-25 stencil-master exception,
cleared for authored starters 2026-12-13). No other Microsoft content
is re-used. Regenerate the assets like goldens: run the generator
against this directory and commit the result with the generator
change.

**Set:** six A4/metric starters mirroring the CDN catalog's flagship
categories — Basic flowchart, Basic diagram, Cross-functional
flowchart (plain-geometry lane bands), Org chart (drop-across-drop
routing), Block diagram, Basic network (authored flat light-blue
fills; the masters' themed gradients render black today, #392). US
twins can follow the #156 metric-twin pattern later.
