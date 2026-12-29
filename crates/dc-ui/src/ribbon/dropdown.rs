//! The ribbon dropdown's row model (#452 A6, DS-024): the flyout rows
//! gain check marks, the current-value accent mark, leading icon and
//! painted-sample columns, nested submenus and the right-aligned
//! shortcut hint column. Defaults reproduce the pre-#452 plain label
//! row exactly — the A7 painter composes the new columns AROUND the
//! same `egui::Button`, so plain rows stay pixel-identical.

use egui::Ui;

use super::control::ToggleState;
use super::{Action, Icon};

/// The reserved leading-column width (check / icon / sample): wide
/// enough for the 18 px icon tier and the check glyph (DS-024).
const GUTTER_W: f32 = 22.0;
/// The label elision cap — a furnished row's label elides with an
/// ellipsis past this width instead of growing the popup unboundedly
/// (Visio's dropdowns stay narrow; the German length audit's rule).
const LABEL_CAP: f32 = 240.0;
/// Past this many rows a menu scrolls instead of growing (A9, the
/// `fmt_dropdown` precedent — the arrow gallery's rule).
pub(crate) const TALL_CAP: usize = 24;

/// Paint a menu's rows inside its popup (#452 A7, DS-024). Menus
/// without furniture (no check/icon/sample row, no hint) keep the
/// pre-#452 plain-row path EXACTLY — the A1 golden's
/// byte-for-byte referee; furnished menus compose the leading
/// column, the hint column and the current-value accent AROUND the
/// same `egui::Button` label widget.
pub(crate) fn rows(ui: &mut Ui, entries: &[MenuEntry], on_pick: &mut dyn FnMut(&MenuEntry)) {
    // One leading column for every row when ANY row leads with
    // furniture (a checked sibling reserves the column — the
    // task-panes raster; an all-off menu paints no column).
    let reserve = entries
        .iter()
        .any(|e| e.check != ToggleState::Off || e.icon.is_some() || e.sample.is_some());
    // A lone .current() row also takes the furnished painter —
    // plain_row never reads the mark (CodeRabbit on #452).
    let furnished = reserve || entries.iter().any(|e| e.hint.is_some() || e.current);
    let mut paint = |ui: &mut Ui, e: &MenuEntry| {
        if e.separator {
            ui.separator();
        }
        if !e.submenu.is_empty() && e.enabled {
            // A cascade row: the arrow IS the trailing slot (a hint
            // would collide with it — hints belong to leaf rows).
            submenu_row(ui, e, reserve, on_pick);
        } else if furnished {
            furnished_row(ui, e, reserve, on_pick);
        } else {
            plain_row(ui, e, on_pick);
        }
    };
    if entries.len() > TALL_CAP {
        // A9: a tall list scrolls with an always-visible bar instead
        // of growing past the screen (the `fmt_dropdown` precedent).
        // Wheel and keyboard focus both scroll — egui scrolls a
        // focused widget into view.
        egui::ScrollArea::vertical()
            .max_height(TALL_CAP as f32 * 20.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show(ui, |ui| {
                for e in entries {
                    paint(ui, e);
                }
            });
    } else {
        for e in entries {
            paint(ui, e);
        }
    }
}

/// Whether a menu's row count trips the scroll cap — the popup's
/// close behavior switches with it (a scrollbar drag must not
/// dismiss the flyout; the `fmt_dropdown` rule).
pub(crate) fn is_tall(entries: &[MenuEntry]) -> bool {
    entries.len() > TALL_CAP
}

/// The pre-#452 row, verbatim (plus I5's explicit close): the plain
/// flyout's pixels do not move.
fn plain_row(ui: &mut Ui, e: &MenuEntry, on_pick: &mut dyn FnMut(&MenuEntry)) {
    let b = ui.add_enabled(
        e.enabled,
        egui::Button::new(egui::RichText::new(&e.label).size(11.5)),
    );
    scroll_focused_into_view(&b);
    hover_tip(&b, e);
    if b.clicked() {
        on_pick(e);
        egui::Popup::close_all(ui.ctx());
    }
}

/// A9: keyboard focus must reach every row of a tall list — egui
/// 0.38 does not scroll a focused button into view on its own, so a
/// focused row asks. A no-op outside scroll areas (and when nothing
/// has focus), so the plain paths' pixels never move.
fn scroll_focused_into_view(b: &egui::Response) {
    // Only on the frame focus ARRIVES: a per-frame re-issue would
    // fight the user's wheel for the scroll target.
    if b.gained_focus() {
        // No animation: an instant, deterministic jump (a menu row
        // is a navigation step, not a showcase).
        b.scroll_to_me_animation(
            Some(egui::Align::Center),
            egui::style::ScrollAnimation::none(),
        );
    }
}

/// A disabled entry's tip reads on hover — the only way a greyed
/// command can say what it is (the pre-#452 rule, shared).
fn hover_tip(b: &egui::Response, e: &MenuEntry) {
    match (&e.tip, e.enabled) {
        (Some(tip), true) => {
            b.clone().on_hover_text(tip);
        }
        (Some(tip), false) => {
            b.clone().on_disabled_hover_text(tip);
        }
        (None, _) => {}
    }
}

/// A row with DS-024 furniture: the reserved leading column (check /
/// icon / sample), the same `egui::Button` label (elided past the
/// cap), the right-aligned hint column, and the current-value
/// accent mark over the row's extent.
fn furnished_row(ui: &mut Ui, e: &MenuEntry, reserve: bool, on_pick: &mut dyn FnMut(&MenuEntry)) {
    ui.horizontal(|ui| {
        let mut row = egui::Rect::NOTHING;
        if reserve {
            let (g, _) = ui.allocate_exact_size(egui::vec2(GUTTER_W, 18.0), egui::Sense::hover());
            paint_leading(ui, g, e);
            row = row.union(g);
        }
        let label = elide(ui, &e.label, LABEL_CAP);
        let b = ui.add_enabled(
            e.enabled,
            egui::Button::new(egui::RichText::new(label).size(11.5)),
        );
        scroll_focused_into_view(&b);
        hover_tip(&b, e);
        row = row.union(b.rect);
        if let Some(hint) = &e.hint {
            // The trailing shortcut-hint column, right-aligned in the
            // row's remaining width.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(egui::RichText::new(hint.clone()).size(10.0));
            });
        }
        if e.current {
            // The current-value accent mark: a light tint plus an
            // outline over the whole row (the orientation raster's
            // selection box; translucent, so the label reads
            // through).
            let t = crate::theme::shell_tokens(ui.visuals());
            ui.painter()
                .rect_filled(row, 2.0, t.ribbon_selected.gamma_multiply(0.18));
            ui.painter().rect_stroke(
                row,
                2.0,
                egui::Stroke::new(1.0, t.ribbon_selected_edge),
                egui::StrokeKind::Middle,
            );
        }
        if b.clicked() {
            on_pick(e);
            egui::Popup::close_all(ui.ctx());
        }
    });
}

