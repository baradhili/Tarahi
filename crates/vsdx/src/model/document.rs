//! The parsed document and resolution through master and style
//! inheritance.

use std::borrow::Cow;

use crate::opc::Package;

use super::cell::{Cell, Row, Section};
use super::data::DataParts;
use super::master::Master;
use super::page::Page;
use super::raw::{Attrs, RawEl};
use super::shape::{find_shape_by_id, find_shape_by_name_u, Shape};
use super::sheet::{Sheet, SheetChild};
use super::style::{builtin_defaults, StyleSheet};
use super::validation::Validation;

/// A child of `<VisioDocument>`, in document order (round-trip fidelity:
/// unknown children are kept as [`RawEl`] and re-emitted in place).
#[derive(Debug, Clone, PartialEq)]
pub enum DocItem {
    StyleSheets,
    Colors,
    DocumentSheet,
    Raw(RawEl),
}

/// A media part added at runtime (GitHub #113, picture insertion):
/// the package part (`visio/media/imageN.png`), its bytes, the OWNING
/// page id, and the relationship id that page's `ForeignData`
/// references — the writer materializes the part, the page-part rels
/// entry, and the content-type default.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRef {
    pub part: String,
    pub bytes: Vec<u8>,
    pub page: i64,
    pub rid: String,
    /// `png` / `jpeg` — extension and content-type family.
    pub ext: String,
}

/// The Office color scheme from `visio/theme/theme1.xml`'s
/// `<a:clrScheme>` (GitHub #392): the twelve DrawingML slots plus
/// Visio's thirteenth `vt:bkgnd` extension. Each slot is `#RRGGBB`,
/// or `None` when the theme does not define it (or no readable
/// scheme exists at all — no theme part, no `<a:clrScheme>`).
///
/// `lt1` keeps its stored off-by-one white (`#FEFFFF`) verbatim:
/// that is the value Visio itself writes and draws, not a typo to
/// correct (the #392 labels are lt1 exactly).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeSchemeColors {
    pub dk1: Option<String>,
    pub lt1: Option<String>,
    pub dk2: Option<String>,
    pub lt2: Option<String>,
    pub accent1: Option<String>,
    pub accent2: Option<String>,
    pub accent3: Option<String>,
    pub accent4: Option<String>,
    pub accent5: Option<String>,
    pub accent6: Option<String>,
    pub hlink: Option<String>,
    pub fol_hlink: Option<String>,
    /// Visio's `<vt:bkgnd>` extension inside the clrScheme's `extLst`
    /// — the BackgroundColor quick-color slot.
    pub bkgnd: Option<String>,
}

impl ThemeSchemeColors {
    /// No readable slot at all: no theme part, or a `<a:clrScheme>`
    /// without a single parseable color. Callers treat this as
    /// theme-less (GitHub #392: a page only counts as themed when
    /// its index cells point at a scheme that can actually answer).
    pub fn is_empty(&self) -> bool {
        self.dk1.is_none()
            && self.lt1.is_none()
            && self.dk2.is_none()
            && self.lt2.is_none()
            && self.accent1.is_none()
            && self.accent2.is_none()
            && self.accent3.is_none()
            && self.accent4.is_none()
            && self.accent5.is_none()
            && self.accent6.is_none()
            && self.hlink.is_none()
            && self.fol_hlink.is_none()
            && self.bkgnd.is_none()
    }
}

/// The data-linking part payloads a session authored (#32 W2.2):
/// complete part texts from dc-data's authoring, embedded by the
/// write path under `visio/data/` with their content types and the
/// two-level rel wiring. `recordsets_xml` carries its XML
/// declaration; `cache_xml` does not — the witnessed ADO snapshot
/// opens with its `<xml>` root directly. Part NAMES, content types,
/// and relationships belong to the package writer, not the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthoredDataParts {
    /// The `visio/data/recordsets.xml` container payload.
    pub recordsets_xml: String,
    /// The `visio/data/recordset1.xml` ADO snapshot cache payload.
    pub cache_xml: String,
}

/// A fully parsed VSDX-family package.
#[derive(Debug, Clone, Default)]
pub struct Document {
    pub pages: Vec<Page>,
    /// Runtime-added media parts (#113): empty for parsed-only docs;
    /// the write path merges them (retained-package documents only).
    pub extra_media: Vec<MediaRef>,
    /// Masters in masters-index order.
    pub masters: Vec<Master>,
    /// Stylesheets in document order.
    pub stylesheets: Vec<StyleSheet>,
    /// Color table entries (`Colors`) in document order.
    pub colors: Vec<(i64, String)>,
    /// `<VisioDocument>` children in document order.
    pub items: Vec<DocItem>,
    /// Document-level sheet (`DocumentSheet`).
    pub sheet: Sheet,
    /// `<VisioDocument>` opening-tag attributes (namespaces included).
    pub root_attrs: Attrs,
    /// `<Pages>`/`<Masters>` index root attributes.
    pub pages_attrs: Attrs,
    pub masters_attrs: Attrs,
    /// Main document part name (usually `visio/document.xml`).
    pub doc_part: String,
    /// Pages-index part name (usually `visio/pages/pages.xml`).
    pub pages_part: String,
    /// Masters-index part name, when the document has masters.
    pub masters_part: Option<String>,
    /// The raw source package, retained so unmodeled parts round-trip
    /// byte-for-byte. `None` for documents built in code.
    pub package: Option<Package>,
    /// The diagram-validation part (`visio/validation.xml`, GitHub
    /// #470): rule sets, rules, and the issues persisted from the last
    /// validation. `None` for a package without the part, and a save of
    /// such a document writes none — the writer re-serializes only the
    /// validation the source package carried.
    pub validation: Option<Validation>,
    /// Data-linking parts authored this session (#32 W2.2), embedded
    /// by the write path under `visio/data/` with content types and the
    /// two-level rel wiring. `None` for parsed documents — a source
    /// package's own data parts are modeled as [`DataParts`] instead
    /// (W2.3); a session embedding refuses a package that already
    /// carries any of them.
    pub authored_data: Option<AuthoredDataParts>,
    /// The data-linking parts a source package carried (#32 W2.3):
    /// the `visio/data/recordsets.xml` container plus the ADO
    /// snapshot caches its rels wire, parsed and re-serialized on
    /// save (canonical-XML equality in the round-trip verifier).
    /// `None` when the package carries none, or when a part this
    /// reader cannot make sense of stays an unmodeled byte-identical
    /// copy — `connections.xml` always does (W3.3's work).
    pub data_parts: Option<DataParts>,
    /// The theme's variant colors, read once from `package` on first
    /// use: style resolution asks for them on every THEMEVAL cell, and
    /// re-reading the theme XML each time made big pages crawl.
    pub theme_variants: std::sync::OnceLock<Vec<String>>,
    /// The theme's Office color scheme, read once from `package` on
    /// first use (GitHub #392) — page-aware resolution asks for it on
    /// every Themed cell.
    pub theme_scheme: std::sync::OnceLock<ThemeSchemeColors>,
    /// The main part's content type, read from the source package —
    /// the package KIND (drawing, template, stencil). A save preserves
    /// it so a round-trip keeps the kind byte-stable in
    /// `[Content_Types].xml`; documents built in code carry `None` and
    /// the writer's stencil/no-pages heuristic decides (#111 review:
    /// the generated `.vstx` starters must declare the TEMPLATE type,
    /// like every shipped Visio template).
    pub main_content_type: Option<String>,
}

