//! The ribbon — Visio 2016's command surface, reimplemented as an egui
//! widget: a title band with the Quick Access Toolbar, a tab strip, and
//! a content row of grouped buttons with small vector-drawn icons
//! (cleanroom: no Microsoft assets).

use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};

pub use self::combo::{ComboPick, ComboValidate};
pub use self::control::ToggleState;
use self::control::{arrow_strip, ControlKind, ControlZone, MenuSource};
pub use self::dropdown::{MenuEntry, Sample};
use crate::theme;

/// Per-tab content modules (#252): each tab's group layout lives in
/// its own file under `ribbon/`; `app.rs` keeps only the [`TabCtx`]
/// snapshot and the dispatch glue (owner decomposition direction,
/// 2026-10-26).
pub mod combo;
pub mod container_tools;
pub mod control;
pub mod data;
pub mod design;
pub mod developer;
pub mod dropdown;
pub mod home;
pub mod insert;
pub mod palette;
pub mod review;
pub mod view;

/// Everything a tab's group builder needs from the app — one snapshot
/// computed per frame in `app.rs`, so the per-tab modules never borrow
/// the app and stay pure layout. `pub` since #204 step 1: the Tell Me
/// registry takes the same snapshot as its input.
#[derive(Debug, Clone)]
pub struct TabCtx {
    pub has_doc: bool,
    /// The open document carries at least one data recordset (the
    /// link commands' enablement, #604).
    pub has_recordsets: bool,
    pub has_sel: bool,
    /// 2+ shapes selected on the current page (aligns arm).
    pub multi_sel: bool,
    /// 3+ shapes selected on the current page (distribution arms).
    pub tri_sel: bool,
    pub tool: crate::app::Tool,
    pub painter_armed: bool,
    pub selby_open: bool,
    pub align_to_page: bool,
    pub pagesetup_open: bool,
    pub backgrounds_open: bool,
    pub contgal_open: bool,
    pub show_rulers: bool,
    pub show_grid: bool,
    pub show_comments: bool,
    pub dynamic_grid: bool,
    pub snap_dlg_open: bool,
    /// #209 step 2: the document's AutoConnect toggle.
    pub autoconnect: bool,
    /// #209 step 7: Presentation Mode is on (the chrome is hidden).
    pub chrome_hidden: bool,
    /// A shapesheet window is open for the selection.
    pub shapesheet_open: bool,
    /// #272: the current page's PageSheet window is open.
    pub page_sheet_open: bool,
    /// #272: the DocumentSheet window is open.
    pub doc_sheet_open: bool,
    /// #212 (FS-044): the Drawing Explorer panel is open.
    pub explorer_open: bool,
    /// The selection includes at least one group (Ungroup arms).
    pub sel_group: bool,
    /// The selection is a container (Container Tools arms Disband).
    pub sel_container: bool,
    pub container_highlight: bool,
    /// #453 B3 (FS-051): the Font/Paragraph commands' selection
    /// snapshot — tri-state toggles and the uniform combo/one-of-N
    /// values, computed through A13 once per selection/version
    /// change (`App::ribbon_ctx` caches it against the `SelKey`).
    pub text: control::TextFmtCtx,
    /// #454 C11: the three colour buttons' current-value bar states,
    /// read fresh from the selection through A13 (cached against the
    /// SelKey like `text`).
    pub colors: control::ColorCtx,
    /// #453 B10: the font enumeration's state — `true` while the
    /// background answer is pending (the combo's list then carries
    /// the disabled loading row).
    pub fonts_loading: bool,
    /// #453 B10: the installed families for the Font combo's list —
    /// the enumeration's SHARED answer (an Arc clone per frame,
    /// never a copy); empty while loading.
    pub font_families: std::sync::Arc<Vec<String>>,
}

/// The tab-strip content dispatcher: the fixed tabs' layouts plus the
/// contextual Container Tools tab (File opens the backstage view
/// instead of ribbon content).
pub(crate) fn groups(tab: Tab, ctx: &TabCtx) -> Vec<Group> {
    let mut groups = build(crate::i18n::strs(), tab, ctx);
    // #257 item 3: an RTL chrome reads right-to-left — group order,
    // column order within a group, and button order within a column
    // (and each grid's rows) flip so the eye travels the ribbon the
    // way the text reads.
    if crate::i18n::rtl() {
        groups.reverse();
        for g in &mut groups {
            g.cols.reverse();
            for col in &mut g.cols {
                match col {
                    Col::Big(_) => {}
                    Col::Stack(v) => v.reverse(),
                    Col::Grid(rows) => {
                        rows.reverse();
                        for row in rows {
                            row.reverse();
                        }
                    }
                }
            }
        }
    }
    groups
}

/// The tab layouts under one language's strings (#257): the `groups`
/// dispatcher reads the current language through it; `anchor_labels`
/// rebuilds the same tree under ENGLISH so a non-Latin chrome keys its
/// keytip letters off the English command names (the RTL Office
/// scheme) instead of collapsing to the digit fallback. `pub(crate)`
/// since #204 step 1: the Tell Me registry flattens this UNMIRRORED
/// tree — search order is direction-independent; the RTL mirror in
/// [`groups`] is a paint-time concern only.
pub(crate) fn build(s: &'static crate::l10n::L10nLanguage, tab: Tab, ctx: &TabCtx) -> Vec<Group> {
    match tab {
        Tab::File => Vec::new(),
        Tab::Home => home::groups(s, ctx),
        Tab::Insert => insert::groups(s, ctx),
        Tab::Design => design::groups(s, ctx),
        Tab::Data => data::groups(s, ctx),
        Tab::Review => review::groups(s, ctx),
        Tab::View => view::groups(s, ctx),
        Tab::Developer => developer::groups(s, ctx),
        Tab::ContainerTools => container_tools::groups(s, ctx),
    }
}

/// The English a11y labels of a tab's content-row buttons, in the SAME
/// traversal order [`content_row`] lays the localized buttons out —
/// the parallel list the keytip anchor zip walks (#257). The tree is
/// rebuilt under [`L10n::En`]'s strings and flattened in the identical
/// group→column→button order (the builders are pure functions of the
/// snapshot, so the two runs are structurally identical). Under RTL
/// the [`groups`] dispatcher feeds [`content_row`] the fully mirrored
/// tree (groups, columns, stacks and grid rows all reversed) — a
/// reversal at EVERY nesting level is exactly the flat reversal, so
/// the anchor list reverses with it and the positional zip keeps
/// pairing each badge with its OWN control's English name (PR #269
/// review: the un-reversed list keyed every Persian button off an
/// unrelated command).
pub(crate) fn anchor_labels(tab: Tab, ctx: &TabCtx) -> Vec<String> {
    let en = crate::i18n::strs_for(crate::l10n::L10n::En);
    // One PER-CONTROL label list, so the RTL outer reversal below
    // mirrors control order without flipping any zoned Split's
    // [face, arrow] pair — the badges emit that pair in code order
    // whatever the chrome direction (CodeRabbit round on this branch).
    let mut per_control: Vec<Vec<String>> = Vec::new();
    for g in build(en, tab, ctx) {
        for col in g.cols {
            match col {
                Col::Big(b) => per_control.push(control_labels(&b)),
                Col::Stack(v) => {
                    for b in &v {
                        per_control.push(control_labels(b));
                    }
                }
                Col::Grid(rows) => {
                    for row in rows {
                        for b in &row {
                            per_control.push(control_labels(b));
                        }
                    }
                }
            }
        }
    }
    if crate::i18n::rtl() {
        per_control.reverse();
    }
    per_control.into_iter().flatten().collect()
}

/// One control's anchor labels, in paint order: the face label, plus
/// the arrow zone's label when the control is a zoned Split (#452
/// A4) — the positional zip pairs each badge with its own zone's
/// English name under RTL as well.
fn control_labels(b: &RibbonButton) -> Vec<String> {
    let mut out = vec![b.a11y_label().to_string()];
    if b.split_zoned() {
        out.push(RibbonButton::arrow_label_en(b.a11y_label()));
    }
    out
}

/// Where a Slide Show starts (#130): F5 and the ribbon button run
/// from the first page (PowerPoint's rule), Shift+F5 from the
/// current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowFrom {
    First,
    Current,
}

/// #453 B12 (453-D4): one Change Case row and the Character row-0
/// write it commits — `Case` 0/1/2 per the ShapeSheet reference,
/// small caps as `Style` bit 8 (#700 renders both).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextCaseKind {
    /// `Case = 0`, bit 8 cleared.
    Normal,
    /// `Case = 1`, bit 8 cleared.
    AllCaps,
    /// `Case = 2`, bit 8 cleared.
    InitialCaps,
    /// `Case = 0`, bit 8 set.
    SmallCaps,
}

/// Everything the ribbon can ask the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    NewDoc,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    NewPage,
    Delete,
    ZoomIn,
    ZoomOut,
    Zoom100,
    FitPage,
    /// #209 step 7: Presentation Mode — hide the chrome, Esc restores.
    /// #130: the mode is full screen now (the toggle drives the
    /// viewport command with the chrome).
    PresentationMode,
    /// #130: enter the Slide Show — the read-only, page-at-a-time
    /// full-screen presentation (F5 / Shift+F5 / the View ▸ Views
    /// button). `ShowFrom` picks the first slide.
    Slideshow(ShowFrom),
    /// #209 step 3: Visio's Page Width — zoom to the page's width.
    FitPageWidth,
    /// #209 step 3: the Zoom dialog (the status-bar % button and the
    /// View ▸ Zoom… button).
    ZoomDialog,
    /// #209 step 3: a zoom percentage (0–800) from the Zoom dialog.
    ZoomSet(u32),
    ZoomSelection,
    About,
    ToggleGrid,
    ToggleRulers,
    ToggleComments,
    /// #210: the Size & Position window.
    ToggleSizePosition,
    /// #211: the Pan & Zoom window (View ▸ Task Panes ▸ Pan & Zoom).
    TogglePanZoom,
    /// #211: open the View ▸ Task Panes dropdown (the anchor is the
    /// dispatch frame's pointer position — `App::pointer_last`).
    TaskPanesMenu,
    ToggleUnits,
    ToggleDynamicGrid,
    SnapGlue,
    /// #209 step 2: the document's AutoConnect toggle (View ▸ Visual
    /// Aids button and the status-bar Connect chip).
    ToggleAutoConnect,
    PointerTool,
    ConnectorTool,
    /// #283: the Pan tool (Home ▸ Tools) — a plain drag moves the view.
    PanTool,
    AlignLeft,
    AlignHCenter,
    AlignRight,
    AlignTop,
    AlignVCenter,
    AlignBottom,
    AlignToPage,
    DistributeH,
    DistributeV,
    SelectAll,
    SelectByType,
    LassoTool,
    ConnPointTool,
    FreeformTool,
    FormatPainter,
    /// Double-clicked Format Painter (#110): stay armed across
    /// applications until Esc or a cancel click.
    FormatPainterSticky,
    /// #252 Home ▸ Arrange: group the selection (Visio's Group).
    Group,
    /// #252 Home ▸ Arrange: ungroup the selected group(s).
    Ungroup,
    /// #252 Insert ▸ Links: open the Hyperlinks dialog (#28/#71) on
    /// the primary selection.
    Hyperlink,
    /// #267 Insert ▸ Text: open the Insert Field dialog on the
    /// primary selection (caret-precise when the text editor is
    /// open).
    InsertField,
    /// #252 Container Tools ▸ Membership: release the container's
    /// members and delete it (one undo step).
    ContainerDisband,
    /// #156: apply the SDCONT style (master NameU) — wraps the
    /// selection, or re-wraps the selected container's members.
    ContainerStyle(&'static str),
    /// #156: open the Container Styles gallery (Design ▸ Containers…).
    ContainerGallery,
    /// #156: the Container Tools member-highlight toggle.
    ContainerHighlight,
    PageOrientation,
    PageSizeDialog,
    CopyAsPicture,
    InsertPicture,
    PageBackgrounds,
    ShowShapeSheet,
    /// #272: the current page's PageSheet.
    ShowPageSheet,
    /// #272: the DocumentSheet.
    ShowDocumentSheet,
    Macros,
    FillMenu,
    LineMenu,
    /// #150: Home ▸ Font — the Text color button opens the shared
    /// palette on #73's `ColorTarget::Text` (the Character row-0
    /// Color cell, written across the whole selection).
    TextColorMenu,
    /// #453 (FS-051): Home ▸ Font — toggle Character row-0 `Style`
    /// bit 1 (Bold), 2 (Italic), 4 (Underline) across the selection,
    /// one undo step.
    TextBold,
    TextItalic,
    TextUnderline,
    /// #453: toggle `Strikethru` (0/1).
    TextStrike,
    /// #453 B12 (453-D4): a Change Case row — `Char.Case` and/or
    /// `Style` bit 8 per the kind.
    TextCase(TextCaseKind),
    /// #453 B7: `Para.HorzAlign` 0 left / 1 center / 2 right / 3
    /// justify (radio behaviour — every pick writes the value).
    TextAlign(u8),
    /// #453 B8 (453-D1): toggle the #437 bullet row on/off.
    TextBullets,
    /// #453 B9 (453-D6): indent one `DefaultTabStop` step in/out.
    TextIndentLess,
    TextIndentMore,
    /// #453 B10/B11: the Font and Size combos' NOMINAL commands —
    /// the picks ride `ComboPick` through the `on_combo` channel;
    /// these dispatch only on the command-activation route (a keytip
    /// or Tell Me activation of the box), where they note the real
    /// affordance (the box types, the caret picks).
    TextFontFamily,
    TextFontSize,
    FontGrow,
    FontShrink,
    RotateLeft,
    RotateRight,
    /// #246: open the Language dialog (View ▸ Window).
    /// #121 Review ▸ Proofing: the dialog-driven Check Spelling pass
    /// over the page's shape text (F7).
    SpellCheck,
    /// #115 phase 2 (FS 1 §3.2): open the Editing group's Find
    /// dropdown — Find… (and Replace…, phase 3). The anchor is the
    /// dispatch frame's pointer (the Task Panes rule).
    FindMenu,
    /// #456/#418: open the Editing group's Select dropdown — Select
    /// All / Select by Type… / Lasso Select / Area Select (disabled,
    /// #628). The command-activation route Tell Me and the Select
    /// keytip take; the mouse keeps the button's own flyout. The
    /// anchor is the dispatch frame's pointer (the Task Panes rule).
    SelectMenu,
    /// #131: Home ▸ Editing ▸ Change Shape — open the master picker.
    ChangeShape,
    /// #115 phase 2: open the Find dialog (spec 2).
    FindDialog,
    /// #115 phase 3: open the Replace dialog (spec 3).
    ReplaceDialog,
    /// #212 (FS-044): the Show/Hide Drawing Explorer checkbox — the
    /// left-docked document tree panel.
    ToggleDrawingExplorer,
    /// #32 W2.8: the Data tab's External Data Window toggle — the
    /// recordset grid with its Refresh.
    ToggleExternalData,
    /// #32 W2.8: the Data tab's Refresh All — every recordset with a
    /// named source, one undoable batch each.
    RefreshAll,
    RefreshData,
    /// #604 W2.9a: the Data tab's Quick Import — the single-page
    /// selector over today's sources (CSV/JSON/SQLite), embedding the
    /// recordset into the open package as one undoable batch.
    QuickImport,
    /// #604 W2.9b: the Data tab's Link Data to Shapes — the key-based
    /// link flow over the W2.4/W2.5 binding engine.
    LinkData,
    /// #604 W2.9c: the Data tab's Automatically Link — the one-shot
    /// key match, no picks.
    AutoLink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    File,
    Home,
    Insert,
    Design,
    Data,
    Review,
    View,
    Developer,
    /// #156: Visio's contextual tab — drawn after the strip's fixed
    /// tabs while a container is selected (never in [`TABS`]).
    ContainerTools,
}

