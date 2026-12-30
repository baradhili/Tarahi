//! #453 (FS-051): the Home ▸ Font/Paragraph command writes — every
//! one a Character or Paragraph **row 0** `SetRowCell` per selected
//! shape inside ONE `Macro` (the `fmt_set_row` contract: one undo
//! step, first-edit materialization seeds the row). The reads that
//! feed them walk the same instance → master → style cascade the
//! renderer resolves through (`effective_sheet`), so a toggle's
//! pressed state and its committed value agree.

use super::*;

/// The #437 bullet row (B0's witness): toggling bullets ON writes
/// `Bullet=1` with the hanging-indent pair Visio renders —
/// `IndLeft=0.25`, `IndFirst=-0.25` — and leaves `BulletFontSize`
/// to the style (its `-1` = 100 % of the text size).
const BULLET_IND_LEFT: f64 = 0.25;
const BULLET_IND_FIRST: f64 = -0.25;

impl App {
    /// The selected shapes' first-row cell of a section, as a number —
    /// through the RENDER cascade (`cascade_row_cell`: instance row →
    /// instance-source row → text-style stylesheet chain, PER CELL),
    /// never `effective_sheet`, which is either/or and would hide the
    /// master's `Style` behind an instance row that holds only `Size`
    /// (CodeRabbit on PR #716). Paragraph cells SKIP inherited
    /// (`F="Inh"`) snapshots exactly like the renderer's `para_cell`
    /// walk — their cached V can be stale against the parent, so an
    /// `IndLeft=0, F="Inh"` instance over a master `IndLeft=1` must
    /// read 1 or Increase Indent writes from the wrong base
    /// (CodeRabbit round 2 on PR #716); Character cells keep their
    /// cached V, matching `char_cell`. `None` when the cell resolves
    /// nowhere (the toggle then starts from 0).
    fn textfmt_row_num(&self, page_id: i64, sid: i64, section: &str, cell: &str) -> Option<f64> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page_id)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, sid)?;
        let chain = shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .cascade_row_cell(sh, &chain, section, cell, section == "Paragraph")
            .and_then(|c| c.numeric())
    }

    /// One `Macro` carrying `cells` (name → value) written as row-0
    /// `SetRowCell`s on every selected shape — the whole-selection
    /// single undo step every #453 command commits through.
    fn textfmt_macro(&mut self, label: String, cells: Vec<(&'static str, &'static str, String)>) {
        let targets = self.sel_set.clone();
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            for (section, cell, value) in &cells {
                cmds.push(Box::new(SetRowCell::new(
                    Scope::Shape {
                        page: page_id,
                        shape: sid,
                    },
                    *section,
                    0,
                    dc_core::commands::RowSel::Ix(0),
                    *cell,
                    vsdx::Cell::value(value.clone()),
                )));
            }
        }
        self.apply_with_text_refreshes(label, cmds);
    }

    /// A formatting write changes what the text PAINTS like, so the
    /// text-derived block caches (TxtWidth/TxtHeight under
    /// TEXTWIDTH/TEXTHEIGHT formulas) must refresh in the SAME macro
    /// — the renderer trusts the cached values over their formulas
    /// (CodeRabbit on PR #716). The refresh measures the POST-write
    /// shape: clone the document, apply the pending writes, and
    /// measure each target against the clone. The clone is skipped
    /// when no target carries a text-derived formula cell.
    fn apply_with_text_refreshes(
        &mut self,
        label: String,
        mut cmds: Vec<Box<dyn dc_core::Command>>,
    ) {
        if cmds.is_empty() {
            return;
        }
        let targets = self.sel_set.clone();
        let needs_refresh = self.ed.as_ref().is_some_and(|ed| {
            targets.iter().any(|(page_id, sid)| {
                let Some(page) = ed.doc.pages.iter().find(|p| p.id == *page_id) else {
                    return false;
                };
                let Some(sh) = vsdx::model::find_shape_by_id(&page.shapes, *sid) else {
                    return false;
                };
                let Ok(chain) = shape_chain(&ed.doc, *page_id, *sid) else {
                    return false;
                };
                dc::textfunc::TEXT_DERIVED_CELLS.iter().any(|name| {
                    dc_core::effective_formula(&ed.doc, sh, &chain, name).is_some_and(|f| {
                        let up = f.to_ascii_uppercase();
                        up.contains("TEXTWIDTH") || up.contains("TEXTHEIGHT")
                    })
                })
            })
        });
        if needs_refresh {
            if let Some(ed) = self.ed.as_ref() {
                let mut post = ed.doc.clone();
                for c in cmds.iter_mut() {
                    let _ = c.apply(&mut post);
                }
                for (page_id, sid) in &targets {
                    cmds.extend(dc::textfunc::format_cache_refreshes(
                        &post,
                        &Scope::Shape {
                            page: *page_id,
                            shape: *sid,
                        },
                    ));
                }
            }
        }
        self.apply(Macro::new(label, cmds));
    }

    /// #453 B4/B6: toggle one `Character.Style` bit (1 bold, 2
    /// italic, 4 underline) across the selection — each shape flips
    /// against its own effective value.
    pub(super) fn toggle_char_style(&mut self, bit: u32) {
        let strs = crate::i18n::strs();
        let label = match bit {
            1 => strs.msg_undo_text_bold().to_string(),
            2 => strs.msg_undo_text_italic().to_string(),
            _ => strs.msg_undo_text_underline().to_string(),
        };
        let targets = self.sel_set.clone();
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            let cur = self
                .textfmt_row_num(page_id, sid, "Character", "Style")
                .unwrap_or(0.0) as u32;
            let next = cur ^ bit;
            cmds.push(Box::new(SetRowCell::new(
                Scope::Shape {
                    page: page_id,
                    shape: sid,
                },
                "Character",
                0,
                dc_core::commands::RowSel::Ix(0),
                "Style",
                vsdx::Cell::value(format!("{next}")),
            )));
        }
        if !cmds.is_empty() {
            self.apply_with_text_refreshes(label, cmds);
        }
    }

    /// #453 B6: toggle `Character.Strikethru` (0/1) across the
    /// selection.
    pub(super) fn toggle_char_strike(&mut self) {
        let targets = self.sel_set.clone();
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            let on = self
                .textfmt_row_num(page_id, sid, "Character", "Strikethru")
                .unwrap_or(0.0)
                != 0.0;
            cmds.push(Box::new(SetRowCell::new(
                Scope::Shape {
                    page: page_id,
                    shape: sid,
                },
                "Character",
                0,
                dc_core::commands::RowSel::Ix(0),
                "Strikethru",
                vsdx::Cell::value(if on { "0" } else { "1" }),
            )));
        }
        if !cmds.is_empty() {
            let label = crate::i18n::strs()
                .msg_undo_text_strikethrough()
                .to_string();
            self.apply_with_text_refreshes(label, cmds);
        }
    }

    /// #453 B12 (453-D4): set the Change Case state — `Char.Case`
    /// 0/1/2 and `Style` bit 8 (small caps, #700) in one undo step;
    /// the Style write preserves the other bits.
    pub(super) fn set_char_case(&mut self, kind: crate::ribbon::TextCaseKind) {
        let (case, small_caps) = match kind {
            crate::ribbon::TextCaseKind::Normal => (0u32, false),
            crate::ribbon::TextCaseKind::AllCaps => (1, false),
            crate::ribbon::TextCaseKind::InitialCaps => (2, false),
            crate::ribbon::TextCaseKind::SmallCaps => (0, true),
        };
        let targets = self.sel_set.clone();
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            let style = self
                .textfmt_row_num(page_id, sid, "Character", "Style")
                .unwrap_or(0.0) as u32;
            let style = if small_caps { style | 8 } else { style & !8 };
            for (cell, value) in [("Case", format!("{case}")), ("Style", format!("{style}"))] {
                cmds.push(Box::new(SetRowCell::new(
                    Scope::Shape {
                        page: page_id,
                        shape: sid,
                    },
                    "Character",
                    0,
                    dc_core::commands::RowSel::Ix(0),
                    cell,
                    vsdx::Cell::value(value),
                )));
            }
        }
        if !cmds.is_empty() {
            let label = crate::i18n::strs().msg_undo_text_case().to_string();
            self.apply_with_text_refreshes(label, cmds);
        }
    }

    /// #453 B7: set `Paragraph.HorzAlign` (0 left / 1 center / 2
    /// right / 3 justify) across the selection.
    pub(super) fn set_para_horz_align(&mut self, v: u8) {
        let label = crate::i18n::strs().msg_undo_text_align().to_string();
        self.textfmt_macro(
            label,
            vec![("Paragraph", "HorzAlign", format!("{}", v as i32))],
        );
    }

    /// #453 B8 (453-D1): toggle the #437 bullet row — on writes
    /// `Bullet=1` with the hanging-indent pair, off writes `Bullet=0`
    /// (the indents stay as authored).
    pub(super) fn toggle_bullets(&mut self) {
        let targets = self.sel_set.clone();
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            let on = self
                .textfmt_row_num(page_id, sid, "Paragraph", "Bullet")
                .unwrap_or(0.0)
                != 0.0;
            let cells: Vec<(&'static str, String)> = if on {
                vec![("Bullet", "0".to_string())]
            } else {
                vec![
                    ("Bullet", "1".to_string()),
                    ("IndLeft", format!("{BULLET_IND_LEFT}")),
                    ("IndFirst", format!("{BULLET_IND_FIRST}")),
                ]
            };
            for (cell, value) in cells {
                cmds.push(Box::new(SetRowCell::new(
                    Scope::Shape {
                        page: page_id,
                        shape: sid,
                    },
                    "Paragraph",
                    0,
                    dc_core::commands::RowSel::Ix(0),
                    cell,
                    vsdx::Cell::value(value),
                )));
            }
        }
        if !cmds.is_empty() {
            let label = crate::i18n::strs().msg_undo_text_bullets().to_string();
            self.apply_with_text_refreshes(label, cmds);
        }
    }

    /// #453 B9 (453-D6): indent one step — `IndLeft ± DefaultTabStop`
    /// (the document sheet's cell, fallback 0.5 in), floored at 0.
    pub(super) fn nudge_indent(&mut self, out: bool) {
        let targets = self.sel_set.clone();
        let step = self
            .ed
            .as_ref()
            .and_then(|ed| ed.doc.sheet.cell("DefaultTabStop"))
            .and_then(|c| c.numeric())
            .unwrap_or(0.5)
            .max(0.01);
        let mut cmds: Vec<Box<dyn dc_core::Command>> = Vec::new();
        for (page_id, sid) in targets {
            let cur = self
                .textfmt_row_num(page_id, sid, "Paragraph", "IndLeft")
                .unwrap_or(0.0);
            let next = if out {
                (cur - step).max(0.0)
            } else {
                cur + step
            };
            cmds.push(Box::new(SetRowCell::new(
                Scope::Shape {
                    page: page_id,
                    shape: sid,
                },
                "Paragraph",
                0,
                dc_core::commands::RowSel::Ix(0),
                "IndLeft",
                vsdx::Cell::value(format!("{next:.6}")),
            )));
        }
        if !cmds.is_empty() {
            let label = crate::i18n::strs().msg_undo_text_indent().to_string();
            self.apply_with_text_refreshes(label, cmds);
        }
    }

    /// #453 B10/B11: a combo commit — a picked row or a validated
    /// typed value, identified by its nominal action. The Font law:
    /// the value (picked or typed) commits only when it resolves to
    /// an INSTALLED family, case-insensitively, and the canonical
    /// casing is what lands in the cell; anything else routes the
    /// name note and commits nothing. The Size law: the widget's
    /// `SizePt` validation already ran, so the value parses inside
    /// the clamp — it lands as inches (`pt / 72`).
    pub(super) fn apply_combo_pick(&mut self, pick: crate::ribbon::ComboPick) {
        let strs = crate::i18n::strs();
        match pick.action {
            crate::ribbon::Action::TextFontFamily => {
                let want = pick.value.trim();
                let canonical = self.fonts.ready().and_then(|families| {
                    families
                        .iter()
                        .find(|f| f.eq_ignore_ascii_case(want))
                        .cloned()
                });
                match canonical {
                    Some(name) => {
                        let label = strs.msg_undo_text_font().to_string();
                        // The pick commits verbatim (the file carries
                        // the family Visio itself would honor), but a
                        // NON-STOCK family never paints as itself —
                        // the #232 rule substitutes the Calibri chain
                        // — so the note discloses that instead of the
                        // box presenting the pick as applied
                        // (CodeRabbit round 2 on PR #716).
                        let substituted = !dc::svg::family_renders_named(&name);
                        let display = name.clone();
                        self.textfmt_macro(label, vec![("Character", "Font", name)]);
                        if substituted {
                            self.status = strs.msg_combo_font_substituted(display);
                        }
                    }
                    None => self.status = strs.msg_combo_name_invalid(),
                }
            }
            crate::ribbon::Action::TextFontSize => match pick.value.trim().parse::<f64>() {
                // The widget validated against the same clamp; parse
                // and clamp again at the commit boundary anyway.
                Ok(pt) if (super::CHAR_SIZE_PT.0..=super::CHAR_SIZE_PT.1).contains(&pt) => {
                    let label = strs.msg_undo_text_size().to_string();
                    self.textfmt_macro(
                        label,
                        vec![("Character", "Size", format!("{:.6}", pt / 72.0))],
                    );
                }
                _ => self.status = strs.msg_combo_size_invalid(),
            },
            // No other combo is live; a stray pick is observed only.
            _ => {}
        }
    }

    /// #453 B3: the selection's Font/Paragraph snapshot — A13's
    /// `SelValue` classification over the selected shapes' effective
    /// (instance → master → style) first-row cells. No document or
    /// no selection reads as the all-`None` default. Pure over the
    /// document so the unit tests construct fixtures directly.
    pub(super) fn textfmt_ctx_for(
        doc: &vsdx::model::Document,
        page_id: i64,
        shapes: &[&vsdx::model::Shape],
    ) -> crate::ribbon::control::TextFmtCtx {
        use crate::ribbon::control::TextFmtCtx;
        use crate::ribbon::TextCaseKind;
        // One shape's effective first-row cell, as a number — through
        // the RENDER cascade (`cascade_row_cell`), per cell, never
        // `effective_sheet` (either/or, hides the master's cells).
        // Paragraph cells skip inherited snapshots like the
        // renderer's `para_cell`; Character cells keep them like
        // `char_cell` (CodeRabbit round 2 on PR #716).
        let eff = |sh: &vsdx::model::Shape, section: &str, cell: &str| -> Option<f64> {
            let Ok(chain) = shape_chain(doc, page_id, sh.id) else {
                return None;
            };
            doc.cascade_row_cell(sh, &chain, section, cell, section == "Paragraph")
                .and_then(|c| c.numeric())
        };
        // A shape whose chain resolves is READABLE: its absent cells
        // classify as their RENDERER defaults (Style 0 — not bold, no
        // strike, no bullet), never as an unreadable shape to skip —
        // one styled shape beside one bare shape reads Mixed, not
        // uniform-on (CodeRabbit on PR #716).
        let readable = |sh: &vsdx::model::Shape| shape_chain(doc, page_id, sh.id).is_ok();
        let style_bit = |bit: u32| {
            let v = super::selvalue::SelValue::classify(shapes, |sh| {
                eff(sh, "Character", "Style")
                    .map(|s| (s as u32 & bit) != 0)
                    .or_else(|| readable(sh).then_some(false))
            });
            sel_to_toggle(v)
        };
        let toggle = |section: &str, cell: &str| {
            sel_to_toggle(super::selvalue::SelValue::classify(shapes, |sh| {
                eff(sh, section, cell)
                    .map(|v| v != 0.0)
                    .or_else(|| readable(sh).then_some(false))
            }))
        };
        // The uniform values: None when nothing is selected or the
        // selection disagrees. Cells whose ABSENCE has a documented
        // default read it (the renderer's own `unwrap_or`) — a shape
        // with no Paragraph section still marks the center row.
        let uniform = |section: &str, cell: &str, default: Option<f64>| {
            match super::selvalue::SelValue::classify(shapes, |sh| {
                eff(sh, section, cell).or(default)
            }) {
                super::selvalue::SelValue::Uniform(v) => Some(v),
                _ => None,
            }
        };
        let align = uniform("Paragraph", "HorzAlign", Some(1.0)).map(|v| v.clamp(0.0, 3.0) as u8);
        // The Change Case row: (Case, small-caps bit) both uniform.
        let case = match (
            uniform("Character", "Case", Some(0.0)),
            style_bit_quiet(&eff, &readable, 8, shapes),
        ) {
            (Some(0.0), Some(false)) => Some(TextCaseKind::Normal),
            (Some(1.0), _) => Some(TextCaseKind::AllCaps),
            (Some(2.0), _) => Some(TextCaseKind::InitialCaps),
            (Some(0.0), Some(true)) => Some(TextCaseKind::SmallCaps),
            _ => None,
        };
        // A readable shape with NO resolvable family classifies as
        // the EMPTY name, not a skip — one shape with an explicit
        // family beside one without reads blank (mixed), never the
        // explicit family as uniform; a uniform empty reads back as
        // `None` (the blank box). Only chains that fail to resolve
        // skip (CodeRabbit round 2 on PR #716).
        let font = match super::selvalue::SelValue::classify(shapes, |sh| {
            let Ok(chain) = shape_chain(doc, page_id, sh.id) else {
                return None;
            };
            let named = doc
                .cascade_row_cell(sh, &chain, "Character", "Font", false)
                .and_then(|c| c.v.clone())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty() && v.parse::<f64>().is_err());
            Some(named.unwrap_or_default())
        }) {
            super::selvalue::SelValue::Uniform(name) if !name.is_empty() => Some(name),
            _ => None,
        };
        TextFmtCtx {
            bold: style_bit(1),
            italic: style_bit(2),
            underline: style_bit(4),
            strike: toggle("Character", "Strikethru"),
            bullets: toggle("Paragraph", "Bullet"),
            align,
            case,
            font,
            size_pt: uniform("Character", "Size", None).map(|inches| inches * 72.0),
        }
    }
}