/// A cascade row (A8, DS-024): the row button with a trailing ▶
/// (mirrored ◀ under RTL), opening a NESTED popup beside itself —
/// the side that fits, with the mirrored side as the flip
/// alternative at the screen edge. The submenu's rows ride the same
/// [`rows`] painter, so a commit anywhere closes the whole chain
/// (every pick's `Popup::close_all`).
fn submenu_row(ui: &mut Ui, e: &MenuEntry, reserve: bool, on_pick: &mut dyn FnMut(&MenuEntry)) {
    let rtl = crate::i18n::rtl();
    ui.horizontal(|ui| {
        if reserve {
            let (g, _) = ui.allocate_exact_size(egui::vec2(GUTTER_W, 18.0), egui::Sense::hover());
            paint_leading(ui, g, e);
        }
        let label = elide(ui, &e.label, LABEL_CAP);
        let btn = ui.add_enabled(
            e.enabled,
            egui::Button::new(egui::RichText::new(label).size(11.5)),
        );
        scroll_focused_into_view(&btn);
        hover_tip(&btn, e);
        // The cascade arrow, trailing (leading under RTL) — the
        // small caret's own geometry.
        let t = crate::theme::shell_tokens(ui.visuals());
        let ink = if e.enabled {
            t.tab_text_inactive
        } else {
            egui::Color32::from_gray(185)
        };
        let br = btn.rect;
        let c = if rtl {
            egui::pos2(br.left() + 5.0, br.center().y)
        } else {
            egui::pos2(br.right() - 5.0, br.center().y)
        };
        let d = if rtl { -2.5 } else { 2.5 };
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(c.x - d, c.y - 3.0),
                egui::pos2(c.x - d, c.y + 3.0),
                egui::pos2(c.x + d, c.y),
            ],
            ink,
            egui::Stroke::NONE,
        ));
        // The nested popup (A8): beside the row — RIGHT under LTR,
        // the mirrored LEFT under `fa` — flipping to the other side
        // (and below) when the screen edge leaves no room. It is a
        // FORCED-open popup (egui's own submenu route): the popup
        // memory holds ONE popup per viewport, so the PARENT flyout
        // keeps its slot and this cascade's open state is the row's
        // hover, bridged by the popup's last-frame rect (egui's
        // `was_open_last_frame` read) so the pointer can cross into
        // it. The chain closes through the picks' `close_all` and the
        // parent's own close (nothing paints the cascade without it).
        let sub_id = btn.id.with("dc-ribbon-submenu");
        // Anchor the cascade at the PARENT MENU's rect (not the
        // narrow row button — the child would open over the menu's
        // own area; CodeRabbit on #452): the child lands beside the
        // menu, below-and-aligned with it (the A0 evidence: "nested
        // to the SIDE of its parent row, below-and-aligned with the
        // parent menu").
        let menu_rect = ui.max_rect();
        // THE SIDE THAT FITS, decided here rather than through egui's
        // alternatives: an Area's first-frame placement (sized 0×0,
        // so "everything fits") is sticky, and the later re-anchoring
        // never flips it (CodeRabbit on #452). The decision uses the
        // menu's edge and the child's known width (the last frame's,
        // floored at the 150px min).
        let sub_w = ui
            .ctx()
            .read_response(sub_id)
            .map_or(150.0, |r| r.rect.width().max(150.0));
        let screen = ui.clip_rect();
        let (align, alts): (egui::RectAlign, Vec<egui::RectAlign>) = if rtl {
            let fits_left = menu_rect.left() >= sub_w;
            (
                if fits_left {
                    egui::RectAlign::LEFT_START
                } else {
                    egui::RectAlign::RIGHT_START
                },
                vec![egui::RectAlign::BOTTOM_START],
            )
        } else {
            let fits_right = menu_rect.right() + sub_w <= screen.right();
            (
                if fits_right {
                    egui::RectAlign::RIGHT_START
                } else {
                    egui::RectAlign::LEFT_START
                },
                vec![egui::RectAlign::BOTTOM_START],
            )
        };
        let pointer = ui.ctx().pointer_hover_pos();
        let sub_rect = ui.ctx().read_response(sub_id).map(|r| r.rect);
        // The pointer BRIDGE: the cascade opens beside the whole
        // menu, so the pointer crosses unused row space (and the
        // popup margin) between the row button and the child — a
        // hover-only condition would close the chain mid-crossing.
        // It stays open while the pointer rides the ROW's vertical
        // band across the menu∪child span (the classic submenu
        // hover bridge; CodeRabbit on #452).
        let bridged = match (pointer, sub_rect) {
            (Some(p), Some(sub)) => {
                sub.contains(p)
                    || (btn.rect.y_range().contains(p.y)
                        && p.x >= menu_rect.left().min(sub.left())
                        && p.x <= menu_rect.right().max(sub.right()))
            }
            _ => false,
        };
        // KEYBOARD activation (URS-1217 — no mouse-only gesture):
        // Enter/Space on the focused row fires the button's
        // `clicked` (egui synthesizes it for keyboard activation),
        // opening the cascade; it stays open while the row — or
        // anything inside the child — holds keyboard focus (the
        // keyboard twin of the pointer bridge; CodeRabbit on #452).
        let kb_key = sub_id.with("kb-open");
        let mut kb_open = ui.data_mut(|d| d.get_temp::<bool>(kb_key)).unwrap_or(false);
        if btn.clicked() {
            kb_open = true;
        }
        let focus_in_child = ui.ctx().memory(|mem| mem.focused()).is_some_and(|fid| {
            sub_rect.is_some_and(|sr| {
                ui.ctx()
                    .read_response(fid)
                    .is_some_and(|fr| sr.contains(fr.rect.center()))
            })
        });
        if kb_open && !btn.has_focus() && !focus_in_child {
            kb_open = false;
        }
        ui.data_mut(|d| d.insert_temp(kb_key, kb_open));
        let open = e.enabled && (btn.hovered() || bridged || kb_open);
        if open {
            // Register the open cascade with the parent menu's state
            // (egui's own submenu rule): the parent then knows a
            // submenu is open and does not close on this row's click.
            egui::menu::MenuState::from_ui(ui, |state, _| {
                state.open_item = Some(sub_id);
            });
        }
        let mut popup = egui::Popup::from_response(&btn)
            .id(sub_id)
            .kind(egui::PopupKind::Menu)
            .open(open)
            .anchor(menu_rect)
            .align(align)
            .align_alternatives(&alts)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks);
        // Vertical rows either way (a right_to_left layout would
        // stack the rows side-by-side — CodeRabbit on #452); RTL
        // cross-aligns right.
        popup = if rtl {
            popup.layout(egui::Layout::top_down(egui::Align::Max))
        } else {
            popup.layout(egui::Layout::top_down_justified(egui::Align::Min))
        };
        popup.show(|ui| {
            ui.set_min_width(150.0);
            rows(ui, &e.submenu, on_pick);
        });
    });
}

