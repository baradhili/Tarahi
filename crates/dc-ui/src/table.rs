//! Native table shapes (#135 wave 1, #475): the substrate — the
//! builder and the detection predicate. A table is one `Type='Group'`
//! shape whose grid is recorded as named rows in the group's `User`
//! section; each cell is one plain `Type='Shape'` member. The group
//! XForm is the members' union bbox with `LocPin` at its bottom-left
//! (the `GroupShapes` convention), so move / resize / z-order inherit
//! from existing group semantics. Synthetic cells only — no Microsoft
//! content (cleanroom policy).
//!
//! Two of those inherited group semantics need naming so the lane
//! metadata's owner stays unambiguous:
//!
//! - **Resize**: a group resize scales the members' literal XForm
//!   cells only (`scale_group_members`); it does not rewrite these
//!   `User` rows. The re-sync owner is THIS wave's steps S9/S10 —
//!   detect the scaled table and append `SetRowCell` writes
//!   recomputing `RowH.*` / `ColW.*` — not derivation from the
//!   members. Until those steps land, lane metadata is
//!   builder-written and update-free.
//! - **Duplicate**: `DuplicateShape` renumbers only the cloned root;
//!   descendants keep their original IDs — a pre-existing dc-core gap
//!   for every group with sub-shapes (#637). A duplicated table
//!   inherits that gap; it is not a table-specific guarantee.
//!
//! Grid metadata (row name → meaning):
//!
//! | row name | meaning |
//! |---|---|
//! | `Rows` | row count (Value) |
//! | `Cols` | column count (Value) |
//! | `RowH.<i>` | row height, inches (Value) |
//! | `ColW.<j>` | column width, inches (Value) |
//! | `Merge.<r>.<c>` | merged region (wave 3; not written here) |
//!
//! Each member carries its grid position in `User.Pos` (Prompt
//! `r,c,rs,cs`), so positions stay grid-owned. `is_table` — the
//! group sheet carries `User.Rows` — is the single detection
//! predicate every guard and later wave keys on. No authoring UI in
//! this wave: the Insert ▸ Table dialog is wave 2.

use vsdx::model::{Cell, Row, Section, Shape, ShapeFlow, SheetChild};

/// Per-cell formatting applied to every table cell. The default
/// follows the plain-rectangle convention the built-in catalog uses:
/// hairline black outline, white fill, 12 pt text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CellDefaults {
    /// Outline weight, inches (hairline = 0.75 pt).
    pub line_weight_in: f64,
    /// Outline color, Visio palette index (0 = black).
    pub line_color: i64,
    /// Fill color, Visio palette index (1 = white).
    pub fill_color: i64,
    /// Text size, points — written as the `Size` cell of Character
    /// row 0 (the VSDX form; a top-level `Char.Size` literal maps to
    /// nothing).
    pub font_size_pt: f64,
}

impl Default for CellDefaults {
    fn default() -> Self {
        Self {
            line_weight_in: 0.75 / 72.0,
            line_color: 0,
            fill_color: 1,
            font_size_pt: 12.0,
        }
    }
}

/// The single detection predicate: a table is a `Type='Group'` shape
/// whose sheet carries `User.Rows`. Every guard and later wave
/// resolves table membership through helpers built on this.
pub fn is_table(shape: &Shape) -> bool {
    shape.type_.as_deref() == Some("Group") && user_row(shape, "Rows").is_some()
}

/// The named `User` row on a shape's sheet, skipping locally deleted
/// rows (#293 semantics: Visio honors `Del='1'` as gone).
fn user_row<'a>(shape: &'a Shape, name: &str) -> Option<&'a Row> {
    shape.sheet.children.iter().find_map(|c| match c {
        SheetChild::Section(s) if s.name == "User" => s
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some(name) && !r.is_deleted()),
        _ => None,
    })
}

/// A named User row with a Value cell and an optional Prompt cell.
fn user_row_value(sheet: &mut vsdx::model::Sheet, name: &str, v: String, prompt: Option<String>) {
    let mut cells = vec![("Value".to_string(), Cell::value(v))];
    if let Some(p) = prompt {
        cells.push(("Prompt".to_string(), Cell::value(p)));
    }
    let row = Row {
        n: Some(name.to_string()),
        cells,
        ..Row::default()
    };
    if let Some(SheetChild::Section(sec)) = sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "User"))
    {
        sec.rows.push(row);
    } else {
        sheet.children.push(SheetChild::Section(Section {
            name: "User".into(),
            rows: vec![row],
            ..Section::default()
        }));
    }
}

