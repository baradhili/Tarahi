//! #454 C3: the palette pick's write forms as pure `(V, F)` pairs —
//! literal picks carry `V` only (today's `apply_color` write,
//! byte-identical), theme picks and Use Default carry the
//! `THEMEGUARD(THEMEVAL(…))` formula with `V` computed by the same
//! formula engine the renderer evaluates, so a later theme change
//! re-colors the shape (DS-025; the witness note
//! `Analysis/ribbon-colour-dropdown.md`, C0). No `App` here — the
//! commit entry (C5) applies the pair.

use super::format::pattern_is_none;
use super::*;
use vsdx::formula::Env;
use vsdx::model::ThemeSchemeColors;

/// #454 C6: the Recent Colors bound (DS-025: "bounded, newest first").
#[allow(dead_code)] // the palette popup (C7) paints the list
pub(crate) const RECENT_COLORS_CAP: usize = 10;

/// Normalize a colour string to the `#RRGGBB` form Recent Colors
/// stores: trimmed, `#`-prefixed, upper-cased hex. `None` when it is
/// not a six-digit hex at all.
#[allow(dead_code)] // C9's More Colors entry path shares it
pub(crate) fn normalize_hex(hex: &str) -> Option<String> {
    let t = hex.trim().trim_start_matches('#');
    if t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", t.to_ascii_uppercase()))
    } else {
        None
    }
}

/// The Theme Colors grid's ten columns (C0 §3; the rasters' column
/// order — Background 1, Text 1, Background 2, Text 2, Accent 1–6).
#[allow(dead_code)] // C5 (apply_palette_pick) is the caller; C3 ships the forms
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThemeSlot {
    Background1,
    Text1,
    Background2,
    Text2,
    /// 1–6.
    Accent(u8),
}

impl ThemeSlot {
    /// The THEMEVAL selector name the pick's formula carries (C0 §3 —
    /// the names dc's `theme_slot_color` resolves, so restyling
    /// follows).
    pub(crate) fn themeval_name(self) -> &'static str {
        match self {
            ThemeSlot::Background1 => "Light",
            ThemeSlot::Text1 => "Dark",
            ThemeSlot::Background2 => "Light2",
            ThemeSlot::Text2 => "Dark2",
            ThemeSlot::Accent(1) => "AccentColor",
            ThemeSlot::Accent(2) => "AccentColor2",
            ThemeSlot::Accent(3) => "AccentColor3",
            ThemeSlot::Accent(4) => "AccentColor4",
            ThemeSlot::Accent(5) => "AccentColor5",
            ThemeSlot::Accent(6) => "AccentColor6",
            ThemeSlot::Accent(_) => "AccentColor",
        }
    }

    /// The built-in Office scheme's value for this slot — the palette's
    /// eval/display base where the document carries no readable slot
    /// (a theme-less document's palette shows the built-in scheme and
    /// caches its color in `V`, exactly the Visio witness file's
    /// behavior). Values are the corpus-witnessed Office scheme the
    /// dc fixture pins (`crates/dc/src/svg/tests/theme.rs`).
    fn office_default(self) -> &'static str {
        match self {
            ThemeSlot::Background1 => "#FEFFFF",
            ThemeSlot::Text1 => "#000000",
            ThemeSlot::Background2 => "#E7E6E6",
            ThemeSlot::Text2 => "#44546A",
            ThemeSlot::Accent(1) => "#5B9BD5",
            ThemeSlot::Accent(2) => "#ED7D31",
            ThemeSlot::Accent(3) => "#A5A5A5",
            ThemeSlot::Accent(4) => "#FFC000",
            ThemeSlot::Accent(5) => "#4672C4",
            ThemeSlot::Accent(6) => "#70AD47",
            ThemeSlot::Accent(_) => "#5B9BD5",
        }
    }
}

/// The grid's six shade rows (C0 §2): base + Lighter 80/60/40 % +
/// Darker 25/50 %.
#[allow(dead_code)] // C5 is the caller; C3 ships the forms
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShadeStep {
    Base,
    Lighter80,
    Lighter60,
    Lighter40,
    Darker25,
    Darker50,
}

impl ShadeStep {
    /// The pinned `TINT` argument (C0 §2): 84/48/−24 sampled, 66/−48
    /// chosen unwitnessed. `None` = the base row carries no `TINT`.
    pub(crate) fn tint_arg(self) -> Option<i64> {
        match self {
            ShadeStep::Base => None,
            ShadeStep::Lighter80 => Some(84),
            ShadeStep::Lighter60 => Some(66),
            ShadeStep::Lighter40 => Some(48),
            ShadeStep::Darker25 => Some(-24),
            ShadeStep::Darker50 => Some(-48),
        }
    }
}

/// What one palette interaction commits (DS-025's sections).
#[allow(dead_code)] // C5 is the caller; C3 ships the forms
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pick {
    /// A fixed hex — Standard Colors, Recent Colors, More Colors. `V`
    /// only, byte-identical to today's write (plan §5.3).
    Literal(String),
    /// A Theme Colors grid pick.
    Theme(ThemeSlot, ShadeStep),
    /// The Use Default row: the target's theme-default formula
    /// (witnessed for fill; documented-only for line and text,
    /// 454-D4).
    Default,
}

/// The effective slot hex: the document's readable scheme slot, else
/// the built-in Office default. Both spellings are `#RRGGBB`.
#[allow(dead_code)] // C5 is the caller; C3 ships the forms
pub(crate) fn slot_hex(scheme: &ThemeSchemeColors, slot: ThemeSlot) -> String {
    let doc = match slot {
        ThemeSlot::Background1 => scheme.lt1.clone(),
        ThemeSlot::Text1 => scheme.dk1.clone(),
        ThemeSlot::Background2 => scheme.lt2.clone(),
        ThemeSlot::Text2 => scheme.dk2.clone(),
        ThemeSlot::Accent(n) => match n {
            1 => scheme.accent1.clone(),
            2 => scheme.accent2.clone(),
            3 => scheme.accent3.clone(),
            4 => scheme.accent4.clone(),
            5 => scheme.accent5.clone(),
            _ => scheme.accent6.clone(),
        },
    };
    // The renderer's own slot law (dc svg/mod.rs hex()): '#' + six
    // ASCII hex digits — a multibyte byte-length-7 impostor would
    // panic tint_via_engine's mid-character slice (CodeRabbit on
    // #454 round 1).
    doc.filter(|c| {
        c.starts_with('#') && c.len() == 7 && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
    })
    .unwrap_or_else(|| slot.office_default().to_string())
}

/// The grid's ten columns in paint order (C0 §3): Background 1,
/// Text 1, Background 2, Text 2, Accent 1–6.
#[allow(dead_code)] // C10's popup and C14's routed names share it
pub(crate) const GRID_SLOTS: [ThemeSlot; 10] = [
    ThemeSlot::Background1,
    ThemeSlot::Text1,
    ThemeSlot::Background2,
    ThemeSlot::Text2,
    ThemeSlot::Accent(1),
    ThemeSlot::Accent(2),
    ThemeSlot::Accent(3),
    ThemeSlot::Accent(4),
    ThemeSlot::Accent(5),
    ThemeSlot::Accent(6),
];

