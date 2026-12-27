//! Native table shapes (#135 wave 1, #475): the substrate — the
//! builder and the detection predicate. A table is one `Type='Group'`
//! shape whose grid is recorded as named rows in the group's `User`
//! section; each cell is one plain `Type='Shape'` member. The group
//! XForm is the members' union bbox with `LocPin` at its bottom-left
//! (the `GroupShapes` convention), so move / resize / z-order inherit
//! from existing group semantics. Synthetic cells only — no Microsoft
//! content (cleanroom policy).
//!
//! Three of those inherited group semantics need naming so the lane
//! metadata's owner stays unambiguous:
//!
//! - **Resize**: a group resize scales the members' literal XForm
//!   cells only (`scale_group_members`); the lane rows are NOT
//!   derived from the members — the resize commit re-syncs them
//!   itself (S9, `table_resize_resync` in `app/tables.rs`: every
//!   table in the resized subtree gets `RowH.*` × ky / `ColW.*` × kx
//!   as `SetRowCell` writes riding the resize's Macro, absent lanes
//!   included). An axis with an EFFECTIVE lock (S10 —
//!   `LockWidth`/`LockHeight`, local or inherited through the shape
//!   chain) cancels its scale for the frame, the members and the
//!   metadata alike: member scaling already keeps a locked shape's
//!   size, and the locked axis's lanes stay verbatim with it.
//! - **Duplicate**: `DuplicateShape` renumbers the cloned subtree and
//!   rewrites the copy's in-tree `Sheet.<id>!` formulas (#637), so a
//!   duplicated table carries unique member IDs. The `User.Pos`
//!   positions are plain metadata strings, not formulas, and clone
//!   verbatim.
//! - **Ungroup** (S8): `UngroupShape` removes the group sheet, and
//!   the grid's `User` rows die with it — the break is one-way
//!   (re-grouping makes an ordinary group, never a table) and the
//!   status note says so. The members stay as bare cell rectangles:
//!   their leftover `User.Pos` rows are inert with no owning table,
//!   and nothing strips them.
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
//! group sheet carries BOTH grid markers, `User.Rows` and
//! `User.Cols` — is the single detection predicate every guard and
//! later wave keys on. No authoring UI in this wave: the Insert ▸
//! Table dialog is wave 2.
//!
//! The reader (`grid`, S2) walks the `User` rows in ONE pass,
//! dispatching counts, lanes and `Merge.*` by row name — a
//! per-coordinate probe would be O(rows × cols × meta) on the UI
//! thread. An ABSENT lane row takes its documented default
//! (`DEFAULT_ROW_H_IN` / `DEFAULT_COL_W_IN`); a PRESENT lane row
//! with a missing, non-numeric, non-finite or non-positive Value
//! REFUSES the grid — the lane defines real geometry, and guessing
//! would diverge from the drawn cells — and so does a count that is
//! absent, non-integer, zero or above `MAX_LANES`. `member_pos`
//! parses a member's `User.Pos` Prompt raw; `member_pos_in`
//! validates it against a grid (zero spans rejected, anchor and
//! spans clamped to real lanes) and is the only accessor indexing
//! sites may use.