/// The leading column's content: the check glyph (On/Mixed), the
/// icon, or the sample's reserved slot (A11 paints through dc's
/// primitives; until then the slot reserves the column).
fn paint_leading(ui: &Ui, g: egui::Rect, e: &MenuEntry) {
    let t = crate::theme::shell_tokens(ui.visuals());
    let ink = if e.enabled { t.label } else { t.label_disabled };
    if let Some(icon) = e.icon {
        icon.paint(ui, g, e.enabled);
    } else if let Some(sample) = e.sample {
        paint_sample(ui, g, sample, ink);
    } else if e.check == super::control::ToggleState::On {
        // The checkbox tier's tick, sized to the gutter.
        let c = g.center();
        ui.painter().line(
            vec![
                egui::pos2(c.x - 4.0, c.y + 0.5),
                egui::pos2(c.x - 1.5, c.y + 3.0),
                egui::pos2(c.x + 4.3, c.y - 3.2),
            ],
            egui::Stroke::new(1.6, ink),
        );
    } else if e.check == super::control::ToggleState::Mixed {
        // The indeterminate dash.
        let c = g.center();
        ui.painter().line_segment(
            [egui::pos2(c.x - 3.5, c.y), egui::pos2(c.x + 3.5, c.y)],
            egui::Stroke::new(1.6, ink),
        );
    }
}