/// Text Block Format cells without a `Txt`/`Text` prefix. They belong
/// to the text style in Visio, so the style cascade must start at the
/// shape's `TextStyle`, not its line or fill style.
fn is_text_block_cell(name: &str) -> bool {
    matches!(
        name,
        "VerticalAlign"
            | "LeftMargin"
            | "RightMargin"
            | "TopMargin"
            | "BottomMargin"
            | "DefaultTabStop"
    )
}

/// Fill Format cells: the fill itself and the shape's shadow, which
/// Visio keeps in the same section and so inherits through the fill
/// style (Greptile on PR #335: shadow cells walked the line style).
fn is_fill_format_cell(name: &str) -> bool {
    name.starts_with("Fill")
        || name.starts_with("ShapeShdw")
        || matches!(
            name,
            "ShdwForegnd" | "ShdwForegndTrans" | "ShdwPattern" | "ShdwBkgnd" | "ShdwBkgndTrans"
        )
}

impl Document {
    pub fn master(&self, id: i64) -> Option<&Master> {
        self.masters.iter().find(|m| m.id == id)
    }
    pub fn stylesheet(&self, id: i64) -> Option<&StyleSheet> {
        self.stylesheets.iter().find(|s| s.id == id)
    }
    pub fn color(&self, ix: i64) -> Option<&String> {
        self.colors.iter().find(|(i, _)| *i == ix).map(|(_, c)| c)
    }