use std::collections::{BTreeMap, HashSet};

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
/// whose sheet carries BOTH grid markers, `User.Rows` and `User.Cols`
/// — the pair the builder always writes, and the only pair a grid
/// reader could actually supply. Every guard and later wave resolves
/// table membership through helpers built on this. A lone `Rows`
/// marker (a stray user row, or one copied onto a detached group by a
/// generic inheritance snapshot) must NOT classify a table: the grid
/// reader refuses without `Cols`, and the drag guard would over-fire
/// on children the base armed (#642 architecture review).
pub fn is_table(shape: &Shape) -> bool {
    shape.type_.as_deref() == Some("Group")
        && user_row(shape, "Rows").is_some()
        && user_row(shape, "Cols").is_some()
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

/// One `User.*` row's Prompt cell text (the `Pos` / `Merge`
/// row-span carrier).
fn user_prompt(shape: &Shape, name: &str) -> Option<String> {
    user_row(shape, name)
        .and_then(|r| r.cell("Prompt"))
        .and_then(|c| c.v.clone())
}

/// Does the named lane row's `Value` cell carry a real formula (an
/// `F` that is neither `Inh` nor `No Formula`)? A formula-owned lane
/// is never the resize re-sync's to write (#475 S9): the author
/// pinned the value (a `GUARD`, a function), and overwriting the
/// cell would destroy the formula silently — the same
/// never-ours-to-write rule `scale_group_members` applies to a
/// member's formula-driven Xform cells. The row keeps evaluating to
/// what its author pinned; the re-sync leaves it and scales the
/// other lanes. The reader still reads the row's cached `V`
/// (`Cell::numeric` does not consult `F`), so such a lane stays a
/// valid grid lane — readable, not writable. A locally deleted row
/// is the reader's absent-lane case and remains materializable.
pub fn lane_formula_owned(shape: &Shape, name: &str) -> bool {
    user_row(shape, name)
        .and_then(|r| r.cell("Value"))
        .is_some_and(|c| {
            c.f.as_deref()
                .is_some_and(|f| f != "Inh" && f != "No Formula")
        })
}

/// The lane row the READER resolves for lane `i` of one family
/// (`"RowH."` / `"ColW."` — the prefix with its dot): the first row,
/// across the `User` sections in document order and skipping
/// locally deleted rows, whose name parses to that lane index —
/// returned as (its section's IX, its ACTUAL name). The reader's
/// suffix parse is lenient (`RowH.00` is lane zero), so a write must
/// target THAT row under its own spelling: a canonical `RowH.0`
/// appended beside it would be a second occurrence the reader never
/// takes, and the section must be the one the row actually lives in
/// (document order decides, not IX). `None` when no row resolves —
/// the caller materializes the canonical name in the
/// document-first section.
pub fn lane_row_address(s: &Shape, prefix: &str, i: usize) -> Option<(i64, String)> {
    for c in &s.sheet.children {
        let SheetChild::Section(sec) = c else {
            continue;
        };
        if sec.name != "User" {
            continue;
        }
        for r in &sec.rows {
            if r.is_deleted() {
                continue;
            }
            let Some(name) = r.n.as_deref() else { continue };
            if name
                .strip_prefix(prefix)
                .and_then(|sfx| sfx.trim().parse::<usize>().ok())
                == Some(i)
            {
                return Some((sec.ix, name.to_string()));
            }
        }
    }
    None
}

/// The document-first `User` section's IX — where a materialized
/// lane row lands (`user_row_value`'s own targeting rule, so a
/// first-occurrence reader takes it). `None` only for a sheet with
/// no `User` section at all — never a readable table, whose
/// `is_table` markers live in one.
pub fn user_section_ix(s: &Shape) -> Option<i64> {
    s.sheet.children.iter().find_map(|c| match c {
        SheetChild::Section(sec) if sec.name == "User" => Some(sec.ix),
        _ => None,
    })
}

/// The parsed grid: counts materialized as lane-size vectors (top
/// row / leftmost column first), inches throughout, plus the merged
/// regions.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// Row heights, inches.
    pub row_h: Vec<f64>,
    /// Column widths, inches.
    pub col_w: Vec<f64>,
    /// Merged regions: (anchor row, anchor col, row span, col span).
    pub merges: Vec<(usize, usize, usize, usize)>,
}

/// The row height `grid()` substitutes for an ABSENT `RowH.<i>` row,
/// inches.
pub const DEFAULT_ROW_H_IN: f64 = 0.35;
/// The column width `grid()` substitutes for an ABSENT `ColW.<j>`
/// row, inches.
pub const DEFAULT_COL_W_IN: f64 = 0.9;
/// The lane-count ceiling: a `Rows` / `Cols` count of 0 or above
/// this refuses the grid.
pub const MAX_LANES: usize = 500;

/// One lane-count cell: a readable integer in `1..=MAX_LANES`.
/// Absent, non-numeric, non-finite, fractional, zero and oversized
/// counts all refuse (`None`) — a fractional count cannot index
/// lanes, and an oversized one would make every grid walk O(500²).
fn lane_count(v: Option<f64>) -> Option<usize> {
    let v = v?;
    if !v.is_finite() || v < 1.0 || v > MAX_LANES as f64 || v.fract() != 0.0 {
        return None;
    }
    Some(v as usize)
}