/// Sample display scales: the renderer's geometry at legible sizes
/// (A11). Weight samples keep TRUE relative thickness at 150 px/in —
/// the hairline nominal reads ≈1.6 px, the 0.02 in default 3 px. Dash
/// samples stroke a 0.02 in line and scale the on/off lengths at
/// 40 px/in so a 7/5 pattern fits two periods in the strip. Arrow
/// glyphs keep their TRUE relative unit sizes (the gallery's identity
/// — a len-1 V vs a len-3 chevron) at a scale where the widest glyph
/// (6 units) fills the strip.
const WEIGHT_PX_PER_IN: f32 = 150.0;
const DASH_PX_PER_IN: f32 = 40.0;
const DASH_SAMPLE_WEIGHT_IN: f64 = 0.02;
const HEAD_PEN_PX: f32 = 1.2;

/// Paint a row's sample through dc's public primitives (A10) —
/// "as the renderer actually draws them, not as text" (DS-024): the
/// real dash table, the real stroke law, the real arrow gallery
/// paths; only the display scale is the menu's.
fn paint_sample(ui: &Ui, g: egui::Rect, sample: Sample, ink: egui::Color32) {
    let y = g.center().y;
    match sample {
        Sample::Weight(w) => {
            let thick = ((dc::svg::sample_stroke_in(w as f64) * WEIGHT_PX_PER_IN as f64) as f32)
                .clamp(1.0, g.height() - 2.0);
            ui.painter().line_segment(
                [
                    egui::pos2(g.left() + 2.0, y),
                    egui::pos2(g.right() - 2.0, y),
                ],
                egui::Stroke::new(thick, ink),
            );
        }
        Sample::Dash(p) => {
            let stroke = egui::Stroke::new(1.5, ink);
            match dc::svg::dasharray_geometry(p as f64, DASH_SAMPLE_WEIGHT_IN) {
                None => {
                    // 0/1/out-of-gallery: solid, like the renderer.
                    ui.painter().line_segment(
                        [
                            egui::pos2(g.left() + 2.0, y),
                            egui::pos2(g.right() - 2.0, y),
                        ],
                        stroke,
                    );
                }
                Some(vals) => {
                    let end = g.right() - 2.0;
                    let mut x = g.left() + 2.0;
                    let mut i = 0usize;
                    while x < end {
                        let len = (vals[i % vals.len()] * DASH_PX_PER_IN as f64) as f32;
                        let seg_end = (x + len).min(end);
                        if i.is_multiple_of(2) && seg_end > x {
                            ui.painter()
                                .line_segment([egui::pos2(x, y), egui::pos2(seg_end, y)], stroke);
                        }
                        x = seg_end;
                        i += 1;
                    }
                }
            }
        }
        Sample::Arrow(kind) => {
            if let Some((_unit, parts)) = dc::svg::arrow_sample(kind as i64, 2.0, 0.0) {
                paint_head_glyph(ui, g, parts, ink);
            }
        }
    }
}

/// One parsed subpath of an arrow gallery `d` string (the renderer's
/// paths are absolute `M`/`L`/`C`/`Z` only): the polyline through the
/// `M`/`L` anchors, the `C` segments in order, and whether `Z`
/// closed it. Unit space, y-up (SVG); mapped to the strip by
/// [`paint_head_glyph`].
struct GlyphSub {
    anchors: Vec<egui::Pos2>,
    cubics: Vec<[egui::Pos2; 4]>,
    closed: bool,
}

/// Split a gallery `d` into its `(command, numbers)` runs — the
/// grammar is absolute `M`/`L`/`C`/`Z` with `,-` and space/glue
/// separators (`M-2,-1 C…`).
fn head_commands(d: &str) -> Vec<(char, Vec<f64>)> {
    fn take(buf: &mut String, nums: &mut Vec<f64>) {
        if !buf.is_empty() {
            if let Ok(v) = buf.parse::<f64>() {
                nums.push(v);
            }
            buf.clear();
        }
    }
    let mut out: Vec<(char, Vec<f64>)> = Vec::new();
    let mut cmd: Option<char> = None;
    let mut buf = String::new();
    let mut nums: Vec<f64> = Vec::new();
    for c in d.chars() {
        match c {
            'M' | 'L' | 'C' | 'Z' => {
                take(&mut buf, &mut nums);
                if let Some(prev) = cmd.replace(c) {
                    out.push((prev, std::mem::take(&mut nums)));
                }
            }
            ',' | ' ' | '\t' => take(&mut buf, &mut nums),
            _ => buf.push(c),
        }
    }
    take(&mut buf, &mut nums);
    if let Some(prev) = cmd {
        out.push((prev, nums));
    }
    out
}