    /// The page with this pages-index `ID`.
    pub fn page_by_id(&self, id: i64) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// The page order Visio numbers by (#435): every foreground page
    /// first, then every background page, each group in `pages.xml`
    /// file order. Visio lists and numbers pages this way whatever
    /// the order of the `<Page>` elements — its page 1 is the drawing
    /// even when the file stores the background ahead of it (which
    /// Visio itself does: dropping a stencil background creates the
    /// background page first). Returned values are indices into
    /// [`Document::pages`].
    pub fn visio_page_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.pages.len())
            .filter(|&i| !self.pages[i].is_background())
            .collect();
        order.extend((0..self.pages.len()).filter(|&i| self.pages[i].is_background()));
        order
    }

    /// Resolve a page-layout cell (the PageSheet's PageLayout section —
    /// `LineJumpFactorX`, `LineToLineX`, …) through the page's style
    /// inheritance: the PageSheet's own cell first, then the chain its
    /// `LineStyle` attribute opens. Visio writes pages with
    /// `LineStyle="0"` and **no inline layout cells** — the "No Style"
    /// stylesheet in document.xml carries the values, which is how
    /// Visio itself resolves them (GitHub #294: the shipped repro's
    /// page sets nothing and Visio still hops with `LineJumpFactorX =
    /// 0.6667` from stylesheet 0; reading the PageSheet alone fell
    /// back to 1.0). `None` when nothing in the chain carries the cell.
    pub fn resolve_page_layout_cell(&self, page: &Page, name: &str) -> Option<Cell> {
        let sheet = page.sheet()?;
        if let Some(c) = sheet.cell(name) {
            if !c.is_inherited() {
                return Some(c.clone());
            }
        }
        let style_id = sheet
            .attrs
            .iter()
            .find(|(n, _)| n == "LineStyle")
            .and_then(|(_, v)| v.parse::<i64>().ok())
            .unwrap_or(0);
        self.stylesheet_cascade_cell(style_id, name)
    }

    /// The page's resolved `LineToLineX` (inches — the horizontal
    /// clearance between parallel connectors), falling back to Visio's
    /// 0.125 in default when neither the PageSheet nor its style chain
    /// carries it (#294).
    pub fn page_line_to_line_x(&self, page: &Page) -> f64 {
        self.resolve_page_layout_cell(page, "LineToLineX")
            .and_then(|c| c.numeric())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.125)
    }

    /// The page's resolved `LineToLineY` (inches — the vertical
    /// clearance), falling back to Visio's 0.125 in default like the X
    /// twin (#294; PR #299 review — vertical stored jumps are authored
    /// at the Y spacing, so the Y cells need their own resolver).
    pub fn page_line_to_line_y(&self, page: &Page) -> f64 {
        self.resolve_page_layout_cell(page, "LineToLineY")
            .and_then(|c| c.numeric())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.125)
    }

    /// The page's resolved `LineJumpFactorX` (Visio's jump-size
    /// multiplier), falling back to Visio's 2/3 default (#294 — the
    /// shipped corpus's "No Style" and the #294 repro both carry
    /// 0.66666666666667; the old PageSheet-only read defaulted to 1.0).
    /// An EXPLICIT 0 is valid ([MS-Learn] LineJumpFactorX cell) and
    /// means zero-size hops — only missing or non-finite/negative
    /// values fall back (#294 review).
    pub fn page_line_jump_factor(&self, page: &Page) -> f64 {
        self.resolve_page_layout_cell(page, "LineJumpFactorX")
            .and_then(|c| c.numeric())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(2.0 / 3.0)
    }

    /// The page's resolved `LineJumpFactorY` — the vertical hop-size
    /// multiplier, same fallback contract as the X twin (PR #299
    /// review).
    pub fn page_line_jump_factor_y(&self, page: &Page) -> f64 {
        self.resolve_page_layout_cell(page, "LineJumpFactorY")
            .and_then(|c| c.numeric())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(2.0 / 3.0)
    }

    /// Deep model equality ignoring the retained raw package (part bytes
    /// legitimately differ after a write).
    pub fn same_model(&self, other: &Document) -> bool {
        self.pages == other.pages
            && self.masters == other.masters
            && self.stylesheets == other.stylesheets
            && self.colors == other.colors
            && self.items == other.items
            && self.sheet == other.sheet
            && self.root_attrs == other.root_attrs
            && self.doc_part == other.doc_part
            && self.pages_part == other.pages_part
            && self.masters_part == other.masters_part
            && self.main_content_type == other.main_content_type
            && self.validation == other.validation
            && self.data_parts == other.data_parts
    }

    /// The master-side shape whose sheet an instance inherits from.
    ///
    /// `Master='8'` resolves inside master 8 (optionally to its `MasterShape`
    /// sub-shape). A shape carrying only `MasterShape` inherits from that
    /// sub-shape of the nearest enclosing group's master — the standard
    /// layout for group instances. A bare sub-shape of a master-backed group
    /// falls back to ID matching inside that master.
    pub fn instance_source<'a>(
        &'a self,
        shape: &'a Shape,
        ancestors: &[&'a Shape],
    ) -> Option<&'a Shape> {
        if let Some(mid) = shape.master {
            let m = self.master(mid)?;
            return match shape.master_shape {
                Some(msid) => find_shape_by_id(&m.shapes, msid),
                None => m.shapes.first(),
            };
        }
        // Nearest ancestor that instantiates a master.
        let enclosing = ancestors.iter().rev().find(|a| a.master.is_some())?;
        let m = self.master(enclosing.master?)?;
        if let Some(msid) = shape.master_shape {
            return find_shape_by_id(&m.shapes, msid);
        }
        // Bare sub-shape: match by ID inside the master tree. Visio
        // renumbers inline copies (`Name.NNN` suffix), so fall back to the
        // NameU base when the ID does not exist in the master.
        find_shape_by_id(&m.shapes, shape.id).or_else(|| {
            let name = shape.name_u.as_deref()?;
            let (base, sfx) = name.rsplit_once('.')?;
            if sfx.is_empty() || !sfx.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            find_shape_by_name_u(&m.shapes, base)
        })
    }

    /// Write onto `target` the inheritance its lookup resolves from
    /// `source`'s sheet — the bulk form of SetRowCell's on-edit
    /// materialization (#196). A duplicate lifted out of its
    /// master-backed ancestors (#236, #642) has no context left for
    /// [`Self::instance_source`] — the #637 `MasterShape` pins record
    /// the resolved source, but resolving them needs a master-bearing
    /// ANCESTOR, which the top-level clone lacks — so whatever the
    /// shapes inherited through the lost ancestors is written on as
    /// local content:
    ///
    /// - top-level cells, per the resolver ownership rules (`page`
    ///   selects the themed arm): the master cell lands only when the
    ///   local cell would LOSE the shape-sheet step — absent, or an
    ///   `F='Inh'` cache the master step used to win. A cached xform
    ///   snapshot and a genuine local cell stay; a themed cache stays
    ///   only where the page theme makes it a value
    ///   (`resolve_cell_for_page` returns it before the master step) —
    ///   theme-less, the master step won and its value lands;
    /// - materialized cells are VALUES, not formulas: the formula
    ///   lived in the MASTER's namespace, where its `Sheet.N!`
    ///   references name master-tree shapes — on the page they would
    ///   misbind, and the duplicate's renumbering remap could rewrite
    ///   them onto unrelated cloned members. Themed cells keep their
    ///   formula (it IS the theme value carrier, evaluated against
    ///   the page theme); value-less cells carry nothing and are
    ///   skipped;
    /// - the style-id fields — `shape_style_for` falls back through
    ///   `instance_source` for them — when the target carries none,
    ///   except that a missing LineStyle is filled only without a
    ///   target FillStyle (the generic fallback branch must keep its
    ///   anchor, #642 review);
    /// - named `User` rows, the [`Self::effective_user_row`] layering
    ///   (same value rule per cell).
    ///
    /// Sections beyond `User` are deliberately NOT copied: geometry
    /// renders only from OWN sections (`render_all_geometry`), and the
    /// renderer's row merge and the Field lookups degrade without
    /// source context exactly as they did before this materialization
    /// existed — copying master-frame rows would render them unscaled.
    pub fn materialize_inheritance(&self, target: &mut Shape, source: &Shape, page: &Page) {
        let themed = self.page_theme_resolves(page);
        // The resolver's first-step ownership rule (`themed` selects
        // resolve_cell_for_page's arm): whether this LOCAL cell wins
        // the shape-sheet step, so the master step — and with it the
        // cascade — never runs for the name.
        let owned = |cell: Option<&Cell>, name: &str| -> bool {
            let Some(local) = cell else {
                return false;
            };
            (local.v.is_some() && is_xform_cell(name))
                || (!local.is_inherited() && !local.is_themed())
                || if themed {
                    local.is_themed()
                } else {
                    // Theme-less, a local THEMEVAL cell still wins:
                    // the resolver diverts it straight to the No
                    // Style value, never to the master step.
                    local.is_theme_eval()
                }
        };
        // The materialized form of a source cell: the VALUE as a
        // snapshot (see the doc comment), `None` for a cell that
        // carries no value at all.
        let materialized = |cell: &Cell| -> Option<Cell> {
            if cell.is_themed() {
                return Some(cell.clone());
            }
            cell.v.clone()?;
            let mut c = cell.clone();
            c.f = None;
            Some(c)
        };
        // Cells: the source's non-inherited cells (the master step's
        // winners), plus the master step's THEMED winner — under a
        // resolving page theme a `V='Themed' F='Inh'` cell WINS the
        // master step (`resolve_cell_opt`'s themed arm, #658) and
        // must land on the detached target or it falls back to its
        // FillStyle value; theme-less the inherited cell never won
        // and ordinary inherited caches never won either way — both
        // stay skipped. Names the target owns outright are skipped.
        for child in &source.sheet.children {
            let SheetChild::Cell(name, cell) = child else {
                continue;
            };
            if cell.is_inherited() && !(themed && cell.is_themed()) {
                continue;
            }
            let Some(snapshot) = materialized(cell) else {
                continue;
            };
            if !owned(target.sheet.cell(name), name) {
                target.sheet.set_cell(name, snapshot);
            }
        }
        // Style ids: the shape-sheet fields the style cascade reads.
        // A missing LineStyle is filled only when the target carries
        // no FillStyle either: `shape_style_for`'s generic branch
        // prefers the target's own LineStyle over its FillStyle, so
        // filling it would re-anchor that fallback from the target's
        // fill onto the master child's line style and change what
        // every generic-branch name resolves to (#642 review). A
        // target-anchored fill keeps answering the generic branch
        // exactly as before; the master child's LINE cells still ride
        // the cell materialization above. fill_style and text_style
        // fill unconditionally — their branches read only their own
        // field.
        for (src, attr, slot) in [
            (source.line_style, "LineStyle", 0usize),
            (source.fill_style, "FillStyle", 1usize),
            (source.text_style, "TextStyle", 2usize),
        ] {
            let Some(v) = src else { continue };
            let fills = slot != 0 || target.fill_style.is_none();
            let field = match slot {
                0 => &mut target.line_style,
                1 => &mut target.fill_style,
                _ => &mut target.text_style,
            };
            if field.is_none() && fills {
                *field = Some(v);
                sync_shape_attr(&mut target.attrs, attr, &v.to_string());
            }
        }
        // The mixed-style bake (#642 review round 3): when the
        // LineStyle field was NOT filled above (the target's FillStyle
        // anchors the generic fallback), the Line* names resolve
        // post-move from No Style instead of the source's line
        // cascade — `shape_style_for` picks Line* cells by the
        // line_style field alone. The cell loop above covered the
        // master child's OWN cells; whatever only the STYLE cascade
        // carried is baked here from the source's line style, so the
        // drawn line formatting survives the lost context.
        let line_cascade = source
            .line_style
            .filter(|_| target.line_style.is_none() && target.fill_style.is_some());
        if let Some(style_id) = line_cascade {
            // Every LINE-branch name some style of the source's line
            // cascade defines — the only Line* names the lost context
            // could answer. The walk mirrors the cascade's hops (the
            // sheet's own LineStyle linking cell, else the style's
            // LineStyle attribute).
            let mut names: Vec<String> = Vec::new();
            let mut cur = self.stylesheet(style_id);
            let mut seen = std::collections::HashSet::new();
            for _ in 0..8 {
                let Some(style) = cur else { break };
                if !seen.insert(style.id) {
                    break;
                }
                for child in &style.sheet.children {
                    if let SheetChild::Cell(name, _) = child {
                        // "LineStyle" on a style sheet is the parent
                        // LINK, not a formatting cell.
                        if name.starts_with("Line") && name != "LineStyle" {
                            names.push(name.clone());
                        }
                    }
                }
                let next_id = style
                    .sheet
                    .cell("LineStyle")
                    .and_then(|c| c.numeric())
                    .map(|v| v as i64)
                    .or_else(|| {
                        style
                            .attrs
                            .iter()
                            .find(|(n, _)| n == "LineStyle")
                            .and_then(|(_, v)| v.parse::<i64>().ok())
                    });
                match next_id {
                    Some(nid) if nid != style.id => cur = self.stylesheet(nid),
                    _ => break,
                }
            }
            for name in names {
                // The target's own cell and the master child's cell
                // both outrank the cascade when they actually WIN — a
                // mere `F='Inh'` cache does not (it deferred to this
                // very cascade before the duplicate, so the cascade's
                // value lands) (#642 review round 4). "Wins" for the
                // source cell means the master step — which the cell
                // loop above already materialized.
                if owned(target.sheet.cell(&name), &name) || owned(source.sheet.cell(&name), &name)
                {
                    continue;
                }
                // The page-aware walk (#658): armed with `themed`, a
                // style chain whose LineColor is Themed stops at the
                // Themed cell instead of walking past it to No Style —
                // the theme-less walk would bake that numeric No
                // Style snapshot over the themed color the resolver
                // had been winning. Theme-less pages keep the
                // two-arg walk's behavior exactly.
                // Per-name (PR #659 round): only LineColor takes the
                // themed walk — it is the one Line* name the renderer
                // resolves page-aware (the themed/plain intersection
                // of #658's color cells). Every other Line* name
                // resolves PLAIN post-detach, so a baked Themed
                // LinePattern/LineWeight would be skipped by that
                // plain resolver and No Style's value would show
                // through; the plain walk bakes the plain answer.
                let c = if name == "LineColor" {
                    self.stylesheet_cascade_cell_opt(style_id, &name, themed)
                } else {
                    self.stylesheet_cascade_cell(style_id, &name)
                };
                if let Some(c) = c {
                    if let Some(snapshot) = materialized(&c) {
                        target.sheet.set_cell(&name, snapshot);
                    }
                }
            }
        }
        // Named User rows: the target keeps its own (first occurrence
        // wins, as in `effective_user_row`); the source's land locally,
        // values only — except the rows a generic snapshot must never
        // carry (`excluded_from_snapshot_row`).
        let own_names: Vec<&str> = target
            .sheet
            .sections_named("User")
            .iter()
            .flat_map(|sec| sec.rows.iter().filter_map(|r| r.n.as_deref()))
            .collect();
        let missing: Vec<Row> = source
            .sheet
            .sections_named("User")
            .iter()
            .flat_map(|sec| sec.rows.iter())
            .filter(|r| {
                let Some(name) = r.n.as_deref() else {
                    return false;
                };
                // The table markers are table state only on a GROUP.
                !own_names.contains(&name)
                    && !excluded_from_snapshot_row(name, target.type_.as_deref() == Some("Group"))
            })
            .map(|r| Row {
                cells: r
                    .cells
                    .iter()
                    .filter_map(|(n, c)| {
                        materialized(c).map(|mc| {
                            let mut mc = mc;
                            // Row cells are written with their
                            // attribute list VERBATIM (`push_cell` —
                            // unlike `set_cell`, which rebuilds it),
                            // so a STRIPPED formula must leave the
                            // list too. A retained formula (themed —
                            // the theme value carrier) keeps its
                            // attribute, or the save loses it (#642
                            // review round 6).
                            if mc.f.is_none() {
                                mc.attrs.retain(|(k, _)| k != "F");
                            }
                            (n.clone(), mc)
                        })
                    })
                    .collect(),
                ..r.clone()
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        let first_user = target.sheet.children.iter_mut().find_map(|c| match c {
            SheetChild::Section(s) if s.name == "User" => Some(s),
            _ => None,
        });
        match first_user {
            Some(sec) => sec.rows.extend(missing),
            None => target.sheet.children.push(SheetChild::Section(Section {
                name: "User".into(),
                ix: 0,
                rows: missing,
                ..Section::default()
            })),
        }
    }

    /// Resolve a cell for `shape` walking the inheritance chain:
    /// shape → master root shape (or master sub-shape via `MasterShape`)
    /// → stylesheet (shape's LineStyle/FillStyle/TextStyle default 0) →
    /// built-in defaults.
    /// Like [`resolve_cell`](Self::resolve_cell) but returns `None` when
    /// no explicit value exists on the shape, its master, or the style
    /// cascade — i.e. stops before the document-sheet and builtin
    /// fallbacks. Used to spot values that are only defaults (e.g. 1-D
    /// connectors must not inherit the builtin FillPattern=1).
    pub fn resolve_cell_explicit(
        &self,
        shape: &Shape,
        ancestors: &[&Shape],
        name: &str,
    ) -> Option<Cell> {
        if let Some(c) = shape.sheet.cell(name) {
            if c.v.is_some() && is_xform_cell(name) {
                return Some(c.clone());
            }
            if (!c.is_inherited() && !c.is_themed()) || self.theme_evaluates(c) {
                return Some(c.clone());
            }
            if c.is_theme_eval() {
                return self.stylesheet_cascade_cell(0, name);
            }
        }
        if let Some(t) = self.instance_source(shape, ancestors) {
            if let Some(c) = t.sheet.cell(name) {
                if (!c.is_inherited() && !c.is_themed()) || self.theme_evaluates(c) {
                    return Some(c.clone());
                }
                if c.is_theme_eval() {
                    return self.stylesheet_cascade_cell(0, name);
                }
            }
        }
        let style_id = self.shape_style_for(shape, ancestors, name);
        self.stylesheet_cascade_cell(style_id, name)
    }

    /// Variant colors from `visio/theme/theme1.xml` (DrawingML scheme),
    /// indexed by `THEMEVAL("VariantColorN")` formulas (N = 1…8).
    pub fn theme_variant_colors(&self) -> Vec<String> {
        self.theme_variants_cached().to_vec()
    }

    /// The Office color scheme from `visio/theme/theme1.xml`, parsed
    /// once (GitHub #392). The all-`None` value means "no readable
    /// scheme": no theme part, or no `<a:clrScheme>` in it — callers
    /// treat that as theme-less and keep today's walk.
    pub fn theme_scheme_colors(&self) -> ThemeSchemeColors {
        self.theme_scheme_cached().clone()
    }

    /// [`Document::theme_scheme_colors`] without the clone, parsed once.
    fn theme_scheme_cached(&self) -> &ThemeSchemeColors {
        self.theme_scheme
            .get_or_init(|| self.parse_theme_scheme_colors())
    }

    /// `<a:clrScheme>` slots from `visio/theme/theme1.xml` (GitHub
    /// #392), read with the crate's quick-xml event reader so any
    /// LEGAL spelling of an attribute parses — single or double
    /// quotes, whitespace around `=`: the package keeps the part's
    /// original bytes (`Package::part`), and not every producer
    /// writes Visio-canonical XML; the exact-text matching this
    /// replaced silently dropped such themes to the all-`None`
    /// scheme and the theme-less walk (PR #576 review). The theme
    /// part needs no lossless round-trip, only its colors read out.
    /// A slot element carries exactly one color child —
    /// `<a:srgbClr val="RRGGBB"/>` or `<a:sysClr val="windowText"
    /// lastClr="RRGGBB"/>` (the RGB lives in `lastClr` for sysClr;
    /// DrawingML themes usually express dk1/lt1 that way even though
    /// the four #392 samples all ship srgbClr). Anything else leaves
    /// the slot `None` rather than guessing.
    fn parse_theme_scheme_colors(&self) -> ThemeSchemeColors {
        fn local(name: &str) -> &str {
            name.rsplit(':').next().unwrap_or_default()
        }
        fn is_slot(n: &str) -> bool {
            matches!(
                n,
                "dk1"
                    | "lt1"
                    | "dk2"
                    | "lt2"
                    | "accent1"
                    | "accent2"
                    | "accent3"
                    | "accent4"
                    | "accent5"
                    | "accent6"
                    | "hlink"
                    | "folHlink"
                    | "bkgnd"
            )
        }
        fn set_slot(c: &mut ThemeSchemeColors, slot: &str, v: String) {
            match slot {
                "dk1" => c.dk1 = Some(v),
                "lt1" => c.lt1 = Some(v),
                "dk2" => c.dk2 = Some(v),
                "lt2" => c.lt2 = Some(v),
                "accent1" => c.accent1 = Some(v),
                "accent2" => c.accent2 = Some(v),
                "accent3" => c.accent3 = Some(v),
                "accent4" => c.accent4 = Some(v),
                "accent5" => c.accent5 = Some(v),
                "accent6" => c.accent6 = Some(v),
                "hlink" => c.hlink = Some(v),
                "folHlink" => c.fol_hlink = Some(v),
                "bkgnd" => c.bkgnd = Some(v),
                _ => {}
            }
        }
        // The slot's color: `lastClr` when present (sysClr), else the
        // 6-hex `val` (srgbClr); a non-6-char value is no color.
        fn hex_attr(e: &quick_xml::events::BytesStart<'_>) -> Option<String> {
            let (mut val, mut last) = (None, None);
            for a in e.attributes().flatten() {
                let v = a
                    .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .unwrap_or_default()
                    .into_owned();
                match a.key.as_ref() {
                    "val" => val = Some(v),
                    "lastClr" => last = Some(v),
                    _ => {}
                }
            }
            let hex = |s: Option<String>| s.filter(|v| v.len() == 6);
            hex(last).or_else(|| hex(val)).map(|v| format!("#{v}"))
        }
        let Some(pkg) = self.package.as_ref() else {
            return ThemeSchemeColors::default();
        };
        let Some(raw) = pkg.part("visio/theme/theme1.xml") else {
            return ThemeSchemeColors::default();
        };
        let xml = String::from_utf8_lossy(raw).into_owned();
        let mut r = quick_xml::Reader::from_str(&xml);
        let mut buf = Vec::new();
        let mut colors = ThemeSchemeColors::default();
        // Inside <a:clrScheme>…</a:clrScheme>: the twelve slots are
        // direct children, and `vt:bkgnd` rides the extLst at the
        // same level — the variation extensions there spell their
        // element names differently and never collide with a slot's,
        // so a depth-less inside-walk is enough. A self-closing slot
        // (`<a:dk1/>`) has no color child and stays `None`.
        let mut in_scheme = false;
        let mut slot: Option<String> = None;
        loop {
            use quick_xml::events::Event;
            match r.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let full = e.name().as_ref().to_string();
                    let name = local(&full);
                    if !in_scheme {
                        if name == "clrScheme" {
                            in_scheme = true;
                        }
                    } else if is_slot(name) {
                        slot = Some(name.to_string());
                    } else if slot.is_some() && (name == "srgbClr" || name == "sysClr") {
                        if let Some(v) = hex_attr(&e) {
                            set_slot(&mut colors, slot.as_deref().unwrap_or_default(), v);
                        }
                        slot = None;
                    }
                }
                Ok(Event::Empty(e)) => {
                    let full = e.name().as_ref().to_string();
                    let name = local(&full);
                    // A self-closing slot carries no color child; a
                    // self-closing color child reads like a Start.
                    if in_scheme && slot.is_some() && (name == "srgbClr" || name == "sysClr") {
                        if let Some(v) = hex_attr(&e) {
                            set_slot(&mut colors, slot.as_deref().unwrap_or_default(), v);
                        }
                        slot = None;
                    }
                }
                Ok(Event::End(e)) => {
                    let full = e.name().as_ref().to_string();
                    let name = local(&full);
                    if in_scheme {
                        if name == "clrScheme" {
                            break;
                        }
                        if slot.as_deref() == Some(name) {
                            slot = None;
                        }
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        colors
    }

    /// Does `page` carry a theme this document can actually resolve
    /// (GitHub #392)? Themed pages set the Theme Properties row on
    /// their `PageSheet` (`ThemeIndex`/`ColorSchemeIndex` …; index 0
    /// is "no theme" — the shipped stencils and corpus carry no theme
    /// parts at all, which is why nothing in-repo exercises this
    /// path). Either index non-zero counts: Visio's `Page.SetTheme`
    /// writes the row as a unit, and the color scheme is what fill
    /// resolution reads. The document side needs a readable
    /// `<a:clrScheme>` — an index pointing at nothing keeps today's
    /// theme-less walk. Matching the index to a specific
    /// `vt:schemeID` (for `theme2.xml` parts) stays out until such
    /// parts appear in evidence.
    pub fn page_theme_resolves(&self, page: &Page) -> bool {
        let Some(sheet) = page.sheet() else {
            return false;
        };
        let index = ["ColorSchemeIndex", "ThemeIndex"]
            .into_iter()
            .find_map(|n| sheet.cell(n).and_then(|c| c.numeric()).filter(|v| *v > 0.0));
        index.is_some() && !self.theme_scheme_cached().is_empty()
    }

    /// [`Document::theme_variant_colors`] without the copy, parsed once.
    fn theme_variants_cached(&self) -> &[String] {
        self.theme_variants
            .get_or_init(|| self.parse_theme_variant_colors())
    }

    fn parse_theme_variant_colors(&self) -> Vec<String> {
        let Some(pkg) = self.package.as_ref() else {
            return Vec::new();
        };
        let Some(raw) = pkg.part("visio/theme/theme1.xml") else {
            return Vec::new();
        };
        // <vt:varColorN><a:srgbClr val="RRGGBB"/>...</vt:varColorN>,
        // read structurally so any legal spelling of `val` counts (GitHub
        // #685). The first `srgbClr` inside each N decides that variant:
        // a non-6-char value is recorded as invalid and ends the list, and
        // later `srgbClr` elements in the same variant are ignored. A
        // missing N also ends the list.
        // `found[i]`: None = no srgbClr seen yet; Some(None) = first one
        // was invalid; Some(Some(v)) = valid 6-char value.
        fn open(
            e: &quick_xml::events::BytesStart<'_>,
            is_start: bool,
            current: &mut Option<usize>,
            found: &mut [Option<Option<String>>; 8],
        ) {
            let full = e.name().as_ref().to_string();
            let name = full.rsplit(':').next().unwrap_or_default();
            if let Some(n) = name
                .strip_prefix("varColor")
                .and_then(|s| s.parse::<usize>().ok())
            {
                // Each start claims its own slot, even if an earlier
                // variant's end tag was lost to malformed markup.
                if is_start && (1..=8).contains(&n) {
                    *current = Some(n - 1);
                }
            } else if name == "srgbClr" {
                if let Some(i) = *current {
                    if found[i].is_none() {
                        found[i] = Some(
                            e.attributes()
                                .flatten()
                                .find(|a| a.key.as_ref() == "val")
                                .and_then(|a| {
                                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok()
                                })
                                .map(|v| v.into_owned())
                                .filter(|v| v.len() == 6),
                        );
                    }
                }
            }
        }
        let xml = String::from_utf8_lossy(raw).into_owned();
        let mut r = quick_xml::Reader::from_str(&xml);
        let mut buf = Vec::new();
        let mut found: [Option<Option<String>>; 8] = Default::default();
        let mut current: Option<usize> = None;
        let mut last_err_pos = None;
        loop {
            use quick_xml::events::Event;
            match r.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => open(&e, true, &mut current, &mut found),
                Ok(Event::Empty(e)) => open(&e, false, &mut current, &mut found),
                Ok(Event::End(e)) => {
                    let full = e.name().as_ref().to_string();
                    if full
                        .rsplit(':')
                        .next()
                        .unwrap_or_default()
                        .starts_with("varColor")
                    {
                        current = None;
                    }
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(_) => {
                    // Malformed markup elsewhere in the part must not hide
                    // the variants: keep reading past it, and stop only if
                    // the reader makes no progress.
                    let pos = r.error_position();
                    if last_err_pos == Some(pos) {
                        break;
                    }
                    last_err_pos = Some(pos);
                }
            }
            buf.clear();
        }
        // A missing variant or an invalid first value ends the list.
        found
            .into_iter()
            .map_while(|c| c.flatten().map(|v| format!("#{v}")))
            .collect()
    }

    /// A Themed `THEMEVAL("VariantColorN")` cell that this document's
    /// theme actually evaluates: it is a real value (the renderer reads
    /// the variant color from the formula), not a theme-less No Style
    /// fallback (Greptile on PR #335).
    fn theme_evaluates(&self, c: &Cell) -> bool {
        let Some(f) = c.f.as_deref() else {
            return false;
        };
        if !c.is_theme_eval() || !f.contains("THEMEVAL") {
            return false;
        }
        let variants = self.theme_variants_cached().len();
        (1..=variants).any(|n| f.contains(&format!("VariantColor{n}")))
    }

    /// The stylesheet a shape's `name` cell cascades into: the shape's
    /// own LineStyle/FillStyle/TextStyle attribute, else its master
    /// source's — a master instance (or sub-shape) written without
    /// style attributes uses the master shape's styles, not No Style
    /// (Visio 2021 witness: network-stencil sub-shapes take their
    /// gradient stops from "Tower Front" & co.).
    pub fn shape_style_for(&self, shape: &Shape, ancestors: &[&Shape], name: &str) -> i64 {
        let pick = |s: &Shape| match name {
            n if n.starts_with("Line") => s.line_style,
            n if is_fill_format_cell(n) => s.fill_style,
            n if n.starts_with("Txt") | n.starts_with("Text") | is_text_block_cell(n) => {
                s.text_style
            }
            _ => s.line_style.or(s.fill_style),
        };
        pick(shape)
            .or_else(|| self.instance_source(shape, ancestors).and_then(pick))
            .unwrap_or(0)
    }

    /// The shared stylesheet walk (GitHub #294): `start_id`'s sheet first,
    /// then up the style chain, 8 links deep — the linking `LineStyle`
    /// cell when a style carries one, else the style's own parent
    /// attribute for this kind of cell (`FillStyle` for Fill and shadow cells,
    /// `TextStyle` for text-block cells, `LineStyle` otherwise; the
    /// schema carries the link in both places). A `V='Themed'` value is
    /// no value without an evaluated theme ([`Cell::is_themed`]), so the
    /// walk continues past it — the shipped stencils chain
    /// Normal → Theme → No Style through attributes, and the Theme
    /// style's `THEMEVAL()` cells used to stop the walk (or, before the
    /// attribute link was followed, the cell-only walk ended early) and
    /// paint theme-less drawings solid black.
    fn stylesheet_cascade_cell(&self, start_id: i64, name: &str) -> Option<Cell> {
        self.stylesheet_cascade_cell_opt(start_id, name, false)
    }

    /// The walk above with the #392 page-theme arm armed (`themed`):
    /// identical to it otherwise — `themed=false` is the only caller
    /// the shipped corpus exercises, and it must stay byte-for-byte.
    fn stylesheet_cascade_cell_opt(&self, start_id: i64, name: &str, themed: bool) -> Option<Cell> {
        let mut cur = self.stylesheet(start_id)?;
        // The style's own parent for THIS kind of cell (a style's
        // FillStyle/LineStyle/TextStyle attributes name three parents).
        let parent_attr = match name {
            n if is_fill_format_cell(n) => "FillStyle",
            n if n.starts_with("Txt") | n.starts_with("Text") | is_text_block_cell(n) => {
                "TextStyle"
            }
            _ => "LineStyle",
        };
        for _ in 0..8 {
            if let Some(c) = cur.sheet.cell(name) {
                if (!c.is_inherited() && !c.is_themed()) || self.theme_evaluates(c) {
                    return Some(c.clone());
                }
                // A resolving page theme turns the Themed cell into the
                // value's source (#392): return it — formula included —
                // instead of walking past it to No Style. The Theme
                // style's `FillForegnd=THEMEVAL()` is the witnessed
                // chain's stop; `F='Inh'` Themed cells on the
                // in-between styles stop here too (the cell NAME maps
                // to the theme property downstream).
                if themed && c.is_themed() {
                    return Some(c.clone());
                }
                // THEMEVAL() with no evaluated theme: the No Style value.
                if c.is_theme_eval() && cur.id != 0 {
                    if let Some(no_style) = self.stylesheet(0) {
                        if let Some(c) = no_style.sheet.cell(name) {
                            if !c.is_themed() {
                                return Some(c.clone());
                            }
                        }
                    }
                    return None;
                }
            }
            // A style without its own value — absent, `Inh`, or Themed
            // with no evaluated theme — inherits from its parent style
            // for this kind of cell: the linking cell when present,
            // else the style's FillStyle/LineStyle/TextStyle attribute
            // (the only link the stencils' Normal → Theme → No Style
            // chain carries).
            let next_id = cur
                .sheet
                .cell("LineStyle")
                .and_then(|c| c.numeric())
                .map(|v| v as i64)
                .or_else(|| {
                    cur.attrs
                        .iter()
                        .find(|(n, _)| n == parent_attr)
                        .and_then(|(_, v)| v.parse::<i64>().ok())
                });
            match next_id {
                Some(nid) if nid != cur.id => match self.stylesheet(nid) {
                    Some(next) => cur = next,
                    None => break,
                },
                _ => break,
            }
        }
        None
    }

    pub fn resolve_cell(&self, shape: &Shape, ancestors: &[&Shape], name: &str) -> Option<Cell> {
        self.resolve_cell_opt(shape, ancestors, name, false)
    }

    /// [`Document::resolve_cell`] for a page whose theme resolves
    /// (GitHub #392, plan step 3): the SAME walk — shape → master →
    /// style cascade → terminal defaults — but a `V='Themed'`
    /// candidate cell is returned WITH ITS FORMULA instead of being
    /// skipped or diverted to No Style, because the page's theme can
    /// actually evaluate it. The witnessed chain: page shapes carry
    /// no fill cells, the Theme style's `FillForegnd` is
    /// `V='Themed' F='THEMEVAL()'`, and Visio draws accent1 — the
    /// renderer evaluates the returned formula against the page's
    /// scheme (the follow-up task); this method only decides WHICH
    /// cell wins.
    ///
    /// Theme-less pages keep today's walk byte-for-byte: the
    /// predicate fails and the call delegates to
    /// [`resolve_cell`](Self::resolve_cell) outright — the pinned
    /// theme-less witnesses (white fill / black line, never the
    /// style tint; `cell.rs`) must not move, and every existing
    /// `resolve_cell` caller is untouched.
    pub fn resolve_cell_for_page(
        &self,
        page: &Page,
        shape: &Shape,
        ancestors: &[&Shape],
        name: &str,
    ) -> Option<Cell> {
        if !self.page_theme_resolves(page) {
            return self.resolve_cell(shape, ancestors, name);
        }
        self.resolve_cell_opt(shape, ancestors, name, true)
    }

    /// The shared [`Document::resolve_cell`] walk; `themed` arms the
    /// #392 page-theme return of Themed candidate cells (see
    /// [`resolve_cell_for_page`](Self::resolve_cell_for_page)).
    fn resolve_cell_opt(
        &self,
        shape: &Shape,
        ancestors: &[&Shape],
        name: &str,
        themed: bool,
    ) -> Option<Cell> {
        if let Some(c) = shape.sheet.cell(name) {
            // Xform/placement cells keep an instance-local snapshot under
            // F='Inh': Visio caches the resolved position in `V` when the
            // master is instanced (the master's own value is its canvas
            // placement, meaningless on the page). Style cells
            // (LineWeight, FillForegnd, …) live-inherit: master wins.
            if c.v.is_some() && is_xform_cell(name) {
                return Some(c.clone());
            }
            if (!c.is_inherited() && !c.is_themed()) || self.theme_evaluates(c) {
                return Some(c.clone());
            }
            // A resolving page theme: the Themed cell wins as-is
            // (#392) — before the theme-less No Style diversion
            // below, which must not fire for it.
            if themed && c.is_themed() {
                return Some(c.clone());
            }
            // THEMEVAL() with no evaluated theme: the No Style value, else
            // the terminal defaults — never the master's or the style's
            // value (CodeRabbit on PR #335).
            if c.is_theme_eval() {
                return self
                    .stylesheet_cascade_cell(0, name)
                    .or_else(|| self.terminal_default(name));
            }
        }
        // Master inheritance.
        if let Some(t) = self.instance_source(shape, ancestors) {
            if let Some(c) = t.sheet.cell(name) {
                if (!c.is_inherited() && !c.is_themed()) || self.theme_evaluates(c) {
                    return Some(c.clone());
                }
                // Same page-theme arm as above, on the master's cell.
                if themed && c.is_themed() {
                    return Some(c.clone());
                }
                if c.is_theme_eval() {
                    return self
                        .stylesheet_cascade_cell(0, name)
                        .or_else(|| self.terminal_default(name));
                }
            }
        }
        // Stylesheet cascade.
        let style_id = self.shape_style_for(shape, ancestors, name);
        if let Some(c) = self.stylesheet_cascade_cell_opt(style_id, name, themed) {
            return Some(c);
        }
        self.terminal_default(name)
    }

    /// The last resort below the style cascade: the document sheet's
    /// own value, else the built-in default.
    fn terminal_default(&self, name: &str) -> Option<Cell> {
        if let Some(c) = self.sheet.cell(name) {
            if !c.is_inherited() {
                return Some(c.clone());
            }
        }
        builtin_defaults()
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| Cell {
                v: Some(v.to_string()),
                u: None,
                f: None,
                attrs: Default::default(),
                raw_inner: None,
            })
    }

    /// The shape (or master shape) whose sheet geometry should be rendered
    /// for `shape` — i.e. the effective sheet after master inheritance.
    pub fn effective_sheet<'a>(
        &'a self,
        shape: &'a Shape,
        ancestors: &[&'a Shape],
    ) -> Cow<'a, Sheet> {
        if shape.sheet.has_sections() {
            return Cow::Borrowed(&shape.sheet);
        }
        if let Some(src) = self.instance_source(shape, ancestors) {
            return Cow::Borrowed(&src.sheet);
        }
        Cow::Borrowed(&shape.sheet)
    }

    /// The first row's `cell` of a NAME-INDEXED section (`Character`,
    /// `Paragraph`) resolved through the RENDER cascade: the instance
    /// sheet's row, then the instance source's, then the text-style
    /// stylesheet chain — PER CELL, unlike [`effective_sheet`], which
    /// is either/or (a sheet with ANY local sections returns only
    /// that sheet, so an instance Character row holding only `Size`
    /// would hide the master's `Style`). #453's formatting reads and
    /// the renderer's cell walks must agree on this layering or a
    /// toggle's pressed state drifts from what paints
    /// (CodeRabbit on PR #716). `skip_inherited` drops `F='Inh'`
    /// markers (the page-theme arm — dc's `char_cell_for_page`).
    pub fn cascade_row_cell<'a>(
        &'a self,
        shape: &'a Shape,
        ancestors: &[&'a Shape],
        section: &str,
        cell: &str,
        skip_inherited: bool,
    ) -> Option<&'a Cell> {
        let take = |c: &'a Cell| (!skip_inherited || !c.is_inherited()).then_some(c);
        let first_row = |sheet: &'a Sheet| {
            sheet
                .sections_named(section)
                .into_iter()
                .next()
                .and_then(|sec| sec.rows.first())
        };
        if let Some(c) = first_row(&shape.sheet)
            .and_then(|r| r.cell(cell))
            .and_then(take)
        {
            return Some(c);
        }
        let source = self.instance_source(shape, ancestors);
        if let Some(c) = source
            .and_then(|src| first_row(&src.sheet).and_then(|r| r.cell(cell)))
            .and_then(take)
        {
            return Some(c);
        }
        // Text-style stylesheet cascade (parents through TextStyle).
        let style_id = shape
            .text_style
            .or_else(|| source.and_then(|src| src.text_style))?;
        let mut cur = self.stylesheet(style_id)?;
        for _ in 0..8 {
            if let Some(c) = first_row(&cur.sheet)
                .and_then(|r| r.cell(cell))
                .and_then(take)
            {
                return Some(c);
            }
            let next_id = cur
                .attrs
                .iter()
                .find(|(k, _)| k == "TextStyle")
                .and_then(|(_, v)| v.parse::<i64>().ok())
                .or_else(|| {
                    cur.sheet
                        .cell("TextStyle")
                        .and_then(|c| c.numeric())
                        .map(|v| v as i64)
                })?;
            if next_id == cur.id {
                return None;
            }
            cur = self.stylesheet(next_id)?;
        }
        None
    }

    /// Resolve a named User row for `shape` across the master chain: the
    /// instance sheet first, then the master root shape's sheet — the
    /// same layering [`resolve_cell`](Self::resolve_cell) uses for
    /// cells. `effective_sheet` cannot serve this: it is either/or (a
    /// sheet with ANY local sections returns only that sheet), so a real
    /// Visio-authored instance — which virtually always carries local
    /// Geometry/Character snapshots — would hide the master root's
    /// `User.msvStructureType` and friends, breaking container
    /// recognition for exactly the containers that carry the row
    /// (#191).
    pub fn effective_user_row<'a>(
        &'a self,
        shape: &'a Shape,
        ancestors: &[&'a Shape],
        name: &str,
    ) -> Option<&'a Row> {
        if let Some(r) = shape
            .sheet
            .sections_named("User")
            .iter()
            .find_map(|sec| sec.named_row(name))
        {
            return Some(r);
        }
        let src = self.instance_source(shape, ancestors)?;
        src.sheet
            .sections_named("User")
            .iter()
            .find_map(|sec| sec.named_row(name))
    }

    /// Resolve a section (by name and IX) for `shape` across the master
    /// chain: the instance sheet first, then the master root's — the
    /// same layering [`effective_user_row`](Self::effective_user_row)
    /// uses for rows. Like that accessor, `effective_sheet` cannot
    /// serve this: it is either/or (a sheet with ANY local sections
    /// returns only that sheet), so a real Visio-authored instance
    /// would hide the master root's other sections — the seed
    /// `SetRowCell` materializes a missing section from (#196).
    pub fn effective_section<'a>(
        &'a self,
        shape: &'a Shape,
        ancestors: &[&'a Shape],
        name: &str,
        ix: i64,
    ) -> Option<&'a Section> {
        if let Some(s) = shape.sheet.section(name, ix) {
            return Some(s);
        }
        let src = self.instance_source(shape, ancestors)?;
        src.sheet.section(name, ix)
    }
}