/// The strip's fixed tabs (owner 2026-11-09: the Process tab is
/// dropped — its Re-layout command moves to Design ▸ Layout; Layout
/// is not a Visio tab).
pub const TABS: &[Tab] = &[
    Tab::File,
    Tab::Home,
    Tab::Insert,
    Tab::Design,
    Tab::Data,
    Tab::Review,
    Tab::View,
    Tab::Developer,
];

/// Icon glyphs drawn with epaint primitives. One enum per ribbon icon;
/// cheap and colorful like the Office ribbon, but ours. `EnumIter` is
/// the #626 reopen guard's enumeration — every variant walks the
/// stem→registry-arm check in `tests/icon_pixels.rs`.
#[derive(Debug, Clone, Copy, strum::EnumIter)]
pub enum Icon {
    Save,
    Undo,
    Redo,
    Open,
    New,
    Paste,
    Cut,
    Copy,
    Painter,
    FontA,
    Bold,
    Italic,
    Underline,
    Strike,
    Subscript,
    Superscript,
    TextColor,
    Grow,
    Shrink,
    ClearAll,
    Numbering,
    IndentLess,
    IndentMore,
    LineSpacing,
    Effects,
    Bucket,
    Pen,
    BringFront,
    SendBack,
    Align,
    AlignCenter,
    AlignRight,
    Bullets,
    Rotate,
    Group,
    Container,
    Callout,
    Field,
    Comment,
    Spell,
    DataGraphic,
    Link,
    Refresh,
    Swimlane,
    Check,
    Picture,
    OnlinePic,
    Orientation,
    Pointer,
    TextBox,
    NewPage,
    Theme,
    Fit,
    ZoomSelection,
    Help,
    ZoomIn,
    ZoomOut,
    Grid,
    Rulers,
    Shapes,
    Macro,
    ShapeSheet,
    Units,
    Delete,
    TellMe,
    Magnet,
    Connector,
    Lasso,
    ConnPoint,
    AlignTop,
    AlignMiddle,
    AlignBottom,
    DistH,
    DistV,
    /// #252 Home fidelity wave additions.
    Justify,
    TextTool,
    RectTool,
    EllipseTool,
    LineTool,
    Stamp,
    /// Home ▸ Editing ▸ Find (MDI magnify — the observed Visio 2016
    /// plain-magnifier glyph remap, #418; the expand-arrows zoom
    /// affordance stays on ZoomSelection).
    Find,
    FindReplace,
    SelectionPane,
    Eraser,
    /// #252 Insert wave.
    DateTime,
    Title,
    /// #252 Review wave.
    Eye,
    /// #252 Container Tools wave.
    Lock,
    /// #246 i18n: the Language command.
    /// #149: the context-menu mini-toolbar's Flip flyout.
    FlipVertical,
    /// #283: the Pan tool (MDI hand-back-right-outline, the hand
    /// Visio's pan reads as).
    Hand,
    /// #209 step 7: Presentation Mode (MDI projector).
    Presentation,
    /// #130: Slide Show (MDI play — the page-at-a-time deck).
    Play,
    /// #396: the Options dialog's page headers — General (MDI cog).
    Cog,
    /// #396: Options ▸ Advanced (MDI tune, the sliders idiom).
    Tune,
    /// #396: Options ▸ Customize Ribbon (MDI tab).
    Tab,
    /// #396: Options ▸ Quick Access Toolbar (MDI dock-top, the
    /// toolbar strip pinned above the ribbon).
    DockTop,
    /// #396: Options ▸ Add-ins (MDI puzzle, the plug-in idiom).
    Puzzle,
    /// #396: the Options ▸ Language page header (MDI translate; the
    /// asset has been vendored since #246, now mapped).
    Translate,
    /// Home ▸ Editing ▸ Change Shape (MDI shape-outline — the
    /// observed Visio 2016 overlapping-shapes glyph remap, #418;
    /// the shape gallery placeholder stays, the real swap is #131).
    ChangeShape,
    /// #115 phase 4: Home ▸ Editing ▸ Layers (MDI layers).
    Layers,
    /// #115 phase 4: Home ▸ Font ▸ Text Case (MDI format-letter-case).
    TextCase,
    /// #115 phase 4: Home ▸ Paragraph ▸ Text Direction (MDI
    /// format-text-rotation-none).
    TextDirection,
    /// #212 Developer ribbon wave (spec pair DS-014…DS-018): Visual
    /// Basic and View Code (MDI code-tags).
    CodeTags,
    /// #212: Record Macro (MDI record).
    Record,
    /// #212: Pause Recording (MDI pause).
    Pause,
    /// #212: Macro Security (MDI shield-check-outline).
    ShieldCheck,
    /// #212: Design Mode (MDI pencil-ruler).
    PencilRuler,
    /// #212: Properties (MDI table-cog).
    TableCog,
    /// #212: the Add-ins Insert dropdown (MDI cursor-default-click-outline).
    CursorClick,
    /// #212: Shape Name (MDI rename-box).
    RenameBox,
    /// #212 (DS-019): the Drawing Explorer footer's pin.
    Pin,
    /// #212 (DS-019): the Drawing Explorer footer's close (X).
    WindowClose,
    /// #111: a New-gallery template card that has no local copy yet
    /// (MDI cloud-download-outline — the fetch-on-first-use affordance).
    CloudDownload,
}