/// `Merge.<r>.<c>` → (anchor row, anchor col); anything else `None`.
fn parse_merge_name(name: &str) -> Option<(usize, usize)> {
    let s = name.strip_prefix("Merge.")?;
    let (r, c) = s.split_once('.')?;
    Some((r.trim().parse().ok()?, c.trim().parse().ok()?))
}

/// Read a table group's grid metadata: `None` for a non-table or an
/// unreadable grid. ONE pass over the `User` rows dispatches
/// counts, lanes and `Merge.*` by row name.
///
/// An ABSENT lane row takes its documented default
/// (`DEFAULT_ROW_H_IN` / `DEFAULT_COL_W_IN`); a PRESENT lane row
/// whose Value is missing, non-numeric, non-finite or non-positive
/// refuses the whole grid — the lane defines real geometry, and
/// guessing would diverge from the drawn cells. A count that is
/// absent, non-integer, non-finite, zero or above `MAX_LANES`
/// refuses likewise (see `lane_count`). Duplicate rows take the
/// first occurrence (the same rule `user_row` applies). Lane rows
/// with an unparseable or out-of-count index are not our lanes and
/// are ignored — the counts define the grid's extent.
///
/// `Merge.*` records are read leniently (wave 3's consumers
/// re-validate against live members): a record without a readable
/// Value span or anchored outside the grid is skipped, row spans
/// come from the Prompt (default 1) and spans are clamped to the
/// grid edge, and only regions wider or taller than one cell are
/// kept — a 1×1 record is not a merge.
pub fn grid(s: &Shape) -> Option<Grid> {
    // A non-table has no grid, whatever rows it carries — the doc
    // promise and the single-predicate rule (`is_table`) agree.
    if !is_table(s) {
        return None;
    }
    let mut n_rows: Option<f64> = None;
    let mut n_cols: Option<f64> = None;
    let mut rows_seen = false;
    let mut cols_seen = false;
    // Present lane rows by parsed index → their Value (None = the
    // row is there but carries no readable number).
    let mut row_lanes: BTreeMap<usize, Option<f64>> = BTreeMap::new();
    let mut col_lanes: BTreeMap<usize, Option<f64>> = BTreeMap::new();
    let mut merge_rows: Vec<(usize, usize, Option<f64>, Option<usize>)> = Vec::new();
    // Anchors already recorded — duplicate `Merge.<r>.<c>` rows take
    // the first occurrence, the same rule as the counts and lanes.
    let mut merge_anchors = HashSet::new();

    // The User rows in DOCUMENT order — the order `user_row` reads,
    // `user_prompt` reads and `user_row_value` writes (it targets the
    // document-first section) — so every reader's first-occurrence
    // rule picks the same row. (`sections_named` sorts by IX, which
    // can disagree with document order on a multi-section sheet.)
    let user_rows = s.sheet.children.iter().filter_map(|c| match c {
        SheetChild::Section(sec) if sec.name == "User" => Some(sec),
        _ => None,
    });
    let user_rows = user_rows.flat_map(|sec| sec.rows.iter());
    for r in user_rows {
        if r.is_deleted() {
            continue;
        }
        let Some(name) = r.n.as_deref() else {
            continue;
        };
        let value = r.cell("Value").and_then(|c| c.numeric());
        match name {
            "Rows" if !rows_seen => {
                rows_seen = true;
                n_rows = value;
            }
            "Cols" if !cols_seen => {
                cols_seen = true;
                n_cols = value;
            }
            _ => {
                if let Some(i) = name
                    .strip_prefix("RowH.")
                    .and_then(|s| s.trim().parse().ok())
                {
                    row_lanes.entry(i).or_insert(value);
                } else if let Some(j) = name
                    .strip_prefix("ColW.")
                    .and_then(|s| s.trim().parse().ok())
                {
                    col_lanes.entry(j).or_insert(value);
                } else if let Some((mr, mc)) = parse_merge_name(name) {
                    if merge_anchors.insert((mr, mc)) {
                        let rs = r
                            .cell("Prompt")
                            .and_then(|p| p.v.as_deref())
                            .and_then(|p| p.trim().parse::<usize>().ok());
                        merge_rows.push((mr, mc, value, rs));
                    }
                }
            }
        }
    }

    let rows = lane_count(n_rows)?;
    let cols = lane_count(n_cols)?;
    let mut row_h = Vec::with_capacity(rows);
    for i in 0..rows {
        match row_lanes.get(&i) {
            None => row_h.push(DEFAULT_ROW_H_IN),
            Some(Some(v)) if v.is_finite() && *v > 0.0 => row_h.push(*v),
            // Present but unreadable, non-finite or non-positive.
            Some(_) => return None,
        }
    }
    let mut col_w = Vec::with_capacity(cols);
    for j in 0..cols {
        match col_lanes.get(&j) {
            None => col_w.push(DEFAULT_COL_W_IN),
            Some(Some(v)) if v.is_finite() && *v > 0.0 => col_w.push(*v),
            Some(_) => return None,
        }
    }
    let mut merges = Vec::new();
    for (r, c, cs_v, rs_p) in merge_rows {
        let Some(cs_v) = cs_v else {
            continue;
        };
        if r >= rows || c >= cols {
            continue;
        }
        let cs = (cs_v.max(1.0) as usize).min(cols - c);
        let rs = rs_p.unwrap_or(1).max(1).min(rows - r);
        if rs > 1 || cs > 1 {
            merges.push((r, c, rs, cs));
        }
    }
    Some(Grid {
        row_h,
        col_w,
        merges,
    })
}

