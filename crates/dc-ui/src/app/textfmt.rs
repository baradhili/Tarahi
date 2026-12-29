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
    /// The selected shapes' effective first-row cell of a section, as
    /// a number — `None` when the cell resolves nowhere (the toggle
    /// then starts from 0).
    fn textfmt_row_num(
        &self,
        page_id: i64,
        sid: i64,
        section: &str,
        cell: &str,
    ) -> Option<f64> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page_id)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, sid)?;
        let chain = shape_chain(&ed.doc, page_id, sid).ok()?;
        ed.doc
            .effective_sheet(sh, &chain)
            .sections_named(section)
            .first()
            .and_then(|sec| sec.rows.first())
            .and_then(|r| r.cell(cell))
            .and_then(|c| c.numeric())
    }

    /// One `Macro` carrying `cells` (name → value) written as row-0
    /// `SetRowCell`s on every selected shape — the whole-selection
    /// single undo step every #453 command commits through.
    fn textfmt_macro(
        &mut self,
        label: String,
        cells: Vec<(&'static str, &'static str, String)>,
    ) {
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
        if !cmds.is_empty() {
            self.apply(Macro::new(label, cmds));
        }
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
            self.apply(Macro::new(label, cmds));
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
            let label = crate::i18n::strs().msg_undo_text_strikethrough().to_string();
            self.apply(Macro::new(label, cmds));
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
            let style = if small_caps {
                style | 8
            } else {
                style & !8
            };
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
            self.apply(Macro::new(label, cmds));
        }
    }

    /// #453 B7: set `Paragraph.HorzAlign` (0 left / 1 center / 2
    /// right / 3 justify) across the selection.
    pub(super) fn set_para_horz_align(&mut self, v: u8) {
        let label = crate::i18n::strs().msg_undo_text_align().to_string();
        self.textfmt_macro(label, vec![("Paragraph", "HorzAlign", format!("{}", v as i32))]);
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
            self.apply(Macro::new(label, cmds));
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
            self.apply(Macro::new(label, cmds));
        }
    }
}