/// The grid's six shade rows, top to bottom (C0 §2).
#[allow(dead_code)]
pub(crate) const GRID_STEPS: [ShadeStep; 6] = [
    ShadeStep::Base,
    ShadeStep::Lighter80,
    ShadeStep::Lighter60,
    ShadeStep::Lighter40,
    ShadeStep::Darker25,
    ShadeStep::Darker50,
];

/// The 10×6 theme grid resolved against `scheme`, ROWS-major (row r
/// holds every column's shade r) — the palette's swatch data (C10).
#[allow(dead_code)]
pub(crate) fn grid_colors(scheme: &ThemeSchemeColors) -> Vec<Vec<egui::Color32>> {
    let to32 = |hex: &str| egui::Color32::from_hex(hex).unwrap_or(egui::Color32::GRAY);
    let per_column: Vec<Vec<egui::Color32>> = GRID_SLOTS
        .iter()
        .map(|slot| {
            let hex = slot_hex(scheme, *slot);
            GRID_STEPS
                .iter()
                .map(|step| match step.tint_arg() {
                    None => to32(&hex),
                    Some(k) => to32(&tint_via_engine(&hex, k)),
                })
                .collect()
        })
        .collect();
    (0..GRID_STEPS.len())
        .map(|r| per_column.iter().map(|col| col[r]).collect())
        .collect()
}

/// The grid swatches' accessible names, 454-D6's slot+step law —
/// base rows carry the bare slot, shaded rows the composite the
/// catalog orders (`palette-name`).
pub(crate) fn grid_names(s: &'static crate::l10n::L10nLanguage) -> Vec<Vec<String>> {
    let slot_names = [
        s.msg_slot_background_1(),
        s.msg_slot_text_1(),
        s.msg_slot_background_2(),
        s.msg_slot_text_2(),
        s.msg_accent_1(),
        s.msg_accent_2(),
        s.msg_accent_3(),
        s.msg_accent_4(),
        s.msg_accent_5(),
        s.msg_accent_6(),
    ];
    let step_names = [
        None,
        Some(s.msg_shade_lighter_80()),
        Some(s.msg_shade_lighter_60()),
        Some(s.msg_shade_lighter_40()),
        Some(s.msg_shade_darker_25()),
        Some(s.msg_shade_darker_50()),
    ];
    // Fluent wraps each interpolation in bidi-isolate marks (U+2066
    // .. U+2069) — invisible, but they would pollute the a11y names
    // and break label matching.
    let clean = |name: String| {
        name.chars()
            .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}'))
            .collect()
    };
    (0..GRID_STEPS.len())
        .map(|row| {
            slot_names
                .iter()
                .map(|slot| match step_names[row].as_ref() {
                    None => clean(slot.clone()),
                    Some(shade) => clean(s.msg_palette_name(slot, shade)),
                })
                .collect()
        })
        .collect()
}

/// `#RRGGBB` → the `TINT(RGB(r,g,b),arg)` result through the formula
/// engine — the SAME evaluator the renderer substitutes with, so the
/// cached `V` and a later re-evaluation agree by construction.
#[allow(dead_code)] // C5 is the caller; C3 ships the forms
fn tint_via_engine(hex: &str, arg: i64) -> String {
    let r = u8::from_str_radix(&hex[1..3], 16).unwrap_or(0);
    let g = u8::from_str_radix(&hex[3..5], 16).unwrap_or(0);
    let b = u8::from_str_radix(&hex[5..7], 16).unwrap_or(0);
    let expr = format!("TINT(RGB({r},{g},{b}),{arg})");
    match vsdx::formula::eval(&expr, &Env::new())
        .ok()
        .and_then(|v| v.as_f64())
    {
        Some(n) => match vsdx::formula::color_channels(n) {
            Some([r, g, b]) => format!("#{r:02X}{g:02X}{b:02X}"),
            None => hex.to_string(),
        },
        None => hex.to_string(),
    }
}

/// The cell a palette pick commits: `(v, f)` — `f` is `None` for a
/// literal (the `V`-only write today's path makes, plan §5.3) and the
/// theme-linked formula for a theme pick or Use Default (the only
/// picks that must follow a theme).
#[allow(dead_code)] // C5 is the caller; C3 ships the forms
pub(crate) fn write_for(
    target: ColorTarget,
    pick: &Pick,
    scheme: &ThemeSchemeColors,
) -> (String, Option<String>) {
    match pick {
        Pick::Literal(hex) => (hex.clone(), None),
        Pick::Theme(slot, step) => {
            let hex = slot_hex(scheme, *slot);
            match step.tint_arg() {
                None => (
                    hex,
                    Some(format!(
                        "THEMEGUARD(THEMEVAL(\"{}\"))",
                        slot.themeval_name()
                    )),
                ),
                Some(k) => (
                    tint_via_engine(&hex, k),
                    Some(format!(
                        "THEMEGUARD(TINT(THEMEVAL(\"{}\"),{k}))",
                        slot.themeval_name()
                    )),
                ),
            }
        }
        Pick::Default => {
            // The cached V resolves the FORMULA against the document's
            // own scheme (the witness law: Visio caches the color
            // under the ACTIVE theme at pick time — the witness file's
            // Use-Default V is the default theme's white); the
            // constants are the theme-less fallbacks for selectors the
            // scheme cannot answer (CodeRabbit on PR #724, round 3).
            let resolved = |slot: &str, fallback: &str| -> String {
                let hex = match slot {
                    "BackgroundColor" => scheme.bkgnd.clone(),
                    "LineColor" => scheme.accent1.clone(),
                    "Dark" => scheme.dk1.clone(),
                    // FillColor2 has no dc scheme slot — the fallback
                    // stands (the #702 family, recorded in the C0
                    // note).
                    _ => None,
                };
                hex.filter(|c| {
                    c.starts_with('#')
                        && c.len() == 7
                        && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
                })
                .unwrap_or_else(|| fallback.to_string())
            };
            match target {
                // Witnessed: FillForegnd V='#ffffff'
                // F='THEMEGUARD(THEMEVAL("BackgroundColor"))' (C0 §1).
                ColorTarget::Fill => (
                    resolved("BackgroundColor", "#FFFFFF"),
                    Some("THEMEGUARD(THEMEVAL(\"BackgroundColor\"))".into()),
                ),
                // Chosen, unwitnessed: the fallback-form spelling the
                // corpus's FillBkgnd cells carry (FillBkgnd
                // F='THEMEVAL("FillColor2",RGB(…))').
                ColorTarget::FillBkgnd => (
                    resolved("FillColor2", "#FFFFFF"),
                    Some("THEMEGUARD(THEMEVAL(\"FillColor2\",RGB(255,255,255)))".into()),
                ),
                // Documented only, unwitnessed (454-D4).
                ColorTarget::Line => (
                    resolved("LineColor", "#000000"),
                    Some("THEMEVAL(\"LineColor\")".into()),
                ),
                ColorTarget::Text => (
                    resolved("Dark", "#000000"),
                    Some("THEMEVAL(\"Dark\")".into()),
                ),
            }
        }
    }
}