impl Icon {
    /// The vendored MDI asset stem for this icon (see assets/icons).
    pub fn asset(self) -> Option<&'static str> {
        let a = match self {
            Icon::Save => "save",
            Icon::Undo => "undo",
            Icon::FlipVertical => "flip-vertical",
            Icon::Redo => "redo",
            Icon::Open => "open",
            Icon::New => "new",
            Icon::Paste => "paste",
            Icon::Cut => "cut",
            Icon::Copy => "copy",
            Icon::Painter => "painter",
            Icon::FontA => "fonta",
            Icon::Bold => "bold",
            Icon::Italic => "italic",
            Icon::Underline => "underline",
            Icon::Strike => "strike",
            Icon::Subscript => "subscript",
            Icon::Superscript => "superscript",
            Icon::TextColor => "textcolor",
            Icon::Grow => "grow",
            Icon::Shrink => "shrink",
            Icon::ClearAll => "clear",
            Icon::Numbering => "numbering",
            Icon::IndentLess => "indentless",
            Icon::IndentMore => "indentmore",
            Icon::LineSpacing => "linespacing",
            Icon::Effects => "effects",
            Icon::Bucket => "bucket",
            Icon::Justify => "justify",
            Icon::TextTool => "texttool",
            Icon::RectTool => "rect",
            Icon::EllipseTool => "selection-ellipse",
            Icon::LineTool => "line",
            Icon::Stamp => "stamp",
            Icon::Find => "magnify",
            Icon::FindReplace => "findreplace",
            Icon::SelectionPane => "selectionpane",
            Icon::Eraser => "clear",
            Icon::DateTime => "datetime",
            Icon::Title => "title",
            Icon::Eye => "eye",
            Icon::Lock => "lock",
            Icon::Pen => "pen",
            Icon::BringFront => "bringfront",
            Icon::SendBack => "sendback",
            Icon::Align => "align",
            Icon::AlignCenter => "aligncenter",
            Icon::AlignRight => "alignright",
            Icon::Bullets => "bullets",
            Icon::Rotate => "rotate",
            Icon::Group => "group",
            Icon::Container => "container",
            Icon::Callout => "callout",
            Icon::Field => "field",
            Icon::Comment => "comment",
            Icon::Spell => "spell",
            Icon::DataGraphic => "datagraphic",
            Icon::Link => "link",
            Icon::Refresh => "refresh",
            Icon::Swimlane => "swimlane",
            Icon::Check => "check",
            Icon::Picture => "picture",
            Icon::OnlinePic => "onlinepic",
            Icon::Orientation => "orientation",
            Icon::Hand => "hand",
            Icon::Presentation => "projector",
            Icon::Play => "play",
            Icon::Pointer => "pointer",
            Icon::TextBox => "textbox",
            Icon::NewPage => "newpage",
            Icon::Theme => "theme",
            Icon::Fit => "fit",
            Icon::ZoomSelection => "magnify-expand",
            Icon::Help => "help-circle-outline",
            Icon::ZoomIn => "zoomin",
            Icon::ZoomOut => "zoomout",
            Icon::Grid => "grid",
            Icon::Rulers => "rulers",
            Icon::Shapes => "shapes",
            Icon::Macro => "macro",
            Icon::ShapeSheet => "shapesheet",
            Icon::Units => "units",
            Icon::Delete => "delete",
            Icon::TellMe => "lightbulb",
            Icon::Magnet => "magnet",
            Icon::Connector => "connector",
            Icon::Lasso => "selection-ellipse",
            Icon::ConnPoint => "vector-point",
            Icon::AlignTop => "format-vertical-align-top",
            Icon::AlignMiddle => "format-vertical-align-center",
            Icon::AlignBottom => "format-vertical-align-bottom",
            Icon::DistH => "arrow-expand-horizontal",
            Icon::DistV => "arrow-expand-vertical",
            Icon::Cog => "cog",
            Icon::Tune => "tune",
            Icon::Tab => "tab",
            Icon::DockTop => "dock-top",
            Icon::Puzzle => "puzzle",
            Icon::Translate => "translate",
            Icon::ChangeShape => "shape-outline",
            Icon::Layers => "layers",
            Icon::TextCase => "format-letter-case",
            Icon::TextDirection => "format-text-rotation-none",
            Icon::CodeTags => "code-tags",
            Icon::Record => "record",
            Icon::Pause => "pause",
            Icon::ShieldCheck => "shield-check-outline",
            Icon::PencilRuler => "pencil-ruler",
            Icon::TableCog => "table-cog",
            Icon::CursorClick => "cursor-default-click-outline",
            Icon::RenameBox => "rename-box",
            Icon::Pin => "pin",
            Icon::WindowClose => "window-close",
            Icon::CloudDownload => "cloud-download",
        };
        Some(a)
    }

    /// Paint the icon centered in `r`. Disabled commands paint the same
    /// glyph in muted grays (Office dims; it never hides icons). Uses
    /// the vendored MDI texture when available, falling back to the
    /// built-in epaint glyph.
    /// Office-family accent per icon (wordcraft-style: one accent tone
    /// per command family — clipboard warm, text dark, data blue...).
    /// `pub(crate)`: the context menu re-tints per theme via
    /// `MenuTokens::icon_tint` (GitHub #48).
    pub(crate) fn office_color(self) -> Color32 {
        match self {
            Icon::Paste | Icon::Open => Color32::from_rgb(0xb5, 0x8a, 0x2a),
            Icon::Cut
            | Icon::Copy
            | Icon::Bucket
            | Icon::OnlinePic
            | Icon::Field
            | Icon::Container
            | Icon::Callout
            | Icon::DataGraphic
            | Icon::Save => Color32::from_rgb(0x2e, 0x74, 0xb5),
            Icon::Painter | Icon::Comment | Icon::Effects | Icon::ClearAll => {
                Color32::from_rgb(0xe0, 0x7b, 0x1f)
            }
            Icon::TextColor | Icon::Strike => Color32::from_rgb(0xc0, 0x3a, 0x2b),
            Icon::Grow
            | Icon::Shrink
            | Icon::Numbering
            | Icon::IndentLess
            | Icon::IndentMore
            | Icon::LineSpacing => Color32::from_rgb(0x42, 0x42, 0x42),
            Icon::Delete => Color32::from_rgb(0xc0, 0x3a, 0x2b),
            Icon::Spell | Icon::Refresh | Icon::Check | Icon::New | Icon::Play => {
                Color32::from_rgb(0x2e, 0x8b, 0x57)
            }
            Icon::TellMe => Color32::from_rgb(0x82, 0x82, 0x82),
            // #396: the Options page headers share the data-blue
            // family, except the add-ins puzzle in the warm tone.
            Icon::Cog | Icon::Tune | Icon::Tab | Icon::DockTop | Icon::Translate => {
                Color32::from_rgb(0x2e, 0x74, 0xb5)
            }
            Icon::Puzzle => Color32::from_rgb(0xe0, 0x7b, 0x1f),
            // #212: the Developer wave rides the existing families —
            // code/macro tools in the data blue, the security shield
            // and recording controls in the green action tone, the
            // control-insertion cursor in warm.
            Icon::CodeTags
            | Icon::TableCog
            | Icon::RenameBox
            | Icon::PencilRuler
            | Icon::CursorClick => Color32::from_rgb(0x2e, 0x74, 0xb5),
            Icon::Record | Icon::Pause | Icon::ShieldCheck => Color32::from_rgb(0x2e, 0x8b, 0x57),
            Icon::Magnet => Color32::from_rgb(0x2e, 0x75, 0xb6),
            Icon::Connector => Color32::from_rgb(0x2e, 0x75, 0xb6),
            Icon::AlignTop | Icon::AlignMiddle | Icon::AlignBottom | Icon::DistH | Icon::DistV => {
                Color32::from_rgb(0x42, 0x42, 0x42)
            }
            _ => Color32::from_rgb(0x42, 0x42, 0x42),
        }
    }

    pub fn paint(self, ui: &Ui, r: Rect, enabled: bool) {
        // GitHub #52: on dark surfaces the light Office palette is
        // lifted the same way the context menu tints its icons (#48);
        // light keeps the observed Office colors untouched.
        let office = self.office_color();
        let tint = if enabled {
            if ui.visuals().dark_mode {
                crate::theme::lift_for_dark(office)
            } else {
                office
            }
        } else {
            Color32::from_gray(178)
        };
        if !self.paint_texture(ui, r, tint) {
            // no texture asset/raster: the glyph fallback keeps the
            // caller's enabled state (e.g. grayed disabled buttons).
            self.paint_glyph(ui, r, enabled);
        }
    }

    /// Paint with an explicit tint — for surfaces that follow the theme
    /// (the context menu derives it from `MenuTokens::icon_tint`). The
    /// default [`Self::paint`] keeps the light Office palette, which is
    /// right for the always-light ribbon surface.
    pub fn paint_tinted(self, ui: &Ui, r: Rect, tint: Color32) {
        if !self.paint_texture(ui, r, tint) {
            self.paint_glyph(ui, r, true);
        }
    }

    /// Paint the tinted MDI texture; `false` when the asset is unknown
    /// or rasterization fails, so the caller can use its glyph fallback.
    fn paint_texture(self, ui: &Ui, r: Rect, tint: Color32) -> bool {
        if let Some(name) = self.asset() {
            if let Some(tex) = crate::icontex::texture(ui.ctx(), name, tint) {
                let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0));
                ui.painter().image(tex.id(), r, uv, Color32::WHITE);
                return true;
            }
        }
        false
    }

    /// The built-in epaint glyph (fallback and baseline for compare).
    fn paint_glyph(self, ui: &Ui, r: Rect, enabled: bool) {
        let p = ui.painter();
        let c = r.center();
        let dark = ui.visuals().dark_mode;
        let dim = Color32::from_gray(178);
        // Dark surfaces lift the accent tones like the texture path
        // does (GitHub #52); light keeps the observed Office palette.
        let lift = |col: Color32| {
            if dark {
                crate::theme::lift_for_dark(col)
            } else {
                col
            }
        };
        let lit = |col: Color32| if enabled { lift(col) } else { dim };
        let blue = lit(Color32::from_rgb(0x2a, 0x6f, 0xb5));
        let accent_ink = lit(theme::HIGHLIGHT);
        let orange = lit(Color32::from_rgb(0xd8, 0x7b, 0x0b));
        let gray = if enabled {
            Color32::from_rgb(0x77, 0x77, 0x77)
        } else {
            Color32::from_gray(190)
        };
        let red = lit(Color32::from_rgb(0xc0, 0x3a, 0x2b));
        let stroke = |col| Stroke::new(1.6, col);
        match self {
            Icon::Save => {
                p.rect_filled(r.shrink(2.0), 1.0, blue);
                p.rect_filled(
                    Rect::from_min_size(r.left_top() + Vec2::new(3.0, 3.0), Vec2::new(8.0, 4.0)),
                    0.0,
                    Color32::WHITE,
                );
                p.rect_filled(
                    Rect::from_min_size(r.left_top() + Vec2::new(3.0, 9.0), Vec2::new(8.0, 5.0)),
                    0.0,
                    Color32::WHITE,
                );
            }
            Icon::Undo | Icon::Redo => {
                let dir = if matches!(self, Icon::Redo) {
                    1.0
                } else {
                    -1.0
                };
                let pts: Vec<Pos2> = (0..=10)
                    .map(|i| {
                        let a = 0.6 + (i as f32 / 10.0) * 3.4;
                        c + Vec2::new(dir * 6.0 * a.cos(), 6.0 * a.sin())
                    })
                    .collect();
                p.add(egui::Shape::line(pts, stroke(blue)));
                p.line_segment(
                    [
                        c + Vec2::new(dir * 7.0, -4.0),
                        c + Vec2::new(dir * 3.0, -4.0),
                    ],
                    stroke(blue),
                );
                p.line_segment(
                    [
                        c + Vec2::new(dir * 7.0, -4.0),
                        c + Vec2::new(dir * 5.0, -7.0),
                    ],
                    stroke(blue),
                );
            }
            Icon::New => {
                // blank page with a dog-ear fold (File → New)
                let pg = Rect::from_center_size(c, Vec2::new(10.0, 13.0));
                p.rect_filled(pg, 1.0, Color32::WHITE);
                p.rect_stroke(pg, 1.0, stroke(blue), egui::StrokeKind::Middle);
                let fold = Vec2::new(3.0, 3.0);
                let tr = pg.right_top();
                p.line_segment(
                    [tr - Vec2::new(0.0, fold.y), tr + Vec2::new(fold.x, 0.0)],
                    stroke(blue),
                );
                p.line_segment(
                    [tr - Vec2::new(fold.x, 0.0), tr + Vec2::new(fold.x, 0.0)],
                    stroke(blue),
                );
            }
            Icon::Open => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(11.0)),
                    1.0,
                    stroke(orange),
                    egui::StrokeKind::Middle,
                );
                p.rect_filled(
                    Rect::from_min_size(r.left_top() + Vec2::new(4.0, 6.0), Vec2::new(9.0, 5.0)),
                    0.0,
                    Color32::from_rgb(0xff, 0xe8, 0xb0),
                );
            }
            Icon::Copy => {
                // Office style: two crisp white pages, blue outlines.
                let back =
                    Rect::from_min_size(r.left_top() + Vec2::new(2.0, 2.0), Vec2::splat(11.0));
                let front =
                    Rect::from_min_size(r.left_top() + Vec2::new(7.0, 7.0), Vec2::splat(11.0));
                p.rect_filled(back, 1.5, Color32::from_gray(235));
                p.rect_stroke(
                    back,
                    1.5,
                    Stroke::new(1.4, Color32::from_gray(150)),
                    egui::StrokeKind::Middle,
                );
                p.rect_filled(front, 1.5, Color32::WHITE);
                p.rect_stroke(front, 1.5, Stroke::new(1.6, blue), egui::StrokeKind::Middle);
                for i in 0..3 {
                    let y = front.top() + 3.5 + i as f32 * 2.6;
                    p.line_segment(
                        [
                            Pos2::new(front.left() + 2.5, y),
                            Pos2::new(front.right() - 2.5, y),
                        ],
                        Stroke::new(1.1, Color32::from_gray(185)),
                    );
                }
            }
            Icon::Painter => {
                // Office format painter: angled brush, wooden handle.
                p.line_segment(
                    [c + Vec2::new(-7.0, 7.0), c + Vec2::new(-1.0, 1.0)],
                    Stroke::new(3.4, lit(Color32::from_rgb(0x8a, 0x5a, 0x2b))),
                );
                let tip = Rect::from_center_size(c + Vec2::new(3.0, -3.0), Vec2::new(7.0, 7.0));
                p.rect_filled(tip, 1.5, Color32::from_gray(170));
                p.line_segment(
                    [c + Vec2::new(6.0, -8.0), c + Vec2::new(9.0, -5.0)],
                    Stroke::new(3.2, blue),
                );
                p.line_segment(
                    [c + Vec2::new(-1.0, 1.0), c + Vec2::new(2.0, -2.0)],
                    Stroke::new(2.4, Color32::from_gray(120)),
                );
            }
            Icon::FontA => {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "A",
                    egui::FontId::proportional(17.0),
                    lit(Color32::from_rgb(0x31, 0x31, 0x31)),
                );
                p.line_segment(
                    [
                        Pos2::new(r.left() + 1.0, r.bottom() - 1.0),
                        Pos2::new(r.right() - 1.0, r.bottom() - 1.0),
                    ],
                    Stroke::new(1.6, blue),
                );
            }
            Icon::Bold => {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "B",
                    egui::FontId::proportional(17.0),
                    lit(Color32::from_rgb(0x31, 0x31, 0x31)),
                );
            }
            Icon::Italic => {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "I",
                    egui::FontId::proportional(17.0),
                    lit(Color32::from_rgb(0x31, 0x31, 0x31)),
                );
                p.line_segment(
                    [
                        Pos2::new(r.left() + 2.0, r.bottom() - 1.0),
                        Pos2::new(r.right() - 2.0, r.bottom() - 1.0),
                    ],
                    Stroke::new(1.4, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
            }
            Icon::Underline => {
                p.text(
                    c + Vec2::new(0.0, -1.5),
                    egui::Align2::CENTER_CENTER,
                    "U",
                    egui::FontId::proportional(16.0),
                    lit(Color32::from_rgb(0x31, 0x31, 0x31)),
                );
                p.line_segment(
                    [
                        Pos2::new(r.left() + 2.0, r.bottom() - 2.0),
                        Pos2::new(r.right() - 2.0, r.bottom() - 2.0),
                    ],
                    Stroke::new(1.6, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
            }
            Icon::Bucket => {
                // Office fill: tipped paint bucket with a color drip.
                let body = Rect::from_center_size(c + Vec2::new(1.0, 2.5), Vec2::new(11.0, 9.0));
                p.rect_filled(body, 1.5, lit(Color32::from_rgb(0xd9, 0xea, 0xf6)));
                p.rect_stroke(body, 1.5, Stroke::new(1.5, blue), egui::StrokeKind::Middle);
                let handle = [
                    Pos2::new(body.left() + 1.0, body.top() + 1.0),
                    c + Vec2::new(-4.0, -5.0),
                    c + Vec2::new(4.0, -5.0),
                    Pos2::new(body.right() - 1.0, body.top() + 1.0),
                ];
                p.line(
                    vec![handle[0], handle[1], handle[2], handle[3]],
                    Stroke::new(1.5, Color32::from_gray(130)),
                );
                p.line_segment(
                    [c + Vec2::new(6.0, -6.0), c + Vec2::new(8.0, -3.0)],
                    Stroke::new(2.6, lit(Color32::from_rgb(0xe0, 0x4a, 0x2f))),
                );
                p.circle_filled(
                    c + Vec2::new(8.5, -1.5),
                    1.4,
                    lit(Color32::from_rgb(0xe0, 0x4a, 0x2f)),
                );
            }
            Icon::Pen => {
                // Office line color: felt pen at 45°.
                p.line_segment(
                    [c + Vec2::new(-7.0, 7.0), c + Vec2::new(2.0, -2.0)],
                    Stroke::new(4.0, lit(Color32::from_rgb(0x3a, 0x3a, 0x3a))),
                );
                p.line_segment(
                    [c + Vec2::new(2.0, -2.0), c + Vec2::new(5.0, -5.0)],
                    Stroke::new(4.0, blue),
                );
                p.line_segment(
                    [c + Vec2::new(5.0, -5.0), c + Vec2::new(9.0, -7.0)],
                    Stroke::new(2.8, lit(Color32::from_rgb(0xe0, 0x4a, 0x2f))),
                );
            }
            Icon::BringFront | Icon::SendBack => {
                // Office z-order: layered rounded squares + arrow.
                let front = matches!(self, Icon::BringFront);
                let top = Rect::from_center_size(
                    c + Vec2::new(-1.5, if front { -3.5 } else { 3.5 }),
                    Vec2::splat(8.0),
                );
                let bot = Rect::from_center_size(
                    c + Vec2::new(2.5, if front { 3.0 } else { -3.0 }),
                    Vec2::splat(8.0),
                );
                p.rect_filled(bot, 1.5, Color32::from_gray(180));
                p.rect_stroke(bot, 1.5, Stroke::new(1.2, gray), egui::StrokeKind::Middle);
                p.rect_filled(top, 1.5, lit(Color32::from_rgb(0x8f, 0xcd, 0xb4)));
                p.rect_stroke(
                    top,
                    1.5,
                    Stroke::new(1.4, theme::HIGHLIGHT),
                    egui::StrokeKind::Middle,
                );
                let ay = if front { c.y - 6.5 } else { c.y + 6.5 };
                let dir: f32 = if front { -1.0 } else { 1.0 };
                p.line(
                    vec![
                        Pos2::new(c.x + 8.0, ay + 6.0 * dir),
                        Pos2::new(c.x + 8.0, ay - 2.0 * dir),
                        Pos2::new(c.x + 8.0, ay - 2.0 * dir),
                        Pos2::new(c.x + 5.5, ay + 0.5 * dir),
                        Pos2::new(c.x + 8.0, ay - 2.0 * dir),
                        Pos2::new(c.x + 10.5, ay + 0.5 * dir),
                    ],
                    Stroke::new(1.6, Color32::from_rgb(0x2a, 0x6f, 0xb5)),
                );
            }
            Icon::Strike
            | Icon::Subscript
            | Icon::Superscript
            | Icon::TextColor
            | Icon::Grow
            | Icon::Shrink
            | Icon::ClearAll
            | Icon::Numbering
            | Icon::IndentLess
            | Icon::IndentMore
            | Icon::LineSpacing
            | Icon::Effects => {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "a",
                    egui::FontId::proportional(13.0),
                    blue,
                );
            }
            Icon::Align | Icon::AlignCenter | Icon::AlignRight | Icon::Bullets => {
                // MDI texture covers these; fallback = generic align bars
                for (i, w) in [12.0, 7.0, 12.0, 7.0].iter().enumerate() {
                    let y = c.y - 4.5 + i as f32 * 3.0;
                    p.line_segment(
                        [Pos2::new(c.x - w / 2.0, y), Pos2::new(c.x - w / 2.0 + w, y)],
                        Stroke::new(
                            2.0,
                            if i == 0 {
                                blue
                            } else {
                                lit(Color32::from_rgb(0x59, 0x59, 0x59))
                            },
                        ),
                    );
                }
            }
            Icon::Rotate => {
                p.line(
                    vec![
                        Pos2::new(c.x - 6.0, c.y + 4.0),
                        Pos2::new(c.x - 6.0, c.y - 3.0),
                        Pos2::new(c.x + 4.0, c.y - 3.0),
                    ],
                    Stroke::new(1.8, blue),
                );
                p.line(
                    vec![
                        Pos2::new(c.x + 4.0, c.y - 6.0),
                        Pos2::new(c.x + 8.0, c.y - 3.0),
                        Pos2::new(c.x + 4.0, c.y),
                    ],
                    Stroke::new(1.8, blue),
                );
            }
            Icon::Group => {
                let g = Rect::from_center_size(c, Vec2::splat(13.0));
                let s = Rect::from_center_size(c, Vec2::splat(6.0));
                p.rect_filled(s, 1.0, Color32::from_rgb(0xff, 0xe8, 0xb0));
                p.rect_stroke(s, 1.0, stroke(orange), egui::StrokeKind::Middle);
                let cl = 4.0;
                for (a, b) in [
                    (g.left_top(), Pos2::new(g.left() + cl, g.top())),
                    (g.left_top(), Pos2::new(g.left(), g.top() + cl)),
                    (g.right_top(), Pos2::new(g.right() - cl, g.top())),
                    (g.right_top(), Pos2::new(g.right(), g.top() + cl)),
                    (g.left_bottom(), Pos2::new(g.left() + cl, g.bottom())),
                    (g.left_bottom(), Pos2::new(g.left(), g.bottom() - cl)),
                    (g.right_bottom(), Pos2::new(g.right() - cl, g.bottom())),
                    (g.right_bottom(), Pos2::new(g.right(), g.bottom() - cl)),
                ] {
                    p.line_segment([a, b], stroke(gray));
                }
            }
            Icon::FlipVertical => {
                // The fallback flip glyph: a dashed mirror axis with a
                // filled triangle above and a hollow one below (the
                // MDI flip-vertical shape).
                let g = Rect::from_center_size(c, Vec2::new(14.0, 10.0));
                for (dx, w) in [(-7.0, 2.5), (-2.5, 2.5), (2.0, 2.5), (6.5, 0.5)] {
                    p.line_segment(
                        [Pos2::new(c.x + dx, c.y), Pos2::new(c.x + dx + w, c.y)],
                        stroke(gray),
                    );
                }
                p.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(c.x - 3.0, c.y - 2.0),
                        Pos2::new(c.x + 3.0, c.y - 2.0),
                        Pos2::new(c.x, g.top()),
                    ],
                    gray,
                    Stroke::NONE,
                ));
                p.add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(c.x - 3.0, c.y + 2.0),
                        Pos2::new(c.x + 3.0, c.y + 2.0),
                        Pos2::new(c.x, g.bottom()),
                    ],
                    Color32::TRANSPARENT,
                    stroke(gray),
                ));
            }
            Icon::Container => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(14.0, 10.0)),
                    2.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(0.0, -2.0), Vec2::new(8.0, 4.0)),
                    1.0,
                    Color32::from_rgb(0xff, 0xe8, 0xb0),
                );
            }
            Icon::Callout => {
                p.rect_stroke(
                    Rect::from_center_size(c + Vec2::new(0.0, -1.5), Vec2::new(13.0, 8.0)),
                    1.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                p.line(
                    vec![
                        Pos2::new(c.x - 3.0, c.y + 2.5),
                        Pos2::new(c.x - 5.0, c.y + 7.0),
                        Pos2::new(c.x, c.y + 2.5),
                    ],
                    Stroke::new(1.4, blue),
                );
            }
            Icon::Field => {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "{ }",
                    egui::FontId::monospace(12.0),
                    blue,
                );
            }
            Icon::Comment => {
                p.rect_stroke(
                    Rect::from_center_size(c + Vec2::new(0.0, -1.0), Vec2::new(13.0, 8.0)),
                    3.0,
                    stroke(orange),
                    egui::StrokeKind::Middle,
                );
                p.line_segment(
                    [
                        Pos2::new(c.x - 2.0, c.y + 3.0),
                        Pos2::new(c.x - 4.0, c.y + 7.0),
                    ],
                    stroke(orange),
                );
            }
            Icon::Spell => {
                p.text(
                    c + Vec2::new(-2.0, 0.0),
                    egui::Align2::CENTER_CENTER,
                    "abc",
                    egui::FontId::proportional(9.0),
                    Color32::BLACK,
                );
                p.line(
                    vec![
                        Pos2::new(c.x + 1.0, c.y + 3.0),
                        Pos2::new(c.x + 3.5, c.y + 6.0),
                        Pos2::new(c.x + 8.0, c.y - 4.0),
                    ],
                    Stroke::new(1.8, accent_ink),
                );
            }
            Icon::DataGraphic => {
                for (i, h) in [5.0, 9.0, 12.0].iter().enumerate() {
                    let x = c.x - 6.0 + i as f32 * 5.0;
                    p.rect_filled(
                        Rect::from_min_size(Pos2::new(x, c.y + 6.0 - h), Vec2::new(3.5, *h)),
                        0.5,
                        if i == 2 { orange } else { blue },
                    );
                }
            }
            Icon::Link => {
                p.line_segment(
                    [c + Vec2::new(-6.0, -3.0), c + Vec2::new(6.0, 3.0)],
                    Stroke::new(2.2, gray),
                );
                p.circle_stroke(c + Vec2::new(-5.0, -3.0), 3.5, stroke(blue));
                p.circle_stroke(c + Vec2::new(5.0, 3.0), 3.5, stroke(blue));
            }
            Icon::Refresh => {
                p.line(
                    vec![
                        Pos2::new(c.x - 5.0, c.y - 4.0),
                        Pos2::new(c.x + 3.0, c.y - 4.0),
                        Pos2::new(c.x + 3.0, c.y + 4.0),
                        Pos2::new(c.x - 5.0, c.y + 4.0),
                    ],
                    Stroke::new(1.7, accent_ink),
                );
                p.line(
                    vec![
                        Pos2::new(c.x - 5.0, c.y - 7.0),
                        Pos2::new(c.x - 8.0, c.y - 4.0),
                        Pos2::new(c.x - 5.0, c.y - 1.0),
                    ],
                    stroke(accent_ink),
                );
            }
            Icon::Swimlane => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(14.0, 11.0)),
                    1.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                p.line_segment(
                    [
                        Pos2::new(c.x - 4.0, c.y - 5.5),
                        Pos2::new(c.x - 4.0, c.y + 5.5),
                    ],
                    stroke(blue),
                );
                p.line_segment(
                    [
                        Pos2::new(c.x - 7.0, c.y - 1.0),
                        Pos2::new(c.x + 7.0, c.y - 1.0),
                    ],
                    stroke(blue),
                );
            }
            Icon::Check => {
                p.line(
                    vec![
                        Pos2::new(c.x - 6.0, c.y),
                        Pos2::new(c.x - 2.0, c.y + 4.0),
                        Pos2::new(c.x + 7.0, c.y - 5.0),
                    ],
                    Stroke::new(2.0, accent_ink),
                );
            }
            Icon::Picture => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::splat(12.0)),
                    1.0,
                    stroke(gray),
                    egui::StrokeKind::Middle,
                );
                p.circle_filled(c + Vec2::new(-3.0, -3.0), 1.8, orange);
                p.line(
                    vec![
                        Pos2::new(c.x - 5.0, c.y + 4.0),
                        Pos2::new(c.x - 1.0, c.y - 1.0),
                        Pos2::new(c.x + 2.0, c.y + 2.0),
                        Pos2::new(c.x + 5.0, c.y - 1.0),
                    ],
                    stroke(accent_ink),
                );
            }
            Icon::OnlinePic => {
                p.circle_stroke(c, 6.0, stroke(blue));
                p.line_segment(
                    [Pos2::new(c.x - 6.0, c.y), Pos2::new(c.x + 6.0, c.y)],
                    stroke(blue),
                );
                p.line_segment(
                    [Pos2::new(c.x, c.y - 6.0), Pos2::new(c.x, c.y + 6.0)],
                    stroke(blue),
                );
            }
            Icon::Orientation => {
                p.rect_stroke(
                    Rect::from_center_size(c + Vec2::new(-3.5, -1.0), Vec2::new(6.0, 9.0)),
                    1.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                p.rect_stroke(
                    Rect::from_center_size(c + Vec2::new(4.5, 2.0), Vec2::new(9.0, 6.0)),
                    1.0,
                    stroke(gray),
                    egui::StrokeKind::Middle,
                );
            }
            Icon::Paste => {
                // Office paste: warm clipboard, clip at top, paper lines.
                let board = r.shrink(3.0);
                p.rect_filled(board, 2.0, lit(Color32::from_rgb(0xf3, 0xe2, 0xb8)));
                p.rect_stroke(
                    board,
                    2.0,
                    Stroke::new(1.5, lit(Color32::from_rgb(0xb5, 0x8a, 0x2a))),
                    egui::StrokeKind::Middle,
                );
                let clip =
                    Rect::from_center_size(Pos2::new(c.x, board.top() + 1.0), Vec2::new(7.0, 4.0));
                p.rect_filled(clip, 1.0, lit(Color32::from_rgb(0xb5, 0x8a, 0x2a)));
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(0.0, -5.5), Vec2::new(6.0, 3.0)),
                    0.0,
                    gray,
                );
                p.line(
                    vec![c + Vec2::new(-3.0, 1.0), c + Vec2::new(3.0, 1.0)],
                    stroke(blue),
                );
                p.line(
                    vec![c + Vec2::new(-3.0, 4.0), c + Vec2::new(3.0, 4.0)],
                    stroke(blue),
                );
            }
            Icon::Cut => {
                // Office scissors: silver filled blades, blue ring handles.
                for dx in [-4.0, 4.0] {
                    p.circle_stroke(c + Vec2::new(dx, 5.0), 3.2, Stroke::new(2.0, blue));
                }
                p.line_segment(
                    [c + Vec2::new(-4.0, 4.0), c + Vec2::new(5.0, -6.5)],
                    Stroke::new(2.8, Color32::from_gray(120)),
                );
                p.line_segment(
                    [c + Vec2::new(4.0, 4.0), c + Vec2::new(-5.0, -6.5)],
                    Stroke::new(2.8, Color32::from_gray(150)),
                );
            }
            Icon::Pointer => {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + Vec2::new(-5.0, -6.0),
                        c + Vec2::new(5.0, 1.0),
                        c + Vec2::new(0.0, 1.5),
                        c + Vec2::new(3.0, 7.0),
                        c + Vec2::new(0.5, 7.5),
                        c + Vec2::new(-2.0, 1.5),
                        c + Vec2::new(-5.0, 2.0),
                    ],
                    gray,
                    Stroke::new(0.8, Color32::BLACK),
                ));
            }
            Icon::TextBox => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(13.0, 9.0)),
                    1.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                p.line_segment(
                    [c + Vec2::new(-4.0, 0.0), c + Vec2::new(4.0, 0.0)],
                    Stroke::new(1.2, blue),
                );
            }
            Icon::NewPage => {
                p.rect_stroke(
                    Rect::from_center_size(c + Vec2::new(-1.0, 0.0), Vec2::new(10.0, 13.0)),
                    1.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                p.line_segment(
                    [c + Vec2::new(-4.0, 0.0), c + Vec2::new(5.0, 0.0)],
                    Stroke::new(1.6, accent_ink),
                );
                p.line_segment(
                    [c + Vec2::new(0.5, -5.0), c + Vec2::new(0.5, 5.0)],
                    Stroke::new(1.6, accent_ink),
                );
            }
            Icon::Theme => {
                p.rect_filled(Rect::from_center_size(c, Vec2::new(6.0, 6.0)), 1.0, blue);
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(-5.0, 4.0), Vec2::new(5.0, 5.0)),
                    1.0,
                    orange,
                );
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(5.0, 4.0), Vec2::new(5.0, 5.0)),
                    1.0,
                    accent_ink,
                );
            }
            Icon::Fit => {
                p.line_segment(
                    [c + Vec2::new(-6.0, -4.0), c + Vec2::new(-6.0, 4.0)],
                    stroke(gray),
                );
                p.line_segment(
                    [c + Vec2::new(-6.0, -4.0), c + Vec2::new(-3.0, -4.0)],
                    stroke(gray),
                );
                p.line_segment(
                    [c + Vec2::new(6.0, 4.0), c + Vec2::new(6.0, -4.0)],
                    stroke(gray),
                );
                p.line_segment(
                    [c + Vec2::new(6.0, 4.0), c + Vec2::new(3.0, 4.0)],
                    stroke(gray),
                );
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(7.0, 5.0)),
                    0.5,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
            }
            Icon::ZoomIn => {
                p.circle_stroke(
                    c + Vec2::new(-2.0, -2.0),
                    5.0,
                    Stroke::new(2.0, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
                p.line_segment(
                    [c + Vec2::new(1.5, 1.5), c + Vec2::new(6.5, 6.5)],
                    Stroke::new(2.6, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
                p.line_segment(
                    [c + Vec2::new(-4.5, -2.0), c + Vec2::new(0.5, -2.0)],
                    Stroke::new(1.8, blue),
                );
                p.line_segment(
                    [c + Vec2::new(-2.0, -4.0), c + Vec2::new(-2.0, 0.0)],
                    Stroke::new(1.2, blue),
                );
            }
            Icon::ZoomOut => {
                p.circle_stroke(
                    c + Vec2::new(-2.0, -2.0),
                    5.0,
                    Stroke::new(2.0, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
                p.line_segment(
                    [c + Vec2::new(1.5, 1.5), c + Vec2::new(6.5, 6.5)],
                    Stroke::new(2.6, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
                p.line_segment(
                    [c + Vec2::new(-4.5, -2.0), c + Vec2::new(0.5, -2.0)],
                    Stroke::new(1.8, blue),
                );
            }
            Icon::Help => {
                // help-circle-outline: ring + the question mark strokes.
                p.circle_stroke(
                    c,
                    8.0,
                    Stroke::new(1.8, lit(Color32::from_rgb(0x2a, 0x6f, 0xb5))),
                );
                let ink = lit(Color32::from_rgb(0x31, 0x31, 0x31));
                p.line_segment(
                    [c + Vec2::new(-3.0, -2.5), c + Vec2::new(-2.0, -4.5)],
                    Stroke::new(1.8, ink),
                );
                p.line_segment(
                    [c + Vec2::new(-2.0, -4.5), c + Vec2::new(0.5, -5.0)],
                    Stroke::new(1.8, ink),
                );
                p.line_segment(
                    [c + Vec2::new(0.5, -5.0), c + Vec2::new(3.0, -3.5)],
                    Stroke::new(1.8, ink),
                );
                p.line_segment(
                    [c + Vec2::new(3.0, -3.5), c + Vec2::new(1.5, -1.0)],
                    Stroke::new(1.8, ink),
                );
                p.line_segment(
                    [c + Vec2::new(1.5, -1.0), c + Vec2::new(0.5, 0.0)],
                    Stroke::new(1.8, ink),
                );
                p.line_segment(
                    [c + Vec2::new(0.5, 0.0), c + Vec2::new(0.5, 2.5)],
                    Stroke::new(1.8, ink),
                );
                p.circle_filled(c + Vec2::new(0.5, 5.5), 1.3, ink);
            }
            Icon::ZoomSelection => {
                // The magnify-expand glyph: magnifier over frame corners.
                p.circle_stroke(
                    c + Vec2::new(-1.5, -1.5),
                    4.5,
                    Stroke::new(2.0, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
                p.line_segment(
                    [c + Vec2::new(1.5, 1.5), c + Vec2::new(5.5, 5.5)],
                    Stroke::new(2.4, lit(Color32::from_rgb(0x31, 0x31, 0x31))),
                );
                let s = Stroke::new(1.6, accent_ink);
                for (dx, dy) in [(-8.0, -8.0), (6.0, -8.0), (-8.0, 6.0), (6.0, 6.0)] {
                    let q = c + Vec2::new(dx, dy);
                    p.line_segment([q, q + Vec2::new(3.0, 0.0)], s);
                    p.line_segment([q, q + Vec2::new(0.0, 3.0)], s);
                }
            }
            Icon::Grid => {
                for i in -1..=1 {
                    let t = i as f32;
                    p.line_segment(
                        [c + Vec2::new(t * 5.0, -6.0), c + Vec2::new(t * 5.0, 6.0)],
                        Stroke::new(0.8, gray),
                    );
                    p.line_segment(
                        [c + Vec2::new(-6.0, t * 5.0), c + Vec2::new(6.0, t * 5.0)],
                        Stroke::new(0.8, gray),
                    );
                }
            }
            Icon::Rulers => {
                p.rect_filled(
                    Rect::from_center_size(c, Vec2::new(14.0, 6.0)),
                    0.0,
                    Color32::from_rgb(0xf5, 0xef, 0xd8),
                );
                for i in -2..=2 {
                    let t = i as f32;
                    p.line_segment(
                        [c + Vec2::new(t * 3.0, -3.0), c + Vec2::new(t * 3.0, -1.0)],
                        Stroke::new(0.8, gray),
                    );
                }
            }
            Icon::Shapes => {
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(-4.0, -3.0), Vec2::splat(6.0)),
                    0.5,
                    orange,
                );
                p.circle_filled(c + Vec2::new(4.0, -3.0), 3.5, accent_ink);
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + Vec2::new(0.0, 3.0),
                        c + Vec2::new(4.0, 9.0),
                        c + Vec2::new(-4.0, 9.0),
                    ],
                    blue,
                    Stroke::NONE,
                ));
            }
            Icon::Macro => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(12.0, 9.0)),
                    1.0,
                    stroke(accent_ink),
                    egui::StrokeKind::Middle,
                );
                p.line_segment(
                    [c + Vec2::new(-4.0, -1.0), c + Vec2::new(4.0, -1.0)],
                    Stroke::new(1.4, accent_ink),
                );
                p.line_segment(
                    [c + Vec2::new(-4.0, 2.0), c + Vec2::new(2.0, 2.0)],
                    Stroke::new(1.4, accent_ink),
                );
            }
            Icon::ShapeSheet => {
                p.rect_stroke(
                    Rect::from_center_size(c, Vec2::new(13.0, 10.0)),
                    1.0,
                    stroke(blue),
                    egui::StrokeKind::Middle,
                );
                for y in [-1.0, 1.5] {
                    p.line_segment(
                        [c + Vec2::new(-6.0, y * 2.0), c + Vec2::new(6.0, y * 2.0)],
                        Stroke::new(0.7, gray),
                    );
                }
                p.line_segment(
                    [c + Vec2::new(-2.0, -5.0), c + Vec2::new(-2.0, 5.0)],
                    Stroke::new(0.7, gray),
                );
            }
            Icon::Units => {
                p.text(
                    c,
                    Align2::CENTER_CENTER,
                    "mm",
                    egui::FontId::monospace(12.0),
                    accent_ink,
                );
            }
            Icon::Delete => {
                p.line_segment(
                    [c + Vec2::new(-5.5, -5.5), c + Vec2::new(5.5, 5.5)],
                    Stroke::new(2.6, red),
                );
                p.line_segment(
                    [c + Vec2::new(5.5, -5.5), c + Vec2::new(-5.5, 5.5)],
                    Stroke::new(2.6, red),
                );
            }
            Icon::TellMe => {
                // bulb outline (fallback only; the MDI glyph is shipped)
                p.circle_stroke(c + Vec2::new(0.0, -1.5), 5.5, Stroke::new(1.4, gray));
                p.line_segment(
                    [c + Vec2::new(-2.0, 5.0), c + Vec2::new(2.0, 5.0)],
                    Stroke::new(1.4, gray),
                );
            }
            Icon::AlignTop | Icon::AlignMiddle | Icon::AlignBottom => {
                let dy = match self {
                    Icon::AlignTop => -6.0,
                    Icon::AlignBottom => 6.0,
                    _ => 0.0,
                };
                p.line_segment(
                    [c + Vec2::new(-6.0, dy), c + Vec2::new(6.0, dy)],
                    Stroke::new(1.6, gray),
                );
                p.line_segment(
                    [c + Vec2::new(0.0, -6.0), c + Vec2::new(0.0, 6.0)],
                    Stroke::new(1.2, gray),
                );
            }
            Icon::DistH | Icon::DistV => {
                let horiz = matches!(self, Icon::DistH);
                let (a, b) = if horiz {
                    (Vec2::new(-6.0, 0.0), Vec2::new(6.0, 0.0))
                } else {
                    (Vec2::new(0.0, -6.0), Vec2::new(0.0, 6.0))
                };
                p.line_segment([c + a, c + b], Stroke::new(1.6, gray));
                for v in [a, b] {
                    p.line_segment(
                        [c + v + Vec2::new(-2.0, 4.0), c + v],
                        Stroke::new(1.2, gray),
                    );
                    p.line_segment(
                        [c + v + Vec2::new(-2.0, -4.0), c + v],
                        Stroke::new(1.2, gray),
                    );
                }
            }
            Icon::Connector => {
                // diagonal line + arrow tip (fallback; MDI ships)
                p.line_segment(
                    [c + Vec2::new(-6.0, 6.0), c + Vec2::new(5.0, -5.0)],
                    Stroke::new(2.0, blue),
                );
                p.line_segment(
                    [c + Vec2::new(5.0, -5.0), c + Vec2::new(0.5, -5.5)],
                    Stroke::new(2.0, blue),
                );
                p.line_segment(
                    [c + Vec2::new(5.0, -5.0), c + Vec2::new(5.5, -0.5)],
                    Stroke::new(2.0, blue),
                );
            }
            Icon::Lasso => {
                // dashed ellipse loop (fallback; the MDI glyph ships)
                let n = 14;
                let (rx, ry) = (7.0f32, 5.5f32);
                for i in 0..n {
                    let a0 = i as f32 * std::f32::consts::TAU / n as f32;
                    let a1 = (i as f32 + 0.55) * std::f32::consts::TAU / n as f32;
                    let pt = |a: f32| c + Vec2::new(a.cos() * rx, a.sin() * ry);
                    p.line_segment([pt(a0), pt(a1)], Stroke::new(1.6, blue));
                }
            }
            Icon::Hand => {
                // open-hand fallback (the MDI hand-back-right-outline
                // glyph ships): four finger stubs over a rounded palm
                // with an out-thumbed heel.
                let fingers = [
                    (-4.5, -4.0, -4.5, -6.5),
                    (-1.5, -4.0, -1.5, -7.5),
                    (1.5, -4.0, 1.5, -7.0),
                    (4.5, -4.0, 4.5, -5.5),
                ];
                for (x0, y0, x1, y1) in fingers {
                    p.line_segment([c + Vec2::new(x0, y0), c + Vec2::new(x1, y1)], stroke(blue));
                }
                p.rect_filled(
                    Rect::from_min_size(c + Vec2::new(-6.0, -1.0), Vec2::new(12.0, 8.0)),
                    2.5,
                    blue,
                );
                p.line_segment(
                    [c + Vec2::new(-6.0, 2.0), c + Vec2::new(-8.5, -2.0)],
                    stroke(blue),
                );
            }
            Icon::ConnPoint => {
                // square with an × — the connection-point glyph
                let r = Rect::from_center_size(c, Vec2::splat(12.0));
                p.rect_stroke(r, 0.0, Stroke::new(1.6, blue), egui::StrokeKind::Middle);
                let d = 3.0;
                for (a, b) in [
                    (c - Vec2::new(d, d), c + Vec2::new(d, d)),
                    (c - Vec2::new(d, -d), c + Vec2::new(d, -d)),
                ] {
                    p.line_segment([a, b], Stroke::new(1.6, blue));
                }
            }
            Icon::Magnet => {
                // horseshoe magnet (fallback; the MDI glyph is shipped):
                // two prongs over a bezier heel, blue pole tips.
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(-3.0, -1.0), Vec2::new(3.0, 10.0)),
                    0.5,
                    gray,
                );
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(3.0, -1.0), Vec2::new(3.0, 10.0)),
                    0.5,
                    gray,
                );
                p.line_segment(
                    [c + Vec2::new(-4.5, 4.0), c + Vec2::new(0.0, 8.5)],
                    Stroke::new(3.0, gray),
                );
                p.line_segment(
                    [c + Vec2::new(0.0, 8.5), c + Vec2::new(4.5, 4.0)],
                    Stroke::new(3.0, gray),
                );
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(-3.0, -6.0), Vec2::new(4.0, 3.0)),
                    0.5,
                    blue,
                );
                p.rect_filled(
                    Rect::from_center_size(c + Vec2::new(3.0, -6.0), Vec2::new(4.0, 3.0)),
                    0.5,
                    blue,
                );
            }
            // #252 wave additions all carry MDI assets; this glyph
            // fallback only draws if an asset ever fails to load.
            // #396 Options headers ride the same contract.
            Icon::Justify
            | Icon::TextTool
            | Icon::RectTool
            | Icon::EllipseTool
            | Icon::LineTool
            | Icon::Stamp
            | Icon::Find
            | Icon::FindReplace
            | Icon::SelectionPane
            | Icon::Eraser
            | Icon::DateTime
            | Icon::Title
            | Icon::Eye
            | Icon::Lock
            | Icon::Presentation
            | Icon::Play
            | Icon::Cog
            | Icon::Tune
            | Icon::Tab
            | Icon::DockTop
            | Icon::Puzzle
            | Icon::Translate => {
                p.rect_filled(r.shrink(6.0), 2.0, gray);
            }
            // Texture-backed placeholders (#115 phase 4): a plain chip
            // if the MDI raster ever fails — the asset is the glyph.
            Icon::ChangeShape | Icon::Layers | Icon::TextCase | Icon::TextDirection => {
                p.rect_filled(r.shrink(6.0), 2.0, gray);
            }
            // Texture-backed placeholders (#212 Developer wave): same
            // chip fallback rule.
            Icon::CodeTags
            | Icon::Record
            | Icon::Pause
            | Icon::ShieldCheck
            | Icon::PencilRuler
            | Icon::TableCog
            | Icon::CursorClick
            | Icon::RenameBox
            | Icon::Pin
            | Icon::WindowClose
            | Icon::CloudDownload => {
                p.rect_filled(r.shrink(6.0), 2.0, gray);
            }
        }
    }
}

