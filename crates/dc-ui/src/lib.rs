//! dc-ui — the Tarahi application (M5): a Visio 2016-idiom GUI
//! (ribbon shell, stencil pane, metric rulers) rendering through the
//! SVG backend and editing through the dc-core command layer. The
//! crate builds for the desktop (the `tarahi` binary) and, as a
//! library, for wasm32 — the browser entry point is the `dc-web`
//! crate, with every desktop/browser difference behind the
//! [`platform`] seam (#511).

pub mod align;
pub mod app;
pub mod autorecover;
pub mod canvas;
pub mod cmd;
pub mod connectors;
pub mod export;
pub mod fields_dlg;
pub mod find_dlg;
pub mod freeform;
#[doc(hidden)]
pub mod group_fixture;
pub mod guides;
pub mod hyperlink;
pub mod i18n;
pub mod icontex;
pub mod keytips;
/// Generated fluent-typed accessors (`build.rs` from the project-level
/// `locales/` catalogs); re-exported through [`i18n`]. #246.
#[allow(clippy::all)]
mod l10n;
mod layers;
pub mod loading;
pub mod mini_toolbar;
pub mod options;
pub mod os_theme;
pub mod perf;
/// #511: the desktop/browser seam — dialog payloads, downloads, and
/// the wasm halves of save/open/link-following.
pub mod platform;
pub mod props;
pub mod quickshapes;
mod rasterpool;
pub mod recent;
pub mod replace_dlg;
pub mod ribbon;
pub mod shapesheet;
pub mod snap;
pub mod spellcheck;
pub mod stencil;
pub mod svgimg;
/// Native table shapes (#135 wave 1, #475): builder + detection — the
/// substrate the later table waves build on.
pub mod table;
/// #204: the Tell Me command search — the flattened-ribbon registry
/// (step 1) and, in later steps, matching and the results popup.
pub mod tellme;
/// #111: The New-from-template gallery — the curated online seed
/// index, the My Shapes template cache, and the on-demand fetch
/// (native-only in the web build, #511 v1).
pub mod templates;
pub mod textedit;
pub mod theme;
pub mod units;