impl super::App {
    /// #454 C5 (DS-025): the palette's commit entry — one Macro per
    /// pick across the selection. A literal rides today's
    /// [`App::apply_color`] byte-for-byte (the identical-`Cell`
    /// criterion, roundtrip-verifiable); a theme pick or Use Default
    /// commits the `(V, F)` pair [`write_for`] computes against the
    /// document's own scheme. The palette's No Fill / No Line row is
    /// C4's [`App::commit_target_none`] — the popup wires that row
    /// directly (C10).
    #[allow(dead_code)] // the palette popup (C7/C10) is the caller
    pub(super) fn apply_palette_pick(&mut self, target: ColorTarget, pick: &Pick) {
        let Pick::Literal(hex) = pick else {
            let scheme = match self.ed.as_ref() {
                Some(ed) => ed.doc.theme_scheme_colors(),
                None => ThemeSchemeColors::default(),
            };
            let (v, f) = write_for(target, pick, &scheme);
            self.commit_color_cells(target, &v, f.as_deref());
            // Every explicit pick pushes its resolved hex (C6) — a
            // theme pick's Recent entry is the FIXED resolved color,
            // the acceptance criterion's "Standard/Recent fixed". Use
            // Default is a reset, not a colour pick, and pushes none.
            if matches!(pick, Pick::Theme(..)) {
                self.push_recent_color(&v);
            }
            return;
        };
        self.apply_color(target, hex);
        self.push_recent_color(hex);
    }

    /// #454 C6: push one hex onto the in-session Recent Colors —
    /// normalized `#RRGGBB`, newest first, deduped, bounded at ten.
    /// Unparseable strings never enter the list.
    fn push_recent_color(&mut self, hex: &str) {
        let norm = normalize_hex(hex);
        let Some(norm) = norm else {
            return;
        };
        self.recent_colors.retain(|c| *c != norm);
        self.recent_colors.insert(0, norm);
        self.recent_colors.truncate(RECENT_COLORS_CAP);
    }

    /// Commit one `(V, F)` colour cell across the selection — the
    /// sheet-cell path of [`App::apply_color`] generalized to carry a
    /// formula, one Macro, the same undo-label law.
    fn commit_color_cells(&mut self, target: ColorTarget, v: &str, f: Option<&str>) {
        let cell_name = match target {
            // Text stays the Character row-0 SetRowCell write (#73):
            // first-edit materialization seeds the row, the formula
            // rides the same row cell.
            ColorTarget::Text => {
                self.fmt_set_row_cell_vf("Character", "Color", v, f);
                return;
            }
            ColorTarget::Fill => "FillForegnd",
            ColorTarget::FillBkgnd => "FillBkgnd",
            ColorTarget::Line => "LineColor",
        };
        let targets = self.sel_set.clone();
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            cmds.push(Box::new(SetCell::new(
                Scope::Shape {
                    page: page_id,
                    shape: sid,
                },
                cell_name,
                vsdx::Cell {
                    v: Some(v.to_owned()),
                    f: f.map(str::to_owned),
                    ..vsdx::Cell::default()
                },
            )));
        }
        if !cmds.is_empty() {
            let s = crate::i18n::strs();
            let label = match target {
                ColorTarget::Fill => s.msg_undo_fill_color(),
                ColorTarget::FillBkgnd => s.msg_undo_fill_bkgnd(),
                ColorTarget::Line => s.msg_undo_line_color(),
                // Handled by the row write above.
                ColorTarget::Text => unreachable!("text color writes a row cell"),
            };
            self.apply(Macro::new(label, cmds));
        }
    }
}

/// #454 C11: one selected shape's colour read for `target` — the
/// NONE marker when the target's pattern cell reads "none" (the
/// slashed bar), else the C2-resolved colour. `None` when the shape
/// cannot answer at all.
#[allow(dead_code)]
fn target_color_read(
    doc: &vsdx::Document,
    page: &vsdx::Page,
    shape: &vsdx::model::Shape,
    target: ColorTarget,
) -> Option<Result<String, ()>> {
    let chain: Vec<&vsdx::model::Shape> = shape_chain(doc, page.id, shape.id).unwrap_or_default();
    let pattern_cell = match target {
        ColorTarget::Text => None,
        ColorTarget::Fill | ColorTarget::FillBkgnd => Some("FillPattern"),
        ColorTarget::Line => Some("LinePattern"),
    };
    if let Some(cell) = pattern_cell {
        let sheet = doc.effective_sheet(shape, &chain);
        let v = sheet.cell(cell).and_then(|c| c.v.clone());
        if pattern_is_none(v.as_deref()) {
            return Some(Err(()));
        }
    }
    let hex = match target {
        ColorTarget::Text => {
            let sheet = doc.effective_sheet(shape, &chain);
            let cell = sheet
                .sections_named("Character")
                .first()
                .and_then(|sec| sec.rows.first())
                .and_then(|r| r.cell("Color"))?
                .clone();
            dc::svg::resolve_color_cell(
                doc,
                Some(page),
                shape,
                &chain,
                "Color",
                cell.v.as_deref().unwrap_or(""),
                cell.f.as_deref(),
            )
        }
        _ => {
            let name = match target {
                ColorTarget::Fill => "FillForegnd",
                ColorTarget::FillBkgnd => "FillBkgnd",
                ColorTarget::Line => "LineColor",
                ColorTarget::Text => unreachable!(),
            };
            dc::svg::resolve_color_cell_named(doc, Some(page), shape, &chain, name)
        }
    };
    Some(Ok(hex))
}

/// #454 C11 (DS-025): the three colour buttons' bar states across the
/// selection — uniform colour fills, the none marker slashes, a
/// disagreement double-slashes, and an unreadable/empty selection
/// carries no bar. The A13 classification over
/// [`target_color_read`].
pub(crate) fn color_ctx_for(
    doc: &vsdx::Document,
    page: &vsdx::Page,
    shapes: &[&vsdx::model::Shape],
) -> crate::ribbon::control::ColorCtx {
    use crate::app::selvalue::SelValue;
    use crate::ribbon::control::{ColorBar, ColorCtx};
    let bar_for = |target: ColorTarget| match SelValue::classify(shapes.iter().copied(), |sh| {
        target_color_read(doc, page, sh, target)
    }) {
        SelValue::None => None,
        SelValue::Mixed => Some(ColorBar::DoubleSlashed),
        SelValue::Uniform(Err(())) => Some(ColorBar::Slashed),
        SelValue::Uniform(Ok(hex)) => egui::Color32::from_hex(&hex).ok().map(ColorBar::Filled),
    };
    ColorCtx {
        fill: bar_for(ColorTarget::Fill),
        line: bar_for(ColorTarget::Line),
        text: bar_for(ColorTarget::Text),
    }
}