/// A ribbon button: icon + caption, hero- or compact-style.
/// `Clone` only since #246: the label/tip translate per language.
#[derive(Clone)]
pub struct RibbonButton {
    pub icon: Icon,
    pub label: String,
    pub tip: String,
    pub enabled: bool,
    /// #452 (DS-023): the checked state — tri-state. `On` paints
    /// today's chip, `Mixed` the outline "partially on" state (a
    /// toggle on for only part of a multi-selection), `Off` nothing.
    pub check: ToggleState,
    pub action: Action,
    /// #452 (DS-023): the control's ONE kind — Button, Split, Menu,
    /// Check or Combo — replacing the `combo`/`split`/`check` bools,
    /// which could not express a real split (face fires, arrow opens).
    pub kind: ControlKind,
    /// #452: where the dropdown content lives — ribbon rows, an
    /// app-owned popup, or nothing. `menu` carries the rows when
    /// this is [`MenuSource::Rows`].
    pub menu_source: MenuSource,
    /// Fixed control width (comboboxes: font 140 / size 52, Office-style).
    pub width: Option<f32>,
    /// Accessible name when the painted label is empty (#252): the
    /// compact icon-only tier keeps screen-reader and kittest label
    /// lookups working (e.g. the align buttons paint icons only).
    pub alt: Option<String>,
    /// #212 (DS-016/DS-018): the flyout rows — painted as a dropdown
    /// below the control when `menu_source` is `Rows`.
    pub menu: Vec<MenuEntry>,
    /// #452 A14: a Combo's live value — the text painted in the box.
    /// Empty falls back to the label (the placeholder combos'
    /// behavior until #453 wires live values in).
    pub value: String,
    /// #452 A15: the Combo's inline-edit validator — `None` accepts
    /// any non-empty text.
    pub validator: Option<combo::ComboValidate>,
    /// #454 C11 (DS-025): the current-value bar under the icon —
    /// filled / slashed / double-slashed, read from the selection.
    /// `None` paints no bar; big buttons ignore it (the three hosts
    /// are small controls).
    pub color_bar: Option<control::ColorBar>,
}