/// A cell outline as RELATIVE geometry rows (`RelMoveTo` /
/// `RelLineTo`, 0..1 fractions of Width / Height — the renderer
/// scales them by the frame), so a cell keeps its drawn bounds when a
/// later wave grows or merges it.
fn add_cell_geometry(sheet: &mut vsdx::model::Sheet) {
    let rows = [
        (1, "RelMoveTo", 0.0, 0.0),
        (2, "RelLineTo", 1.0, 0.0),
        (3, "RelLineTo", 1.0, 1.0),
        (4, "RelLineTo", 0.0, 1.0),
        (5, "RelLineTo", 0.0, 0.0),
    ]
    .into_iter()
    .map(|(ix, t, x, y)| Row {
        t: Some(t.into()),
        ix,
        attrs: vec![("T".into(), t.into()), ("IX".into(), ix.to_string())],
        cells: vec![
            ("X".into(), Cell::value(format!("{x:.6}"))),
            ("Y".into(), Cell::value(format!("{y:.6}"))),
        ],
        ..Row::default()
    })
    .collect();
    sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        attrs: vec![("N".into(), "Geometry".into()), ("IX".into(), "0".into())],
        rows,
        ..Section::default()
    }));
}

/// Plain-rectangle formatting on a cell: hairline black outline,
/// white fill, and the text size as the `Size` cell of Character row
/// 0.
fn apply_cell_defaults(sheet: &mut vsdx::model::Sheet, d: &CellDefaults) {
    sheet.set_cell(
        "LineWeight",
        Cell::value(format!("{:.6}", d.line_weight_in)),
    );
    sheet.set_cell("LineColor", Cell::value(d.line_color.to_string()));
    sheet.set_cell("FillForegnd", Cell::value(d.fill_color.to_string()));
    sheet.children.push(SheetChild::Section(Section {
        name: "Character".into(),
        rows: vec![Row {
            ix: 0,
            attrs: vec![("IX".into(), "0".into())],
            cells: vec![(
                "Size".into(),
                Cell::value(format!("{:.6}", d.font_size_pt / 72.0)),
            )],
            ..Row::default()
        }],
        ..Section::default()
    }));
}