/// The Standard Colors row, C0 §4's sampled ten (454-D6 keeps the
/// Office names — routed per catalog by [`standard_color_name`]).
#[allow(dead_code)] // C10's popup paints it
pub(crate) const STANDARD_COLORS: [&str; 10] = [
    "#C00000", "#FF0000", "#FFC000", "#FFFF00", "#92D050", "#00B050", "#00B0F0", "#0070C0",
    "#002060", "#7030A0",
];

/// The routed Office name for a Standard Color hex — unknown hexes
/// fall to the hex itself (Recent Colors carries arbitrary picks).
#[allow(dead_code)]
pub(crate) fn standard_color_name(hex: &str, s: &'static crate::l10n::L10nLanguage) -> String {
    match hex {
        "#C00000" => s.msg_color_dark_red(),
        "#FF0000" => s.msg_color_red(),
        "#FFC000" => s.msg_color_orange(),
        "#FFFF00" => s.msg_color_yellow(),
        "#92D050" => s.msg_color_light_green(),
        "#00B050" => s.msg_color_green(),
        "#00B0F0" => s.msg_color_light_blue(),
        "#0070C0" => s.msg_color_blue(),
        "#002060" => s.msg_color_dark_blue(),
        "#7030A0" => s.msg_color_purple(),
        other => other.to_string(),
    }
}

impl super::App {
    /// #454 C10 (DS-025): the app-owned palette popup hanging off the
    /// Fill / Line / Text Color buttons — anchored below the
    /// button's rect (the paint-time capture), the side that fits.
    /// Commits route through [`Self::apply_palette_pick`] and the
    /// C4 none row; More Colors… opens the C9 picker; every commit
    /// closes the popup.
    pub(super) fn palette_popup(&mut self, ctx: &egui::Context) {
        let Some(target) = self.palette_open else {
            return;
        };
        let Some(anchor) = self.palette_anchor else {
            self.palette_open = None;
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.palette_open = None;
            return;
        }
        // The content is a pure function of the snapshot: grid colors
        // and names, the standard row, the recents, and the
        // selection's current colour (uniform only — a mixed or empty
        // selection carries no accent outline; C11's bar states it).
        let scheme = match self.ed.as_ref() {
            Some(ed) => ed.doc.theme_scheme_colors(),
            None => ThemeSchemeColors::default(),
        };
        let s = crate::i18n::strs();
        let grid = grid_colors(&scheme);
        let grid_names = grid_names(s);
        let standard: Vec<(String, String)> = STANDARD_COLORS
            .iter()
            .map(|hex| (hex.to_string(), standard_color_name(hex, s)))
            .collect();
        let recent = self.recent_colors.clone();
        let current = self.uniform_target_color(target);
        let params = crate::ribbon::palette::PaletteParams {
            use_default: s.msg_palette_use_default(),
            theme_colors: s.msg_palette_theme_colors(),
            standard_colors: s.msg_palette_standard_colors(),
            recent_colors: s.msg_palette_recent_colors(),
            none_label: match target {
                // The pane's Background target has no none row — its
                // "none" would have to mean the fill's pattern, which
                // is the Fill palette's row to write.
                ColorTarget::Fill => Some(s.msg_palette_no_fill()),
                ColorTarget::Line => Some(s.msg_palette_no_line()),
                ColorTarget::Text | ColorTarget::FillBkgnd => None,
            },
            more_colors: s.msg_palette_more_colors(),
            grid: &grid,
            grid_names: &grid_names,
            standard: &standard,
            recent: &recent,
            current,
        };
        let mut pick: Option<crate::ribbon::palette::PalettePick> = None;
        // The higher modals drawn later in the frame own Escape — the
        // palette defers to them (CodeRabbit on PR #724, round 4).
        let higher_modal = self.repair_report.is_some()
            || self.confirm_new
            || self.confirm_close.is_some()
            || self.about_open;
        let rtl = crate::i18n::rtl();
        let popup = egui::Popup::new(
            egui::Id::unique("dc-color-palette"),
            ctx.clone(),
            anchor,
            egui::LayerId::background(),
        )
        .kind(egui::PopupKind::Menu)
        // The side that fits: below the button, start-aligned toward
        // the reading direction (mirrored under `fa`), flipping at
        // the window edge.
        .align(if rtl {
            egui::RectAlign::BOTTOM_END
        } else {
            egui::RectAlign::BOTTOM_START
        })
        .align_alternatives(&[egui::RectAlign::TOP_END, egui::RectAlign::TOP_START])
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        // The open state is APP-BOUND (`open_bool`): an outside click
        // or Esc sets the flag false through egui's own close path —
        // the default Open kind marks the close but nothing persists
        // it, and the popup would re-show every frame (CodeRabbit on
        // PR #724).
        let mut open = true;
        let popup = popup.open_bool(&mut open);
        popup.show(|ui| {
            ui.set_min_width(250.0);
            crate::ribbon::palette::palette_ui(ui, &params, &mut |p| pick = Some(p));
        });
        // A higher modal (the confirm prompts, the Open-and-Repair
        // report, About) owns Escape — egui's open_bool closed the
        // popup on the same press, but the modal is frontmost: the
        // palette survives (CodeRabbit on PR #724, round 4).
        if higher_modal && !open {
            open = true;
        }
        if let Some(p) = pick {
            self.apply_palette_row(target, p);
            self.palette_open = None;
        } else if !open {
            self.palette_open = None;
        }
    }

    /// One palette row's commit through the C5 entry, the C4 none row
    /// or the C9 picker.
    fn apply_palette_row(
        &mut self,
        target: ColorTarget,
        pick: crate::ribbon::palette::PalettePick,
    ) {
        use crate::ribbon::palette::PalettePick as P;
        match pick {
            P::UseDefault => self.apply_palette_pick(target, &Pick::Default),
            P::Theme { col, row } => {
                let slot = GRID_SLOTS.get(col).copied();
                let step = GRID_STEPS.get(row).copied();
                if let (Some(slot), Some(step)) = (slot, step) {
                    self.apply_palette_pick(target, &Pick::Theme(slot, step));
                }
            }
            P::Literal(hex) => self.apply_palette_pick(target, &Pick::Literal(hex)),
            P::None => self.commit_target_none(target),
            P::MoreColors => {
                self.more_colors = Some(MoreColorsSession {
                    target,
                    draft: [255, 255, 255],
                    hex: String::new(),
                });
            }
        }
    }

    /// The selection's uniform colour for `target`, read through
    /// [`target_color_read`]'s renderer-equivalent walks — `None` on
    /// a mixed or unreadable selection (no accent outline; the C11
    /// bar states mixed).
    fn uniform_target_color(&self, target: ColorTarget) -> Option<egui::Color32> {
        use crate::app::selvalue::SelValue;
        let ed = self.ed.as_ref()?;
        let page_id = self.page_id()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page_id)?;
        let resolved = self.selection_value(&mut |sh: &vsdx::model::Shape| {
            target_color_read(&ed.doc, page, sh, target).and_then(|r| r.ok())
        });
        match resolved {
            SelValue::Uniform(hex) => egui::Color32::from_hex(&hex).ok(),
            _ => None,
        }
    }
}