/// The named User rows a generic inheritance snapshot must never
/// carry (#642 architecture review):
///
/// - `msvSDContainerShape`, ALWAYS and for every source shape type:
///   it is a PAGE relationship — its value names a PAGE shape ID, and
///   a master-side source never expressed one toward the DESTINATION
///   page. The UI's membership walk (`container_member_ids`) reads
///   the row locally, so a copy would publish membership in an
///   unrelated top-level shape the base never had — movable-with,
///   Disband-offerable, and surviving save/reopen. The exclusion is
///   unconditional; only a row the TARGET already owns locally — a
///   real relationship of its own — is untouched, and by the
///   own-names rule, never by this predicate.
/// - The #475 table grid markers (`Rows`, `Cols`, `RowH.*`, `ColW.*`,
///   `Merge.*`) only in GROUP context (`group_context`): they are
///   table-INTERNAL state, not appearance — a detached group carrying
///   a lone copied marker classifies as a table the grid reader
///   cannot supply, and the drag guard over-fires where the base
///   armed. On a non-Group shape the same names are ordinary custom
///   User rows and their values are preserved. A real duplicated
///   table is later-wave table-aware duplicate territory, not
///   generic inheritance.
fn excluded_from_snapshot_row(name: &str, group_context: bool) -> bool {
    name == "msvSDContainerShape"
        || (group_context
            && (name == "Rows"
                || name == "Cols"
                || name.starts_with("RowH.")
                || name.starts_with("ColW.")
                || name.starts_with("Merge.")))
}

