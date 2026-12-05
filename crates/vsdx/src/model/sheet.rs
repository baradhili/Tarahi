//! The ShapeSheet and its ordered child containers.

use super::cell::{Cell, Section};
use super::raw::{Attrs, RawEl};

/// One child of a sheet body, in document order. Real sheets interleave
/// `Cell`s with `Trigger`s (and occasionally other elements), so order is
/// part of the round-trip contract.
#[derive(Debug, Clone, PartialEq)]
pub enum SheetChild {
    Cell(String, Cell),
    Section(Section),
    Raw(RawEl),
}

/// A ShapeSheet: an ordered child list plus the derived text fields.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sheet {
    /// Opening-tag attributes (`PageSheet LineStyle='0' …`).
    pub attrs: Attrs,
    /// Cells, sections, and raw elements (`Trigger`, …) in document order.
    pub children: Vec<SheetChild>,
    /// Plain text content of `<Text>` (markup stripped) — rendering input.
    pub text: Option<String>,
    /// Raw inner XML of `<Text>` (markup, entities, CDATA verbatim) —
    /// writing output. `Some("")` for an empty `<Text/>`.
    pub text_raw: Option<String>,
}

impl Sheet {
    pub fn cell(&self, name: &str) -> Option<&Cell> {
        self.children.iter().find_map(|c| match c {
            SheetChild::Cell(n, cell) if n == name => Some(cell),
            _ => None,
        })
    }

    /// Insert or replace a cell by name, preserving position on replace.
    pub fn set_cell(&mut self, name: &str, cell: Cell) {
        let cell = Cell {
            attrs: {
                let mut a: Attrs = vec![("N".into(), name.to_string())];
                if let Some(v) = &cell.v {
                    a.push(("V".into(), v.clone()));
                }
                if let Some(u) = &cell.u {
                    a.push(("U".into(), u.clone()));
                }
                if let Some(f) = &cell.f {
                    a.push(("F".into(), f.clone()));
                }
                a
            },
            ..cell
        };
        for child in self.children.iter_mut() {
            if let SheetChild::Cell(n, slot) = child {
                if n == name {
                    *slot = cell;
                    return;
                }
            }
        }
        self.children.push(SheetChild::Cell(name.to_string(), cell));
    }

    /// Whether the sheet carries any section.
    pub fn has_sections(&self) -> bool {
        self.children
            .iter()
            .any(|c| matches!(c, SheetChild::Section(_)))
    }

    /// All sections with the given name, ordered by IX.
    pub fn sections_named(&self, name: &str) -> Vec<&Section> {
        let mut v: Vec<&Section> = self
            .children
            .iter()
            .filter_map(|c| match c {
                SheetChild::Section(s) if s.name == name => Some(s),
                _ => None,
            })
            .collect();
        v.sort_by_key(|s| s.ix);
        v
    }

    /// The section with exactly this (name, ix), if present.
    pub fn section(&self, name: &str, ix: i64) -> Option<&Section> {
        self.children.iter().find_map(|c| match c {
            SheetChild::Section(s) if s.name == name && s.ix == ix => Some(s),
            _ => None,
        })
    }

    /// Every shape-data section on the sheet, canonical spelling
    /// first (#433) — the one-concept readers consult when order
    /// matters (a row name living under both spellings belongs to the
    /// canonical one).
    pub fn shape_data_sections(&self) -> Vec<&Section> {
        SHAPE_DATA_SECTIONS
            .iter()
            .flat_map(|n| self.sections_named(n))
            .collect()
    }

    /// The (section, IX) a LOCAL shape-data row name lives in,
    /// canonical spelling first (#433) — the write target for an edit
    /// of that row, so a `Property` section at a nonzero IX (a sheet
    /// can carry Property at IX 0 and IX 2) or a legacy `Prop` row is
    /// edited where it lives instead of forking a row at IX 0.
    /// `None` when only the master carries the row (the edit
    /// materializes it — see [`Sheet::shape_data_section_for_write`]).
    pub fn shape_data_row_origin(&self, name: &str) -> Option<(String, i64)> {
        for sec in self.shape_data_sections() {
            if sec
                .rows
                .iter()
                .any(|r| r.n.as_deref() == Some(name) && !r.is_deleted())
            {
                return Some((sec.name.clone(), sec.ix));
            }
        }
        None
    }

    /// The section name a shape-data WRITE targets (#433): the sheet's
    /// existing canonical section if it carries one, else its legacy
    /// `Prop` section (edits land where the rows live instead of
    /// forking a second section), else the canonical name for the
    /// section the write materializes.
    pub fn shape_data_section_for_write(&self) -> &'static str {
        for name in SHAPE_DATA_SECTIONS {
            if !self.sections_named(name).is_empty() {
                return name;
            }
        }
        SHAPE_DATA_SECTIONS[0]
    }
}

/// The shape-data section spellings, canonical first (#433): the
/// corpus, `dc edit`'s cell router, and ChangeShape write
/// `<Section N='Property'>`; `Prop` is the legacy spelling the Shape
/// Data dialog wrote before the unification, kept readable so
/// dialog-authored documents keep working. One concept, one row
/// namespace — the canonical spelling wins name collisions.
pub const SHAPE_DATA_SECTIONS: [&str; 2] = ["Property", "Prop"];

/// A child of a `<Page>`/`<Master>` index entry, in document order.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexChild {
    /// `<PageSheet>`/`<MasterSheet>` — `tag` preserves which, `sheet.attrs`
    /// hold the opening-tag attributes.
    Sheet { tag: String, sheet: Sheet },
    /// `<Rel r:id='…'/>`.
    Rel(Attrs),
    /// Anything else (notably `<Icon>`), kept verbatim.
    Raw(RawEl),
}