/// #454 C9: the More Colors… picker's session — the target the
/// literal commits to, the draft sRGB triple the picker edits, and
/// the synced hex entry.
pub(super) struct MoreColorsSession {
    pub(super) target: ColorTarget,
    pub(super) draft: [u8; 3],
    pub(super) hex: String,
}

impl super::App {
    /// #454 C9 (DS-025): the More Colors… picker window — an sRGB
    /// picker and a hex entry committing a LITERAL through the palette
    /// entry (which feeds Recent Colors, C6). There is no picker to
    /// reuse; this window IS the picker (plan §1.2).
    #[allow(dead_code)] // the palette popup (C10) opens it; C9 ships it
    pub(super) fn more_colors_window(&mut self, ctx: &egui::Context) {
        let Some(session) = self.more_colors.as_mut() else {
            return;
        };
        // Esc cancels — the session is an app-owned surface and its
        // only other close paths are a commit, Cancel and the ✕
        // (egui's Window::open adds no Esc dismissal; CodeRabbit on
        // PR #724). The higher modals drawn later in the frame (the
        // Open-and-Repair report, the confirm prompts, About) own the
        // key first — this window sits early in the draw order, so it
        // yields to them and CONSUMES the press it handles: one
        // Escape must not cancel the picker AND the modal behind it
        // (CodeRabbit on PR #724).
        let higher_modal = self.repair_report.is_some()
            || self.confirm_new
            || self.confirm_close.is_some()
            || self.about_open;
        if !higher_modal
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.more_colors = None;
            return;
        }
        let mut open = true;
        let mut cancel = false;
        let mut commit: Option<String> = None;
        egui::Window::new(crate::i18n::strs().msg_palette_more_colors())
            .id(egui::Id::unique("dc-more-colors"))
            .open(&mut open)
            .show(ctx, |ui| {
                // The draft drives the hex; a valid hex entry drives
                // the draft back — the two stay one value.
                let before = session.draft;
                ui.horizontal(|ui| {
                    ui.label(crate::i18n::strs().msg_palette_color_label());
                    egui::color_picker::color_edit_button_srgb(ui, &mut session.draft);
                    let hex_label = crate::i18n::strs().msg_hex();
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut session.hex)
                            .desired_width(90.0)
                            .hint_text("#RRGGBB"),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, hex_label.clone())
                    });
                });
                if session.draft != before {
                    session.hex = format!(
                        "#{:02X}{:02X}{:02X}",
                        session.draft[0], session.draft[1], session.draft[2]
                    );
                }
                if let Some(norm) = normalize_hex(&session.hex) {
                    session.draft = [
                        u8::from_str_radix(&norm[1..3], 16).unwrap_or(0),
                        u8::from_str_radix(&norm[3..5], 16).unwrap_or(0),
                        u8::from_str_radix(&norm[5..7], 16).unwrap_or(0),
                    ];
                }
                ui.horizontal(|ui| {
                    let strs = crate::i18n::strs();
                    if ui.button(strs.msg_ok()).clicked() {
                        // An EMPTY entry commits the DRAFT — the color
                        // the picker itself shows, which the user
                        // accepted as-is (a nonempty entry must spell
                        // a valid hex; CodeRabbit on PR #724).
                        commit = Some(if session.hex.trim().is_empty() {
                            format!(
                                "#{:02X}{:02X}{:02X}",
                                session.draft[0], session.draft[1], session.draft[2]
                            )
                        } else {
                            session.hex.clone()
                        });
                    }
                    if ui.button(strs.msg_cancel()).clicked() {
                        cancel = true;
                    }
                });
            });
        // A validated hex commits; an invalid one keeps the window
        // open (the draft is unchanged — nothing to commit).
        if let Some(hex) = commit.and_then(|h| normalize_hex(&h)) {
            let target = self.more_colors.as_ref().unwrap().target;
            self.apply_palette_pick(target, &Pick::Literal(hex));
            self.more_colors = None;
        } else if cancel || !open {
            self.more_colors = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evaluate a `THEMEVAL("Name")`-bearing formula against a scheme
    /// the way dc's substitution does — every known name becomes its
    /// `RGB(r,g,b)` and the engine evaluates the rest. The invariant
    /// under test: `eval(F) == V` for every cell C3 writes.
    fn eval_with_scheme(f: &str, scheme: &ThemeSchemeColors) -> Option<String> {
        let mut out = f.to_string();
        // The two-arg fallback form the FillBkgnd default writes:
        // dc's substitution law keeps a fallback expression when the
        // name carries no slot — FillColor2 has none, so the
        // fallback's RGB stands (paren-free in every form C3 writes).
        out = out.replace(
            "THEMEVAL(\"FillColor2\",RGB(255,255,255))",
            "RGB(255,255,255)",
        );
        for name in [
            "BackgroundColor",
            "Light",
            "Dark",
            "Light2",
            "Dark2",
            "AccentColor",
            "AccentColor2",
            "AccentColor3",
            "AccentColor4",
            "AccentColor5",
            "AccentColor6",
            "LineColor",
            "FillColor2",
        ] {
            let quoted = format!("THEMEVAL(\"{name}\")");
            let slot = match name {
                // The Use Default fill's selector: the scheme's bkgnd
                // slot when readable — dc's law gives UP when it is
                // not (no fallback argument), and the render keeps the
                // cached V (the witnessed default).
                "BackgroundColor" => scheme
                    .bkgnd
                    .clone()
                    .filter(|c| c.starts_with('#') && c.len() == 7),
                "Light" => Some(slot_hex(scheme, ThemeSlot::Background1)),
                "Dark" => Some(slot_hex(scheme, ThemeSlot::Text1)),
                "Light2" => Some(slot_hex(scheme, ThemeSlot::Background2)),
                "Dark2" => Some(slot_hex(scheme, ThemeSlot::Text2)),
                "AccentColor" => Some(slot_hex(scheme, ThemeSlot::Accent(1))),
                "AccentColor2" => Some(slot_hex(scheme, ThemeSlot::Accent(2))),
                "AccentColor3" => Some(slot_hex(scheme, ThemeSlot::Accent(3))),
                "AccentColor4" => Some(slot_hex(scheme, ThemeSlot::Accent(4))),
                "AccentColor5" => Some(slot_hex(scheme, ThemeSlot::Accent(5))),
                "AccentColor6" => Some(slot_hex(scheme, ThemeSlot::Accent(6))),
                // The renderer's own law: LineColor resolves accent1
                // (theme_slot_color) or gives up on a slot-less scheme
                // (no fallback argument — the cached V stands).
                "LineColor" => scheme
                    .accent1
                    .clone()
                    .filter(|c| c.starts_with('#') && c.len() == 7),
                "FillColor2" => Some("#FFFFFF".into()),
                // The loop's fixed name list covers every arm above.
                _ => None,
            };
            let Some(slot) = slot else { continue };
            let r = u8::from_str_radix(&slot[1..3], 16).unwrap();
            let g = u8::from_str_radix(&slot[3..5], 16).unwrap();
            let b = u8::from_str_radix(&slot[5..7], 16).unwrap();
            out = out.replace(&quoted, &format!("RGB({r},{g},{b})"));
        }
        let n = vsdx::formula::eval(&out, &Env::new()).ok()?.as_f64()?;
        let [r, g, b] = vsdx::formula::color_channels(n)?;
        Some(format!("#{r:02X}{g:02X}{b:02X}"))
    }

    /// The scheme-agnostic scheme: every slot None — the palette falls
    /// to the built-in Office defaults (the theme-less document's
    /// behavior).
    fn bare_scheme() -> ThemeSchemeColors {
        ThemeSchemeColors::default()
    }

    /// Every theme pick's F evaluates, under the same scheme, to its
    /// own V — "eval(F) == V" for every cell the palette can write
    /// (the C3 gate, over the whole 10×6 grid).
    #[test]
    fn every_theme_pick_evaluates_to_its_own_v() {
        let scheme = bare_scheme();
        let slots = [
            ThemeSlot::Background1,
            ThemeSlot::Text1,
            ThemeSlot::Background2,
            ThemeSlot::Text2,
            ThemeSlot::Accent(1),
            ThemeSlot::Accent(2),
            ThemeSlot::Accent(3),
            ThemeSlot::Accent(4),
            ThemeSlot::Accent(5),
            ThemeSlot::Accent(6),
        ];
        let steps = [
            ShadeStep::Base,
            ShadeStep::Lighter80,
            ShadeStep::Lighter60,
            ShadeStep::Lighter40,
            ShadeStep::Darker25,
            ShadeStep::Darker50,
        ];
        for slot in slots {
            for step in steps {
                let (v, f) = write_for(ColorTarget::Fill, &Pick::Theme(slot, step), &scheme);
                let f = f.expect("a theme pick always carries a formula");
                assert_eq!(
                    eval_with_scheme(&f, &scheme),
                    Some(v.clone()),
                    "eval(F) == V for {slot:?} {step:?}: {f} → {v}"
                );
            }
        }
    }

    /// The Use Default formulas evaluate to their V's too — the fill
    /// form is the corpus witness itself (FillForegnd V='#ffffff'
    /// F='THEMEGUARD(THEMEVAL("BackgroundColor"))', ×2 in the
    /// Visio-saved witness file); line/text/fillbkgnd are the
    /// documented-only forms 454-D4/C0 pin.
    #[test]
    fn use_default_forms_match_the_witnesses_and_evaluate() {
        let scheme = bare_scheme();
        let (v, f) = write_for(ColorTarget::Fill, &Pick::Default, &scheme);
        assert_eq!(v, "#FFFFFF", "the witnessed cached V");
        assert_eq!(
            f.as_deref(),
            Some("THEMEGUARD(THEMEVAL(\"BackgroundColor\"))"),
            "the witnessed formula form"
        );
        // The bare fixture carries no vt:bkgnd slot: dc's substitution
        // gives up (no fallback argument) and the theme-less page
        // keeps the cached V.
        assert_eq!(
            eval_with_scheme(f.as_deref().unwrap(), &scheme),
            None,
            "the unresolvable selector gives up; the cached V stands"
        );

        // Line on the BARE scheme: its selector carries no fallback
        // argument and accent1 is empty, so dc's substitution gives
        // UP — eval is None and the render keeps the cached V (the
        // theme-less black). Text's Dark resolves through the same
        // office-default law the V used, so it still evaluates to V;
        // FillColor2 rides its own fallback argument (white).
        for (target, want_v, want_f, want_eval) in [
            (
                ColorTarget::Line,
                "#000000",
                "THEMEVAL(\"LineColor\")",
                None,
            ),
            (
                ColorTarget::Text,
                "#000000",
                "THEMEVAL(\"Dark\")",
                Some("#000000".to_string()),
            ),
            (
                ColorTarget::FillBkgnd,
                "#FFFFFF",
                "THEMEGUARD(THEMEVAL(\"FillColor2\",RGB(255,255,255)))",
                Some("#FFFFFF".to_string()),
            ),
        ] {
            let (v, f) = write_for(target, &Pick::Default, &scheme);
            assert_eq!((v.as_str(), f.as_deref()), (want_v, Some(want_f)));
            assert_eq!(
                eval_with_scheme(want_f, &scheme),
                want_eval,
                "{want_f}: the theme-less page keeps the cached V"
            );
        }
    }

    /// A NON-default scheme's Use Default: the cached V resolves the
    /// formula against the ACTIVE scheme (dk1 #123456 → Text's V is
    /// #123456, not the theme-less black; Line rides accent1; Fill
    /// rides bkgnd), while the FORMULAS are unchanged (CodeRabbit on
    /// PR #724, round 3 — the reviewer's requested test case).
    #[test]
    fn use_default_v_resolves_against_the_active_scheme() {
        let mut scheme = bare_scheme();
        scheme.dk1 = Some("#123456".into());
        scheme.accent1 = Some("#336699".into());
        scheme.bkgnd = Some("#F0F0F0".into());
        let (v, f) = write_for(ColorTarget::Text, &Pick::Default, &scheme);
        assert_eq!(v, "#123456");
        assert_eq!(f.as_deref(), Some("THEMEVAL(\"Dark\")"));
        assert_eq!(eval_with_scheme(f.as_deref().unwrap(), &scheme), Some(v));
        let (v, f) = write_for(ColorTarget::Line, &Pick::Default, &scheme);
        assert_eq!(v, "#336699", "LineColor resolves accent1");
        assert_eq!(eval_with_scheme(f.as_deref().unwrap(), &scheme), Some(v));
        let (v, f) = write_for(ColorTarget::Fill, &Pick::Default, &scheme);
        assert_eq!(v, "#F0F0F0");
        assert_eq!(eval_with_scheme(f.as_deref().unwrap(), &scheme), Some(v));
        // FillColor2 has no scheme slot — the theme-less white stands.
        let (v, f) = write_for(ColorTarget::FillBkgnd, &Pick::Default, &scheme);
        assert_eq!(v, "#FFFFFF");
        assert_eq!(
            f.as_deref(),
            Some("THEMEGUARD(THEMEVAL(\"FillColor2\",RGB(255,255,255)))")
        );
    }

    /// The theme pick FORM the corpus witnesses — modulo the
    /// THEME→THEMEVAL spelling change the plan pins (#702 is the
    /// THEME-spelling gap): the Visio pick wrote
    /// `THEMEGUARD(TINT(THEME("AccentColor5"),48))` (C0 §1); #454
    /// writes the THEMEVAL spelling, and the +48 argument is the
    /// witnessed one.
    #[test]
    fn theme_pick_form_matches_the_witness_spelling() {
        let scheme = bare_scheme();
        let (_, f) = write_for(
            ColorTarget::Fill,
            &Pick::Theme(ThemeSlot::Accent(5), ShadeStep::Lighter40),
            &scheme,
        );
        assert_eq!(
            f.as_deref(),
            Some("THEMEGUARD(TINT(THEMEVAL(\"AccentColor5\"),48))")
        );
    }

    /// Literal picks stay `V`-only — byte-identical to today's
    /// apply_color write (plan §5.3: a Standard/Recent pick must
    /// produce the Cell the window produced).
    #[test]
    fn literal_picks_carry_v_only() {
        let scheme = bare_scheme();
        let (v, f) = write_for(ColorTarget::Line, &Pick::Literal("#FF0000".into()), &scheme);
        assert_eq!(v, "#FF0000");
        assert!(f.is_none(), "no formula on a literal pick");
    }

    /// A readable document scheme wins over the Office defaults, and a
    /// malformed slot value falls through (the parser's own law).
    #[test]
    fn document_scheme_wins_over_the_office_defaults() {
        let mut scheme = bare_scheme();
        scheme.accent5 = Some("#123456".into());
        scheme.dk2 = Some("nothex".into()); // malformed — falls through
        assert_eq!(slot_hex(&scheme, ThemeSlot::Accent(5)), "#123456");
        assert_eq!(slot_hex(&scheme, ThemeSlot::Text2), "#44546A");
        assert_eq!(slot_hex(&bare_scheme(), ThemeSlot::Accent(1)), "#5B9BD5");
    }

    /// A byte-length-7 NON-ASCII impostor ("#aéabc" — é is two bytes)
    /// must fall to the Office default like any other garbage: the old
    /// length-only check passed it and a tinted pick's byte slice then
    /// panicked mid-character (CodeRabbit on #454 round 1).
    #[test]
    fn multibyte_slot_impostor_falls_to_the_default() {
        let mut scheme = bare_scheme();
        scheme.accent5 = Some("#a\u{e9}abc".into());
        assert_eq!(slot_hex(&scheme, ThemeSlot::Accent(5)), "#4672C4");
        // The whole tinted pick survives — no panic, a valid pair.
        let (v, f) = write_for(
            ColorTarget::Fill,
            &Pick::Theme(ThemeSlot::Accent(5), ShadeStep::Lighter40),
            &scheme,
        );
        assert!(v.starts_with('#') && v.len() == 7);
        assert!(f.is_some());
    }
}