/// Keep one shape attribute in `attrs` in step with its parsed field —
/// the same contract as dc-core's `sync_shape_attr` twin (which serves
/// the duplicate surgery's own pins): an existing entry is updated in
/// place, a missing one is appended only when the list is already
/// non-empty. An EMPTY list stays empty: the writer synthesizes the
/// shape's attributes from the parsed fields (`write.rs` `push_shape`)
/// and appending would flip the list non-empty, dropping every
/// synthesized attribute — including the one being set.
fn sync_shape_attr(attrs: &mut Attrs, name: &str, value: &str) {
    if let Some(slot) = attrs.iter_mut().find(|(k, _)| k == name) {
        slot.1 = value.to_string();
    } else if !attrs.is_empty() {
        attrs.push((name.to_string(), value.to_string()));
    }
}

/// Cells whose `F='Inh'` marks an instance-time snapshot rather than live
/// master inheritance (see `resolve_cell`).
fn is_xform_cell(name: &str) -> bool {
    matches!(
        name,
        "PinX"
            | "PinY"
            | "LocPinX"
            | "LocPinY"
            | "Width"
            | "Height"
            | "Angle"
            | "FlipX"
            | "FlipY"
            | "TxtPinX"
            | "TxtPinY"
            | "TxtLocPinX"
            | "TxtLocPinY"
            | "TxtWidth"
            | "TxtHeight"
            | "TxtAngle"
            | "BeginX"
            | "BeginY"
            | "EndX"
            | "EndY"
    )
}
