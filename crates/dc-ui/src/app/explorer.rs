//! #212 (FS-044 / DS-019): the Drawing Explorer — the left-docked,
//! read-only document tree the Developer ribbon's Show/Hide checkbox
//! opens. Root = the document's file path; the spec's seven folders
//! (Foreground/Background Pages, Styles, Masters, Fill/Line Patterns,
//! Line Ends) expand in place. Contract deltas honoured: no layers
//! node, no context menu, no rename, and NO click-to-select/selection
//! sync — none are in FS-044.

use super::*;

/// The tree's expandable folders — FS-044's set, nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ExplorerFolder {
    ForegroundPages,
    BackgroundPages,
    Styles,
    Masters,
    FillPatterns,
    LinePatterns,
    LineEnds,
}

impl ExplorerFolder {
    /// The folder label (catalog id per folder).
    fn label(self, s: &'static crate::l10n::L10nLanguage) -> String {
        match self {
            ExplorerFolder::ForegroundPages => s.msg_foreground_pages(),
            ExplorerFolder::BackgroundPages => s.msg_background_pages(),
            ExplorerFolder::Styles => s.msg_styles(),
            ExplorerFolder::Masters => s.msg_masters(),
            ExplorerFolder::FillPatterns => s.msg_fill_patterns(),
            ExplorerFolder::LinePatterns => s.msg_line_patterns(),
            ExplorerFolder::LineEnds => s.msg_line_ends(),
        }
    }

    const ALL: [ExplorerFolder; 7] = [
        ExplorerFolder::ForegroundPages,
        ExplorerFolder::BackgroundPages,
        ExplorerFolder::Styles,
        ExplorerFolder::Masters,
        ExplorerFolder::FillPatterns,
        ExplorerFolder::LinePatterns,
        ExplorerFolder::LineEnds,
    ];
}

/// The row list under one folder (page names, style names, …) —
/// computed per frame from the document; the pane owns no cache.
fn folder_children(doc: &vsdx::model::Document, f: ExplorerFolder) -> Vec<String> {
    let is_bg = |p: &vsdx::model::Page| {
        p.attrs.iter().any(|(k, v)| k == "Background" && v == "1")
    };
    match f {
        ExplorerFolder::ForegroundPages => doc
            .pages
            .iter()
            .filter(|p| !is_bg(p))
            .map(|p| p.name.clone())
            .collect(),
        ExplorerFolder::BackgroundPages => doc
            .pages
            .iter()
            .filter(|p| is_bg(p))
            .map(|p| p.name.clone())
            .collect(),
        ExplorerFolder::Styles => doc
            .stylesheets
            .iter()
            .filter_map(|s| s.name_u.clone())
            .collect(),
        ExplorerFolder::Masters => doc
            .masters
            .iter()
            .filter_map(|m| m.name_u.clone())
            .collect(),
        // The pattern tables live on the DocumentSheet — named rows
        // by name, unnamed ones by row index.
        ExplorerFolder::FillPatterns => pattern_rows(doc, "FillPattern"),
        ExplorerFolder::LinePatterns => pattern_rows(doc, "LinePattern"),
        ExplorerFolder::LineEnds => pattern_rows(doc, "LineEnd"),
    }
}

/// The DocumentSheet pattern rows for one table (`FillPattern`,
/// `LinePattern`, `LineEnd`), by row name or index.
fn pattern_rows(doc: &vsdx::model::Document, section: &str) -> Vec<String> {
    doc.sheet
        .section(section, 0)
        .map(|s| {
            s.rows
                .iter()
                .map(|r| match &r.n {
                    Some(n) => n.clone(),
                    None => format!("#{}", r.ix),
                })
                .collect()
        })
        .unwrap_or_default()
}