/// The C5 gate, in-module: a literal pick through the entry writes
/// the IDENTICAL `Cell` the old `apply_color` path wrote, and a theme
/// pick lands its `THEMEGUARD(THEMEVAL(…))` pair as one undo step.
#[cfg(test)]
mod app_tests {
    use super::*;
    use vsdx::model::Shape;

    fn app_with_two_selected_rects() -> (App, i64) {
        let mut app = App::with_doc_opt(None);
        app.do_new();
        let mk = |id: i64| Shape {
            id,
            ..Shape::default()
        };
        let page_id;
        {
            let ed = app.ed.as_mut().unwrap();
            page_id = ed.doc.pages[0].id;
            ed.doc.pages[0].shapes.push(mk(1));
            ed.doc.pages[0].shapes.push(mk(2));
        }
        app.sel = Some((page_id, 1));
        app.sel_set = vec![(page_id, 1), (page_id, 2)];
        (app, page_id)
    }

    fn cell_of(app: &App, page_id: i64, sid: i64, name: &str) -> Option<vsdx::Cell> {
        app.ed
            .as_ref()
            .unwrap()
            .doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .unwrap()
            .shapes
            .iter()
            .find(|s| s.id == sid)
            .unwrap()
            .sheet
            .cell(name)
            .cloned()
    }