/// Parse an arrow gallery path's `d` (absolute M/L/C/Z, multiple
/// subpaths). A `C`'s first point is the SVG current position, so
/// each cubic carries it explicitly. Anything unparseable drops to
/// no subpaths — the glyph paints nothing rather than wrong (every
/// GALLERY entry today parses; unit-tested).
fn parse_head_path(d: &str) -> Vec<GlyphSub> {
    let mut subs: Vec<GlyphSub> = Vec::new();
    // The current position across the whole walk (SVG semantics).
    let mut cur = egui::Pos2::ZERO;
    for (cmd, nums) in head_commands(d) {
        let pt = |k: usize| egui::pos2(nums[k] as f32, nums[k + 1] as f32);
        match cmd {
            'M' if nums.len() >= 2 => {
                cur = pt(0);
                subs.push(GlyphSub {
                    anchors: vec![cur],
                    cubics: Vec::new(),
                    closed: false,
                });
            }
            'L' if nums.len() >= 2 => {
                cur = pt(0);
                if let Some(sub) = subs.last_mut() {
                    sub.anchors.push(cur);
                }
            }
            'C' if nums.len() >= 6 => {
                let quad = [cur, pt(0), pt(2), pt(4)];
                cur = quad[3];
                if let Some(sub) = subs.last_mut() {
                    sub.cubics.push(quad);
                }
            }
            'Z' => {
                if let Some(sub) = subs.last_mut() {
                    sub.closed = true;
                }
                // Z returns to the subpath's first anchor.
                if let Some(sub) = subs.last() {
                    if let Some(first) = sub.anchors.first() {
                        cur = *first;
                    }
                }
            }
            _ => {}
        }
    }
    subs
}

/// How a STROKED subpath closes (CodeRabbit on #452): SVG's `Z`
/// strokes a final edge from the path's true end back to its first
/// anchor — the diamond's fourth side — so the painter must draw it,
/// not just the fill. A pure-line path folds the edge into its one
/// line shape (the corner keeps its join); a curved path rides it as
/// its own segment after the beziers.
enum StrokedClose {
    /// Append the first anchor to the polyline points.
    FoldIntoLine,
    /// Draw `[end, first]` as its own segment after the cubics.
    Segment(egui::Pos2, egui::Pos2),
    /// Open subpath, no anchors — or the path already returns to its
    /// anchor (the parser's `Z` walk), so there is no edge to add.
    None,
}

fn stroked_close(anchors: &[egui::Pos2], cubics: &[[egui::Pos2; 4]], closed: bool) -> StrokedClose {
    if !closed {
        return StrokedClose::None;
    }
    let Some(first) = anchors.first() else {
        return StrokedClose::None;
    };
    let end = match cubics.last() {
        Some(cb) => cb[3],
        None => match anchors.last() {
            Some(a) => *a,
            None => return StrokedClose::None,
        },
    };
    if end == *first {
        return StrokedClose::None;
    }
    if cubics.is_empty() {
        StrokedClose::FoldIntoLine
    } else {
        StrokedClose::Segment(end, *first)
    }
}