/// A member's grid position: (row, col, row span, col span) from its
/// own `User.Pos` Prompt (`r,c,rs,cs` — members carry their grid
/// coordinates with them because their positions are grid-owned).
/// Raw parse: out-of-grid and zero-span values pass through; every
/// indexing site goes through `member_pos_in` instead.
pub fn member_pos(s: &Shape) -> Option<(usize, usize, usize, usize)> {
    let p = user_prompt(s, "Pos")?;
    let f: Vec<&str> = p.split(',').collect();
    if f.len() != 4 {
        return None;
    }
    let n: Option<Vec<usize>> = f.iter().map(|x| x.trim().parse::<usize>().ok()).collect();
    let n = n?;
    Some((n[0], n[1], n[2], n[3]))
}

/// `member_pos` validated and clamped against a grid: zero spans are
/// rejected and both the anchor and the spans are clamped to real
/// lanes, so the returned position always indexes `Grid` LANES
/// without further checks. It does NOT promise a member: the lane
/// bounds say nothing about the live member set (a merge removes
/// covered members — wave 3 — so the members are never a dense
/// `rows × cols` array), and member resolution must be a checked
/// lookup against the owning group, never `sub_shapes[r * cols + c]`.
/// `None` for a member without a readable position, a zero span, or
/// an empty grid.
pub fn member_pos_in(s: &Shape, g: &Grid) -> Option<(usize, usize, usize, usize)> {
    let (r, c, rs, cs) = member_pos(s)?;
    if rs == 0 || cs == 0 {
        return None;
    }
    let (rows, cols) = (g.row_h.len(), g.col_w.len());
    if rows == 0 || cols == 0 {
        return None;
    }
    let r = r.min(rows - 1);
    let c = c.min(cols - 1);
    Some((r, c, rs.min(rows - r), cs.min(cols - c)))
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

/// A six-decimal cell value, falling back to the shortest round-trip
/// spelling when six decimals would round a POSITIVE value to zero
/// (the S12 closing round's precision guard — the same rule the
/// resize re-sync's lane writes apply to a tiny lane): a positive
/// size the builder accepted must never serialize as the
/// present-but-non-positive value the grid reader refuses —
/// `0.0000001` stays readable instead of rounding to `0.000000`.
fn in_cell(v: f64) -> String {
    let fixed = format!("{v:.6}");
    if v > 0.0 && fixed.parse::<f64>().is_ok_and(|p| p <= 0.0) {
        format!("{v}")
    } else {
        fixed
    }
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
    // #475 S12 closing round, CodeRabbit round 2: an axis whose lane
    // is too small for the six-decimal house form keeps FULL
    // precision for the frame and every member position on it — six
    // decimals would round distinct lanes onto one shared position
    // (columns overlapping inside the frame). Ordinary dimensions
    // keep the six-decimal spelling (the committed fixture's bytes).
    let lane_tiny =
        |lane: f64| lane > 0.0 && format!("{lane:.6}").parse::<f64>().is_ok_and(|p| p <= 0.0);
    let tiny_x = lane_tiny(w);
    let tiny_y = lane_tiny(h);
    let axis_cell = |v: f64, tiny: bool| if tiny { format!("{v}") } else { in_cell(v) };
    let mut group = Shape {
        id,
        name_u: Some(format!("Group.{id}")),
        type_: Some("Group".into()),
        flow: vec![ShapeFlow::Shapes],
        ..Shape::default()
    };
    let g = &mut group.sheet;
    g.set_cell("PinX", Cell::value(axis_cell(origin.0, tiny_x)));
    g.set_cell("PinY", Cell::value(axis_cell(origin.1, tiny_y)));
    g.set_cell("Width", Cell::value(axis_cell(total_w, tiny_x)));
    g.set_cell("Height", Cell::value(axis_cell(total_h, tiny_y)));
    g.set_cell("LocPinX", Cell::value("0"));
    g.set_cell("LocPinY", Cell::value("0"));
    g.set_cell("Angle", Cell::value("0"));
    g.set_cell("FlipX", Cell::value("0"));
    g.set_cell("FlipY", Cell::value("0"));
    user_row_value(g, "Rows", rows.to_string(), None);
    user_row_value(g, "Cols", cols.to_string(), None);
    for i in 0..rows {
        user_row_value(g, &format!("RowH.{i}"), in_cell(h), None);
    }
    for j in 0..cols {
        user_row_value(g, &format!("ColW.{j}"), in_cell(w), None);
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
            m.sheet.set_cell("PinX", Cell::value(axis_cell(x, tiny_x)));
            m.sheet.set_cell("PinY", Cell::value(axis_cell(y, tiny_y)));
            m.sheet.set_cell("Width", Cell::value(axis_cell(w, tiny_x)));
            m.sheet
                .set_cell("Height", Cell::value(axis_cell(h, tiny_y)));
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

    /// Overwrite (or erase, `None`) a named User row's Value cell —
    /// the S2 refusal tests' lever for present-but-invalid lanes.
    fn set_user_value(s: &mut Shape, name: &str, v: Option<&str>) {
        for c in s.sheet.children.iter_mut() {
            if let SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(name) && !r.is_deleted() {
                            for (n, cell) in r.cells.iter_mut() {
                                if n == "Value" {
                                    cell.v = v.map(|v| v.to_string());
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        panic!("no User.{name} row to edit");
    }

    /// Mark a named User row locally deleted (#293) — the absent-lane
    /// tests' lever.
    fn del_user_row(s: &mut Shape, name: &str) {
        for c in s.sheet.children.iter_mut() {
            if let SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(name) {
                            r.attrs.push(("Del".into(), "1".into()));
                            return;
                        }
                    }
                }
            }
        }
        panic!("no User.{name} row to delete");
    }

    /// Set (or clear, `None`) a named User row's Value-cell formula —
    /// the formula-owned-lane tests' lever.
    fn set_user_formula(s: &mut Shape, name: &str, f: Option<&str>) {
        for c in s.sheet.children.iter_mut() {
            if let SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some(name) && !r.is_deleted() {
                            for (n, cell) in r.cells.iter_mut() {
                                if n == "Value" {
                                    cell.f = f.map(|f| f.to_string());
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        panic!("no User.{name} row to edit");
    }

    #[test]
    fn tiny_positive_lanes_stay_readable() {
        // S12 closing round's precision guard: a positive size below
        // the six-decimal formatting floor must never serialize as the
        // present-but-non-positive lane the grid reader refuses — the
        // shortest round-trip spelling keeps the built table coherent.
        let t = table_shape(10, 1, 1, (0.0, 0.0), (1e-7, 0.35), CellDefaults::default());
        let g = grid(&t).expect("the built table reads back");
        assert!(
            (g.col_w[0] - 1e-7).abs() < 1e-12,
            "the tiny lane stays positive: {}",
            g.col_w[0]
        );
        assert!((g.row_h[0] - 0.35).abs() < 1e-9);
        // Ordinary sizes keep their six-decimal spelling — the
        // committed fixture's bytes do not churn.
        let ordinary = table_shape(11, 1, 1, (0.0, 0.0), (0.9, 0.35), CellDefaults::default());
        assert_eq!(user_value(&ordinary, "ColW.0"), "0.900000");
    }

    #[test]
    fn tiny_columns_keep_distinct_positions() {
        // CodeRabbit S12 round 2: the one-column guard kept a tiny
        // lane READABLE, but the ACCUMULATED positions still rounded —
        // a 1e-6-wide frame of 1e-7 lanes serialized columns 5–9 all
        // onto the one shared PinX "0.000001", overlapping cells
        // inside the frame. The tiny axis keeps full precision for
        // the frame and every member position on it.
        let t = table_shape(10, 1, 10, (0.0, 0.0), (1e-7, 0.35), CellDefaults::default());
        let spellings: Vec<String> = t
            .sub_shapes
            .iter()
            .map(|m| {
                m.sheet
                    .cell("PinX")
                    .and_then(|c| c.v.clone())
                    .expect("every member carries PinX")
            })
            .collect();
        let mut distinct = spellings.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(
            distinct.len(),
            t.sub_shapes.len(),
            "no two columns share a written PinX: {spellings:?}"
        );
        // And the positions are the exact lane sums, not roundings:
        // column c sits at c × the lane width.
        for (c, m) in t.sub_shapes.iter().enumerate() {
            assert_eq!(num(m, "PinX"), c as f64 * 1e-7, "column {c}");
            assert_eq!(num(m, "Width"), 1e-7, "column {c} keeps its width");
        }
        assert_eq!(num(&t, "Width"), 1e-6, "the frame spans its lanes");
        // Ordinary dimensions keep the six-decimal spelling on both
        // axes (the fixture's bytes do not churn).
        let ordinary = table_shape(11, 1, 2, (0.0, 0.0), (0.9, 0.35), CellDefaults::default());
        assert_eq!(
            ordinary.sub_shapes[1]
                .sheet
                .cell("PinX")
                .and_then(|c| c.v.clone()),
            Some("0.900000".into())
        );
        assert_eq!(user_value(&ordinary, "ColW.0"), "0.900000");
    }

    #[test]
    fn lane_formula_owned_marks_only_real_formulas() {
        let mut t = table_shape(10, 2, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        assert!(
            !lane_formula_owned(&t, "RowH.0"),
            "a literal lane is writable"
        );
        set_user_formula(&mut t, "RowH.0", Some("GUARD(0.35 in)"));
        assert!(
            lane_formula_owned(&t, "RowH.0"),
            "a real formula pins the lane"
        );
        // `Inh` and `No Formula` are not authored formulas — the row
        // stays writable (a first edit materializes the literal, the
        // #196 seeding semantics).
        set_user_formula(&mut t, "RowH.1", Some("Inh"));
        assert!(!lane_formula_owned(&t, "RowH.1"));
        set_user_formula(&mut t, "ColW.0", Some("No Formula"));
        assert!(!lane_formula_owned(&t, "ColW.0"));
        // An absent or unknown row is the materializable absent-lane
        // case, not a formula.
        del_user_row(&mut t, "ColW.1");
        assert!(!lane_formula_owned(&t, "ColW.1"));
        assert!(!lane_formula_owned(&t, "RowH.9"));
    }

    /// Rewrite a member's `User.Pos` Prompt — the position codec
    /// tests' lever.
    fn set_pos_prompt(m: &mut Shape, p: &str) {
        for c in m.sheet.children.iter_mut() {
            if let SheetChild::Section(sec) = c {
                if sec.name == "User" {
                    for r in sec.rows.iter_mut() {
                        if r.n.as_deref() == Some("Pos") && !r.is_deleted() {
                            for (n, cell) in r.cells.iter_mut() {
                                if n == "Prompt" {
                                    cell.v = Some(p.to_string());
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
        panic!("member has no User.Pos row");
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
        // A lone `Rows` marker without `Cols` is not a grid the reader
        // can supply — a stray user row, or one a generic inheritance
        // snapshot copied onto a detached group, must not classify a
        // table (#642 architecture review).
        let mut rows_only = table_shape(40, 2, 2, (0.0, 0.0), (0.5, 0.5), CellDefaults::default());
        for c in rows_only.sheet.children.iter_mut() {
            if let SheetChild::Section(s) = c {
                if s.name == "User" {
                    s.rows.retain(|r| r.n.as_deref() == Some("Rows"));
                }
            }
        }
        assert!(!is_table(&rows_only));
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

    // ---- S2: grid reader + position codec ----

    #[test]
    fn grid_reads_back_counts_lanes_and_no_merges() {
        let t = table_shape(10, 3, 4, (2.0, 3.0), (0.5, 0.25), CellDefaults::default());
        let g = grid(&t).expect("a built table's grid reads back");
        assert_eq!(g.row_h, vec![0.25, 0.25, 0.25]);
        assert_eq!(g.col_w, vec![0.5, 0.5, 0.5, 0.5]);
        assert!(g.merges.is_empty(), "a built table has no merges");
        // A group without the metadata rows has no grid.
        let plain = Shape {
            id: 1,
            type_: Some("Group".into()),
            ..Shape::default()
        };
        assert!(grid(&plain).is_none());
        // Neither has a NON-group that carries the metadata — the doc
        // promises None for a non-table, and `is_table` rejects the
        // same shape (its `!is_table` half is S1's first test).
        let mut not_group = table_shape(30, 2, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        not_group.type_ = Some("Shape".into());
        assert!(grid(&not_group).is_none());
    }

    #[test]
    fn grid_reads_user_sections_in_document_order() {
        // Two User sections whose IX order disagrees with document
        // order: `sections_named` sorts by IX, but the module reads
        // and writes in document order (`user_row`, `user_prompt`,
        // `user_row_value` targets the document-first section), so
        // `grid` must agree with them — the document-first section
        // wins whatever its IX.
        let mut t = table_shape(10, 2, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        let before = grid(&t);
        let fake = Section {
            name: "User".into(),
            ix: 0,
            rows: vec![Row {
                n: Some("Rows".into()),
                cells: vec![("Value".to_string(), Cell::value("3"))],
                ..Row::default()
            }],
            ..Section::default()
        };
        // The real section keeps the document-FIRST slot but takes the
        // HIGHER IX; the fake lands after it in children carrying the
        // LOWER IX — IX-sorted iteration (`sections_named`) would read
        // Rows=3 and widen the grid; document order reads Rows=2.
        let real_ix = t
            .sheet
            .children
            .iter()
            .position(|c| matches!(c, SheetChild::Section(s) if s.name == "User"))
            .expect("the built table has a User section");
        if let Some(SheetChild::Section(sec)) = t.sheet.children.get_mut(real_ix) {
            sec.ix = 1;
        }
        t.sheet.children.push(SheetChild::Section(fake));
        assert_eq!(
            grid(&t),
            before,
            "the document-first section wins, IX or not"
        );
    }

    #[test]
    fn grid_substitutes_the_default_only_for_absent_lanes() {
        let mut t = table_shape(10, 2, 3, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        del_user_row(&mut t, "RowH.1");
        del_user_row(&mut t, "ColW.0");
        let g = grid(&t).expect("defaults substitute for absent lanes");
        assert_eq!(g.row_h, vec![0.25, DEFAULT_ROW_H_IN]);
        assert_eq!(g.col_w, vec![DEFAULT_COL_W_IN, 0.5, 0.5]);
    }

    #[test]
    fn grid_refuses_a_present_but_invalid_lane() {
        for bad in ["-0.1", "0", "NaN", "inf"] {
            let mut t = table_shape(10, 2, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
            set_user_value(&mut t, "RowH.0", Some(bad));
            assert!(grid(&t).is_none(), "RowH.0 = {bad} refuses the grid");
        }
        // A lane row stripped of its Value cell is present-but-invalid
        // too: the row is there, but it defines no readable geometry.
        let mut t = table_shape(10, 2, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        set_user_value(&mut t, "ColW.1", None);
        assert!(grid(&t).is_none());
    }

    #[test]
    fn grid_refuses_zero_and_oversized_counts() {
        let mut t = table_shape(10, 2, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        for bad in ["0", "-1", "2.5", "NaN", "501"] {
            set_user_value(&mut t, "Rows", Some(bad));
            assert!(grid(&t).is_none(), "Rows = {bad} refuses the grid");
            set_user_value(&mut t, "Rows", Some("2"));
            set_user_value(&mut t, "Cols", Some(bad));
            assert!(grid(&t).is_none(), "Cols = {bad} refuses the grid");
            set_user_value(&mut t, "Cols", Some("2"));
        }
        // The ceiling itself is accepted — absent lanes beyond the two
        // written rows take their defaults.
        set_user_value(&mut t, "Rows", Some("500"));
        let g = grid(&t).expect("500 lanes is the ceiling, not above it");
        assert_eq!(g.row_h.len(), 500);
        // With the count row gone the sheet is no longer a readable
        // table.
        del_user_row(&mut t, "Rows");
        assert!(grid(&t).is_none());
    }

    #[test]
    fn member_positions_parse_validate_and_clamp() {
        let t = table_shape(10, 3, 2, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        let g = grid(&t).unwrap();
        let first = &t.sub_shapes[0];
        assert_eq!(member_pos(first), Some((0, 0, 1, 1)));
        assert_eq!(member_pos_in(first, &g), Some((0, 0, 1, 1)));

        let mut m = table_shape(10, 1, 1, (0.0, 0.0), (0.5, 0.25), CellDefaults::default())
            .sub_shapes
            .pop()
            .unwrap();
        // Zero spans reject in the validated view; the raw parse
        // passes them through.
        set_pos_prompt(&mut m, "1,0,0,2");
        assert_eq!(member_pos(&m), Some((1, 0, 0, 2)));
        assert_eq!(member_pos_in(&m, &g), None);
        // Out-of-grid anchors and oversized spans clamp to real lanes.
        set_pos_prompt(&mut m, "9,9,3,3");
        assert_eq!(member_pos(&m), Some((9, 9, 3, 3)));
        assert_eq!(member_pos_in(&m, &g), Some((2, 1, 1, 1)));
        // Unreadable positions refuse both views, and so does an empty
        // grid.
        set_pos_prompt(&mut m, "1,2");
        assert_eq!(member_pos(&m), None);
        assert_eq!(member_pos_in(&m, &g), None);
        let empty = Grid {
            row_h: vec![],
            col_w: vec![],
            merges: vec![],
        };
        set_pos_prompt(&mut m, "0,0,1,1");
        assert_eq!(member_pos_in(&m, &empty), None);
    }

    #[test]
    fn grid_reads_merge_records_in_one_pass() {
        // Merge rows are hand-written here: the builder writes none —
        // merges are wave 3's writes.
        let mut t = table_shape(10, 3, 4, (0.0, 0.0), (0.5, 0.25), CellDefaults::default());
        user_row_value(
            &mut t.sheet,
            "Merge.0.0",
            "2".to_string(),
            Some("2".to_string()),
        );
        user_row_value(
            &mut t.sheet,
            "Merge.2.2",
            "1".to_string(),
            Some("1".to_string()),
        );
        user_row_value(&mut t.sheet, "Merge.0.5", "2".to_string(), None);
        user_row_value(
            &mut t.sheet,
            "Merge.1.3",
            "1".to_string(),
            Some("2".to_string()),
        );
        user_row_value(
            &mut t.sheet,
            "Merge.2.1",
            "2".to_string(),
            Some("1".to_string()),
        );
        user_row_value(
            &mut t.sheet,
            "Merge.1.0",
            "2".to_string(),
            Some("words".to_string()),
        );
        // A record with no readable Value span is skipped outright.
        user_row_value(&mut t.sheet, "Merge.2.0", "2".to_string(), None);
        set_user_value(&mut t, "Merge.2.0", None);
        // Duplicate anchors take the FIRST occurrence: a second,
        // bigger Merge.0.0 changes nothing, and a second Merge.2.2
        // cannot resurrect the 1×1 first record as a merge.
        user_row_value(
            &mut t.sheet,
            "Merge.0.0",
            "3".to_string(),
            Some("3".to_string()),
        );
        user_row_value(
            &mut t.sheet,
            "Merge.2.2",
            "2".to_string(),
            Some("2".to_string()),
        );

        let g = grid(&t).expect("the grid reads with merge records present");
        // Kept: the 2×2 anchor; the partially out-of-bounds region
        // clamps to the grid edge; the 2-wide single-row region at
        // (2,1); the Prompt-less record reads its row span as 1.
        // Dropped: the 1×1 record (and its duplicate), the
        // out-of-bounds anchor (col 5 of 4), and the spanless record.
        assert_eq!(
            g.merges,
            vec![(0, 0, 2, 2), (1, 3, 2, 1), (2, 1, 1, 2), (1, 0, 1, 2)],
            "merged regions read in row order, first anchor wins, clamped to the grid"
        );
    }
}