    /// The literal pick's write is byte-identical to the window's
    /// (plan §5.3 — the roundtrip-verifiable criterion).
    #[test]
    fn literal_pick_writes_the_cell_the_old_path_wrote() {
        let (mut app, page_id) = app_with_two_selected_rects();
        // The old path on the primary shape, the entry on the other —
        // same selection, so the committed Cells must match exactly.
        app.sel_set = vec![(page_id, 1)];
        app.apply_color(ColorTarget::Line, "#FF0000");
        let old = cell_of(&app, page_id, 1, "LineColor");
        app.sel_set = vec![(page_id, 2)];
        app.apply_palette_pick(ColorTarget::Line, &Pick::Literal("#FF0000".into()));
        let new = cell_of(&app, page_id, 2, "LineColor");
        assert_eq!(old.as_ref().and_then(|c| c.v.as_deref()), Some("#FF0000"),);
        assert_eq!(old, new, "the entry writes the identical Cell");
        assert!(new.as_ref().unwrap().f.is_none(), "V only, no F");
    }

    /// A theme pick commits (V, F) — F the THEMEVAL formula, V the
    /// engine's own evaluation — as ONE undo step, on the sheet cell
    /// and on the Character row.
    #[test]
    fn theme_pick_commits_the_formula_pair_as_one_step() {
        let (mut app, page_id) = app_with_two_selected_rects();
        let undo0 = app.debug_undo_len();
        let pick = Pick::Theme(ThemeSlot::Accent(5), ShadeStep::Lighter40);
        app.apply_palette_pick(ColorTarget::Fill, &pick);
        let c = cell_of(&app, page_id, 1, "FillForegnd").unwrap();
        assert_eq!(
            c.f.as_deref(),
            Some("THEMEGUARD(TINT(THEMEVAL(\"AccentColor5\"),48))"),
        );
        assert!(c.v.as_deref().unwrap_or("").starts_with('#'));
        assert_eq!(app.debug_undo_len(), undo0 + 1, "one undo step");
        // Text rides the Character row-0 write, carrying the pair too.
        app.apply_palette_pick(ColorTarget::Text, &pick);
        assert_eq!(app.debug_undo_len(), undo0 + 2, "one undo step");
        let ed = app.ed.as_ref().unwrap();
        let page = ed.doc.pages.iter().find(|p| p.id == page_id).unwrap();
        let color = page
            .shapes
            .iter()
            .find(|s| s.id == 1)
            .unwrap()
            .sheet
            .children
            .iter()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec) if sec.name == "Character" => {
                    sec.rows.first().and_then(|r| r.cell("Color"))
                }
                _ => None,
            })
            .expect("first-edit materialization seeds the Character row");
        assert!(!color.v.as_deref().unwrap_or_default().is_empty());
        assert_eq!(
            color.f.as_deref(),
            Some("THEMEGUARD(TINT(THEMEVAL(\"AccentColor5\"),48))")
        );
    }

    /// Use Default commits the witnessed fill form.
    #[test]
    fn use_default_commits_the_witnessed_fill_form() {
        let (mut app, page_id) = app_with_two_selected_rects();
        app.apply_palette_pick(ColorTarget::Fill, &Pick::Default);
        let c = cell_of(&app, page_id, 1, "FillForegnd").unwrap();
        assert_eq!(c.v.as_deref(), Some("#FFFFFF"));
        assert_eq!(
            c.f.as_deref(),
            Some("THEMEGUARD(THEMEVAL(\"BackgroundColor\"))")
        );
    }
}

/// C6's law, in-module: newest first, deduped (case-insensitively),
/// bounded at ten, garbage never enters — and a literal pick through
/// the commit entry pushes while Use Default does not.
#[cfg(test)]
mod recent_tests {
    use super::*;

