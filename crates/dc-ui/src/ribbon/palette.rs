//! #454 C7 (DS-025): the in-ribbon colour palette — the sectioned
//! popup hanging off the Fill, Line and Font Color buttons. Sections
//! top to bottom: Use Default · Theme Colors (the 10×6 grid) ·
//! Standard Colors · Recent Colors (hidden while empty) ·
//! No Fill / No Line (Fill/Line menus only) · More Colors… — the
//! raster order (§5.1; Variant Colors and the Options… rows are NOT
//! built, 454-D2, #709/#710). App-free paint: the caller resolves the
//! swatch colors against the document's scheme (app/colordrop) and
//! hands the strings in pre-localized; the palette reports
//! [`PalettePick`]s through `on_pick` and the app commits (C5's
//! entry).

use egui::{Color32, Sense, Ui};

/// What one palette interaction reports to the app. Standard/Recent
/// swatches ride [`PalettePick::Literal`] (the `V`-only write);
/// theme swatches report their (column, row) and the app maps them to
/// its slot/step forms (colordrop); Use Default, the none row and
/// More Colors… are their own rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PalettePick {
    /// The Use Default row — the target's theme-default formula.
    UseDefault,
    /// A Theme Colors grid swatch, (column, row) — column 0–9 left to
    /// right (Background 1, Text 1, Background 2, Text 2, Accent 1–6),
    /// row 0–5 top to bottom (base, Lighter 80/60/40, Darker 25/50).
    Theme { col: usize, row: usize },
    /// A Standard or Recent swatch's hex (`#RRGGBB`).
    Literal(String),
    /// The No Fill / No Line row (pattern 0).
    None,
    /// The More Colors… row — opens the picker window (C9).
    MoreColors,
}

/// The palette's content — resolved state and pre-localized strings.
/// Built per open by the app (C10); the paint is a pure function of
/// it.
pub struct PaletteParams<'a> {
    /// Section headers.
    pub use_default: String,
    pub theme_colors: String,
    pub standard_colors: String,
    pub recent_colors: String,
    /// The No Fill / No Line row's label; `None` hides the row (the
    /// Text menu carries none).
    pub none_label: Option<String>,
    /// The More Colors… row's label.
    pub more_colors: String,
    /// The theme grid, ROW-major: six rows of ten resolved swatches,
    /// base row first (C0 §2/§3's geometry).
    pub grid: &'a [Vec<Color32>],
    /// The grid swatches' accessible names, aligned to `grid` (C8 —
    /// "Accent 1, Darker 25%" from the catalogs).
    pub grid_names: &'a [Vec<String>],
    /// The ten Standard swatches: (hex, accessible name).
    pub standard: &'a [(String, String)],
    /// Recent Colors, newest first; the section hides while empty.
    pub recent: &'a [String],
    /// The selection's current colour — its swatch carries the accent
    /// outline (DS-025). `None` paints no outline (nothing selected
    /// or the selection reads no colour).
    pub current: Option<Color32>,
}

/// The swatch pitch: 18 px cells (the rasters' tight grid at the
/// shell's scale); the grid rows separate by the layout spacing.
const SWATCH: f32 = 18.0;