impl RibbonButton {
    pub fn new(icon: Icon, label: impl Into<String>, action: Action) -> Self {
        let label = label.into();
        RibbonButton {
            tip: label.clone(),
            icon,
            label,
            enabled: true,
            check: ToggleState::Off,
            action,
            kind: ControlKind::Button,
            menu_source: MenuSource::None,
            width: None,
            alt: None,
            menu: Vec::new(),
            value: String::new(),
            validator: None,
            color_bar: None,
        }
    }
    /// #454 C11: the current-value bar under the icon; `None` paints
    /// none.
    pub fn color_bar(mut self, bar: Option<control::ColorBar>) -> Self {
        self.color_bar = bar;
        self
    }
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = tip.into();
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn selected(mut self, on: bool) -> Self {
        self.check = if on {
            ToggleState::On
        } else {
            ToggleState::Off
        };
        self
    }
    /// #452: the "partially on" state — outline chip, no fill.
    pub fn mixed(mut self) -> Self {
        self.check = ToggleState::Mixed;
        self
    }
    /// #453 (FS-051): the chip state straight from a
    /// [`TextFmtCtx`](control::TextFmtCtx) toggle — On fills, Mixed
    /// outlines, Off paints nothing.
    pub fn toggle(mut self, state: ToggleState) -> Self {
        self.check = state;
        self
    }
    /// #452 A14: a Combo's live value text (empty falls back to the
    /// label).
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }
    /// #452 A15: the Combo's inline-edit validator.
    pub fn validator(mut self, v: combo::ComboValidate) -> Self {
        self.validator = Some(v);
        self
    }
    pub fn combo(mut self) -> Self {
        self.kind = ControlKind::Combo;
        self
    }
    pub fn split(mut self) -> Self {
        self.kind = ControlKind::Split;
        self
    }
    /// Set the accessible name (#252 compact tier).
    pub fn alt(mut self, a: impl Into<String>) -> Self {
        self.alt = Some(a.into());
        self
    }
    /// Attach a dropdown flyout (#212, DS-018; #452 DS-023): a plain
    /// control becomes a whole-face Menu; a `.split()` control keeps
    /// its Split kind and gains the rows (the real split: face fires
    /// the command, arrow opens these rows). `action` stays the
    /// nominal command for keytips/Tell Me routing.
    pub fn menu(mut self, entries: Vec<MenuEntry>) -> Self {
        self.menu = entries;
        self.menu_source = MenuSource::Rows;
        if self.kind == ControlKind::Button {
            self.kind = ControlKind::Menu;
        }
        self
    }
    /// #452: a Menu whose content the app owns — the click dispatches
    /// the action and the app opens its popup at the pointer (the
    /// Task Panes rule). Honest `Menu` under I1 instead of a Split
    /// that never splits.
    pub fn menu_app(mut self) -> Self {
        self.kind = ControlKind::Menu;
        self.menu_source = MenuSource::App;
        self
    }
    /// Render as a checkbox (#212, DS-017 — the Show/Hide tier).
    pub fn check(mut self) -> Self {
        self.kind = ControlKind::Check;
        self
    }

    /// The name assistive tech / kittest sees (the #184 keytip
    /// letters also key off this — the compact icon-only tier keeps
    /// its name in `alt`).
    pub(crate) fn a11y_label(&self) -> &str {
        self.alt.as_deref().unwrap_or(&self.label)
    }

    /// The combo inline-edit state's persistent key (#452 A15) —
    /// stable per control identity (the a11y name).
    fn combo_edit_key(&self, _ui: &Ui) -> egui::Id {
        // Identity-only (no ui scope): show_menu derives the SAME key
        // without a Ui — the row-pick path clears the edit through
        // it.
        egui::Id::unique("dc-ribbon-combo-edit").with(self.a11y_label())
    }

    fn combo_edit(&self, ui: &Ui) -> Option<combo::ComboEdit> {
        let key = self.combo_edit_key(ui);
        ui.ctx().data_mut(|d| d.get_temp(key))
    }

    /// #452 (I2, A15): a Split with ribbon-owned rows is ZONED —
    /// two hit rects, two a11y nodes, two keytip badges (face = the
    /// command, arrow = open the dropdown). A15 zones a Combo with
    /// rows the same way: the box edits, the caret opens the list.
    /// Every other control is one zone.
    pub(crate) fn split_zoned(&self) -> bool {
        matches!(self.kind, ControlKind::Split | ControlKind::Combo)
            && self.menu_source == MenuSource::Rows
            && !self.menu.is_empty()
    }

    /// A Combo's `menu` rows are VALUES (font families, sizes), not
    /// commands — their nominal action is the `Macros` placeholder,
    /// so walking them into the Tell Me registry would list every
    /// installed family as a no-op command (CodeRabbit on PR #716).
    /// The caret's flyout entry (`split_zoned` → `arrow_entry`) is
    /// how Tell Me reaches the list.
    pub(crate) fn is_combo(&self) -> bool {
        matches!(self.kind, ControlKind::Combo)
    }

    /// The arrow zone's a11y label (#452 A4): the control's name plus
    /// the dropdown suffix — the two zones publish DISTINCT names so
    /// screen readers, kittest and the keytip anchor zip can tell
    /// them apart.
    pub(crate) fn arrow_label(&self) -> String {
        crate::i18n::strs().msg_ribbon_arrow_zone(self.a11y_label())
    }

    /// The ENGLISH arrow-zone label — the anchor form
    /// [`anchor_labels`] emits for the arrow zone (the #257
    /// non-Latin keytip scheme: letters key off English).
    pub(crate) fn arrow_label_en(label: &str) -> String {
        format!("{label} (dropdown)")
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// #452 A4+A5: the two zones of a zoned Split. The layout cell is
    /// allocated inert (hover sense); the FACE registers over the FULL
    /// control rect and the ARROW STRIP registers ON TOP of it —
    /// egui's same-layer tie-break gives a click to the
    /// last-registered widget, so the strip owns its 12 px (I3) and
    /// the face keeps everything else, the big button's caption strip
    /// included (a face-minus-strip rect would leave that area dead —
    /// CodeRabbit round on this branch). The full-rect face also
    /// anchors the flyout below the WHOLE control (DS-018
    /// below-left), not below a truncated rect. Both zones publish
    /// their own `WidgetInfo` (I2). Returns the face response, the
    /// arrow response, and the flyout's stable popup id (the one the
    /// arrow keytip's `Hit::Menu` opens); unzoned controls pass their
    /// cell through untouched.
    fn zoned_interacts(
        &self,
        ui: &mut Ui,
        r: Rect,
        big: bool,
        cell: egui::Response,
        on_rect: OnRect,
    ) -> (egui::Response, Option<egui::Response>, Option<egui::Id>) {
        if !self.split_zoned() {
            return (cell, None, None);
        }
        let strip = arrow_strip(r, big);
        let popup_id = cell.id.with("dc-ribbon-split-menu");
        // The zones take their OWN widget ids: the cell itself stays an
        // inert hover-sense layout slot, and a re-used id would keep
        // the cell's sense and swallow the zone's clicks.
        let face = ui.interact(r, cell.id.with("dc-ribbon-split-face"), Sense::click());
        face.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.a11y_label())
        });
        let face = face.on_hover_text(&self.tip);
        // on_rect with the zone: the badge collector's second entry,
        // carrying the popup id the arrow keytip opens. Paint-order
        // contract (face, then arrow) holds under RTL too — the zones
        // are physical, only the tree order flips.
        on_rect(self, strip, ControlZone::Arrow, Some(popup_id));
        let arrow = ui.interact(strip, cell.id.with("dc-ribbon-split-arrow"), Sense::click());
        arrow.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.arrow_label())
        });
        let arrow = arrow.on_hover_text(&self.tip);
        (face, Some(arrow), Some(popup_id))
    }

    fn paint_frame(&self, ui: &Ui, r: Rect, hovered: bool) {
        // Office 2016 states are flat neutral chips with a hairline
        // border (observed in Visio 2016 shots — no colored fills).
        // `hovered` spans BOTH zones of a zoned Split (A5): the frame
        // is the whole control's, whichever zone is under the pointer.
        if !self.enabled {
            return;
        }
        let t = theme::shell_tokens(ui.visuals());
        match self.check {
            // Mixed = the outline "partially on" state — no fill
            // (DS-023: a toggle on for only part of a
            // multi-selection reads as outline, not filled).
            ToggleState::Mixed => {
                ui.painter().rect_stroke(
                    r,
                    2,
                    Stroke::new(1.0, t.ribbon_selected_edge),
                    egui::StrokeKind::Middle,
                );
            }
            ToggleState::On => {
                ui.painter().rect_filled(r, 2, t.ribbon_selected);
                ui.painter().rect_stroke(
                    r,
                    2,
                    Stroke::new(1.0, t.ribbon_selected_edge),
                    egui::StrokeKind::Middle,
                );
            }
            ToggleState::Off if hovered => {
                ui.painter().rect_filled(r, 2, t.ribbon_hover);
                ui.painter().rect_stroke(
                    r,
                    2,
                    Stroke::new(1.0, t.ribbon_hover_edge),
                    egui::StrokeKind::Middle,
                );
            }
            ToggleState::Off => {}
        }
    }

    /// Button label color for the active visual mode (GitHub #52).
    fn label_color(&self, ui: &Ui) -> Color32 {
        let t = theme::shell_tokens(ui.visuals());
        if self.enabled {
            t.label
        } else {
            t.label_disabled
        }
    }

    /// Visio "hero" button: large icon above the label. `on_rect`
    /// observes the laid-out rect (the #184 keytip badge collector);
    /// `on_action` receives the flyout entry picks (#212). #452 A4:
    /// a zoned Split calls back for BOTH zones (face, then arrow) so
    /// the badge/a11y tree carries two entries.
    pub fn show_big(
        &self,
        ui: &mut Ui,
        on_rect: OnRect,
        on_action: &mut dyn FnMut(Action),
        on_combo: &mut dyn FnMut(ComboPick),
        // Combos are the small tier — the inline edit (the note's
        // only source) lives there; the big tier keeps the channel
        // for signature parity.
        _on_note: &mut dyn FnMut(&str),
    ) -> ButtonClick {
        let size = Vec2::new(58.0, 72.0);
        // A zoned Split allocates its cell inert and interacts the two
        // zones separately (A5); every other control keeps the exact
        // historic single-response path.
        let (r, cell) = ui.allocate_exact_size(
            size,
            if self.split_zoned() {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        on_rect(self, r, ControlZone::Face, None);
        let (resp, arrow, popup_id) = self.zoned_interacts(ui, r, true, cell, on_rect);
        // The caption is a painted galley — attach its text for
        // screen readers and keyboard focus (GitHub #56). For a zoned
        // Split this attaches to the FACE zone's response (inside
        // zoned_interacts); the unzoned path is the historic one.
        if arrow.is_none() {
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.a11y_label())
            });
        }
        let resp = resp.on_hover_text(&self.tip);
        let zoned_hover = arrow.as_ref().is_some_and(|a| a.hovered());
        self.paint_frame(ui, r, resp.hovered() || zoned_hover);
        let icon_r =
            Rect::from_center_size(Pos2::new(r.center().x, r.top() + 21.0), Vec2::splat(32.0));
        if std::env::var_os("DC_UI_DEBUG_ICON").is_some() {
            eprintln!(
                "DEBUG show_big {} r={:?} icon_r={:?}",
                self.label, r, icon_r
            );
        }
        self.icon.paint(ui, icon_r, self.enabled);
        // Localized captions can outgrow the fixed 58 px big-button
        // cell (German "Schnellformatvorlagen"): shrink-to-fit instead
        // of painting across the neighbors. Captions that fit at the
        // Visio 11.5 pt keep exactly the old galley (byte-identical
        // goldens); only oversized ones step down, floored at 8 pt.
        let mut font = egui::FontId::proportional(11.5);
        let mut gal =
            ui.painter()
                .layout_no_wrap(self.label.clone(), font.clone(), self.label_color(ui));
        while gal.size().x > 54.0 && font.size > 8.0 {
            font.size = (font.size - 0.5).max(8.0);
            gal =
                ui.painter()
                    .layout_no_wrap(self.label.clone(), font.clone(), self.label_color(ui));
        }
        // #212: a caption that still overflows the fixed cell at the
        // 8pt floor (the New Stencil (Metric) tier) wraps to a second
        // line instead of painting across the neighbor — Visio's own
        // treatment of the long stencil labels. Captions that fit keep
        // the single-line galley above (byte-identical goldens).
        if gal.size().x > 54.0 {
            gal = ui
                .painter()
                .layout(self.label.clone(), font, self.label_color(ui), 54.0);
        }
        // Single-line galleys keep the exact historic top; a wrapped
        // block anchors its last line in the same caption strip.
        let cap_top = if gal.size().y > 16.0 {
            (r.bottom() - 1.0) - gal.size().y
        } else {
            r.bottom() - 15.0
        };
        ui.painter().galley(
            Pos2::new(r.center().x - gal.size().x / 2.0, cap_top),
            gal,
            egui::Color32::WHITE,
        );
        // #212 (DS-016): a dropdown caret on the big split buttons
        // (Show ShapeSheet, Rectangle), bottom-right between the icon
        // and the caption. #452: the Split and Menu kinds carry it
        // (Combo paints its own inside the bordered box).
        if matches!(self.kind, ControlKind::Split | ControlKind::Menu) {
            let t = theme::shell_tokens(ui.visuals());
            let cx = r.right() - 9.0;
            let cy = r.top() + 47.0;
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(cx - 3.0, cy - 1.5),
                    Pos2::new(cx + 3.0, cy - 1.5),
                    Pos2::new(cx, cy + 2.0),
                ],
                if self.enabled {
                    t.tab_text_inactive
                } else {
                    Color32::from_gray(185)
                },
                Stroke::NONE,
            ));
        }
        self.show_menu(&resp, arrow.as_ref(), popup_id, on_action, on_combo)
    }

    /// Compact button: small icon beside the label (stacked in a
    /// narrow column, Visio small-button style). `on_rect` observes
    /// the laid-out rect (the #184 keytip badge collector); a checkbox
    /// button (#212, DS-017) paints a tick box in the icon slot.
    /// #452 A4: a zoned Split calls back for BOTH zones.
    pub fn show_small(
        &self,
        ui: &mut Ui,
        on_rect: OnRect,
        on_action: &mut dyn FnMut(Action),
        on_combo: &mut dyn FnMut(ComboPick),
        on_note: &mut dyn FnMut(&str),
    ) -> ButtonClick {
        let h = 22.0;
        // A14/#453 B10: a Combo's box carries its live VALUE — blank
        // on empty (the mixed-selection box the reference clears; the
        // label stays the control's accessibility name only).
        let box_text = if self.kind == ControlKind::Combo {
            self.value.clone()
        } else {
            self.label.clone()
        };
        let gal = ui.painter().layout_no_wrap(
            box_text.clone(),
            egui::FontId::proportional(11.5),
            self.label_color(ui),
        );
        let w = self.width.unwrap_or_else(|| {
            16.0 + 4.0
                + gal.size().x
                + 8.0
                + if matches!(self.kind, ControlKind::Split | ControlKind::Menu) {
                    8.0
                } else {
                    0.0
                }
        });
        let (r, cell) = ui.allocate_exact_size(
            Vec2::new(w, h),
            if self.split_zoned() {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        // #453 B17: a fixed-width Combo ELIDES its value — a long
        // family name trails off with an ellipsis inside the box
        // border, never overflowing into the neighbor (the German
        // length audit; the inline edit still gets the full text).
        let gal = if self.kind == ControlKind::Combo && self.width.is_some() {
            // icon column (18 + 1 left + 4 gap) and the caret strip
            // (~8 + padding) own the rest of the box.
            let avail = (r.width() - 31.0).max(8.0);
            elided_galley(
                ui,
                &box_text,
                egui::FontId::proportional(11.5),
                self.label_color(ui),
                avail,
            )
        } else {
            gal
        };
        on_rect(self, r, ControlZone::Face, None);
        let (resp, arrow, popup_id) = self.zoned_interacts(ui, r, false, cell, on_rect);
        // Painted galley caption — name the control (GitHub #56); the
        // compact icon-only tier carries its name in `alt` (#252).
        // The checkbox tier also PUBLISHES its checked state — a bare
        // label leaves screen readers guessing (CodeRabbit local
        // review). A zoned Split's face node is named inside
        // zoned_interacts; unzoned controls keep the historic path.
        if arrow.is_none() {
            resp.widget_info(|| {
                if self.kind == ControlKind::Check {
                    // Mixed publishes NO bool: egui's accesskit walk
                    // maps a CheckBox with no selected value to
                    // `Toggled::Mixed` (its own indeterminate law).
                    let mut info = egui::WidgetInfo::labeled(
                        egui::Role::CheckBox,
                        self.enabled,
                        self.a11y_label(),
                    );
                    info.selected = match self.check {
                        ToggleState::On => Some(true),
                        ToggleState::Off => Some(false),
                        ToggleState::Mixed => None,
                    };
                    info
                } else {
                    egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, self.a11y_label())
                }
            });
        }
        let resp = resp.on_hover_text(&self.tip);
        // #452 A15: a Combo's box IS its edit — a face click arms
        // the inline edit seeded with the current box text; the
        // caret zone keeps opening the list (A14). #453 B10: a blank
        // box seeds a blank edit (the label is the control's name,
        // never seed text).
        if self.kind == ControlKind::Combo && self.enabled && resp.clicked() {
            let key = self.combo_edit_key(ui);
            let seed = self.value.clone();
            ui.data_mut(|d| {
                d.insert_temp(
                    key,
                    combo::ComboEdit {
                        buffer: seed,
                        focus_pending: true,
                    },
                )
            });
        }
        let zoned_hover = arrow.as_ref().is_some_and(|a| a.hovered());
        self.paint_frame(ui, r, resp.hovered() || zoned_hover);
        let icon_r = Rect::from_min_size(r.left_top() + Vec2::new(1.0, 2.0), Vec2::splat(18.0));
        if self.kind == ControlKind::Check {
            // #212 (DS-017): the Show/Hide tier — Office's checkbox:
            // white box, grey hairline, dark check when selected.
            let t = theme::shell_tokens(ui.visuals());
            let box_r = Rect::from_min_size(
                r.left_top() + Vec2::new(2.0, (h - 13.0) / 2.0),
                Vec2::splat(13.0),
            );
            ui.painter().rect_filled(box_r, 2, egui::Color32::WHITE);
            ui.painter().rect_stroke(
                box_r,
                2,
                Stroke::new(
                    1.1,
                    if self.enabled {
                        t.ribbon_group
                    } else {
                        t.label_disabled
                    },
                ),
                egui::StrokeKind::Middle,
            );
            let ink = if self.enabled {
                t.label
            } else {
                t.label_disabled
            };
            let c = box_r.center();
            match self.check {
                ToggleState::On => {
                    ui.painter().line(
                        vec![
                            Pos2::new(c.x - 3.5, c.y + 0.5),
                            Pos2::new(c.x - 1.0, c.y + 3.0),
                            Pos2::new(c.x + 3.8, c.y - 3.2),
                        ],
                        Stroke::new(1.6, ink),
                    );
                }
                // The indeterminate dash — the same mark the dropdown
                // rows' Mixed check paints.
                ToggleState::Mixed => {
                    ui.painter().line_segment(
                        [Pos2::new(c.x - 3.0, c.y), Pos2::new(c.x + 3.0, c.y)],
                        Stroke::new(1.6, ink),
                    );
                }
                ToggleState::Off => {}
            }
        } else {
            self.icon.paint(ui, icon_r, self.enabled);
        }
        // #454 C11: the current-value bar rides the icon's bottom
        // edge (the rasters: Line's yellow bar, the font color's
        // blue bar).
        if let Some(bar) = self.color_bar {
            control::paint_color_bar(ui, icon_r, bar, self.enabled);
        }
        // A combo disabled mid-edit drops the edit BEFORE the paint
        // decision — the disabled control still shows its VALUE this
        // frame instead of an empty box (CodeRabbit on #452).
        if self.kind == ControlKind::Combo && !self.enabled {
            let key = self.combo_edit_key(ui);
            ui.data_mut(|d| d.remove::<combo::ComboEdit>(key));
        }
        // A15: while the inline edit runs, the TextEdit replaces the
        // painted box text (painted inside the Combo arm below).
        let combo_editing = self.kind == ControlKind::Combo && self.combo_edit(ui).is_some();
        if !combo_editing {
            ui.painter().galley(
                Pos2::new(icon_r.right() + 4.0, r.center().y - gal.size().y / 2.0),
                gal,
                egui::Color32::WHITE,
            );
        }
        if matches!(self.kind, ControlKind::Split | ControlKind::Menu) {
            // #211: a split-button dropdown caret (Visio's Task Panes
            // opens a menu below; the menu itself is app-owned — the
            // action dispatches with the pointer as the anchor).
            let t = theme::shell_tokens(ui.visuals());
            let cx = r.right() - 6.0;
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(cx - 2.5, r.center().y - 1.0),
                    Pos2::new(cx + 2.5, r.center().y - 1.0),
                    Pos2::new(cx, r.center().y + 2.0),
                ],
                if self.enabled {
                    t.tab_text_inactive
                } else {
                    Color32::from_gray(185)
                },
                Stroke::NONE,
            ));
        }
        if self.kind == ControlKind::Combo {
            let t = theme::shell_tokens(ui.visuals());
            // Office combobox: visible input border around the control
            ui.painter().rect_stroke(
                r,
                1.0,
                Stroke::new(1.0, t.ribbon_group),
                egui::StrokeKind::Middle,
            );
            let cx = r.right() - 6.0;
            ui.painter().add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(cx - 2.5, r.center().y - 1.0),
                    Pos2::new(cx + 2.5, r.center().y - 1.0),
                    Pos2::new(cx, r.center().y + 2.0),
                ],
                if self.enabled {
                    t.tab_text_inactive
                } else {
                    Color32::from_gray(185)
                },
                Stroke::NONE,
            ));
            // #452 A15: the inline edit — the box's text area becomes
            // a frameless TextEdit seeded with the box text. Enter
            // validates and commits through `on_combo` (nothing on
            // the Action channel); an INVALID input routes the note
            // and keeps the edit ("status note, nothing committed");
            // Esc discards.
            if let Some(mut ed) = self.combo_edit(ui) {
                let strip = arrow_strip(r, false);
                let te_r = Rect::from_min_max(
                    Pos2::new(icon_r.right() + 3.0, r.top() + 2.0),
                    Pos2::new(
                        (strip.left() - 2.0).max(icon_r.right() + 4.0),
                        r.bottom() - 2.0,
                    ),
                );
                let te = egui::TextEdit::singleline(&mut ed.buffer)
                    .frame(egui::Frame::NONE)
                    .desired_width(te_r.width())
                    .font(egui::FontId::proportional(11.5));
                let te_resp = ui.put(te_r, te);
                // The edit answers to the combo's own name (the
                // kittest accessibility check demands a name).
                te_resp.widget_info(|| {
                    egui::WidgetInfo::text_edit(
                        self.enabled,
                        ed.buffer.clone(),
                        ed.buffer.clone(),
                        self.a11y_label(),
                    )
                });
                if ed.focus_pending {
                    te_resp.request_focus();
                    ed.focus_pending = false;
                }
                let enter = te_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let key = self.combo_edit_key(ui);
                if esc {
                    ui.data_mut(|d| d.remove::<combo::ComboEdit>(key));
                } else if enter {
                    let law = self.validator.unwrap_or(combo::ComboValidate::NonEmpty);
                    match law.check(&ed.buffer) {
                        Ok(value) => {
                            ui.data_mut(|d| d.remove::<combo::ComboEdit>(key));
                            on_combo(ComboPick {
                                action: self.action,
                                value,
                            });
                        }
                        Err(note) => {
                            on_note(&note);
                            ed.focus_pending = true;
                            ui.data_mut(|d| d.insert_temp(key, ed));
                        }
                    }
                } else {
                    ui.data_mut(|d| d.insert_temp(key, ed));
                }
            }
        }
        // A14: the combo's caret opens the same plain-row flyout as a
        // Menu — its picks ride `on_combo` (the placeholder popup
        // this replaces never opened: the shipped combos are
        // disabled until #453 wires them live).
        self.show_menu(&resp, arrow.as_ref(), popup_id, on_action, on_combo)
    }

    /// The dropdown flyout (#212, DS-018): a button with menu entries
    /// opens them below itself instead of firing its nominal action —
    /// egui's menu popup owns the below-left anchor, the light-grey
    /// hover highlight, and the outside-click/Esc close. Returns
    /// [`ButtonClick::None`] when a menu is attached (the flyout IS
    /// the click behavior); the plain click classification otherwise.
    fn show_menu(
        &self,
        resp: &egui::Response,
        arrow: Option<&egui::Response>,
        popup_id: Option<egui::Id>,
        on_action: &mut dyn FnMut(Action),
        on_combo: &mut dyn FnMut(ComboPick),
    ) -> ButtonClick {
        // #452: only ribbon-owned rows take the flyout. An App-source
        // Menu dispatches its action (the app opens its own popup at
        // the pointer); anything without rows is a plain click — a
        // Combo's rows still fly out; only its CLICK never fires the
        // nominal action (the face arms the inline edit, A15).
        if self.menu_source != MenuSource::Rows || self.menu.is_empty() {
            if self.kind == ControlKind::Combo {
                return ButtonClick::None;
            }
            return click_kind(resp, self.enabled);
        }
        if !self.enabled {
            return ButtonClick::None;
        }
        // A9: a tall menu scrolls, and a scrollbar drag must not
        // dismiss the flyout — outside-clicks close, and the row
        // picks' `Popup::close_all` still commits-and-closes.
        let tall = dropdown::is_tall(&self.menu);
        let close = tall.then_some(egui::PopupCloseBehavior::CloseOnClickOutside);
        let popup = match arrow {
            // Unzoned: the whole face toggles the flyout (the
            // historic #212 path, byte-identical).
            None => egui::Popup::menu(resp),
            // Zoned (A5): anchored to the FACE (below, left-aligned
            // with the button — DS-018), toggled by the ARROW's
            // click, under the stable id the arrow keytip's
            // `Hit::Menu` opens through `Popup::open_id`.
            Some(arrow) => egui::Popup::menu(resp)
                .id(popup_id.expect("a zoned Split carries its popup id"))
                .open_memory(arrow.clicked().then_some(egui::SetOpenCommand::Toggle)),
        };
        let popup = match close {
            Some(c) => popup.close_behavior(c),
            None => popup,
        };
        // #452 A19: under RTL the flyout anchors at the READING
        // START — right edges below the control — and its content
        // lays out right-to-left (the same pair the A8 submenu
        // applies; egui's own defaults do not mirror).
        let popup = if crate::i18n::rtl() {
            popup
                .align(egui::RectAlign::BOTTOM_END)
                // VERTICAL rows, cross-aligned right — a
                // right_to_left layout would stack the rows
                // SIDE-BY-SIDE (CodeRabbit on #452).
                .layout(egui::Layout::top_down(egui::Align::Max))
        } else {
            popup
        };
        let ctx = resp.ctx.clone();
        // The same key combo_edit_key derives in show_small — built
        // here from the raw salt (show_menu has no Ui to ask).
        let edit_key = egui::Id::unique("dc-ribbon-combo-edit").with(self.a11y_label());
        popup.show(|ui| {
            ui.set_min_width(150.0);
            // #452 A7: the DS-024 row painter — plain menus keep the
            // pre-#452 rows verbatim (the A1 golden's referee);
            // furnished menus compose the columns around the same
            // button. A14: a Combo's picks ride `on_combo` — the
            // row's value is a String the Copy `Action` cannot carry.
            let mut pick = |e: &MenuEntry| {
                if self.kind == ControlKind::Combo {
                    // The pick supersedes any open inline edit — the
                    // box now shows the picked value, and a stale
                    // buffer must not commit later (CodeRabbit).
                    ctx.data_mut(|d| d.remove::<combo::ComboEdit>(edit_key));
                    on_combo(ComboPick {
                        action: self.action,
                        value: e.label.clone(),
                    });
                } else {
                    on_action(e.action);
                }
            };
            dropdown::rows(ui, &self.menu, &mut pick);
        });
        match arrow {
            // Unzoned: the flyout IS the click behavior.
            None => ButtonClick::None,
            // Zoned: the face click runs the command (the arrow owns
            // the flyout above) — a Combo's face arms the inline
            // edit instead, never the nominal action (A15).
            Some(_) if self.kind == ControlKind::Combo => ButtonClick::None,
            Some(_) => click_kind(resp, self.enabled),
        }
    }
}