/// Paint the arrow gallery glyph: unit space (y-up, tip at the
/// origin, extending −x) mapped into the strip with the tip at the
/// label edge, mirrored under RTL so it points into the reading
/// direction. Filled parts fill (the print shows no pen inflation on
/// filled glyphs, #185); stroked parts take the sample pen.
fn paint_head_glyph(ui: &Ui, g: egui::Rect, parts: &[dc::svg::HeadPart], ink: egui::Color32) {
    let px = (g.width() - 2.0) / dc::svg::ARROW_MAX_REACH_UNITS as f32;
    let rtl = ui.layout().prefer_right_to_left();
    let tip = egui::pos2(
        if rtl { g.left() + 1.0 } else { g.right() - 1.0 },
        g.center().y,
    );
    // Unit space: tip at the origin, glyph extending −x. LTR puts
    // the tip at the gutter's RIGHT edge and the glyph extends LEFT
    // (tip.x + dx, dx ≤ 0); RTL puts it at the LEFT edge extending
    // right (tip.x − dx) — the earlier signs pushed both off-gutter
    // (CodeRabbit on #452).
    let map = |x: f64, y: f64| {
        let dx = x as f32 * px;
        egui::pos2(tip.x + if rtl { -dx } else { dx }, tip.y - y as f32 * px)
    };
    // Map a parsed unit-space point through `map` (F1: the anchors
    // and cubic controls reached the painter raw).
    let unmap = |p: &egui::Pos2| map(p.x as f64, p.y as f64);
    let pen = egui::Stroke::new(HEAD_PEN_PX, ink);
    for part in parts {
        if let Some((cx, cy, r)) = part.circle {
            let c = map(cx, cy);
            if part.filled {
                ui.painter().circle_filled(c, r as f32 * px, ink);
            } else {
                ui.painter().circle_stroke(c, r as f32 * px, pen);
            }
            continue;
        }
        for sub in parse_head_path(part.d) {
            // Every coordinate maps into the strip before painting.
            let anchors: Vec<egui::Pos2> = sub.anchors.iter().map(unmap).collect();
            let cubics: Vec<[egui::Pos2; 4]> = sub
                .cubics
                .iter()
                .map(|cb| [unmap(&cb[0]), unmap(&cb[1]), unmap(&cb[2]), unmap(&cb[3])])
                .collect();
            // Fold the cubics into the anchor walk so the fill
            // polygon approximates the curve and the stroke keeps
            // its true beziers.
            if part.filled {
                let mut poly: Vec<egui::Pos2> = anchors.clone();
                for cb in &cubics {
                    poly.extend(cubic_points(cb, 8));
                }
                if sub.closed {
                    poly.push(poly[0]);
                }
                if poly.len() >= 3 {
                    ui.painter().add(egui::Shape::Path(egui::epaint::PathShape {
                        points: poly,
                        closed: true,
                        fill: ink,
                        stroke: Default::default(),
                    }));
                }
            } else {
                let close = stroked_close(&anchors, &cubics, sub.closed);
                if anchors.len() >= 2 {
                    let mut pts = anchors.clone();
                    if matches!(close, StrokedClose::FoldIntoLine) {
                        pts.push(pts[0]);
                    }
                    ui.painter().add(egui::Shape::line(pts, pen));
                }
                for cb in &cubics {
                    ui.painter().add(egui::Shape::CubicBezier(
                        egui::epaint::CubicBezierShape::from_points_stroke(
                            *cb,
                            false,
                            egui::Color32::TRANSPARENT,
                            pen,
                        ),
                    ));
                }
                if let StrokedClose::Segment(end, first) = close {
                    ui.painter()
                        .add(egui::Shape::line_segment([end, first], pen));
                }
            }
        }
    }
}

/// Flatten one cubic (de Casteljau) into `n` points INCLUDING the
/// endpoints' interior — the polygon fill approximation.
fn cubic_points(cb: &[egui::Pos2; 4], n: usize) -> Vec<egui::Pos2> {
    (1..=n)
        .map(|k| {
            let t = k as f32 / n as f32;
            let u = 1.0 - t;
            let b0 = u * u * u;
            let b1 = 3.0 * u * u * t;
            let b2 = 3.0 * u * t * t;
            let b3 = t * t * t;
            egui::Pos2::ZERO
                + (cb[0].to_vec2() * b0
                    + cb[1].to_vec2() * b1
                    + cb[2].to_vec2() * b2
                    + cb[3].to_vec2() * b3)
        })
        .collect()
}

/// Elide `text` with a trailing ellipsis past `cap` px (the
/// no-wrap galley at the row's font).
fn elide(ui: &Ui, text: &str, cap: f32) -> String {
    let font = egui::FontId::proportional(11.5);
    let width = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_string(), font.clone(), egui::Color32::PLACEHOLDER)
            .size()
            .x
    };
    if width(text) <= cap {
        return text.to_string();
    }
    let mut boundaries: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    boundaries.push(text.len());
    while let Some(cut) = boundaries.pop() {
        let cand = format!("{}…", &text[..cut]);
        if cut > 0 && width(&cand) <= cap {
            return cand;
        }
    }
    "…".to_string()
}

/// A painted sample a row can lead with instead of an icon (DS-024):
/// the sample IS what the row picks, drawn as the renderer draws it
/// (A10 exposes dc's primitives; A11 paints through them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    /// A line at a stroke weight (inches, the `LineWeight` cell's
    /// unit) — the Weight ▸ gallery's rows.
    Weight(f32),
    /// A dash pattern (`LinePattern` 2–23) stroked at the sample
    /// weight — the Dashes ▸ gallery's rows.
    Dash(u8),
    /// An arrowhead (`EndArrow` pattern id) — the Arrows ▸ gallery's
    /// rows.
    Arrow(u8),
}