    #[test]
    fn recent_push_is_newest_first_deduped_and_bounded() {
        let mut app = App::with_doc_opt(None);
        app.do_new();
        for hex in ["#FF0000", "#00b050", "#ff0000", "#123456"] {
            app.push_recent_color(hex);
        }
        assert_eq!(
            app.recent_colors,
            vec![
                "#123456".to_string(),
                "#FF0000".to_string(),
                "#00B050".to_string()
            ],
            "newest first, deduped case-insensitively, normalized"
        );
        for i in 0..RECENT_COLORS_CAP + 4 {
            app.push_recent_color(&format!("#{i:06X}"));
        }
        assert_eq!(app.recent_colors.len(), RECENT_COLORS_CAP, "bounded");
        assert_eq!(
            app.recent_colors[0],
            format!("#{:06X}", RECENT_COLORS_CAP + 3),
            "the newest leads"
        );
        assert!(
            !app.recent_colors.contains(&"#FF0000".to_string()),
            "the old entries fell off"
        );
    }

    #[test]
    fn garbage_never_enters_recent() {
        let mut app = App::with_doc_opt(None);
        app.do_new();
        for junk in ["", "nothex", "#12345", "#GGGGGG", "1234567"] {
            app.push_recent_color(junk);
        }
        assert!(
            app.recent_colors.is_empty(),
            "unparseable strings are skipped"
        );
    }

    #[test]
    fn explicit_picks_push_and_use_default_does_not() {
        let (mut app, page_id) = {
            let mut app = App::with_doc_opt(None);
            app.do_new();
            let sh = Shape {
                id: 1,
                ..Shape::default()
            };
            let page_id;
            {
                let ed = app.ed.as_mut().unwrap();
                page_id = ed.doc.pages[0].id;
                ed.doc.pages[0].shapes.push(sh);
            }
            app.sel = Some((page_id, 1));
            app.sel_set = vec![(page_id, 1)];
            (app, page_id)
        };
        app.apply_palette_pick(ColorTarget::Line, &Pick::Literal("#FF0000".into()));
        assert_eq!(app.recent_colors, vec!["#FF0000".to_string()]);
        app.apply_palette_pick(
            ColorTarget::Line,
            &Pick::Theme(ThemeSlot::Accent(1), ShadeStep::Base),
        );
        assert_eq!(
            app.recent_colors[0],
            slot_hex(&ThemeSchemeColors::default(), ThemeSlot::Accent(1)),
            "a theme pick pushes its resolved hex"
        );
        let len = app.recent_colors.len();
        app.apply_palette_pick(ColorTarget::Line, &Pick::Default);
        assert_eq!(
            app.recent_colors.len(),
            len,
            "Use Default is not an explicit colour pick"
        );
        let _ = page_id;
    }
}

/// C11's read law: uniform colour fills the bar, the none pattern
/// slashes, disagreement double-slashes, no selection reads none —
/// and the text target never slashes (it has no pattern cell).
#[cfg(test)]
mod color_ctx_tests {
    use super::*;
    use crate::ribbon::control::ColorBar;
    use vsdx::model::{Page, Section, Shape};

    fn shape_with(id: i64, cells: &[(&str, &str)]) -> Shape {
        let mut sh = Shape {
            id,
            ..Shape::default()
        };
        for (n, v) in cells {
            sh.sheet.set_cell(n, vsdx::Cell::value(*v));
        }
        sh
    }

    fn doc_with(shapes: Vec<Shape>) -> (vsdx::Document, vsdx::Page) {
        let mut doc = vsdx::Document::default();
        let page = vsdx::Page {
            id: 0,
            shapes,
            ..Page::default()
        };
        doc.pages.push(vsdx::Page {
            id: 0,
            ..Page::default()
        });
        (doc, page)
    }

    #[test]
    fn color_ctx_reads_uniform_none_mixed_and_empty() {
        let (doc, page) = doc_with(vec![
            shape_with(1, &[("FillForegnd", "#0070C0"), ("LineColor", "#FF0000")]),
            shape_with(2, &[("FillForegnd", "#0070C0"), ("LineColor", "#FF0000")]),
        ]);
        let shapes: Vec<&Shape> = page.shapes.iter().collect();
        let ctx = color_ctx_for(&doc, &page, &shapes);
        assert_eq!(
            ctx.fill,
            Some(ColorBar::Filled(
                egui::Color32::from_hex("#0070C0").unwrap()
            )),
            "a uniform colour fills the bar"
        );
        assert_eq!(
            ctx.line,
            Some(ColorBar::Filled(
                egui::Color32::from_hex("#FF0000").unwrap()
            )),
        );
        // No Character row anywhere: the text read is unreadable → no
        // bar (the text target has no none state to slash).
        assert_eq!(ctx.text, None);

        // A pattern 0 slashes; a colour disagreement double-slashes.
        let (doc, page) = doc_with(vec![
            shape_with(1, &[("FillForegnd", "#0070C0"), ("FillPattern", "0")]),
            shape_with(2, &[("FillForegnd", "#FF0000")]),
        ]);
        let shapes: Vec<&Shape> = page.shapes.iter().collect();
        let ctx = color_ctx_for(&doc, &page, &shapes);
        assert_eq!(
            ctx.fill,
            Some(ColorBar::DoubleSlashed),
            "colour vs none is mixed"
        );
        let (doc, page) = doc_with(vec![shape_with(1, &[("FillPattern", "0")])]);
        let shapes: Vec<&Shape> = page.shapes.iter().collect();
        let ctx = color_ctx_for(&doc, &page, &shapes);
        assert_eq!(ctx.fill, Some(ColorBar::Slashed), "the none read slashes");
        // An absent LinePattern resolves through the chain to the No
        // Style black — the bar shows what the renderer paints.
        assert_eq!(
            ctx.line,
            Some(ColorBar::Filled(
                egui::Color32::from_hex("#000000").unwrap()
            )),
            "the default solid line is a filled black bar, not none"
        );

        // The empty selection: no bar at all.
        let (doc, page) = doc_with(vec![shape_with(1, &[("FillForegnd", "#0070C0")])]);
        let ctx = color_ctx_for(&doc, &page, &[]);
        assert_eq!(ctx.fill, None, "no shapes read no bar");
    }

    #[test]
    fn text_bar_reads_the_character_row() {
        let mut sh = shape_with(1, &[]);
        let mut row = vsdx::model::Row::default();
        row.cells
            .push(("Color".into(), vsdx::Cell::value("#FF0000")));
        let mut sec = vsdx::model::Section {
            name: "Character".into(),
            ..Section::default()
        };
        sec.rows.push(row);
        sh.sheet
            .children
            .push(vsdx::model::SheetChild::Section(sec));
        let (doc, page) = doc_with(vec![sh]);
        let shapes: Vec<&Shape> = page.shapes.iter().collect();
        let ctx = color_ctx_for(&doc, &page, &shapes);
        assert_eq!(
            ctx.text,
            Some(ColorBar::Filled(
                egui::Color32::from_hex("#FF0000").unwrap()
            )),
            "the Character row-0 Color fills the text bar"
        );
    }
}