impl App {
    /// DS-019's panel body, painted inside the docked `Ui` from
    /// `draw.rs`: the rotated title column on the reading side, the
    /// tree in a both-axes scroll (the horizontal bar appears when
    /// the file path outgrows the panel), and the footer's pin +
    /// close. `close` asks the caller to flip the flag.
    pub(super) fn drawing_explorer_panel(&mut self, ui: &mut Ui) {
        let t = theme::shell_tokens(ui.visuals());
        let strs = crate::i18n::strs();
        let rtl = crate::i18n::rtl();
        let body_dir = if rtl {
            egui::Layout::right_to_left(egui::Align::Min)
        } else {
            egui::Layout::left_to_right(egui::Align::Min)
        };
        let mut close = false;
        ui.with_layout(body_dir, |ui| {
            // -- the rotated title (DS-019): "DRAWING EXPLORER",
            // 90° CCW, blue, semibold, reading bottom-to-top in the
            // narrow column on the pane's opening side.
            {
                let title_h = ui.available_height();
                let (tr, _) =
                    ui.allocate_exact_size(egui::vec2(20.0, title_h), egui::Sense::hover());
                let title = strs.msg_drawing_explorer().to_uppercase();
                let gal = ui.painter().layout(
                    title,
                    egui::FontId::new(11.0, egui::FontFamily::Name("dc-semibold".into())),
                    if ui.visuals().dark_mode {
                        theme::lift_for_dark(EXPLORER_TITLE)
                    } else {
                        EXPLORER_TITLE
                    },
                    f32::INFINITY,
                );
                // -90° in egui's clockwise-positive convention is 90°
                // CCW on screen; the shape's pos anchors the text
                // START, so it sits at the column's bottom.
                let shape = egui::epaint::TextShape::new(
                    egui::pos2(tr.center().x + gal.size().y / 2.0, tr.bottom() - 3.0),
                    gal,
                    if ui.visuals().dark_mode {
                        theme::lift_for_dark(EXPLORER_TITLE)
                    } else {
                        EXPLORER_TITLE
                    },
                )
                .with_angle(-std::f32::consts::FRAC_PI_2);
                ui.painter().add(shape);
            }
            // -- the tree + footer column.
            ui.vertical(|ui| {
                let ed = self.ed.as_ref();
                // Leave the footer its strip (DS-019): the scroll area
                // takes everything above it, never squeezing it out.
                let tree_h = (ui.available_height() - 20.0).max(40.0);
                egui::ScrollArea::both()
                    .id_salt("dc-explorer-tree")
                    .max_height(tree_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            // The root: the document's file path with a
                            // document glyph.
                            let root = self
                                .path
                                .to_string_lossy()
                                .into_owned();
                            let root = if root.is_empty() {
                                strs.msg_untitled()
                            } else {
                                root
                            };
                            let (rr, rresp) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 20.0),
                                egui::Sense::hover(),
                            );
                            rresp.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Label,
                                    true,
                                    root.as_str(),
                                )
                            });
                            explorer_doc_glyph(ui, rr.left_top() + egui::vec2(2.0, 2.0));
                            explorer_text(
                                ui,
                                rr,
                                &root,
                                20.0,
                                t.label,
                                true,
                            );
                            // The folders.
                            let mut toggles: Vec<ExplorerFolder> = Vec::new();
                            if let Some(ed) = ed {
                                for f in ExplorerFolder::ALL {
                                    let open =
                                        self.explorer_expanded.contains(&f);
                                    let label = f.label(strs);
                                    let (fr, fresp) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 20.0),
                                        egui::Sense::click(),
                                    );
                                    fresp.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            label.as_str(),
                                        )
                                    });
                                    if fresp.clicked() {
                                        toggles.push(f);
                                    }
                                    let hot = fresp.hovered();
                                    explorer_toggle(ui, fr.left_top() + egui::vec2(4.0, 5.0), open);
                                    explorer_folder(ui, fr.left_top() + egui::vec2(18.0, 2.0));
                                    explorer_text(
                                        ui,
                                        fr,
                                        &label,
                                        36.0,
                                        t.label,
                                        hot || open,
                                    );
                                    if open {
                                        for child in
                                            folder_children(&ed.doc, f)
                                        {
                                            let (cr, cresp) = ui.allocate_exact_size(
                                                egui::vec2(ui.available_width(), 18.0),
                                                egui::Sense::hover(),
                                            );
                                            cresp.widget_info(|| {
                                                egui::WidgetInfo::labeled(
                                                    egui::Role::Label,
                                                    true,
                                                    child.as_str(),
                                                )
                                            });
                                            explorer_leaf(ui, cr.left_top() + egui::vec2(22.0, 3.0));
                                            explorer_text(
                                                ui,
                                                cr,
                                                &child,
                                                38.0,
                                                t.label,
                                                false,
                                            );
                                        }
                                    }
                                }
                            }
                            // Apply toggles after the immutable borrow.
                            for f in toggles {
                                if !self.explorer_expanded.remove(&f) {
                                    self.explorer_expanded.insert(f);
                                }
                            }
                        });
                    });
                // -- the footer (DS-019): small, low-contrast,
                // right-aligned pin + close.
                let foot_dir = if rtl {
                    egui::Layout::left_to_right(egui::Align::Center)
                } else {
                    egui::Layout::right_to_left(egui::Align::Center)
                };
                ui.with_layout(foot_dir, |ui| {
                    let pin_tip = strs.msg_drawing_explorer_pin_tip();
                    let (pr, presp) = ui.allocate_exact_size(
                        egui::vec2(18.0, 16.0),
                        egui::Sense::click(),
                    );
                    presp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            false,
                            pin_tip.as_str(),
                        )
                    });
                    let _ = presp.clone().on_hover_text(pin_tip);
                    crate::ribbon::Icon::Pin.paint(ui, pr.shrink(2.0), false);
                    let close_tip = strs.msg_drawing_explorer_close_tip();
                    let (xr, xresp) = ui.allocate_exact_size(
                        egui::vec2(18.0, 16.0),
                        egui::Sense::click(),
                    );
                    xresp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            close_tip.as_str(),
                        )
                    });
                    let xresp = xresp.on_hover_text(close_tip);
                    if xresp.hovered() {
                        ui.painter().rect_filled(xr, 2, t.ribbon_hover);
                    }
                    crate::ribbon::Icon::WindowClose.paint(ui, xr.shrink(2.0), true);
                    if xresp.clicked() {
                        close = true;
                    }
                });
            });
        });
        if close {
            self.drawing_explorer_open = false;
        }
    }
}