/// Build a table group: `rows` × `cols` cells of `cell_size`
/// (width, height) inches, with the group's bottom-left at `origin`
/// (page inches). Members are stamped `id` + 1 .. `id` + rows × cols
/// in row-major order (the caller reserves the id block — `AddShape`
/// inserts the tree verbatim), row 0 the TOP row (y-up group frame).
pub fn table_shape(
    id: i64,
    rows: usize,
    cols: usize,
    origin: (f64, f64),
    cell_size: (f64, f64),
    defaults: CellDefaults,
) -> Shape {
    let (w, h) = cell_size;
    let total_w = w * cols as f64;
    let total_h = h * rows as f64;
    let mut group = Shape {
        id,
        name_u: Some(format!("Group.{id}")),
        type_: Some("Group".into()),
        flow: vec![ShapeFlow::Shapes],
        ..Shape::default()
    };
    let g = &mut group.sheet;
    g.set_cell("PinX", Cell::value(format!("{:.6}", origin.0)));
    g.set_cell("PinY", Cell::value(format!("{:.6}", origin.1)));
    g.set_cell("Width", Cell::value(format!("{:.6}", total_w)));
    g.set_cell("Height", Cell::value(format!("{:.6}", total_h)));
    g.set_cell("LocPinX", Cell::value("0"));
    g.set_cell("LocPinY", Cell::value("0"));
    g.set_cell("Angle", Cell::value("0"));
    g.set_cell("FlipX", Cell::value("0"));
    g.set_cell("FlipY", Cell::value("0"));
    user_row_value(g, "Rows", rows.to_string(), None);
    user_row_value(g, "Cols", cols.to_string(), None);
    for i in 0..rows {
        user_row_value(g, &format!("RowH.{i}"), format!("{h:.6}"), None);
    }
    for j in 0..cols {
        user_row_value(g, &format!("ColW.{j}"), format!("{w:.6}"), None);
    }

    let mut members = Vec::with_capacity(rows * cols);
    let mut mid = id + 1;
    for r in 0..rows {
        for c in 0..cols {
            // Group-local frame, y-up: row 0 is the top row, so a
            // cell's bottom edge sits below the lanes above it.
            let x: f64 = (0..c).map(|_| w).sum();
            let y: f64 = total_h - (r + 1) as f64 * h;
            let mut m = Shape {
                id: mid,
                type_: Some("Shape".into()),
                ..Shape::default()
            };
            mid += 1;
            m.sheet.set_cell("PinX", Cell::value(format!("{x:.6}")));
            m.sheet.set_cell("PinY", Cell::value(format!("{y:.6}")));
            m.sheet.set_cell("Width", Cell::value(format!("{w:.6}")));
            m.sheet.set_cell("Height", Cell::value(format!("{h:.6}")));
            m.sheet.set_cell("LocPinX", Cell::value("0"));
            m.sheet.set_cell("LocPinY", Cell::value("0"));
            apply_cell_defaults(&mut m.sheet, &defaults);
            add_cell_geometry(&mut m.sheet);
            // The position lives in the Prompt cell; the Value cell
            // holds a neutral number so Visio sees a well-formed user
            // row.
            user_row_value(
                &mut m.sheet,
                "Pos",
                "1".to_string(),
                Some(format!("{r},{c},1,1")),
            );
            members.push(m);
        }
    }
    group.sub_shapes = members;
    group
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(s: &Shape, n: &str) -> f64 {
        s.sheet
            .cell(n)
            .and_then(|c| c.numeric())
            .unwrap_or_else(|| panic!("cell {n} missing or non-numeric"))
    }

    fn user_value(s: &Shape, name: &str) -> String {
        user_row(s, name)
            .and_then(|r| r.cell("Value").and_then(|c| c.v.clone()))
            .unwrap_or_else(|| panic!("User.{name} missing"))
    }

    #[test]
    fn built_table_is_detectable_and_a_plain_group_is_not() {
        let t = table_shape(10, 2, 3, (1.0, 1.0), (0.5, 0.25), CellDefaults::default());
        assert!(is_table(&t));
        // A group without the metadata row is not a table.
        let plain = Shape {
            id: 1,
            type_: Some("Group".into()),
            ..Shape::default()
        };
        assert!(!is_table(&plain));
        // A non-group carrying the metadata row is not a table — a
        // table is one `Type='Group'` shape.
        let mut not_group = table_shape(30, 2, 2, (0.0, 0.0), (0.5, 0.5), CellDefaults::default());
        not_group.type_ = Some("Shape".into());
        assert!(!is_table(&not_group));
        // A locally deleted `User.Rows` row is gone (#293) — not a table.
        let mut deleted = table_shape(20, 2, 2, (0.0, 0.0), (0.5, 0.5), CellDefaults::default());
        for c in deleted.sheet.children.iter_mut() {
            if let SheetChild::Section(s) = c {
                if s.name == "User" {
                    for r in s.rows.iter_mut() {
                        if r.n.as_deref() == Some("Rows") {
                            r.attrs.push(("Del".into(), "1".into()));
                        }
                    }
                }
            }
        }
        assert!(!is_table(&deleted));
    }

    #[test]
    fn group_frames_the_union_with_grid_metadata() {
        let t = table_shape(10, 3, 4, (2.0, 3.0), (0.5, 0.25), CellDefaults::default());
        assert_eq!(num(&t, "Width"), 2.0);
        assert_eq!(num(&t, "Height"), 0.75);
        assert_eq!(num(&t, "PinX"), 2.0);
        assert_eq!(num(&t, "PinY"), 3.0);
        assert_eq!(num(&t, "LocPinX"), 0.0);
        assert_eq!(num(&t, "LocPinY"), 0.0);
        // The grid metadata reads back: counts and one row per lane.
        assert_eq!(user_value(&t, "Rows"), "3");
        assert_eq!(user_value(&t, "Cols"), "4");
        for i in 0..3 {
            let row_h = user_row(&t, &format!("RowH.{i}"))
                .and_then(|r| r.cell("Value").and_then(|c| c.numeric()))
                .unwrap();
            assert_eq!(row_h, 0.25, "RowH.{i}");
        }
        for j in 0..4 {
            let col_w = user_row(&t, &format!("ColW.{j}"))
                .and_then(|r| r.cell("Value").and_then(|c| c.numeric()))
                .unwrap();
            assert_eq!(col_w, 0.5, "ColW.{j}");
        }
    }

    #[test]
    fn member_zero_zero_sits_in_the_top_row() {
        let t = table_shape(10, 3, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        // Row-major ids: (0,0) is the first member.
        let m = &t.sub_shapes[0];
        assert_eq!(m.id, 11);
        assert_eq!(
            user_row(m, "Pos")
                .and_then(|r| r.cell("Prompt").and_then(|c| c.v.clone()))
                .as_deref(),
            Some("0,0,1,1")
        );
        // y-up frame, row 0 on top: the cell's bottom edge sits one row
        // below the frame's top (LocPin is the bottom-left corner).
        assert_eq!(num(m, "PinX"), 0.0);
        assert_eq!(num(m, "PinY"), 0.75 - 0.25);
        assert_eq!(num(m, "Width"), 0.5);
        assert_eq!(num(m, "Height"), 0.25);
        // The last row's cell rests on the frame's bottom edge
        // (row-major order: the last member is (2,1) for 3 × 2).
        let last = &t.sub_shapes[t.sub_shapes.len() - 1];
        assert_eq!(
            user_row(last, "Pos")
                .and_then(|r| r.cell("Prompt").and_then(|c| c.v.clone()))
                .as_deref(),
            Some("2,1,1,1")
        );
        assert_eq!(num(last, "PinY"), 0.0);
        // Members are plain shapes with relative-outline geometry.
        assert_eq!(m.type_.as_deref(), Some("Shape"));
        let geo = m
            .sheet
            .section("Geometry", 0)
            .expect("member carries a Geometry section");
        assert_eq!(geo.rows[0].t.as_deref(), Some("RelMoveTo"));
        assert_eq!(geo.rows[1].t.as_deref(), Some("RelLineTo"));
    }
}
