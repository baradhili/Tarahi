//! dc-ui — the Tarahi desktop application (M5): a standalone
//! native GUI in the Visio 2016 idiom (ribbon shell, stencil pane,
//! metric rulers) rendering through the SVG backend and editing through
//! the dc-core command layer. No web stack.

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
/// #204: the Tell Me command search — the flattened-ribbon registry
/// (step 1) and, in later steps, matching and the results popup.
pub mod tellme;
/// #111: the New-from-template gallery — the curated online seed
/// index, the My Shapes template cache, and the on-demand fetch.
pub mod templates;
pub mod textedit;
pub mod theme;
pub mod units;