/// #453 B17: lay `text` out single-line, elided with an ellipsis to
/// fit `avail` — the combo box's long-value law (a long family name
/// trails off inside the border, never overflows the box). Short
/// texts lay out verbatim.
fn elided_galley(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    avail: f32,
) -> std::sync::Arc<egui::Galley> {
    let full = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= avail || text.is_empty() {
        return full;
    }
    let mut shown = text.to_string();
    while !shown.is_empty() {
        shown.pop();
        let g = ui
            .painter()
            .layout_no_wrap(format!("{shown}…"), font.clone(), color);
        if g.size().x <= avail {
            return g;
        }
    }
    // Nothing fits — not even one character plus the ellipsis (a
    // too-narrow box): the ellipsis alone respects the budget; the
    // FULL text would overflow the border it was elided for
    // (CodeRabbit on PR #716).
    ui.painter().layout_no_wrap("…".to_string(), font, color)
}

/// Classify a button response (#110): a multi-click (double or triple
/// — egui fires `clicked()` on the second click of the pair too, and
/// a same-frame click pair counts the second as a triple) beats the
/// single.
fn click_kind(resp: &egui::Response, enabled: bool) -> ButtonClick {
    if !enabled {
        return ButtonClick::None;
    }
    if resp.double_clicked() || resp.triple_clicked() {
        ButtonClick::Double
    } else if resp.clicked() {
        ButtonClick::Single
    } else {
        ButtonClick::None
    }
}