/// `SelValue<bool>` → the chip's tri-state (A12): uniform-on paints
/// the filled chip, mixed the outline, none/uniform-off nothing.
fn sel_to_toggle(v: super::selvalue::SelValue<bool>) -> crate::ribbon::control::ToggleState {
    use super::selvalue::SelValue;
    use crate::ribbon::control::ToggleState;
    match v {
        SelValue::None | SelValue::Uniform(false) => ToggleState::Off,
        SelValue::Uniform(true) => ToggleState::On,
        SelValue::Mixed => ToggleState::Mixed,
    }
}

/// Like the style-bit toggle read but returning the plain SelValue
/// (the case row needs uniform-vs-mixed, not a chip).
fn style_bit_quiet(
    eff: &dyn Fn(&vsdx::model::Shape, &str, &str) -> Option<f64>,
    readable: &dyn Fn(&vsdx::model::Shape) -> bool,
    bit: u32,
    shapes: &[&vsdx::model::Shape],
) -> Option<bool> {
    match super::selvalue::SelValue::classify(shapes, |sh| {
        // Same default law as the toggle reads: an absent Style cell
        // is bit-off, not an unreadable shape (CodeRabbit on PR #716).
        eff(sh, "Character", "Style")
            .map(|s| (s as u32 & bit) != 0)
            .or_else(|| readable(sh).then_some(false))
    }) {
        super::selvalue::SelValue::Uniform(v) => Some(v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ribbon::control::ToggleState;
    use crate::ribbon::TextCaseKind;
    use vsdx::model::{Cell, Document, Page, Row, Section, Shape, SheetChild};

    /// A page of shapes with the given Character/Paragraph row-0
    /// cells, under one document.
    fn doc_with_shapes(rows: Vec<Vec<(&'static str, &'static str, &'static str)>>) -> Document {
        let mut doc = Document::default();
        let shapes = rows
            .into_iter()
            .enumerate()
            .map(|(i, cells)| {
                let mut sh = Shape {
                    id: i as i64 + 1,
                    ..Shape::default()
                };
                sh.sheet.text = Some("label".into());
                let mut char_sec = Section {
                    name: "Character".into(),
                    ..Section::default()
                };
                let mut para_sec = Section {
                    name: "Paragraph".into(),
                    ..Section::default()
                };
                let mut char_row = Row {
                    ix: 0,
                    ..Row::default()
                };
                let mut para_row = Row {
                    ix: 0,
                    ..Row::default()
                };
                for (section, cell, value) in cells {
                    let target = if section == "Character" {
                        &mut char_row
                    } else {
                        &mut para_row
                    };
                    target.cells.push((cell.to_string(), Cell::value(value)));
                }
                char_sec.rows.push(char_row);
                para_sec.rows.push(para_row);
                sh.sheet.children.push(SheetChild::Section(char_sec));
                sh.sheet.children.push(SheetChild::Section(para_sec));
                sh
            })
            .collect();
        doc.pages.push(Page {
            id: 0,
            shapes,
            ..Page::default()
        });
        doc
    }

    fn ctx_for(doc: &Document, ids: &[i64]) -> crate::ribbon::control::TextFmtCtx {
        let shapes: Vec<&Shape> = ids
            .iter()
            .filter_map(|id| vsdx::model::find_shape_by_id(&doc.pages[0].shapes, *id))
            .collect();
        App::textfmt_ctx_for(doc, 0, &shapes)
    }

    /// B3's gate: no selection reads the all-Off/None default.
    #[test]
    fn no_selection_reads_all_off() {
        let doc = doc_with_shapes(vec![vec![("Character", "Style", "1")]]);
        let ctx = ctx_for(&doc, &[]);
        assert_eq!(ctx.bold, ToggleState::Off);
        assert_eq!(ctx.align, None);
        assert_eq!(ctx.case, None);
        assert_eq!(ctx.font, None);
        assert_eq!(ctx.size_pt, None);
    }

    /// One shape: every read is its uniform value, through the
    /// effective-sheet walk.
    #[test]
    fn single_selection_reads_uniform_values() {
        let doc = doc_with_shapes(vec![vec![
            ("Character", "Style", "11"), // bold + italic + small caps
            ("Character", "Font", "Calibri"),
            ("Character", "Size", "0.13888"),
            ("Character", "Case", "1"),
            ("Paragraph", "HorzAlign", "2"),
            ("Paragraph", "Bullet", "1"),
        ]]);
        let ctx = ctx_for(&doc, &[1]);
        assert_eq!(ctx.bold, ToggleState::On);
        assert_eq!(ctx.italic, ToggleState::On);
        assert_eq!(ctx.underline, ToggleState::Off);
        assert_eq!(ctx.strike, ToggleState::Off);
        assert_eq!(ctx.bullets, ToggleState::On);
        assert_eq!(ctx.align, Some(2));
        assert_eq!(ctx.case, Some(TextCaseKind::AllCaps));
        assert_eq!(ctx.font.as_deref(), Some("Calibri"));
        assert!((ctx.size_pt.unwrap() - 10.0).abs() < 1e-3);
    }

    /// A multi-selection that agrees reads uniform; one disagreement
    /// flips exactly that read to Mixed/None.
    #[test]
    fn mixed_selection_reads_mixed() {
        let doc = doc_with_shapes(vec![
            vec![
                ("Character", "Style", "1"),
                ("Character", "Font", "Calibri"),
                ("Paragraph", "HorzAlign", "0"),
            ],
            vec![
                ("Character", "Style", "1"),
                ("Character", "Font", "Calibri"),
                ("Paragraph", "HorzAlign", "1"),
            ],
        ]);
        let ctx = ctx_for(&doc, &[1, 2]);
        assert_eq!(ctx.bold, ToggleState::On, "both agree on bold");
        assert_eq!(ctx.font.as_deref(), Some("Calibri"));
        assert_eq!(ctx.align, None, "align disagrees — no pressed row");
        // Now disagree on bold: the outline chip.
        let doc = doc_with_shapes(vec![
            vec![("Character", "Style", "1")],
            vec![("Character", "Style", "0")],
        ]);
        let ctx = ctx_for(&doc, &[1, 2]);
        assert_eq!(ctx.bold, ToggleState::Mixed);
    }

    /// Small caps (bit 8) uniform reads the SmallCaps case row.
    #[test]
    fn small_caps_uniform_marks_the_case_row() {
        let doc = doc_with_shapes(vec![vec![("Character", "Style", "8")]]);
        let ctx = ctx_for(&doc, &[1]);
        assert_eq!(ctx.case, Some(TextCaseKind::SmallCaps));
        // Disagreeing bit 8: no marked row.
        let doc = doc_with_shapes(vec![
            vec![("Character", "Style", "8")],
            vec![("Character", "Style", "0")],
        ]);
        assert_eq!(ctx_for(&doc, &[1, 2]).case, None);
    }

    /// The reads are PER CELL through the render cascade: an instance
    /// whose own Character row holds only `Size` still reads the
    /// master's `Style`/`Font`. The old `effective_sheet` walk is
    /// either/or — its any-section rule would pick the instance sheet
    /// and hide the master cells entirely (CodeRabbit on PR #716).
    #[test]
    fn instance_size_only_still_reads_the_master_style_and_font() {
        // The master: bold + Calibri, no Size of its own.
        let mut master_shape = Shape {
            id: 1,
            ..Shape::default()
        };
        let mut m_char = Section {
            name: "Character".into(),
            ..Section::default()
        };
        let mut m_row = Row {
            ix: 0,
            ..Row::default()
        };
        m_row.cells.push(("Style".into(), Cell::value("1")));
        m_row.cells.push(("Font".into(), Cell::value("Calibri")));
        m_char.rows.push(m_row);
        master_shape
            .sheet
            .children
            .push(SheetChild::Section(m_char));
        let mut doc = Document::default();
        doc.masters.push(vsdx::model::Master {
            id: 0,
            shapes: vec![master_shape],
            ..vsdx::model::Master::default()
        });
        // The instance: a Character row holding ONLY Size (0.152778 in
        // = 11 pt) — a row that exists, so either/or stops here.
        let mut sh = Shape {
            id: 1,
            master: Some(0),
            master_shape: Some(1),
            ..Shape::default()
        };
        sh.sheet.text = Some("label".into());
        let mut i_char = Section {
            name: "Character".into(),
            ..Section::default()
        };
        let mut i_row = Row {
            ix: 0,
            ..Row::default()
        };
        i_row.cells.push(("Size".into(), Cell::value("0.152778")));
        i_char.rows.push(i_row);
        sh.sheet.children.push(SheetChild::Section(i_char));
        doc.pages.push(Page {
            id: 0,
            shapes: vec![sh],
            ..Page::default()
        });
        // Bold and Font come from the MASTER, Size from the instance
        // — the same mix the renderer draws.
        let ctx = ctx_for(&doc, &[1]);
        assert_eq!(
            ctx.bold,
            ToggleState::On,
            "the master's Style is read per cell"
        );
        assert_eq!(ctx.font.as_deref(), Some("Calibri"));
        assert!((ctx.size_pt.unwrap() - 11.0).abs() < 0.01);
    }

    /// A readable shape's ABSENT cells classify as their renderer
    /// defaults, never as unreadable: one bold shape beside one bare
    /// shape reads Mixed bold (not uniform-on) and the shared
    /// HorzAlign default (CodeRabbit on PR #716).
    #[test]
    fn bare_shape_beside_styled_shape_classifies_defaults() {
        let mut doc = doc_with_shapes(vec![vec![("Character", "Style", "1")]]);
        // A bare sibling: text, no Character/Paragraph sections at
        // all — every read falls to its default.
        let mut bare = Shape {
            id: 2,
            ..Shape::default()
        };
        bare.sheet.text = Some("bare".into());
        doc.pages[0].shapes.push(bare);
        let ctx = ctx_for(&doc, &[1, 2]);
        assert_eq!(
            ctx.bold,
            ToggleState::Mixed,
            "one styled shape beside one bare shape is mixed"
        );
        assert_eq!(ctx.align, Some(1), "both read the center default");
    }

    /// Paragraph reads SKIP inherited snapshots like the renderer's
    /// `para_cell`: an instance's cached `Bullet=1, F="Inh"` (or
    /// `IndLeft`, the stepper's base) is a stale marker — the live
    /// master value is what the ribbon must read, or a toggle writes
    /// from a base the renderer never paints (CodeRabbit round 2 on
    /// PR #716).
    #[test]
    fn paragraph_reads_skip_inherited_snapshots() {
        let mut doc = Document::default();
        // The master: Bullet=0.
        let mut master_shape = Shape {
            id: 1,
            ..Shape::default()
        };
        let mut m_para = Section {
            name: "Paragraph".into(),
            ..Section::default()
        };
        let mut m_row = Row {
            ix: 0,
            ..Row::default()
        };
        m_row.cells.push(("Bullet".into(), Cell::value("0")));
        m_para.rows.push(m_row);
        master_shape
            .sheet
            .children
            .push(SheetChild::Section(m_para));
        doc.masters.push(vsdx::model::Master {
            id: 0,
            shapes: vec![master_shape],
            ..vsdx::model::Master::default()
        });
        // The instance: a Paragraph row whose Bullet cell carries a
        // STALE cached V of 1 flagged inherited.
        let mut sh = Shape {
            id: 1,
            master: Some(0),
            master_shape: Some(1),
            ..Shape::default()
        };
        sh.sheet.text = Some("label".into());
        let mut i_para = Section {
            name: "Paragraph".into(),
            ..Section::default()
        };
        let mut i_row = Row {
            ix: 0,
            ..Row::default()
        };
        i_row.cells.push((
            "Bullet".into(),
            Cell {
                v: Some("1".into()),
                f: Some("Inh".into()),
                ..Cell::default()
            },
        ));
        i_para.rows.push(i_row);
        sh.sheet.children.push(SheetChild::Section(i_para));
        doc.pages.push(Page {
            id: 0,
            shapes: vec![sh],
            ..Page::default()
        });
        let ctx = ctx_for(&doc, &[1]);
        assert_eq!(
            ctx.bullets,
            ToggleState::Off,
            "the stale inherited V=1 never marks the chip; the master's 0 rules"
        );
    }

    /// A shape with an explicit Font beside a readable shape with
    /// NONE classifies Mixed — the combo paints blank, never the
    /// explicit family as uniform (CodeRabbit round 2 on PR #716).
    #[test]
    fn absent_font_beside_named_font_reads_mixed() {
        let mut doc = doc_with_shapes(vec![vec![("Character", "Font", "Calibri")]]);
        let mut bare = Shape {
            id: 2,
            ..Shape::default()
        };
        bare.sheet.text = Some("bare".into());
        doc.pages[0].shapes.push(bare);
        // One named: uniform.
        assert_eq!(ctx_for(&doc, &[1]).font.as_deref(), Some("Calibri"));
        // Named beside absent: blank.
        assert_eq!(
            ctx_for(&doc, &[1, 2]).font,
            None,
            "a named family beside an absent family reads blank"
        );
        // Both absent: blank too (uniform empty maps back to None).
        assert_eq!(ctx_for(&doc, &[2]).font, None);
    }
}