/// One entry of a ribbon dropdown (pre-#452 fields) plus the DS-024
/// row furniture. Enablement is baked at build time from the same
/// [`TabCtx`](super::TabCtx) snapshot the layout is a pure function
/// of (FS-048's context-sensitivity).
#[derive(Clone, Debug)]
pub struct MenuEntry {
    pub label: String,
    pub enabled: bool,
    pub action: Action,
    /// A rule above this entry — Visio's grouped menus (the Data tab's
    /// Refresh All menu sets its option apart from its commands).
    pub separator: bool,
    /// The entry's tooltip — a disabled command says what it is and
    /// what it is waiting for, the ribbon buttons' rule.
    pub tip: Option<String>,
    /// A leading check mark (DS-024): `On` paints the check glyph,
    /// `Off` reserves the column and paints nothing, `Mixed` paints
    /// the indeterminate dash (the reference's toggle rows:
    /// `design/connectors-dropdown.png`'s checked "Show Line Jumps").
    pub check: ToggleState,
    /// The current-value accent mark: the row that IS the setting
    /// carries it (the orientation rule's selection box,
    /// `design/orientation-dropdown.png`).
    pub current: bool,
    /// A leading icon column (`view/task-panes-dropdown.png`).
    pub icon: Option<Icon>,
    /// A painted sample column (weight/dash/arrowhead), leading
    /// instead of the icon.
    pub sample: Option<Sample>,
    /// A nested submenu: the row cascades instead of picking
    /// (`design/variants-colours.png`'s Colors ▶).
    pub submenu: Vec<MenuEntry>,
    /// The right-aligned shortcut hint column (DS-024's keyboard
    /// affordance).
    pub hint: Option<String>,
}