/// DS-014/DS-019 blue: the explorer title rides the same steel blue
/// as the active tab.
const EXPLORER_TITLE: egui::Color32 = egui::Color32::from_rgb(0x2A, 0x53, 0xA0);

/// A small document glyph for the root row (cleanroom: ours).
fn explorer_doc_glyph(ui: &mut Ui, at: egui::Pos2) {
    let p = ui.painter();
    let r = egui::Rect::from_min_size(at, egui::vec2(15.0, 16.0));
    p.rect_filled(r, 1.5, egui::Color32::WHITE);
    p.rect_stroke(
        r,
        1.5,
        egui::Stroke::new(1.1, egui::Color32::from_rgb(0x8a, 0x9a, 0xb0)),
        egui::StrokeKind::Middle,
    );
    // The folded corner + two text lines.
    p.line(
        vec![
            egui::pos2(r.right() - 4.0, r.top()),
            egui::pos2(r.right(), r.top() + 4.0),
        ],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(0x8a, 0x9a, 0xb0)),
    );
    p.line(
        vec![
            egui::pos2(r.left() + 3.0, r.top() + 7.0),
            egui::pos2(r.right() - 3.0, r.top() + 7.0),
        ],
        egui::Stroke::new(1.0, egui::Color32::from_gray(0x60)),
    );
    p.line(
        vec![
            egui::pos2(r.left() + 3.0, r.top() + 10.0),
            egui::pos2(r.right() - 3.0, r.top() + 10.0),
        ],
        egui::Stroke::new(1.0, egui::Color32::from_gray(0x60)),
    );
}