/// One column of a ribbon group: a hero button, a vertical stack of
/// compact ones, or a small mini-grid (Office's 2-high clusters).
pub enum Col {
    Big(RibbonButton),
    Stack(Vec<RibbonButton>),
    Grid(Vec<Vec<RibbonButton>>),
}

pub fn big(b: RibbonButton) -> Col {
    Col::Big(b)
}

/// A ribbon button's click outcome (#110): none, a single click, or a
/// double click (Visio's Format Painter stays armed on a double).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonClick {
    None,
    Single,
    Double,
}

impl Action {
    /// The action a DOUBLE click on this button fires (#110): the same
    /// as a single click, except where Visio gives the double its own
    /// behavior (the Format Painter's persistent mode).
    pub fn double_click_action(self) -> Self {
        match self {
            Action::FormatPainter => Action::FormatPainterSticky,
            other => other,
        }
    }
}

pub fn stack(v: Vec<RibbonButton>) -> Col {
    Col::Stack(v)
}

pub fn grid(rows: Vec<Vec<RibbonButton>>) -> Col {
    Col::Grid(rows)
}

/// One ribbon tab's content row: groups separated by thin vertical
/// rules that stop above the label strip, each group's label centered
/// beneath it (Visio 2016 layout). Only some groups carry the dialog
/// launcher (Visio: Font, Paragraph — never Clipboard/Arrange).
pub struct Group {
    pub label: String,
    pub cols: Vec<Col>,
    /// Whether to draw the group dialog launcher (pop-out arrow).
    pub launcher: bool,
    /// #453 B15 (453-D2): the launcher's tooltip, named as the
    /// reference names the dialog ("Font (F11)", "Paragraph") — the
    /// dialog itself lands with #712; the click keeps the status
    /// note until then.
    pub launcher_tip: Option<String>,
    /// #212 (DS-017): a final vertical divider after this group's
    /// columns (the Show/Hide group closes the Developer ribbon off).
    pub tail_divider: bool,
}