/// Paint the palette inside its popup and report picks through
/// `on_pick`. Every commit closes the popup (the caller's rows use
/// the dropdown rows' close law; here a click closes through
/// `Popup::close_all` after the callback — invariant I5).
pub fn palette_ui(ui: &mut Ui, p: &PaletteParams, on_pick: &mut dyn FnMut(PalettePick)) {
    let t = crate::theme::shell_tokens(ui.visuals());
    let mut pick = |ui: &mut Ui, pick: PalettePick| {
        on_pick(pick);
        egui::Popup::close_all(ui.ctx());
    };
    // RTL (C8): every swatch row paints toward the reading start —
    // under `fa` the grid MIRRORS, its column 0 at the right edge,
    // while the reported (col, row) stays LOGICAL (the same array
    // order either way). The popup side itself is the caller's anchor
    // choice (C10).
    let rtl = crate::i18n::rtl();
    let swatch_row = |ui: &mut Ui, paint: &mut dyn FnMut(&mut Ui)| {
        if rtl {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                paint(ui)
            });
        } else {
            ui.horizontal(|ui| paint(ui));
        }
    };

    // Use Default: the outlined current-value swatch at the reading
    // start (all three rasters), the label beside it.
    swatch_row(ui, &mut |ui| {
        let (g, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), Sense::hover());
        let sw = egui::Rect::from_center_size(g.center(), egui::vec2(14.0, 14.0));
        ui.painter()
            .rect_filled(sw, 2.0, p.current.unwrap_or(Color32::WHITE));
        ui.painter().rect_stroke(
            sw,
            2.0,
            egui::Stroke::new(1.0, Color32::from_gray(120)),
            egui::StrokeKind::Middle,
        );
        // Sized to its label (not row-filling): the label sits beside
        // the lead swatch, the way the rasters carry it.
        if ui
            .add(egui::Button::new(
                egui::RichText::new(p.use_default.clone()).size(11.5),
            ))
            .clicked()
        {
            pick(ui, PalettePick::UseDefault);
        }
    });

    section_header(ui, &p.theme_colors);
    let names = |row: usize, col: usize| -> String {
        p.grid_names
            .get(row)
            .and_then(|r| r.get(col))
            .cloned()
            .unwrap_or_default()
    };
    for (row, cells) in p.grid.iter().enumerate() {
        swatch_row(ui, &mut |ui| {
            for (col, color) in cells.iter().enumerate() {
                swatch(
                    ui,
                    *color,
                    names(row, col),
                    p.current == Some(*color),
                    &mut |ui| {
                        pick(ui, PalettePick::Theme { col, row });
                    },
                );
            }
        });
    }

    section_header(ui, &p.standard_colors);
    swatch_row(ui, &mut |ui| {
        for (hex, name) in p.standard {
            let color = Color32::from_hex(hex).unwrap_or(Color32::GRAY);
            swatch(
                ui,
                color,
                name.clone(),
                p.current == Some(color),
                &mut |ui| pick(ui, PalettePick::Literal(hex.clone())),
            );
        }
    });

    if !p.recent.is_empty() {
        section_header(ui, &p.recent_colors);
        swatch_row(ui, &mut |ui| {
            for hex in p.recent {
                let color = Color32::from_hex(hex).unwrap_or(Color32::GRAY);
                swatch(
                    ui,
                    color,
                    hex.clone(),
                    p.current == Some(color),
                    &mut |ui| pick(ui, PalettePick::Literal(hex.clone())),
                );
            }
        });
    }

    if let Some(label) = &p.none_label {
        if button_row(ui, label.clone()).clicked() {
            pick(ui, PalettePick::None);
        }
    }
    if button_row(ui, p.more_colors.clone()).clicked() {
        pick(ui, PalettePick::MoreColors);
    }
    let _ = t;
}

/// A section header — the grey, slightly larger label the rasters
/// carry between rules.
fn section_header(ui: &mut Ui, label: &str) {
    ui.separator();
    ui.weak(egui::RichText::new(label).size(12.0));
}

/// A full-width menu-style row. Returns the click.
fn button_row(ui: &mut Ui, label: String) -> egui::Response {
    ui.add(
        egui::Button::new(egui::RichText::new(label).size(11.5))
            .min_size(egui::vec2(ui.available_width(), 20.0)),
    )
}

/// One swatch: the filled cell, its hairline, the hover outline, the
/// current-colour accent outline, its accessible name, and the click.
fn swatch(
    ui: &mut Ui,
    color: Color32,
    name: String,
    is_current: bool,
    on_click: &mut dyn FnMut(&mut Ui),
) {
    let t = crate::theme::shell_tokens(ui.visuals());
    let (r, resp) = ui.allocate_exact_size(egui::vec2(SWATCH, SWATCH), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    let painter = ui.painter();
    painter.rect_filled(r, 2.0, color);
    painter.rect_stroke(
        r,
        2.0,
        egui::Stroke::new(1.0, Color32::from_gray(120)),
        egui::StrokeKind::Middle,
    );
    if is_current {
        // The current colour's accent outline (DS-025) — over the
        // hairline, two pixels in from the cell so it reads on both
        // light and dark neighbours.
        painter.rect_stroke(
            r.shrink(1.0),
            2.0,
            egui::Stroke::new(2.0, t.accent),
            egui::StrokeKind::Middle,
        );
    }
    if resp.hovered() || resp.has_focus() {
        // Hover outlines the swatch (DS-025); keyboard focus shows
        // the same ring so Enter's target is visible with the
        // pointer elsewhere (CodeRabbit on PR #724).
        painter.rect_stroke(
            r,
            2.0,
            egui::Stroke::new(1.5, t.label),
            egui::StrokeKind::Middle,
        );
    }
    if resp.clicked() {
        on_click(ui);
    }
}