/// DS-019's yellow folder glyph.
fn explorer_folder(ui: &mut Ui, at: egui::Pos2) {
    let p = ui.painter();
    let fill = egui::Color32::from_rgb(0xF7, 0xD1, 0x6B);
    let edge = egui::Color32::from_rgb(0xC8, 0xA1, 0x41);
    // The tab ...
    p.rect_filled(
        egui::Rect::from_min_size(at, egui::vec2(7.0, 4.0)),
        1.0,
        fill,
    );
    // ... and the body.
    p.rect_filled(
        egui::Rect::from_min_size(at + egui::vec2(0.0, 3.0), egui::vec2(15.0, 10.0)),
        1.0,
        fill,
    );
    p.rect_stroke(
        egui::Rect::from_min_size(at + egui::vec2(0.0, 3.0), egui::vec2(15.0, 10.0)),
        1.0,
        egui::Stroke::new(0.9, edge),
        egui::StrokeKind::Middle,
    );
    p.rect_stroke(
        egui::Rect::from_min_size(at, egui::vec2(7.0, 4.0)),
        1.0,
        egui::Stroke::new(0.9, edge),
        egui::StrokeKind::Middle,
    );
}

/// A leaf row's small page glyph.
fn explorer_leaf(ui: &mut Ui, at: egui::Pos2) {
    let p = ui.painter();
    let r = egui::Rect::from_min_size(at, egui::vec2(11.0, 13.0));
    p.rect_filled(r, 1.0, egui::Color32::WHITE);
    p.rect_stroke(
        r,
        1.0,
        egui::Stroke::new(0.9, egui::Color32::from_rgb(0x8a, 0x9a, 0xb0)),
        egui::StrokeKind::Middle,
    );
}

/// The `+`/`-` expand toggle square (DS-019).
fn explorer_toggle(ui: &mut Ui, at: egui::Pos2, open: bool) {
    let p = ui.painter();
    let r = egui::Rect::from_min_size(at, egui::vec2(10.0, 10.0));
    p.rect_filled(r, 1.5, egui::Color32::WHITE);
    p.rect_stroke(
        r,
        1.5,
        egui::Stroke::new(0.9, egui::Color32::from_rgb(0x9a, 0x9a, 0x9a)),
        egui::StrokeKind::Middle,
    );
    let c = r.center();
    p.line(
        vec![
            egui::pos2(c.x - 2.6, c.y),
            egui::pos2(c.x + 2.6, c.y),
        ],
        egui::Stroke::new(1.1, egui::Color32::from_rgb(0x50, 0x50, 0x50)),
    );
    if !open {
        p.line(
            vec![
                egui::pos2(c.x, c.y - 2.6),
                egui::pos2(c.x, c.y + 2.6),
            ],
            egui::Stroke::new(1.1, egui::Color32::from_rgb(0x50, 0x50, 0x50)),
        );
    }
}

/// One tree row's text — painted galley, named for screen readers by
/// the callers (#56).
fn explorer_text(ui: &mut Ui, row: egui::Rect, text: &str, x_off: f32, color: egui::Color32, strong: bool) {
    let gal = ui.painter().layout(
        text.to_string(),
        if strong {
            egui::FontId::new(10.5, egui::FontFamily::Name("dc-semibold".into()))
        } else {
            egui::FontId::proportional(10.5)
        },
        color,
        f32::INFINITY,
    );
    let rtl = crate::i18n::rtl();
    let x = if rtl {
        row.right() - x_off - gal.size().x
    } else {
        row.left() + x_off
    };
    ui.painter().galley(
        egui::pos2(x, row.center().y - gal.size().y / 2.0),
        gal,
        egui::Color32::WHITE,
    );
}