impl Group {
    pub fn new(label: impl Into<String>, cols: Vec<Col>) -> Self {
        Group {
            label: label.into(),
            cols,
            launcher: false,
            launcher_tip: None,
            tail_divider: false,
        }
    }
    /// Draw a final vertical divider after this group (#212, DS-017).
    pub fn tail_divider(mut self) -> Self {
        self.tail_divider = true;
        self
    }
    /// Mark this group as having a dialog launcher (Visio's Font and
    /// Paragraph groups open Format dialogs from theirs).
    pub fn with_launcher(mut self) -> Self {
        self.launcher = true;
        self
    }
    /// Name the launcher's dialog as the reference does (B15).
    pub fn launcher_tip(mut self, tip: impl Into<String>) -> Self {
        self.launcher_tip = Some(tip.into());
        self
    }
}

const CONTENT_H: f32 = 74.0;
const LABEL_H: f32 = 18.0;

/// The zone observer every painted control calls: the button, one
/// zone's rect, and — for the Arrow zone of a zoned Split — the
/// flyout's stable popup id (#452 A5).
pub type OnRect<'a> = &'a mut dyn FnMut(&RibbonButton, Rect, ControlZone, Option<egui::Id>);

fn show_col(
    ui: &mut Ui,
    col: &Col,
    on_action: &mut dyn FnMut(Action),
    on_combo: &mut dyn FnMut(ComboPick),
    on_note: &mut dyn FnMut(&str),
    on_rect: OnRect,
) {
    let fire = |on_action: &mut dyn FnMut(Action), b: &RibbonButton, c: ButtonClick| match c {
        ButtonClick::None => {}
        ButtonClick::Single => on_action(b.action),
        ButtonClick::Double => on_action(b.action.double_click_action()),
    };
    match col {
        Col::Big(b) => {
            let c = (*b).show_big(ui, on_rect, on_action, on_combo, on_note);
            fire(on_action, b, c);
        }
        Col::Stack(v) => {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.vertical(|ui| {
                    for b in v {
                        let c = (*b).show_small(ui, on_rect, on_action, on_combo, on_note);
                        fire(on_action, b, c);
                    }
                });
            });
        }
        Col::Grid(rows) => {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.vertical(|ui| {
                    for row in rows {
                        ui.horizontal(|ui| {
                            for b in row {
                                let c = (*b).show_small(ui, on_rect, on_action, on_combo, on_note);
                                fire(on_action, b, c);
                            }
                        });
                    }
                });
            });
        }
    }
}

pub fn content_row(
    ui: &mut Ui,
    groups: &[Group],
    on_action: &mut dyn FnMut(Action),
    on_combo: &mut dyn FnMut(ComboPick),
    on_note: &mut dyn FnMut(&str),
    on_launcher: &mut dyn FnMut(&str),
    on_rect: OnRect,
) {
    let t = theme::shell_tokens(ui.visuals());
    let mut spans: Vec<(String, f32, f32, bool, Option<String>)> = Vec::new();
    // Narrow-width overflow (observed Visio 2016, owner ruling on
    // the #115 PR): once the window can no longer fit the tab's
    // groups, the row SCROLLS — chevron arrows at both ends walk it
    // — instead of clipping the last group (which carries the
    // working Find/Replace commands). The offset and the content
    // width live in retained egui data keyed by the tab's last group
    // label; the first frame at a new width measures and clips once.
    let scroll_key = ui
        .make_persistent_id(egui::IdSalt::new("dc-ribbon-row-scroll"))
        .with(groups.last().map(|g| g.label.as_str()).unwrap_or(""));
    let (mut offset, mut content_w): (f32, f32) = ui
        .ctx()
        .data_mut(|d| d.get_temp(scroll_key).unwrap_or((0.0, 0.0)));
    let row_avail = ui.available_width();
    let overflow = content_w > row_avail + 1.0;
    if !overflow {
        offset = 0.0;
    }
    // In the mirrored chrome the groups run right-to-left, so the
    // offset shifts the row the other way.
    let rtl = crate::i18n::rtl();
    let shift = if rtl { offset } else { -offset };
    let mut row_rect = egui::Rect::NOTHING;
    ui.vertical(|ui| {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            row_rect = ui.available_rect_before_wrap();
            ui.set_min_height(CONTENT_H);
            ui.add_space(6.0);
            if shift != 0.0 {
                // A horizontal layout's add_space advances x; the
                // negative walks the row left under the clip.
                ui.add_space(shift);
            }
            for (i, g) in groups.iter().enumerate() {
                let x0 = ui.next_widget_position().x;
                // top-aligned group content (small stacks align with the
                // top of the tall hero buttons, like Office)
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                    for col in &g.cols {
                        show_col(ui, col, on_action, on_combo, on_note, on_rect);
                    }
                });
                let x1 = ui.next_widget_position().x - ui.spacing().item_spacing.x;
                spans.push((g.label.clone(), x0, x1, g.launcher, g.launcher_tip.clone()));
                // #212 (DS-017): the group's own closing divider —
                // only on the LAST group in processing order: under
                // RTL the mirrored row already carries the separator
                // between this group and its neighbor, so the tail
                // line would double it.
                let sep = i + 1 < groups.len() || (g.tail_divider && !rtl && i == groups.len() - 1);
                if sep {
                    // Visio: the separator spans the content row and
                    // stops above the group-label strip.
                    let (sr, _) = ui.allocate_exact_size(Vec2::new(1.0, CONTENT_H), Sense::hover());
                    ui.painter().vline(
                        sr.center().x,
                        sr.top()..=sr.bottom(),
                        Stroke::new(1.0, t.ribbon_group),
                    );
                    ui.add_space(6.0);
                }
            }
            // This frame's measurement for the next frame's arrows:
            // the row's extent past the leading pad.
            let content_right = ui.next_widget_position().x - ui.spacing().item_spacing.x;
            content_w = (content_right - (6.0 + shift)).max(0.0);
        });
        // The scroll arrows (both ends once the row overflows; the
        // trailing one only once scrolled) — small overlay chevrons
        // that walk the row by ~one group per click.
        let max_off = (content_w - row_avail).max(0.0);
        offset = offset.clamp(0.0, max_off);
        if overflow && max_off > 0.0 {
            let strs = crate::i18n::strs();
            let step = 140.0;
            let h = CONTENT_H;
            let mk = |x0: f32, dir: f32, id: &'static str, tip: String| {
                let r =
                    egui::Rect::from_min_size(egui::pos2(x0, row_rect.top()), egui::vec2(20.0, h));
                (r, dir, id, tip)
            };
            let (rr, dir_r) = if rtl {
                (
                    mk(
                        row_rect.left(),
                        -1.0,
                        "dc-ribbon-scroll-fwd",
                        strs.msg_scroll_left(),
                    ),
                    -1.0,
                )
            } else {
                (
                    mk(
                        row_rect.right() - 20.0,
                        1.0,
                        "dc-ribbon-scroll-fwd",
                        strs.msg_scroll_right(),
                    ),
                    1.0,
                )
            };
            let arrow = |ui: &mut Ui, r: egui::Rect, dir: f32, id: &'static str, tip: String| {
                let resp = ui.interact(
                    r,
                    ui.make_persistent_id(egui::IdSalt::new(id)),
                    Sense::click(),
                );
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, tip.as_str())
                });
                let resp = resp.on_hover_text(tip.clone());
                let fill = if resp.hovered() {
                    t.ribbon_hover
                } else {
                    egui::Color32::from_gray(0xf3)
                };
                ui.painter().rect_filled(r, 2.0, fill);
                let c = r.center();
                let dx = 3.5 * dir;
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(c.x - dx, c.y - 4.0),
                        egui::pos2(c.x - dx, c.y + 4.0),
                        egui::pos2(c.x + dx, c.y),
                    ],
                    t.label,
                    egui::Stroke::NONE,
                ));
                resp
            };
            let fwd = arrow(ui, rr.0, dir_r, rr.2, rr.3);
            if fwd.clicked() {
                offset = (offset + step).min(max_off);
            }
            // The back arrow appears only once scrolled.
            if offset > 0.0 {
                let (lr, dir_l, tip) = if rtl {
                    (row_rect.right() - 20.0, 1.0, strs.msg_scroll_right())
                } else {
                    (row_rect.left(), -1.0, strs.msg_scroll_left())
                };
                let r =
                    egui::Rect::from_min_size(egui::pos2(lr, row_rect.top()), egui::vec2(20.0, h));
                let back = arrow(ui, r, dir_l, "dc-ribbon-scroll-back", tip);
                if back.clicked() {
                    offset = (offset - step).max(0.0);
                }
            }
        }
        ui.ctx()
            .data_mut(|d| d.insert_temp(scroll_key, (offset, content_w)));
        let (strip, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), LABEL_H), Sense::hover());
        for (label, x0, x1, launcher, launcher_tip) in &spans {
            let gal = ui.painter().layout_no_wrap(
                label.clone(),
                egui::FontId::proportional(9.5),
                t.ribbon_label,
            );
            // the label centers on the group; leave room for the
            // launcher only where the group has one
            let centre = if *launcher {
                (x0 + x1 - 13.0) / 2.0
            } else {
                (x0 + x1) / 2.0
            };
            ui.painter().galley(
                Pos2::new(centre - gal.size().x / 2.0, strip.top() + 3.0),
                gal,
                egui::Color32::WHITE,
            );
            if !launcher {
                continue;
            }
            // the group dialog launcher (pop-out): tiny bordered square
            let lr =
                Rect::from_min_size(Pos2::new(x1 - 11.0, strip.top() + 2.0), Vec2::splat(11.0));
            let lresp = ui.interact(lr, ui.scope_id().with(("launcher", label)), Sense::click());
            // #453 B15: the launcher names its dialog as the
            // reference does — the click itself keeps the status
            // note until the Text dialog (#712) lands.
            let lresp = match launcher_tip {
                Some(tip) => lresp.on_hover_text(tip.clone()),
                None => lresp,
            };
            let hot = lresp.hovered();
            ui.painter().rect_stroke(
                lr,
                1.0,
                Stroke::new(0.8, t.ruler_tick),
                egui::StrokeKind::Middle,
            );
            let c = lr.center();
            ui.painter().line(
                vec![
                    Pos2::new(c.x - 3.0, c.y + 3.0),
                    Pos2::new(c.x + 3.0, c.y - 3.0),
                    Pos2::new(c.x + 3.0, c.y + 0.5),
                    Pos2::new(c.x + 3.0, c.y - 3.0),
                    Pos2::new(c.x - 0.5, c.y - 3.0),
                ],
                Stroke::new(
                    1.2,
                    if hot {
                        t.accent
                    } else {
                        Color32::from_gray(120)
                    },
                ),
            );
            if lresp.clicked() {
                on_launcher(label);
            }
        }
    });
}