impl MenuEntry {
    pub fn new(label: impl Into<String>, enabled: bool, action: Action) -> Self {
        MenuEntry {
            label: label.into(),
            enabled,
            action,
            separator: false,
            tip: None,
            check: ToggleState::Off,
            current: false,
            icon: None,
            sample: None,
            submenu: Vec::new(),
            hint: None,
        }
    }
    /// Draw a separator rule above this entry.
    pub fn separator(mut self) -> Self {
        self.separator = true;
        self
    }
    /// Carry a tooltip (shown live, and on hover while disabled).
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = Some(tip.into());
        self
    }
    /// Lead with a check mark in the state given (DS-024).
    pub fn check(mut self, state: ToggleState) -> Self {
        self.check = state;
        self
    }
    /// Mark this row as the setting's current value (the accent
    /// mark, DS-024).
    pub fn current(mut self) -> Self {
        self.current = true;
        self
    }
    /// Lead with an icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Lead with a painted sample of what the row picks.
    pub fn sample(mut self, sample: Sample) -> Self {
        self.sample = Some(sample);
        self
    }
    /// Cascade into a nested submenu instead of picking.
    pub fn submenu(mut self, entries: Vec<MenuEntry>) -> Self {
        self.submenu = entries;
        self
    }
    /// Carry a right-aligned shortcut hint (e.g. "Ctrl+V").
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A6's contract: the defaults ARE the pre-#452 plain row — no
    /// check, no mark, no columns, no submenu, no hint. The A7
    /// painter's plain-row path must paint these exactly as today.
    #[test]
    fn defaults_reproduce_the_plain_row() {
        let e = MenuEntry::new("Page", true, Action::ShowPageSheet);
        assert_eq!(e.check, ToggleState::Off);
        assert!(!e.current);
        assert!(e.icon.is_none());
        assert!(e.sample.is_none());
        assert!(e.submenu.is_empty());
        assert!(e.hint.is_none());
        assert!(!e.separator);
        assert!(e.tip.is_none());
    }

    /// The builder extensions set what they name, leaving the rest.
    #[test]
    fn builders_set_their_columns() {
        let e = MenuEntry::new("Theme", true, Action::Macros)
            .check(ToggleState::On)
            .current()
            .icon(Icon::Shapes)
            .sample(Sample::Dash(2))
            .submenu(vec![MenuEntry::new("Child", true, Action::Macros)])
            .hint("Ctrl+T");
        assert_eq!(e.check, ToggleState::On);
        assert!(e.current);
        assert!(e.icon.is_some(), "the icon column is set");
        assert_eq!(e.sample, Some(Sample::Dash(2)));
        assert_eq!(e.submenu.len(), 1);
        assert_eq!(e.submenu[0].label, "Child");
        assert_eq!(e.hint.as_deref(), Some("Ctrl+T"));
    }

    /// The pre-#452 builders (separator, tip) still compose with the
    /// new ones — the shipped call sites keep compiling and behaving.
    #[test]
    fn legacy_builders_still_compose() {
        let e = MenuEntry::new("AutoLink", false, Action::Macros)
            .separator()
            .tip("waiting");
        assert!(e.separator);
        assert_eq!(e.tip.as_deref(), Some("waiting"));
        assert_eq!(e.check, ToggleState::Off);
    }

    /// The elision helper: short text passes through unchanged;
    /// long text elides to an ellipsis-terminated prefix that fits
    /// the cap.
    #[test]
    fn elide_caps_long_labels() {
        let mut h = egui_kittest::Harness::new_ui(|ui| {
            assert_eq!(elide(ui, "Page", 240.0), "Page");
            let long = "A".repeat(200);
            let cut = elide(ui, &long, 240.0);
            assert!(cut.ends_with('…'), "the elided label ends with …");
            assert!(cut.len() < long.len());
        });
        h.run();
    }

    /// A11: the gallery grammar parses — a `C`'s first point is the
    /// SVG current position, `Z` closes, multi-`M` starts a new
    /// subpath. The three shapes below are the renderer's own kind 7,
    /// 5 and 25 paths.
    #[test]
    fn head_paths_parse_the_gallery_grammar() {
        let fork = parse_head_path("M-2,-1 C-1.5,-0.3 -0.7,0 0,0 C-0.7,0 -1.5,0.3 -2,1");
        assert_eq!(fork.len(), 1);
        assert_eq!(fork[0].anchors, vec![egui::pos2(-2.0, -1.0)]);
        assert_eq!(fork[0].cubics.len(), 2);
        assert_eq!(
            fork[0].cubics[0][0],
            egui::pos2(-2.0, -1.0),
            "C starts at the current point"
        );
        assert_eq!(
            fork[0].cubics[1][0],
            egui::pos2(0.0, 0.0),
            "the second C chains off the first's end"
        );

        let dart = parse_head_path("M0,0 L-2,-1 C-1.68524,-0.37049 -1.68524,0.37049 -2,1 Z");
        assert_eq!(dart.len(), 1);
        assert!(dart[0].closed);
        assert_eq!(dart[0].anchors.len(), 2, "M + L");
        assert_eq!(dart[0].cubics[0][3], egui::pos2(-2.0, 1.0));

        let ticks = parse_head_path("M-1.5,-0.75 L-1.5,0.75 M-2.25,-0.75 L-2.25,0.75");
        assert_eq!(ticks.len(), 2);
        assert_eq!(
            ticks[1].anchors,
            vec![egui::pos2(-2.25, -0.75), egui::pos2(-2.25, 0.75)]
        );
        assert!(!ticks[0].closed);
    }

    /// The cubic flattener lands on its endpoints exactly — the fill
    /// polygons close without a seam.
    #[test]
    fn cubic_flatten_hits_the_endpoints() {
        let cb = [
            egui::pos2(0.0, 0.0),
            egui::pos2(1.0, 0.0),
            egui::pos2(1.0, 1.0),
            egui::pos2(0.0, 1.0),
        ];
        let pts = cubic_points(&cb, 8);
        assert_eq!(*pts.last().unwrap(), cb[3]);
        assert!(pts
            .iter()
            .all(|p| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y)));
    }

    /// A closed STROKED subpath gets its closing edge — the diamond's
    /// fourth side — and open or self-returning paths get none
    /// (CodeRabbit on #452).
    #[test]
    fn stroked_close_adds_the_closing_edge() {
        let diamond = [
            egui::pos2(0.0, 0.0),
            egui::pos2(-1.0, -0.4),
            egui::pos2(-2.0, 0.0),
            egui::pos2(-1.0, 0.4),
        ];
        assert!(matches!(
            stroked_close(&diamond, &[], true),
            StrokedClose::FoldIntoLine
        ));
        // Open paths never close.
        assert!(matches!(
            stroked_close(&diamond, &[], false),
            StrokedClose::None
        ));
        // A `Z` that already returned to the anchor adds nothing.
        let returned = [
            egui::pos2(0.0, 0.0),
            egui::pos2(-2.0, 0.0),
            egui::pos2(0.0, 0.0),
        ];
        assert!(matches!(
            stroked_close(&returned, &[], true),
            StrokedClose::None
        ));
        // A closed CURVED subpath closes from the last cubic's end.
        let cb = [
            egui::pos2(0.0, 0.0),
            egui::pos2(-1.0, 0.0),
            egui::pos2(-1.0, 1.0),
            egui::pos2(-2.0, 1.0),
        ];
        assert!(matches!(
            stroked_close(&diamond[..1], &[cb], true),
            StrokedClose::Segment(e, f) if e == cb[3] && f == diamond[0]
        ));
    }

    /// The gallery's real closed STROKED kinds demand a closing edge:
    /// the diamond (22) parses closed with an end away from its
    /// first anchor — without the fix it painted three sides
    /// (CodeRabbit on #452).
    #[test]
    fn gallery_diamond_demands_its_closing_edge() {
        let (_, parts) =
            dc::svg::arrow_sample(22, 0.25, 0.02).expect("the diamond's gallery parts");
        let stroked = parts
            .iter()
            .filter(|p| !p.filled && p.circle.is_none())
            .flat_map(|p| parse_head_path(p.d));
        let mut any = false;
        for sub in stroked {
            if !sub.closed || sub.anchors.is_empty() {
                continue;
            }
            any = true;
            let end = sub
                .cubics
                .last()
                .map_or(*sub.anchors.last().unwrap(), |cb| cb[3]);
            assert_ne!(
                end, sub.anchors[0],
                "the diamond's closed subpath needs its closing edge stroked"
            );
        }
        assert!(any, "the diamond carries a closed stroked subpath");
    }
}
