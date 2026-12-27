//! Editing commands — reversible mutations over the [`vsdx`] model.
//!
//! Every command captures what it needs in `apply` to restore the exact
//! prior state in `undo` (verbatim, including original attribute lists),
//! so an undone edit leaves the serialized package byte-identical.

use anyhow::{bail, Context, Result};
use vsdx::model::{Attrs, Cell, Document, IndexChild, Page, Row, Shape};

use crate::connects::{Connect, ConnectsOwner};
use crate::scope::{find_shape_mut, sheet_mut, Scope};

// ---------------------------------------------------------------------------
// Cell mutators
// ---------------------------------------------------------------------------

/// Replace a cell by name with an exact stored [`Cell`] (attrs verbatim);
/// appends when absent. Unlike [`vsdx::model::Sheet::set_cell`] this does
/// not re-synthesize the attribute list — used to restore prior state.
pub fn restore_cell(sheet: &mut vsdx::model::Sheet, name: &str, cell: Cell) {
    for child in sheet.children.iter_mut() {
        if let vsdx::model::SheetChild::Cell(n, slot) = child {
            if n == name {
                *slot = cell;
                return;
            }
        }
    }
    sheet
        .children
        .push(vsdx::model::SheetChild::Cell(name.to_string(), cell));
}

/// Remove a cell by name; returns the removed `(name, cell)` when present.
pub fn remove_cell(sheet: &mut vsdx::model::Sheet, name: &str) -> Option<(String, Cell)> {
    let idx = sheet
        .children
        .iter()
        .position(|c| matches!(c, vsdx::model::SheetChild::Cell(n, _) if n == name))?;
    match sheet.children.remove(idx) {
        vsdx::model::SheetChild::Cell(n, c) => Some((n, c)),
        _ => None,
    }
}

/// Address one row of a section: by `IX` (Geometry and friends) or by
/// name (`N` attribute: User/Prop/Layer rows).
#[derive(Debug, Clone, PartialEq)]
pub enum RowSel {
    Ix(i64),
    Named(String),
}

fn row_index(rows: &[Row], sel: &RowSel) -> Option<usize> {
    rows.iter().position(|r| match sel {
        RowSel::Ix(ix) => r.ix == *ix,
        RowSel::Named(n) => r.n.as_deref() == Some(n.as_str()),
    })
}

/// Find a row (by [`RowSel`]) inside a sheet's section — the per-level
/// lookup `SetRowCell`'s first-edit materialization walks (#196).
fn section_row<'a>(
    sheet: &'a vsdx::model::Sheet,
    section: &str,
    section_ix: i64,
    row: &RowSel,
) -> Option<&'a vsdx::model::Row> {
    let sec = sheet.section(section, section_ix)?;
    let ri = row_index(&sec.rows, row)?;
    sec.rows.get(ri)
}

/// The inherited row a materializing write seeds from, under the
/// write section's name first and its shape-data alias second (#433).
fn seeded_row<'a>(
    sheet: &'a vsdx::model::Sheet,
    names: &[&str],
    section_ix: i64,
    row: &RowSel,
) -> Option<&'a vsdx::model::Row> {
    for name in names {
        if let Some(r) = section_row(sheet, name, section_ix, row) {
            return Some(r);
        }
    }
    None
}

/// Set a cell inside a section row (replace preserving position, or push).
pub fn set_row_cell(
    sheet: &mut vsdx::model::Sheet,
    section: &str,
    section_ix: i64,
    row: &RowSel,
    name: &str,
    cell: Cell,
) -> Result<()> {
    let sec = sheet
        .children
        .iter_mut()
        .find_map(|c| match c {
            vsdx::model::SheetChild::Section(s) if s.name == section && s.ix == section_ix => {
                Some(s)
            }
            _ => None,
        })
        .with_context(|| format!("section {section}:{section_ix} not found"))?;
    let ri = row_index(&sec.rows, row)
        .with_context(|| format!("row {row:?} not found in section {section}:{section_ix}"))?;
    let row = &mut sec.rows[ri];
    match row.cells.iter_mut().find(|(n, _)| n == name) {
        Some((_, slot)) => *slot = cell,
        None => row.cells.push((name.to_string(), cell)),
    }
    Ok(())
}

/// Read a cell inside a section row.
pub fn row_cell<'a>(
    sheet: &'a vsdx::model::Sheet,
    section: &str,
    section_ix: i64,
    row: &RowSel,
    name: &str,
) -> Result<Option<&'a Cell>> {
    let sec = sheet
        .children
        .iter()
        .find_map(|c| match c {
            vsdx::model::SheetChild::Section(s) if s.name == section && s.ix == section_ix => {
                Some(s)
            }
            _ => None,
        })
        .with_context(|| format!("section {section}:{section_ix} not found"))?;
    let ri = row_index(&sec.rows, row)
        .with_context(|| format!("row {row:?} not found in section {section}:{section_ix}"))?;
    Ok(sec.rows[ri].cell(name))
}

/// Replace a section-row cell with an exact stored [`Cell`]; removes the
/// cell when `cell` is `None` (restores "was absent").
pub fn restore_row_cell(
    sheet: &mut vsdx::model::Sheet,
    section: &str,
    section_ix: i64,
    row: &RowSel,
    name: &str,
    cell: Option<Cell>,
) -> Result<()> {
    let sec = sheet
        .children
        .iter_mut()
        .find_map(|c| match c {
            vsdx::model::SheetChild::Section(s) if s.name == section && s.ix == section_ix => {
                Some(s)
            }
            _ => None,
        })
        .with_context(|| format!("section {section}:{section_ix} not found"))?;
    let ri = row_index(&sec.rows, row)
        .with_context(|| format!("row {row:?} not found in section {section}:{section_ix}"))?;
    let row = &mut sec.rows[ri];
    match cell {
        Some(c) => match row.cells.iter_mut().find(|(n, _)| n == name) {
            Some((_, slot)) => *slot = c,
            None => row.cells.push((name.to_string(), c)),
        },
        None => {
            if let Some(pos) = row.cells.iter().position(|(n, _)| n == name) {
                row.cells.remove(pos);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Cell / text commands
// ---------------------------------------------------------------------------

/// Set (or replace) one sheet cell. `new.attrs` is synthesized as
/// `N`/`V`/`U`/`F` on replace, matching [`vsdx::model::Sheet::set_cell`].
#[derive(Debug, Clone)]
pub struct SetCell {
    pub scope: Scope,
    pub name: String,
    pub new: Cell,
    old: Option<Cell>,
}

/// The glue engine's cell write (GitHub #108): like [`SetCell`], but
/// The text engine's cache write (GitHub #147): refresh a derived
/// cell's cached `V` while keeping its `N`/`U`/`F` byte-identical.
/// Text-aware blocks carry formulas like
/// `TxtWidth = MAX(Width, TEXTWIDTH(TheText))`; when the text changes,
/// the evaluator re-runs the formula and this command lands the new
/// cache in the same undo step as the text edit. Like
/// [`SetGluedCell`] this is an OWNER write (the machinery is the
/// formula's maintainer), so no user-protection refusal applies —
/// but unlike it the formula is never touched, only its cache.
#[derive(Debug, Clone)]
pub struct SetCellCache {
    scope: Scope,
    name: String,
    new_v: f64,
    old: Option<Cell>,
}

impl SetCellCache {
    /// Refresh `name`'s cached value on `scope`'s sheet. The sheet
    /// must already carry the cell — a shape without the cell keeps
    /// its inherited/default resolution (introducing cells here would
    /// change how the renderer resolves the block).
    pub fn new(scope: Scope, name: impl Into<String>, new_v: f64) -> SetCellCache {
        SetCellCache {
            scope,
            name: name.into(),
            new_v,
            old: None,
        }
    }
}

impl crate::Command for SetCellCache {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        SetCell {
            scope: self.scope.clone(),
            name: self.name.clone(),
            new: Cell::default(),
            old: None,
        }
        .touched(doc)
    }

    fn label(&self) -> String {
        format!(
            "refresh {}:{} cache = {}",
            self.scope, self.name, self.new_v
        )
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let (name, v) = (self.name.clone(), self.new_v);
        let s = sheet_mut(doc, &self.scope)?;
        let Some(cell) = s.cell(&name).cloned() else {
            // Absent cells are skipped, not created (see `new`).
            return Ok(());
        };
        self.old = Some(cell.clone());
        let mut next = cell;
        // Shortest round-trip form, like the shipped `V`s ("0.25",
        // "0.2667160732693142").
        next.v = Some(format!("{v}"));
        s.set_cell(&name, next);
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        if let Some(old) = self.old.clone() {
            restore_cell(s, &self.name, old);
        }
        Ok(())
    }
}

/// `SetCell`'s GUARD refusal is waived — that refusal protects user
/// edits from clobbering formulas, while the glue machinery IS the
/// formula's owner (the corpus shows Visio rewriting
/// `GUARD(_WALKGLUE(...))` endpoint caches on every reroute, and
/// breaking glue replaces the formula with a plain value). Locks
/// still refuse; undo and touches are identical.
#[derive(Debug, Clone)]
pub struct SetGluedCell {
    scope: Scope,
    name: String,
    new: Cell,
    old: Option<Cell>,
}

impl SetGluedCell {
    pub fn new(scope: Scope, name: impl Into<String>, new: Cell) -> SetGluedCell {
        SetGluedCell {
            scope,
            name: name.into(),
            new,
            old: None,
        }
    }
}

impl crate::Command for SetGluedCell {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        SetCell {
            scope: self.scope.clone(),
            name: self.name.clone(),
            new: self.new.clone(),
            old: None,
        }
        .touched(doc)
    }

    fn label(&self) -> String {
        format!("set glue {}:{} = {:?}", self.scope, self.name, self.new.v)
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        // Only the GUARD waiver differs from SetCell (locks included).
        // The XML door guard does NOT waive: machinery-built values
        // and formulas are numeric or `Sheet.N!` references in
        // practice, but this is a name/value door like any other
        // (#616). The NAME is text too — it becomes the `N`
        // attribute.
        if let Some(reason) = xml_text_refusal(&format!("cell name '{}'", self.name), &self.name) {
            bail!("{reason}");
        }
        if let Some(reason) = xml_cell_refusal(&format!("cell '{}'", self.name), &self.new) {
            bail!("{reason}");
        }
        if let Some(reason) = protection_refusal(doc, &self.scope, &self.name, &self.new, true) {
            bail!("{reason}");
        }
        let (name, new) = (self.name.clone(), self.new.clone());
        let s = sheet_mut(doc, &self.scope)?;
        self.old = s.cell(&name).cloned();
        s.set_cell(&name, new);
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        match self.old.clone() {
            Some(old) => restore_cell(s, &self.name, old),
            None => {
                remove_cell(s, &self.name);
            }
        }
        Ok(())
    }
}

impl SetCell {
    pub fn new(scope: Scope, name: impl Into<String>, new: Cell) -> SetCell {
        SetCell {
            scope,
            name: name.into(),
            new,
            old: None,
        }
    }
}

/// The touched entries for every field-bearing shape whose Value
/// formula references the edited row — own Field rows or the
/// instanced master's. A `Sheet.N!User.X` ref matches from ANY shape;
/// a BARE `User.X` ref means the shape's own row, so it only matches
/// the edited shape itself (Visio's bare-name scoping).
fn field_dependents(
    doc: &Document,
    page_id: i64,
    edited: i64,
    refs: &str,
) -> Vec<crate::TouchList> {
    let Some(page) = doc.pages.iter().find(|p| p.id == page_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // `root` rolls nested field-bearers up to their top-level
    // ancestor — the TouchList contract's rendering unit.
    let qualified = format!("Sheet.{edited}!{refs}");
    #[allow(clippy::too_many_arguments)] // the walk's context, one flat set
    fn walk<'a>(
        doc: &'a Document,
        shapes: &[vsdx::model::Shape],
        ancestors: &[&'a vsdx::model::Shape],
        page_id: i64,
        refs: &str,
        qualified: &str,
        edited: i64,
        root: Option<i64>,
        out: &mut Vec<crate::TouchList>,
    ) {
        for s in shapes {
            let root = root.or(Some(s.id));
            // The REAL ancestor chain: a nested member's master
            // identity lives on its parent group, and the empty chain
            // misses it (CodeRabbit round 3).
            let mut chain: Vec<&vsdx::model::Shape> = ancestors.to_vec();
            chain.push(s);
            let ancestors_only: Vec<&vsdx::model::Shape> =
                chain.iter().copied().filter(|c| c.id != s.id).collect();
            // The shape carries markers locally, or renders them via
            // master mirroring — an instance with no local text still
            // paints its master's subtree, whose children keep their
            // own `<fld>` text (CodeRabbit round 1).
            let carries_flds = |sh: &vsdx::model::Shape| {
                fn any_fld(sh: &vsdx::model::Shape) -> bool {
                    sh.sheet
                        .text_raw
                        .as_deref()
                        .is_some_and(|r| r.contains("<fld"))
                        || sh.sub_shapes.iter().any(any_fld)
                }
                any_fld(sh)
            };
            if s.sheet
                .text_raw
                .as_deref()
                .is_some_and(|r| r.contains("<fld"))
                || doc
                    .instance_source(s, &ancestors_only)
                    .is_some_and(carries_flds)
            {
                let mut formulas = String::new();
                // BOTH the Value and the Format formulas reference
                // data: a Format like `IF(Sheet.1!Prop.Units=1,"0u",`
                // `"0.00u")` re-renders when that Prop row changes
                // (Greptile round 1).
                let mut push_row = |row: &vsdx::model::Row| {
                    for cell_name in ["Value", "Format"] {
                        if let Some(f) = row.cell(cell_name).and_then(|c| c.f.as_deref()) {
                            formulas.push_str(f);
                            formulas.push('\n');
                        }
                    }
                };
                for sec in s.sheet.sections_named("Field") {
                    for row in &sec.rows {
                        push_row(row);
                    }
                }
                if let Some(src) = doc.instance_source(s, &ancestors_only) {
                    // The whole RENDERED master subtree: mirrored
                    // children carry their own Field rows, not just
                    // the root (CodeRabbit round 4).
                    fn push_tree(
                        sh: &vsdx::model::Shape,
                        push_row: &mut dyn FnMut(&vsdx::model::Row),
                    ) {
                        for sec in sh.sheet.sections_named("Field") {
                            for row in &sec.rows {
                                push_row(row);
                            }
                        }
                        for sub in &sh.sub_shapes {
                            push_tree(sub, push_row);
                        }
                    }
                    push_tree(src, &mut push_row);
                }
                let hit =
                    formulas.contains(qualified) || (s.id == edited && formulas.contains(refs));
                if hit {
                    out.push(crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: page_id,
                            shape: root.unwrap_or(s.id),
                            touch: crate::Touch::Ink,
                            sub: None,
                        }],
                    });
                }
            }
            walk(
                doc,
                &s.sub_shapes,
                &chain,
                page_id,
                refs,
                qualified,
                edited,
                root,
                out,
            );
        }
    }
    walk(
        doc,
        &page.shapes,
        &[],
        page_id,
        refs,
        &qualified,
        edited,
        None,
        &mut out,
    );
    out
}

/// #219: the edited shape's own id when it is a nested sub-shape —
/// the canvas layer store's damage-region key (`Touched::sub`). A
/// top-level edit renders its whole (single-shape) layer either way,
/// so it carries no sub.
fn sub_shape(root: i64, shape: i64) -> Option<i64> {
    (shape != root).then_some(shape)
}

impl crate::Command for SetCell {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                let Some(root) = crate::scope::top_level_ancestor(doc, *page, *shape) else {
                    return crate::TouchList::page(*page);
                };
                // PinX/PinY on the top-level shape itself is a pure
                // translation (MoveShape and friends); anything else —
                // including a sub-shape's pin, which moves ink WITHIN
                // its group — is ink.
                let move_only = root == *shape && (self.name == "PinX" || self.name == "PinY");
                crate::TouchList {
                    pages: vec![],
                    shapes: vec![crate::Touched {
                        page: *page,
                        shape: root,
                        touch: if move_only {
                            crate::Touch::Move
                        } else {
                            crate::Touch::Ink
                        },
                        sub: sub_shape(root, *shape),
                    }],
                }
            }
            // Page-sheet geometry (PageWidth…); styles and masters are
            // inherited by every instance — whole-page dirty either way.
            Scope::PageSheet { page } => crate::TouchList::page(*page),
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!("set {}:{} = {:?}", self.scope, self.name, self.new.v)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        // The NAME is text too — it becomes the `N` attribute (#616
        // review round on PR #646).
        if let Some(reason) = xml_text_refusal(&format!("cell name '{}'", self.name), &self.name) {
            bail!("{reason}");
        }
        if let Some(reason) = xml_cell_refusal(&format!("cell '{}'", self.name), &self.new) {
            bail!("{reason}");
        }
        if let Some(reason) = protection_refusal(doc, &self.scope, &self.name, &self.new, false) {
            bail!("{reason}");
        }
        let (name, new) = (self.name.clone(), self.new.clone());
        let s = sheet_mut(doc, &self.scope)?;
        self.old = s.cell(&name).cloned();
        s.set_cell(&name, new);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        match self.old.clone() {
            Some(old) => restore_cell(s, &self.name, old),
            None => {
                remove_cell(s, &self.name);
            }
        }
        Ok(())
    }
}

/// The Protection lock that guards `cell`, if any (Visio's geometry
/// locks — the same four the canvas gestures honor).
fn lock_for(cell: &str) -> Option<&'static str> {
    Some(match cell {
        "Width" => "LockWidth",
        "Height" => "LockHeight",
        "BeginX" | "BeginY" => "LockBegin",
        "EndX" | "EndY" => "LockEnd",
        _ => return None,
    })
}

/// A Protection flag is on when its cell (sheet-level or a Protection
/// section cell/row) resolves non-zero — on one sheet.
fn sheet_locked(sheet: &vsdx::model::Sheet, name: &str) -> bool {
    let on = |c: Option<&Cell>| {
        c.and_then(|c| c.numeric())
            .map(|v| v != 0.0)
            .unwrap_or(false)
    };
    on(sheet.cell(name))
        || sheet
            .sections_named("Protection")
            .iter()
            .any(|sec| on(sec.cell(name)) || sec.rows.iter().any(|r| on(r.cell(name))))
}

/// A Protection flag resolved through the member's inheritance chain:
/// its own sheet first, then the master source's (`instance_source`) —
/// the EFFECTIVE lock the resize walks key on (#475 S10, matching the
/// resize guard; dc-ui's cache-refresh walk shares this predicate).
pub fn member_locked(
    doc: &Document,
    m: &vsdx::model::Shape,
    chain: &[&vsdx::model::Shape],
    name: &str,
) -> bool {
    sheet_locked(&m.sheet, name)
        || doc
            .instance_source(m, chain)
            .map(|src| sheet_locked(&src.sheet, name))
            .unwrap_or(false)
}

/// The effective formula for `name` on `sh`: the instance cell's own
/// formula, or — when the instance carries only an `F='Inh'` snapshot
/// (`resolve_cell` prefers the instance cell for xform cells) — the
/// master-source formula behind it. A `GUARD(` there guards the
/// instance even though the snapshot's `V` sits in front of it.
pub fn effective_formula(
    doc: &Document,
    sh: &vsdx::model::Shape,
    chain: &[&vsdx::model::Shape],
    name: &str,
) -> Option<String> {
    let mut f = doc
        .resolve_cell(sh, chain, name)
        .and_then(|c| c.f.clone())
        .filter(|f| f != "Inh");
    if f.is_none() {
        f = doc
            .instance_source(sh, chain)
            .and_then(|m| m.sheet.cell(name))
            .and_then(|c| c.f.clone())
            .filter(|f| f != "Inh");
    }
    f
}

/// Group-member scaling for a group resize (#69, #26's v1 boundary):
/// under the no-scale rendering convention a group's size lives in
/// its members' local cells, so resizing the group must scale each
/// descendant's LITERAL Xform cells — positions and loc-pins always,
/// sizes unless protected. The #15 per-shape rules, expressed against
/// this codebase's machinery:
///
/// - a cell with a real formula anywhere in its resolution chain
///   (`GUARD(…)`, a proportional master formula) is NOT written —
///   guarded sizes keep their dimensions, and formula-driven cells
///   belong to the #97 cache-refresh walk that runs alongside the
///   resize macro;
/// - an EFFECTIVE Protection lock (`LockWidth`/`LockHeight` — the
///   member's own sheet, or its master source's) keeps the size; the
///   position still scales (#475 S10: the lock resolves through the
///   chain, matching the resize guard's effective semantics);
/// - nested groups recurse with the SAME factors — except a child
///   group's effectively locked axis, which cancels its factor for
///   the subtree too (#475 S10: the frame's size cell kept, so
///   scaled members would overflow the frame the lock held); each
///   level's members scale exactly once (the child group's own Xform
///   scales as a member, and the no-scale convention means its
///   members need the same factor applied directly). A VIRTUAL lock
///   (a caller-supplied predicate, e.g. dc-ui's member-locked table
///   rule) cancels exactly like a Protection one.
pub fn scale_group_members(
    doc: &Document,
    page: i64,
    group: i64,
    kx: f64,
    ky: f64,
) -> Vec<Box<dyn crate::Command>> {
    scale_group_members_with(doc, page, group, kx, ky, &|_, _| (false, false))
}

/// [`scale_group_members`] with a VIRTUAL-lock predicate: `virtually`
/// names group shapes whose axis counts as locked for reasons beyond
/// the Protection section (#475 S10: a table whose MEMBER carries the
/// lock — the grid owns every cell's size, so the frame, the members
/// and the lane metadata keep that axis together, exactly as if the
/// group's own sheet carried the lock). The predicate sees groups
/// only; leaf members keep the plain Protection rule.
pub fn scale_group_members_with(
    doc: &Document,
    page: i64,
    group: i64,
    kx: f64,
    ky: f64,
    virtually: &dyn Fn(&Document, &vsdx::model::Shape) -> (bool, bool),
) -> Vec<Box<dyn crate::Command>> {
    if ((kx - 1.0).abs() < 1e-9) && ((ky - 1.0).abs() < 1e-9) {
        return Vec::new();
    }
    let Some(p) = doc.pages.iter().find(|p| p.id == page) else {
        return Vec::new();
    };
    let Some(root) = vsdx::model::find_shape_by_id(&p.shapes, group) else {
        return Vec::new();
    };
    // #475 S12 (closing round): a locked group axis follows the
    // group's EFFECTIVE size on that axis — the same authoritative
    // evaluation the cache refresh (dc-ui `cmd.rs`) runs for its
    // `F='Inh'` snapshots — so the instance environments are built
    // exactly the refresh's way, at the old and new dims.
    let (env_old, env_new) = scale_envs(doc, root, kx, ky);
    let mut cmds = Vec::new();
    scale_members_of(
        doc,
        page,
        root,
        root,
        kx,
        ky,
        virtually,
        env_old.as_ref(),
        env_new.as_ref(),
        &mut cmds,
    );
    cmds
}

/// #475 S12: the resized root's instance environments at its old and
/// new dims — the pair every growth-aware consumer builds the same
/// way (this walk, the dc-ui cache refresh, the tables lane resync),
/// so a locked axis's growth means the same thing wherever it is
/// asked. `(None, None)` when the root has no master behind it.
pub fn scale_envs(
    doc: &Document,
    root: &vsdx::model::Shape,
    kx: f64,
    ky: f64,
) -> (Option<vsdx::formula::Env>, Option<vsdx::formula::Env>) {
    let master_root = doc.instance_source(root, &[]);
    let dim = |n: &str| {
        doc.resolve_cell(root, &[], n)
            .and_then(|c| c.numeric())
            .filter(|v| v.is_finite() && *v > 1e-9)
    };
    let (old_w, old_h) = (dim("Width").unwrap_or(1.0), dim("Height").unwrap_or(1.0));
    match &master_root {
        Some(m) => (
            Some(vsdx::model::instance_env(m, root, old_w, old_h)),
            Some(vsdx::model::instance_env(m, root, old_w * kx, old_h * ky)),
        ),
        None => (None, None),
    }
}

/// #475 S12 (closing round): a locked group axis's EFFECTIVE growth —
/// the ratio its size actually takes when the cache refresh's
/// authoritative formula path recomputes it: the member's OWN size
/// cell first (a local literal never grows; an instance-authored
/// formula keeps its own ratio — CodeRabbit round 2), then the sub's
/// master formula re-evaluated at the group's old and new dims (a
/// `GUARD(…)` stays fixed → 1.0, a stretch formula keeps growing →
/// its own ratio), 1.0 when the lock keeps a literal (no master
/// behind it, or no real formula on the axis). The blanket no-op the
/// S10 cancellation used would freeze the members of a group whose
/// formula-driven size still grows with the frame — the frame would
/// grow without its
/// contents.
pub fn locked_axis_growth(
    doc: &Document,
    root: &vsdx::model::Shape,
    m: &vsdx::model::Shape,
    env_old: Option<&vsdx::formula::Env>,
    env_new: Option<&vsdx::formula::Env>,
    axis: &str,
) -> f64 {
    // #475 S12 closing round, CodeRabbit round 2: the growth follows
    // the member's OWN size ownership first — a local literal (the
    // walk's lock keeps the size) never grows, an instance-authored
    // formula keeps its own old/new ratio, and only an INHERITED
    // size follows the master formula's growth. A locked literal
    // frame over a growing master formula must not scale the
    // subtree inside a frame that stayed fixed — the same rule the
    // UI cache refresh's growth applies (cmd.rs).
    if let Some(c) = m
        .sheet
        .cell(axis)
        .filter(|c| c.f.as_deref() != Some("Inh") && (c.f.is_some() || c.v.is_some()))
    {
        let eval = |env: Option<&vsdx::formula::Env>| {
            env.and_then(|e| {
                let f =
                    c.f.as_deref()
                        .filter(|f| *f != "Inh" && *f != "No Formula")?;
                vsdx::formula::eval(f, &vsdx::model::qualified_env(e))
                    .ok()
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite() && *v > 1e-9)
            })
        };
        return match (eval(env_old), eval(env_new)) {
            (Some(a), Some(b)) => b / a,
            // A literal has no formula to evaluate: the size stays.
            _ => 1.0,
        };
    }
    let (Some(src), Some(eo), Some(en)) = (doc.instance_source(m, &[root]), env_old, env_new)
    else {
        return 1.0; // no master behind it: the lock keeps the literal
    };
    // The sub's own evaluation environment: qualified root entries
    // only (a bare name in a child formula means the child's own
    // cell) — the refresh's construction, `qualified_env`.
    let eval = |env: &vsdx::formula::Env| {
        src.sheet
            .cell(axis)
            .and_then(|c| c.f.as_deref())
            .filter(|f| *f != "Inh" && *f != "No Formula")
            .and_then(|f| vsdx::formula::eval(f, env).ok().and_then(|v| v.as_f64()))
            .filter(|v| v.is_finite() && *v > 1e-9)
    };
    match (
        eval(&vsdx::model::qualified_env(eo)),
        eval(&vsdx::model::qualified_env(en)),
    ) {
        (Some(a), Some(b)) => b / a,
        _ => 1.0,
    }
}

/// One group's direct members; nested groups recurse after their own
/// Xform scales. `virtually` carries the caller's virtual-lock
/// predicate (see [`scale_group_members_with`]); `root` is the resized
/// group (the instance environments' frame), `env_old`/`env_new` its
/// master environments at the old/new dims.
#[allow(clippy::too_many_arguments)]
fn scale_members_of(
    doc: &Document,
    page: i64,
    root: &vsdx::model::Shape,
    group: &vsdx::model::Shape,
    kx: f64,
    ky: f64,
    virtually: &dyn Fn(&Document, &vsdx::model::Shape) -> (bool, bool),
    env_old: Option<&vsdx::formula::Env>,
    env_new: Option<&vsdx::formula::Env>,
    cmds: &mut Vec<Box<dyn crate::Command>>,
) {
    for m in &group.sub_shapes {
        let chain = crate::scope::shape_chain(doc, page, m.id).unwrap_or_default();
        // A GROUP member's effectively locked axis — its own
        // Protection lock, or a caller's virtual one — keeps the size
        // AND cancels the subtree factor (#475 S10). Leaf members keep
        // the plain per-cell Protection skip below.
        let group_locks = m.type_.as_deref().is_some_and(|t| t == "Group").then(|| {
            let (vx, vy) = virtually(doc, m);
            (
                vx || member_locked(doc, m, &chain, "LockWidth"),
                vy || member_locked(doc, m, &chain, "LockHeight"),
            )
        });
        // #475 S12 (closing round): a locked group axis's LOCAL factor
        // is the axis's effective growth ([`locked_axis_growth`]) —
        // 1.0 when the lock keeps the size (the S10 cancellation),
        // the formula's own ratio when a master-backed stretch
        // formula still grows under the lock. The group's own LocPin
        // follows that factor — it is local to the geometry the lock
        // kept (or that grew by its own formula), so scaling it by the
        // frame factor would shift the contents off the pin — while
        // its Pin (position in the parent) keeps the frame factor.
        let (lx, ly) = match group_locks {
            Some((x, y)) => (
                if x {
                    locked_axis_growth(doc, root, m, env_old, env_new, "Width")
                } else {
                    kx
                },
                if y {
                    locked_axis_growth(doc, root, m, env_old, env_new, "Height")
                } else {
                    ky
                },
            ),
            None => (kx, ky),
        };
        for (name, k) in [
            ("PinX", kx),
            ("PinY", ky),
            ("LocPinX", lx),
            ("LocPinY", ly),
            ("Width", kx),
            ("Height", ky),
        ] {
            if (k - 1.0).abs() < 1e-9 {
                continue; // a guarded group axis: nothing to scale
            }
            let is_size = matches!(name, "Width" | "Height");
            let axis_locked = match (&group_locks, name) {
                (Some((x, _)), "Width") => *x,
                (Some((_, y)), "Height") => *y,
                _ => member_locked(doc, m, &chain, lock_for(name).unwrap_or("")),
            };
            if is_size && axis_locked {
                // #475 S12 closing round, PR #659: an OWNED formula's
                // numeric V cache goes stale when the cells it reads
                // grow — this skip left the cell entirely alone, and
                // nothing else refreshes an owned formula's cache (the
                // dc-ui refresh owns only `F='Inh'` snapshots).
                // `SetCellCache` re-lands the formula's NEW answer as
                // the V — formula untouched, protection-refusal-free
                // (the machinery is the formula's maintainer). A
                // locked LITERAL has no formula to refresh: the lock
                // keeps it unchanged.
                if let (Some(f), Some(en)) = (
                    m.sheet
                        .cell(name)
                        .and_then(|c| c.f.as_deref())
                        .filter(|f| *f != "Inh" && *f != "No Formula"),
                    env_new,
                ) {
                    if let Some(nv) = vsdx::formula::eval(f, &vsdx::model::qualified_env(en))
                        .ok()
                        .and_then(|v| v.as_f64())
                        .filter(|v| v.is_finite() && *v > 1e-9)
                    {
                        cmds.push(Box::new(crate::SetCellCache::new(
                            crate::Scope::Shape { page, shape: m.id },
                            name,
                            nv,
                        )));
                    }
                }
                continue;
            }
            // A real formula anywhere in the resolution chain marks the
            // cell as guarded or refresh-driven — never ours to write.
            if effective_formula(doc, m, &chain, name).is_some() {
                continue;
            }
            let Some(cell) = m.sheet.cell(name) else {
                // No local cell: a resolved LITERAL behind it scales as
                // an instance snapshot (Visio materializes on edit —
                // master instances inside groups carry no local
                // Width/Height, exactly this case).
                let Some(v) = doc
                    .resolve_cell(m, &chain, name)
                    .and_then(|c| c.numeric())
                    .filter(|v| v.is_finite())
                else {
                    continue;
                };
                cmds.push(Box::new(crate::SetCell::new(
                    crate::Scope::Shape { page, shape: m.id },
                    name,
                    Cell::value(format!("{:.6}", v * k)),
                )));
                continue;
            };
            // Only LITERAL local cells are ours (an `F='Inh'` snapshot
            // with a formula behind it was filtered above).
            if cell
                .f
                .as_deref()
                .is_some_and(|f| f != "Inh" && f != "No Formula")
            {
                continue;
            }
            let Some(v) = cell.numeric() else { continue };
            cmds.push(Box::new(crate::SetCell::new(
                crate::Scope::Shape { page, shape: m.id },
                name,
                Cell::value(format!("{:.6}", v * k)),
            )));
        }
        if let Some((x, y)) = group_locks {
            // A child group's effectively (or virtually) locked axis
            // scales its subtree by the axis's effective growth (#475
            // S10 cancelled it wholesale; S12 coordinates with the
            // cache refresh): the frame's size cell kept → 1.0, the
            // members follow the frame that actually results.
            scale_members_of(
                doc,
                page,
                root,
                m,
                if x { lx } else { kx },
                if y { ly } else { ky },
                virtually,
                env_old,
                env_new,
                cmds,
            );
        }
    }
}

/// The #616 door guard: text a saved package could not carry is
/// refused at the command layer, before any mutation lands — the same
/// stance (and the same [`vsdx::xml_illegal_char`] predicate) the
/// datalink boundary applies at import/refresh. XML 1.0 forbids these
/// characters in every position and no character reference can spell
/// them (`&#1;` is ill-formed), so there is no legal encoding and the
/// writer could only emit a part every conforming processor rejects.
/// `field` names what the command was writing, for the refusal.
pub(crate) fn xml_text_refusal(field: &str, value: &str) -> Option<String> {
    vsdx::first_xml_illegal_char(value).map(|bad| {
        format!(
            "{field} carries the character U+{:04X} — XML 1.0 cannot \
             carry it in any position",
            bad as u32
        )
    })
}

/// The cell-level form of [`xml_text_refusal`]: a [`Cell`]'s `V` and
/// `F` are the user-text doors (`U` and the retained attribute list
/// are never command-authored).
fn xml_cell_refusal(field: &str, cell: &Cell) -> Option<String> {
    if let Some(v) = cell.v.as_deref() {
        if let Some(reason) = xml_text_refusal(&format!("{field} value"), v) {
            return Some(reason);
        }
    }
    if let Some(f) = cell.f.as_deref() {
        if let Some(reason) = xml_text_refusal(&format!("{field} formula"), f) {
            return Some(reason);
        }
    }
    None
}

/// Visio protection semantics shared by every surface (#97 §6 item 6):
/// a **plain value** write to a shape cell is refused when the cell —
/// resolved instance → master — carries a `GUARD(...)` formula, or the
/// Protection section locks the cell's axis (LockWidth/Height/Begin/
/// End, on the instance or its master). Writes that carry a formula
/// are the documented escape hatch and always allowed: ShapeSheet
/// editing (the CLI's `--formula`) and the flattened-group cache
/// refresh's `F='Inh'` snapshots legitimately land under guarded
/// master formulas. Before this lived only in the GUI's gestures,
/// `dc edit --cell` silently clobbered every protection the GUI
/// honored.
pub fn protection_refusal(
    doc: &Document,
    scope: &Scope,
    name: &str,
    new: &Cell,
    waive_guard: bool,
) -> Option<String> {
    if new.f.is_some() {
        return None;
    }
    let Scope::Shape { page, shape } = scope else {
        return None;
    };
    let p = doc.pages.iter().find(|p| p.id == *page)?;
    let sh = vsdx::model::find_shape_by_id(&p.shapes, *shape)?;
    let chain = crate::scope::shape_chain(doc, *page, *shape).ok()?;
    if !waive_guard {
        if let Some(f) = effective_formula(doc, sh, &chain, name) {
            let guard = f.trim().trim_start_matches('=').trim();
            if guard.to_ascii_uppercase().starts_with("GUARD(") {
                return Some(format!(
                    "{name} is GUARDed ({f}) — edit the formula to change it"
                ));
            }
        }
    }
    if let Some(lock) = lock_for(name) {
        let locked = sheet_locked(&sh.sheet, lock)
            || doc
                .instance_source(sh, &chain)
                .map(|src| sheet_locked(&src.sheet, lock))
                .unwrap_or(false);
        if locked {
            return Some(format!(
                "{lock} is set (Protection section) — {name} is locked"
            ));
        }
    }
    None
}

/// Set one cell of a section row (e.g. a geometry row coordinate).
#[derive(Debug, Clone)]
pub struct SetRowCell {
    pub scope: Scope,
    pub section: String,
    pub section_ix: i64,
    pub row: RowSel,
    pub name: String,
    pub new: Cell,
    old: Option<Cell>,
    /// Set when apply() created the local section and/or row (Visio
    /// materializes inherited sections on first edit); undo removes them.
    created_section: bool,
    created_row: bool,
    /// The target row carried a `Del` attribute before the write
    /// (#293): the write un-deletes it, and undo restores the marker —
    /// the exact-restoration contract covers row attributes too (#294
    /// review). The attribute itself is captured (value AND position),
    /// not just the parsed flag: `undelete()` drops it entirely, and a
    /// `Del="0"`/`Del="false"`/`Del="true"` spelling must survive an
    /// edit+undo byte-exactly (PR #299 review).
    del_before: Option<(usize, String)>,
}

impl SetRowCell {
    pub fn new(
        scope: Scope,
        section: impl Into<String>,
        section_ix: i64,
        row: RowSel,
        name: impl Into<String>,
        new: Cell,
    ) -> SetRowCell {
        SetRowCell {
            scope,
            section: section.into(),
            section_ix,
            row,
            name: name.into(),
            new,
            old: None,
            created_section: false,
            created_row: false,
            del_before: None,
        }
    }
}

impl crate::Command for SetRowCell {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                let mut list = match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                };
                // #267 live re-evaluation: a User/shape-data row edit
                // feeds field formulas — every field-bearing shape on
                // the page whose (own or master) Field rows reference
                // the edited row re-renders. A substring walk over the
                // page's shapes; the corpus's `Sheet.5!Prop.*` refs
                // make a full dependency graph unnecessary (issue
                // ruling). Both shape-data spellings trigger (#433):
                // the dialog writes the canonical `Property`, the
                // legacy `Prop` sections stay editable.
                if matches!(self.section.as_str(), "User" | "Prop" | "Property") {
                    // An IX-selected edit changes the same row a named
                    // edit would — resolve the row's name (including
                    // the inherited row a first edit materializes
                    // from) so the dependency walk still fires
                    // (CodeRabbit PR review).
                    let row_name = match &self.row {
                        RowSel::Named(n) => Some(n.clone()),
                        RowSel::Ix(ix) => (|| {
                            let page_ref = doc.pages.iter().find(|p| p.id == *page)?;
                            let sh = crate::scope::find_shape(&page_ref.shapes, *shape)?;
                            // The local lookup must not short-circuit:
                            // an edit that MATERIALIZED the local
                            // section leaves nothing behind on undo,
                            // and the inherited row the edit came
                            // from still needs resolving for the
                            // dependent walk (CodeRabbit agent
                            // review).
                            if let Some(r) = sh
                                .sheet
                                .section(&self.section, self.section_ix)
                                .and_then(|sec| sec.row_by_ix(*ix))
                            {
                                return r.n.clone();
                            }
                            // Not local: the inherited row the edit
                            // materializes from.
                            let Ok(chain) = crate::scope::shape_chain(doc, *page, *shape) else {
                                return None;
                            };
                            let ancestors: Vec<_> =
                                chain.into_iter().filter(|c| c.id != *shape).collect();
                            let src = doc.instance_source(sh, &ancestors)?;
                            src.sheet
                                .section(&self.section, self.section_ix)?
                                .row_by_ix(*ix)
                                .and_then(|r| r.n.clone())
                        })(),
                    };
                    if let Some(name) = row_name {
                        // Formulas reference shape data through the
                        // `Prop.` prefix whatever the XML section is
                        // spelled (#433 CodeRabbit round: a
                        // `Property`-section edit used to search
                        // `Property.Name` and miss every dependent).
                        let prefix = if matches!(self.section.as_str(), "Prop" | "Property") {
                            "Prop"
                        } else {
                            self.section.as_str()
                        };
                        let refs = format!("{prefix}.{name}");
                        for t in field_dependents(doc, *page, *shape, &refs) {
                            list.merge(t);
                        }
                    }
                }
                list
            }
            Scope::PageSheet { page } => crate::TouchList::page(*page),
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!(
            "set {}:{}[{:?}].{} = {:?}",
            self.scope, self.section, self.row, self.name, self.new.v
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        // The #616 door guard covers the VALUE and the names this
        // command can materialize — the cell name (the `N`
        // attribute), the section, and a named row all become XML
        // text on first edit.
        if let Some(reason) = xml_text_refusal(&format!("cell name '{}'", self.name), &self.name) {
            bail!("{reason}");
        }
        if let Some(reason) = xml_cell_refusal(&format!("cell '{}'", self.name), &self.new) {
            bail!("{reason}");
        }
        if let Some(reason) =
            xml_text_refusal(&format!("section '{}'", self.section), &self.section)
        {
            bail!("{reason}");
        }
        if let RowSel::Named(name) = &self.row {
            if let Some(reason) = xml_text_refusal(&format!("row name '{name}'"), name) {
                bail!("{reason}");
            }
        }
        // Visio materializes inherited sections/rows on first edit: when
        // the local sheet lacks the section or row, create it seeded with
        // the inherited cells so untouched values keep their master's
        // appearance. #196: both seed lookups are chain-aware per target
        // — instance sheet first, then the master root, like #191's
        // `effective_user_row` — because `effective_sheet` is either/or:
        // an instance with ANY local sections hides the master root's
        // row, and the materialized row landed empty (no Prompt, no
        // unit attribute, no sibling cells).
        //
        // The seed walk below CLONES — the whole effective section,
        // the row, the master's sibling rows — and is needed only on
        // the materialize paths; every seed it returns goes unused
        // when the local sheet already carries the section AND the
        // row. That local-local case is the common one for multi-cell
        // batches (a data-link mint writes 11 cells per row, and only
        // the first cell of each row materializes anything), so the
        // pre-check keeps those writes linear instead of quadratic in
        // section size (CodeRabbit PR #603 round). Same predicates as
        // the has_section/has_row checks below; an unresolvable scope
        // falls through to the walk and errors at `sheet_mut` as
        // before.
        let seeds_needed = |doc: &Document| match crate::scope::sheet(doc, &self.scope) {
            Ok(s) => {
                let has_section = s.children.iter().any(|c| {
                    matches!(c, vsdx::model::SheetChild::Section(sec)
                        if sec.name == self.section && sec.ix == self.section_ix)
                });
                let has_row = s
                    .section(&self.section, self.section_ix)
                    .is_some_and(|sec| row_index(&sec.rows, &self.row).is_some());
                !(has_section && has_row)
            }
            Err(_) => true,
        };
        let (inherited_sec, inherited_row, inherited_siblings): (
            Option<vsdx::model::Section>,
            Option<vsdx::model::Row>,
            Vec<vsdx::model::Row>,
        ) = if seeds_needed(doc) {
            (|| {
                let Scope::Shape {
                    page: page_id,
                    shape: shape_id,
                } = &self.scope
                else {
                    return None;
                };
                let page = doc.pages.iter().find(|p| p.id == *page_id)?;
                let sh = crate::scope::find_shape(&page.shapes, *shape_id)?;
                let chain = crate::scope::shape_chain(doc, *page_id, *shape_id).ok()?;
                // #433: a shape-data write seeds from the inherited row
                // under EITHER spelling — the write section is where the
                // sheet's shape data lives (a legacy `Prop` section
                // beside a canonical `Property` master), while the
                // inherited row may live under the other name. The alias
                // is consulted only after the write section's own name.
                let alias = match self.section.as_str() {
                    "Property" => Some("Prop"),
                    "Prop" => Some("Property"),
                    _ => None,
                };
                let sec_of = |name: &str| {
                    doc.effective_section(sh, &chain, name, self.section_ix)
                        .cloned()
                        .map(|mut sec| {
                            if sec.name != self.section {
                                // Materializing the other spelling's
                                // section under its own name would create
                                // the wrong section — the rows carry over
                                // under the write's name. The rename must
                                // reach the serialized form too:
                                // `push_section` writes the parsed `N`
                                // attribute when the section carries one,
                                // so the alias's `N` would resurrect the
                                // old spelling on save (round 2 review).
                                // Update it in place, every other
                                // attribute and their order preserved.
                                sec.name = self.section.clone();
                                if let Some(n) = sec.attrs.iter_mut().find(|(k, _)| k == "N") {
                                    n.1 = self.section.clone();
                                }
                            }
                            sec
                        })
                };
                // Section seed: the instance's own section when it has
                // one, else the master root's.
                let sec = sec_of(&self.section).or_else(|| alias.and_then(sec_of));
                // Row seed: a chain walk of its own — the instance's
                // section can exist WITHOUT the row (the row still
                // lives on the master root), so deriving the row from
                // the section seed would stop at the instance section.
                let mut seed_names = vec![self.section.as_str()];
                if let Some(a) = alias {
                    seed_names.push(a);
                }
                // A NAMED edit resolves under either spelling — the name
                // IS the row's identity. A NUMERIC address resolves in
                // the REQUESTED spelling only (CodeRabbit round 5): row
                // IX is not an identity across spellings, and a legacy
                // row at the same IX is an unrelated row — an edit of
                // the master's canonical `Property.A` at IX 1 used to
                // seed and fork the local legacy `Prop.B` that happened
                // to sit at IX 1. Once the numeric row resolves and
                // carries a NAME, aliases reconcile by that name (a
                // local row of the name, either spelling, is the same
                // row and its local override seeds); an UNNAMED row
                // (Geometry, Character, …) is its own seed as resolved —
                // name reconciliation applies to named rows only
                // (CodeRabbit round 6: discarding the resolved row for
                // want of a name materialized geometry rows empty).
                let row = match &self.row {
                    RowSel::Named(_) => {
                        seeded_row(&sh.sheet, &seed_names, self.section_ix, &self.row)
                            .or_else(|| {
                                let src = doc.instance_source(sh, &chain)?;
                                seeded_row(&src.sheet, &seed_names, self.section_ix, &self.row)
                            })
                            .cloned()
                    }
                    RowSel::Ix(_) => {
                        let own = [self.section.as_str()];
                        seeded_row(&sh.sheet, &own, self.section_ix, &self.row)
                            .or_else(|| {
                                let src = doc.instance_source(sh, &chain)?;
                                seeded_row(&src.sheet, &own, self.section_ix, &self.row)
                            })
                            .and_then(|r| match r.n.as_deref() {
                                Some(n) => seeded_row(
                                    &sh.sheet,
                                    &seed_names,
                                    self.section_ix,
                                    &RowSel::Named(n.to_string()),
                                )
                                .or(Some(r)),
                                None => Some(r),
                            })
                            .cloned()
                    }
                };
                // The master root's shape-data rows at the write IX,
                // canonical spelling first — the claim order every reader
                // resolves a row name by (Find's `shadowed` walk, the
                // dialog's `prop_rows`).
                let siblings = doc
                    .instance_source(sh, &chain)
                    .map(|src| {
                        src.sheet
                            .shape_data_sections()
                            .iter()
                            .filter(|other| other.ix == self.section_ix)
                            .flat_map(|sec| sec.rows.iter().cloned())
                            .collect()
                    })
                    .unwrap_or_default();
                Some((sec, row, siblings))
            })()
            .unwrap_or((None, None, Vec::new()))
        } else {
            (None, None, Vec::new())
        };

        let s = sheet_mut(doc, &self.scope)?;
        let has_section = s.children.iter().any(|c| {
            matches!(c, vsdx::model::SheetChild::Section(sec) if sec.name == self.section && sec.ix == self.section_ix)
        });
        if !has_section {
            // Seed with the FULL inherited section: an empty partial
            // section would shadow the master's other rows (rich-text
            // runs, multiple Character rows) once it exists locally.
            let sec = match inherited_sec {
                Some(mut sec) => {
                    // …but for shape data the full copy must not
                    // shadow rows the sheet already carries under the
                    // OTHER spelling (round 2 review): a materialized
                    // canonical `Property.Y=42` would win over a local
                    // legacy `Prop.Y=7` at the same IX by canonical
                    // precedence, though the edit never touched Y. A
                    // materialized row keeps the LOCAL row of the same
                    // name at the SAME section IX (either spelling —
                    // Find keys rows by (IX, name), so an override
                    // from another IX would clobber an unrelated
                    // target; local review round 3), tombstones
                    // included: a local deletion stays deleted under
                    // the new spelling. With no local row, the
                    // INHERITED row that was EFFECTIVE for that name
                    // seeds the copy (CodeRabbit round 4): materializing
                    // the legacy section a write resolved in used to
                    // surface the twins the canonical spelling
                    // shadowed — a copied legacy `Prop.Y=7` won over
                    // the canonical `Property.Y=42` behind it, though
                    // the edit never touched Y. `inherited_siblings`
                    // walks canonical first, so the row every reader
                    // displayed — or the tombstone that hid it — is
                    // the one that lands. A row CLAIMS its name the
                    // way every reader does (CodeRabbit round 5): a
                    // tombstone, or a row with an effective value — a
                    // value-less `F='Inh'` placeholder never claims,
                    // so it must not seed either (copying it over a
                    // live legacy row dropped the matched row's
                    // Type/Format when the write touched Value alone).
                    if matches!(self.section.as_str(), "Prop" | "Property") {
                        for row in &mut sec.rows {
                            let Some(name) = row.n.as_deref() else {
                                continue;
                            };
                            let claims = |r: &vsdx::model::Row| {
                                r.n.as_deref() == Some(name)
                                    && (r.is_deleted() || crate::find::value_of(r).is_some())
                            };
                            let effective = s
                                .shape_data_sections()
                                .iter()
                                .filter(|other| other.ix == self.section_ix)
                                .flat_map(|sec| sec.rows.iter())
                                .chain(inherited_siblings.iter())
                                .find(|r| claims(r));
                            if let Some(effective) = effective {
                                // The copy carries CONTENT — cells, name,
                                // deletion — never ADDRESSING: the
                                // destination row keeps its own row IX
                                // and serialized `IX` attribute (local
                                // CodeRabbit round). A copied canonical
                                // IX used to turn a legacy row into
                                // that IX, so the very numeric
                                // `RowSel::Ix` edit materializing the
                                // section stopped finding its row,
                                // appended a seeded twin, and wrote
                                // into the duplicate the effective
                                // view then shadowed.
                                let mut src = effective.clone();
                                src.ix = row.ix;
                                match row.attrs.iter().find(|(k, _)| k == "IX") {
                                    Some((_, v)) => {
                                        if src.attrs.is_empty() {
                                            // A SYNTHETIC row serializes its
                                            // typed fields — the destination's
                                            // IX rides the row's own T/N in
                                            // that synthesized form (CodeRabbit
                                            // round 5). A bare IX list made
                                            // the attrs non-empty, so the
                                            // writer emitted them verbatim and
                                            // the row lost its N on reopen;
                                            // name-based lookup then missed
                                            // the edited row entirely.
                                            let mut attrs = Vec::with_capacity(3);
                                            if let Some(t) = &src.t {
                                                attrs.push(("T".to_string(), t.clone()));
                                            }
                                            attrs.push(("IX".to_string(), v.clone()));
                                            if let Some(n) = &src.n {
                                                attrs.push(("N".to_string(), n.clone()));
                                            }
                                            src.attrs = attrs;
                                        } else {
                                            match src.attrs.iter_mut().find(|(k, _)| k == "IX") {
                                                Some(a) => a.1 = v.clone(),
                                                None => {
                                                    src.attrs.push(("IX".to_string(), v.clone()))
                                                }
                                            }
                                        }
                                    }
                                    None => src.attrs.retain(|(k, _)| k != "IX"),
                                }
                                *row = src;
                            }
                        }
                    }
                    sec
                }
                None => vsdx::model::Section {
                    name: self.section.clone(),
                    ix: self.section_ix,
                    ..Default::default()
                },
            };
            s.children.push(vsdx::model::SheetChild::Section(sec));
            self.created_section = true;
        }
        {
            let sec = s
                .children
                .iter_mut()
                .find_map(|c| match c {
                    vsdx::model::SheetChild::Section(sec)
                        if sec.name == self.section && sec.ix == self.section_ix =>
                    {
                        Some(sec)
                    }
                    _ => None,
                })
                .expect("section just ensured");
            let has_row = match &self.row {
                RowSel::Ix(ix) => sec.rows.iter().any(|r| r.ix == *ix),
                RowSel::Named(n) => sec.rows.iter().any(|r| r.n.as_deref() == Some(n.as_str())),
            };
            if !has_row {
                let mut row = inherited_row.unwrap_or_default();
                if let RowSel::Ix(ix) = &self.row {
                    row.ix = *ix;
                    // The serialized form follows the typed one
                    // (CodeRabbit round 6): aliases reconcile by NAME,
                    // so the seed can be a same-named local row of the
                    // other spelling at ANOTHER row IX, and its parsed
                    // `IX` attribute would otherwise save verbatim —
                    // the row reopened at the seed's IX and the
                    // requested address had moved. An empty attr list
                    // stays empty (the writer synthesizes IX from
                    // `row.ix`, present iff nonzero); a parsed list
                    // carries the same rule — updated in place so the
                    // attribute order and every other attribute, the
                    // name included, are preserved.
                    if !row.attrs.is_empty() {
                        match row.attrs.iter().position(|(k, _)| k == "IX") {
                            Some(at) if *ix == 0 => {
                                row.attrs.remove(at);
                            }
                            Some(at) => row.attrs[at].1 = ix.to_string(),
                            None if *ix != 0 => {
                                // The writer's own attribute order: T, IX, N.
                                let at = row
                                    .attrs
                                    .iter()
                                    .position(|(k, _)| k != "T")
                                    .unwrap_or(row.attrs.len());
                                row.attrs.insert(at, ("IX".to_string(), ix.to_string()));
                            }
                            None => {}
                        }
                    }
                }
                if let RowSel::Named(n) = &self.row {
                    row.n = Some(n.clone());
                }
                sec.rows.push(row);
                self.created_row = true;
            }
        }
        // #293: an edit that writes into a deleted row un-deletes it
        // (the Expected rule — the saved row drops `Del`), so a
        // reroute reusing an inherited-deleted row lands alive and
        // Visio-visible.
        {
            let sec = s
                .children
                .iter_mut()
                .find_map(|c| match c {
                    vsdx::model::SheetChild::Section(sec)
                        if sec.name == self.section && sec.ix == self.section_ix =>
                    {
                        Some(sec)
                    }
                    _ => None,
                })
                .expect("section just ensured");
            let target = match &self.row {
                RowSel::Ix(ix) => sec.rows.iter_mut().find(|r| r.ix == *ix),
                RowSel::Named(n) => sec
                    .rows
                    .iter_mut()
                    .find(|r| r.n.as_deref() == Some(n.as_str())),
            };
            if let Some(row) = target {
                // Capture the original attribute (value AND position),
                // not just the parsed flag (PR #299 review — F9).
                self.del_before = row
                    .attrs
                    .iter()
                    .position(|(n, _)| n == "Del")
                    .map(|ix| (ix, row.attrs[ix].1.clone()));
                row.undelete();
            }
        }
        self.old = row_cell(s, &self.section, self.section_ix, &self.row, &self.name)?.cloned();
        set_row_cell(
            s,
            &self.section,
            self.section_ix,
            &self.row,
            &self.name,
            self.new.clone(),
        )?;
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        restore_row_cell(
            s,
            &self.section,
            self.section_ix,
            &self.row,
            &self.name,
            self.old.clone(),
        )?;
        // #293 (review round): undo restores the row's prior deletion
        // state — the exact-restoration contract covers attributes.
        // The ORIGINAL Del attribute goes back verbatim (value and
        // position): `Del="1"`, `Del="true"`, and the explicit alive
        // `Del="0"`/`Del="false"` spellings all survive edit+undo
        // byte-exactly (PR #299 review — F9).
        if let Some((ix, val)) = self.del_before.take() {
            let sec = s.children.iter_mut().find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            });
            if let Some(sec) = sec {
                let target = match &self.row {
                    RowSel::Ix(ix) => sec.rows.iter_mut().find(|r| r.ix == *ix),
                    RowSel::Named(n) => sec
                        .rows
                        .iter_mut()
                        .find(|r| r.n.as_deref() == Some(n.as_str())),
                };
                if let Some(row) = target {
                    row.undelete();
                    let ix = ix.min(row.attrs.len());
                    row.attrs.insert(ix, ("Del".to_string(), val));
                }
            }
        }
        if self.created_row && !self.created_section {
            // We added a row to a pre-existing section: remove just it.
            if let Some(sec) = s.children.iter_mut().find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            }) {
                let ri = match &self.row {
                    RowSel::Ix(ix) => sec.rows.iter().position(|r| r.ix == *ix),
                    RowSel::Named(n) => sec
                        .rows
                        .iter()
                        .position(|r| r.n.as_deref() == Some(n.as_str())),
                };
                if let Some(i) = ri {
                    sec.rows.remove(i);
                }
            }
            self.created_row = false;
        }
        if self.created_section {
            // We created the section (seeded wholesale from the inherited
            // one); every row in it is ours, so undo removes it whole.
            if let Some(i) = s.children.iter().position(|c| {
                matches!(c, vsdx::model::SheetChild::Section(sec) if sec.name == self.section && sec.ix == self.section_ix)
            }) {
                s.children.remove(i);
            }
            self.created_section = false;
        }
        Ok(())
    }
}

/// Set a sheet's text (plain text; markup is escaped on store). Text
/// belongs to shape sheets — page and master sub-shape scopes.
#[derive(Debug, Clone)]
pub struct SetText {
    pub scope: Scope,
    pub text: String,
    old: Option<(Option<String>, Option<String>)>, // (text, text_raw)
}

impl SetText {
    pub fn new(scope: Scope, text: impl Into<String>) -> SetText {
        SetText {
            scope,
            text: text.into(),
            old: None,
        }
    }
}

impl crate::Command for SetText {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                }
            }
            Scope::PageSheet { page } => crate::TouchList::page(*page),
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!("set text of {} = {:?}", self.scope, self.text)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        if let Some(reason) = xml_text_refusal("the text", &self.text) {
            bail!("{reason}");
        }
        let s = sheet_mut(doc, &self.scope)?;
        self.old = Some((s.text.clone(), s.text_raw.clone()));
        let escaped = self
            .text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        s.text = Some(self.text.clone());
        s.text_raw = Some(escaped);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        let (text, raw) = self.old.clone().unwrap_or((None, None));
        s.text = text;
        s.text_raw = raw;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Fields (#267)
// ---------------------------------------------------------------------------

/// Where an inserted field's `<fld/>` marker lands in the raw text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldInsert {
    /// Append after the existing raw content (the no-editor flow:
    /// existing markers and formatting survive verbatim).
    End,
    /// Insert at this byte offset of the raw text.
    RawOffset(usize),
    /// Replace the plain-text span `[offset, offset+len)` — the
    /// field's display value the editor previewed at the caret —
    /// with the marker (the text-editor caret flow; the plain
    /// projection is unchanged, so a second insertion's offsets
    /// stay valid). Offsets are plain CHARACTERS, mapped onto the
    /// raw through [`vsdx::text::plain_to_raw_offset`].
    ReplacePlain { offset: usize, len: usize },
}

/// Replace one plain-text range of a sheet's text — the spell check's
/// `Change` (GitHub #121). The plain span `[start, start+len)` (plain
/// CHARACTERS over the full projection — field cached displays included,
/// the space [`vsdx::text::plain_to_raw_offset`] maps) is spliced out of
/// the RAW text and `replacement` spliced in, so every other marker
/// (`<cp>`/`<pp>`/`<tp>`/`<fld>`) survives byte-identical — unlike
/// [`SetText`], whose plain-text store would flatten a field-bearing
/// shape. The spell tokenizer never emits a token that overlaps a field
/// run, so the range always lands in literal text.
#[derive(Debug, Clone)]
pub struct ReplaceTextRange {
    pub scope: Scope,
    /// Plain char offset of the span's first character.
    pub start: usize,
    /// Plain char count to replace.
    pub len: usize,
    pub replacement: String,
    old: Option<(Option<String>, Option<String>)>, // (text, text_raw)
}

impl ReplaceTextRange {
    pub fn new(scope: Scope, start: usize, len: usize, replacement: impl Into<String>) -> Self {
        ReplaceTextRange {
            scope,
            start,
            len,
            replacement: replacement.into(),
            old: None,
        }
    }
}

impl crate::Command for ReplaceTextRange {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                }
            }
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!(
            "replace text [{}, +{}) of {}",
            self.start, self.len, self.scope
        )
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        if let Some(reason) = xml_text_refusal("the replacement text", &self.replacement) {
            bail!("{reason}");
        }
        let scope = self.scope.clone();
        let escape = |t: &str| {
            t.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        // The immutable pre-pass: the old values plus the raw seed (the
        // InsertField convention: local raw → escaped local plain → the
        // master's inherited raw — an instance with no local text
        // materializes its master's text rather than growing just the
        // replacement).
        let pre = match &scope {
            Scope::Shape { page, shape } => doc
                .pages
                .iter()
                .find(|p| p.id == *page)
                .and_then(|p| crate::scope::find_shape(&p.shapes, *shape))
                .map(|sh| {
                    let inherited = if sh.sheet.text_raw.is_some() || sh.sheet.text.is_some() {
                        None
                    } else {
                        crate::scope::shape_chain(doc, *page, *shape)
                            .ok()
                            .and_then(|chain| {
                                let ancestors: Vec<_> =
                                    chain.into_iter().filter(|c| c.id != *shape).collect();
                                doc.instance_source(sh, &ancestors).and_then(|src| {
                                    // The master's RAW first, else its
                                    // escaped PLAIN — the same seed find's
                                    // effective projection uses, so a match
                                    // found on either form splices
                                    // (CodeRabbit round on the #115 PR).
                                    src.sheet.text_raw.clone().or_else(|| {
                                        src.sheet.text.clone().map(|t| {
                                            t.replace('&', "&amp;")
                                                .replace('<', "&lt;")
                                                .replace('>', "&gt;")
                                        })
                                    })
                                })
                            })
                    };
                    (sh.sheet.text.clone(), sh.sheet.text_raw.clone(), inherited)
                }),
            _ => None,
        };
        let (old_text, old_raw, inherited) = match pre {
            Some(t) => t,
            None => {
                let s = sheet_mut(doc, &scope)?;
                (s.text.clone(), s.text_raw.clone(), None)
            }
        };
        self.old = Some((old_text.clone(), old_raw.clone()));
        let s = sheet_mut(doc, &scope)?;
        let raw = old_raw
            .or_else(|| old_text.map(|t| escape(&t)))
            .or(inherited)
            .unwrap_or_default();
        // The splice-safe span mapping: bounds land in the text segment
        // that contains the target characters — after a zero-plain
        // marker for the head, before one for the tail (the splice
        // never swallows a marker between two literal runs), and inside
        // a CDATA section when the span lives there (where the
        // replacement is written UNescaped — CDATA content is literal).
        // Bounds GUARD first (PR #299 review): an end past the target's
        // plain length would otherwise splice from the head to the RAW
        // end — the mapper's tail falls back to `raw.len()` — deleting
        // everything after it, CDATA terminator included. Zero-length
        // spans stay insertions, including at the text's end.
        let plain_len = vsdx::text::text_pieces(&raw)
            .iter()
            .map(|p| p.plain().chars().count())
            .sum::<usize>();
        if self.start > plain_len || self.start + self.len > plain_len {
            return Err(anyhow::anyhow!(
                "text span [{}, {}) runs past the text's {} plain characters",
                self.start,
                self.start + self.len,
                plain_len
            ));
        }
        let span = vsdx::text::map_plain_span(&raw, self.start, self.start + self.len).ok_or_else(
            || anyhow::anyhow!("text span crosses a CDATA boundary; nothing spliced"),
        )?;
        let mut new_raw;
        if span.head_is_cdata {
            // CDATA content is literal — but a `]]>` anywhere in the
            // RESULTING content would terminate the section early and
            // leave invalid XML behind. Escaping only the replacement
            // misses the splice JOINS (PR #299 review): a retained
            // `]]` before the head plus a replacement opening with
            // `>` (and the mirror at the tail) form the terminator
            // across the boundary. Rebuild the whole section at
            // content level and split terminators canonically there:
            // `]]>` becomes `]]]]><![CDATA[>` (the section-content
            // scan then finds its `]]>` only after the doubled
            // brackets, so the plain text keeps the literal
            // characters).
            let (cs, ce) = span
                .cdata_content
                .expect("a CDATA-head span carries its section's content range");
            let mut content =
                String::with_capacity((span.tail - span.head) + self.replacement.len() + (ce - cs));
            content.push_str(&raw[cs..span.head]);
            content.push_str(&self.replacement);
            content.push_str(&raw[span.tail..ce]);
            let escaped = content.replace("]]>", "]]]]><![CDATA[>");
            new_raw = String::with_capacity(raw.len() + escaped.len());
            // The section's opener sits at `cs - 9` (`<![CDATA[`'s
            // length) — everything before it is preserved verbatim.
            new_raw.push_str(&raw[..cs - 9]);
            new_raw.push_str("<![CDATA[");
            new_raw.push_str(&escaped);
            if escaped.ends_with(']') {
                // Content ending with `]` cannot precede a bare `]]>`
                // close — the close's own `]]` merges with the content's
                // trailing bracket(s) and the scan eats them. Split the
                // close off through an empty reopened section.
                new_raw.push_str("]]><![CDATA[");
            }
            new_raw.push_str("]]>");
            // `ce` is the close's START — skip the original `]]>` (an
            // unterminated section has none).
            let skip_close = usize::from(raw[ce..].starts_with("]]>"));
            new_raw.push_str(&raw[ce + 3 * skip_close..]);
        } else {
            let replacement = escape(&self.replacement);
            new_raw = String::with_capacity(raw.len() + replacement.len());
            new_raw.push_str(&raw[..span.head]);
            new_raw.push_str(&replacement);
            new_raw.push_str(&raw[span.tail..]);
        }
        s.text_raw = Some(new_raw.clone());
        s.text = Some(
            vsdx::text::text_pieces(&new_raw)
                .iter()
                .map(|p| p.plain())
                .collect::<String>(),
        );
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        let (text, raw) = self.old.take().unwrap_or((None, None));
        s.text = text;
        s.text_raw = raw;
        Ok(())
    }
}

/// Insert a Field row and its `<fld IX='n'/>` marker in ONE undo step
/// (GitHub #267): the row carries the corpus's verbatim cell shape —
/// `Value` (V=""/U=STR/F=formula), `Format` (picture V/U=STR +
/// FIELDPICTURE F), `Type`, and the five default cells
/// UICat/UICod/UIFmt/Calendar/ObjectKind (`V='0' F='No Formula'`) —
/// so the write is the shape a Visio-authored row arrives in. The
/// marker is self-closing (no cached display: our renderer
/// substitutes live, and Visio re-evaluates on open).
pub struct InsertField {
    pub scope: Scope,
    /// The Value formula (`User.Label`, `PAGENUMBER()`, …).
    pub value_f: String,
    /// The Format formula; `None` defaults to `FIELDPICTURE(0)`.
    pub format_f: Option<String>,
    /// Where the marker goes.
    pub insert: FieldInsert,
    /// The display string to cache as the marker's content (the
    /// corpus's value-carrying form: the plain projection and the
    /// measurement bridge keep seeing the value; our renderer
    /// substitutes live anyway). `None` writes the self-closing form.
    pub display: Option<String>,
    /// Pre-state: the whole old Field section (when one existed), and
    /// the old (text, text_raw) pair.
    old: Option<(Option<vsdx::model::Section>, Option<String>, Option<String>)>,
}

impl InsertField {
    pub fn new(scope: Scope, value_f: impl Into<String>, insert: FieldInsert) -> InsertField {
        InsertField {
            scope,
            value_f: value_f.into(),
            format_f: None,
            insert,
            display: None,
            old: None,
        }
    }

    /// Override the Format formula (picture beyond the general one).
    pub fn with_format(mut self, f: impl Into<String>) -> InsertField {
        self.format_f = Some(f.into());
        self
    }

    /// Cache a display string as the marker's content.
    pub fn with_display(mut self, display: impl Into<String>) -> InsertField {
        self.display = Some(display.into());
        self
    }
}

impl crate::Command for InsertField {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                }
            }
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!("insert field {} into {}", self.value_f, self.scope)
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let (value_f, format_f) = (self.value_f.clone(), self.format_f.clone());
        let self_display = self.display.clone();
        let insert = self.insert;
        let scope = self.scope.clone();
        let old_section = {
            let s = sheet_mut(doc, &scope)?;
            s.section("Field", 0).cloned()
        };
        // The master root's Field-row IXs (resolved before the mutable
        // borrow): a fresh LOCAL row must not shadow them — markers
        // already in the text resolve inherited rows by IX, and a
        // colliding local row would silently re-point them (CodeRabbit
        // round 1).
        let (inherited_max, inherited_raw) = (|| -> Option<(i64, Option<String>)> {
            let Scope::Shape {
                page: pid,
                shape: sid,
            } = &scope
            else {
                return None;
            };
            let page = doc.pages.iter().find(|p| p.id == *pid)?;
            let sh = crate::scope::find_shape(&page.shapes, *sid)?;
            // The REAL ancestor chain: a nested group member's master
            // identity lives on its parent, and the empty chain misses
            // it (CodeRabbit round 3).
            let Ok(chain) = crate::scope::shape_chain(doc, *pid, *sid) else {
                return None;
            };
            // `shape_chain` includes the shape itself as the last
            // entry — `instance_source` wants the ancestors only.
            let ancestors: Vec<_> = chain.into_iter().filter(|c| c.id != *sid).collect();
            let src = doc.instance_source(sh, &ancestors)?;
            let max_ix = src
                .sheet
                .section("Field", 0)
                .map(|sec| sec.rows.iter().map(|r| r.ix).max().unwrap_or(-1))
                .unwrap_or(-1);
            // The inherited raw text (verbatim — markers included): a
            // shape with no local text materializes its master's text
            // when a field lands in it, instead of replacing it with
            // just the new marker (CodeRabbit round 2).
            Some((max_ix, src.sheet.text_raw.clone()))
        })()
        .unwrap_or((-1, None));
        let s = sheet_mut(doc, &scope)?;
        self.old = Some((old_section, s.text.clone(), s.text_raw.clone()));

        // The Field section: reuse Field:0, else create it after the
        // last existing section (the corpus keeps Field among the
        // trailing format sections).
        let has_field = s.children.iter().any(|c| {
            matches!(c, vsdx::model::SheetChild::Section(sec) if sec.name == "Field" && sec.ix == 0)
        });
        if !has_field {
            let at = s
                .children
                .iter()
                .rposition(|c| matches!(c, vsdx::model::SheetChild::Section(_)))
                .map_or_else(
                    || {
                        s.children
                            .iter()
                            .rposition(|c| matches!(c, vsdx::model::SheetChild::Cell(_, _)))
                            .map_or(0, |i| i + 1)
                    },
                    |i| i + 1,
                );
            s.children.insert(
                at,
                vsdx::model::SheetChild::Section(vsdx::model::Section {
                    name: "Field".into(),
                    ..vsdx::model::Section::default()
                }),
            );
        }
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec) if sec.name == "Field" && sec.ix == 0 => {
                    Some(sec)
                }
                _ => None,
            })
            .unwrap();
        let ix = sec
            .rows
            .iter()
            .map(|r| r.ix)
            .max()
            .unwrap_or(-1)
            .max(inherited_max)
            + 1;
        let str_cell = |v: &str, f: &str| Cell {
            v: Some(v.to_string()),
            u: Some("STR".into()),
            f: Some(f.to_string()),
            ..Cell::default()
        };
        let format_f = format_f.unwrap_or_else(|| "FIELDPICTURE(0)".to_string());
        let format_v = evaluate_picture(&format_f);
        // Three corpus shapes for the Format cell (CodeRabbit round
        // 4): FIELDPICTURE(...) keeps F+V (V = the table picture); a
        // LITERAL picture ("0.00u") is not a valid formula and rides
        // V alone (no F); a non-FIELDPICTURE FORMULA (the unit-switch
        // IF) keeps F with an EMPTY cached V — it evaluates live at
        // render and dc-core cannot pre-compute its result.
        let is_literal_picture = !format_f.trim().contains('(');
        let format_cell = if is_literal_picture {
            Cell {
                v: Some(format_v.clone()),
                u: Some("STR".into()),
                ..Cell::default()
            }
        } else {
            str_cell(&format_v, &format_f)
        };
        // The percent picture's Value carries U='PER' (the corpus's
        // esc(3) rows) — without it a `0.25` value renders as a
        // length (Greptile round 1).
        let value_cell = if format_f.trim() == "FIELDPICTURE(3)" {
            Cell {
                v: Some(String::new()),
                u: Some("PER".into()),
                f: Some(value_f.clone()),
                ..Cell::default()
            }
        } else {
            str_cell("", &value_f)
        };
        sec.rows.push(Row {
            ix,
            cells: vec![
                ("Value".to_string(), value_cell),
                ("Format".to_string(), format_cell),
                ("Type".to_string(), Cell::value("0")),
                ("UICat".to_string(), no_formula_cell()),
                ("UICod".to_string(), no_formula_cell()),
                ("UIFmt".to_string(), no_formula_cell()),
                ("Calendar".to_string(), no_formula_cell()),
                ("ObjectKind".to_string(), no_formula_cell()),
            ],
            ..Row::default()
        });

        // The marker into the raw text; the plain text recomputes from
        // the pieces (a self-closing marker contributes nothing, a
        // cached display its own text).
        let marker = match &self_display {
            Some(d) => format!(
                "<fld IX='{ix}'>{}</fld>",
                d.replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            ),
            None => format!("<fld IX='{ix}'/>"),
        };
        // The raw-seed chain: local raw → escaped local plain text →
        // the master's inherited raw (an instance with no local text
        // materializes its master's text — markers and all — rather
        // than replacing it with just the new marker) → empty. An
        // empty raw would DELETE the text at the recomputation below
        // (CodeRabbit rounds 1–2).
        let raw = match s.text_raw.clone() {
            Some(raw) => raw,
            None => s
                .text
                .clone()
                .map(|t| {
                    t.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                })
                .or_else(|| inherited_raw.clone())
                .unwrap_or_default(),
        };
        // Normalize a raw byte offset onto a UTF-8 character
        // boundary BEFORE splicing: `RawOffset(1)` into `中文` splits
        // a scalar and the slice below panics after the row was
        // already appended (CodeRabbit PR review).
        let boundary = |at: usize| -> usize {
            let mut at = at.min(raw.len());
            while at > 0 && !raw.is_char_boundary(at) {
                at -= 1;
            }
            at
        };
        // The splice BASE: a plain-selection splice runs against the
        // CDATA-split raw (sections the selection partially covers
        // are re-wrapped as adjacent sections, so the boundaries map
        // BETWEEN sections — the range never swallows unselected
        // content and the marker never lands inside a wrapper,
        // CodeRabbit round 9; the plain projection is unchanged, so
        // the plain offsets still map). `split_cdata_at_plain` passes
        // the raw through untouched when no section is covered.
        let (base, head, tail) = match insert {
            FieldInsert::End => (raw.clone(), raw.len(), raw.len()),
            FieldInsert::RawOffset(at) => (raw.clone(), boundary(at), boundary(at)),
            FieldInsert::ReplacePlain { offset, len } => {
                let base = vsdx::text::split_cdata_at_plain(&raw, &[offset, offset + len]);
                let head = vsdx::text::plain_to_raw_offset(&base, offset);
                let tail = vsdx::text::plain_to_raw_offset(&base, offset + len);
                (base, head, tail)
            }
        };
        let mut new_raw = String::with_capacity(base.len() + marker.len());
        new_raw.push_str(&base[..head]);
        new_raw.push_str(&marker);
        new_raw.push_str(&base[tail..]);
        s.text_raw = Some(new_raw.clone());
        s.text = Some(
            vsdx::text::text_pieces(&new_raw)
                .iter()
                .map(|p| p.plain())
                .collect::<String>(),
        );
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let Some((old_section, text, raw)) = self.old.take() else {
            return Ok(());
        };
        let s = sheet_mut(doc, &self.scope)?;
        // Restore the Field section: the pre-state clone when one
        // existed, else remove the section this command created.
        match old_section {
            Some(sec) => {
                let pos = s.children.iter().position(|c| {
                    matches!(c, vsdx::model::SheetChild::Section(x) if x.name == "Field" && x.ix == 0)
                });
                if let Some(i) = pos {
                    if let vsdx::model::SheetChild::Section(slot) = &mut s.children[i] {
                        *slot = sec;
                    }
                } else {
                    s.children.push(vsdx::model::SheetChild::Section(sec));
                }
            }
            None => {
                s.children.retain(|c| {
                    !matches!(c, vsdx::model::SheetChild::Section(x) if x.name == "Field" && x.ix == 0)
                });
            }
        }
        s.text = text;
        s.text_raw = raw;
        Ok(())
    }
}

/// A `V='0' F='No Formula'` default cell.
fn no_formula_cell() -> Cell {
    Cell {
        v: Some("0".into()),
        f: Some("No Formula".into()),
        ..Cell::default()
    }
}

/// The cached picture string for a Format formula: a literal
/// `FIELDPICTURE(n)` maps through the corpus table; anything else
/// (an IF over unit systems, say) caches the general picture.
fn evaluate_picture(f: &str) -> String {
    let t = f.trim();
    if let Some(rest) = t.strip_prefix("FIELDPICTURE(") {
        if let Some(n) = rest
            .strip_suffix(')')
            .and_then(|n| n.trim().parse::<i64>().ok())
        {
            return vsdx::fieldfmt::field_picture(n);
        }
    }
    // A LITERAL picture ("0.00u", "{{MMM yyyy}}") caches itself —
    // the corpus's bare-F rows carry the picture verbatim; falling
    // back to esc(0) here made the renderer read the wrong cached V
    // (CodeRabbit round 4). A non-FIELDPICTURE FORMULA (the corpus's
    // `IF(User.LUnitsInd=1,"@","0u")` unit switch) evaluates live at
    // render; its cached V stays empty rather than caching the
    // formula TEXT as if it were a picture.
    if t.contains('(') {
        String::new()
    } else {
        t.to_string()
    }
}

// ---------------------------------------------------------------------------
// Shape commands
// ---------------------------------------------------------------------------

/// Index path to a shape: each element is an index into that level's
/// container; the last element is the shape's slot. Empty = not found.
fn shape_path(shapes: &[Shape], id: i64, prefix: &mut Vec<usize>) -> bool {
    for (i, s) in shapes.iter().enumerate() {
        prefix.push(i);
        if s.id == id {
            return true;
        }
        if shape_path(&s.sub_shapes, id, prefix) {
            return true;
        }
        prefix.pop();
    }
    false
}

fn take_shape(shapes: &mut Vec<Shape>, id: i64) -> Option<Shape> {
    let mut path = Vec::new();
    if !shape_path(shapes, id, &mut path) {
        return None;
    }
    let (last, container) = path.split_last()?;
    let mut cur: &mut Vec<Shape> = shapes;
    for i in container {
        cur = &mut cur[*i].sub_shapes;
    }
    Some(cur.remove(*last))
}

/// Next free shape ID on a page (max existing + 1, 1-based start).
pub fn next_shape_id(doc: &Document, page: i64) -> i64 {
    fn walk_all(shapes: &[Shape], max: &mut i64) {
        for s in shapes {
            if s.id > *max {
                *max = s.id;
            }
            walk_all(&s.sub_shapes, max);
        }
    }
    let mut max = 0i64;
    if let Some(p) = doc.pages.iter().find(|p| p.id == page) {
        walk_all(&p.shapes, &mut max);
    }
    max + 1
}

/// Add a shape to a page (top level, or into a group by `parent`).
#[derive(Debug, Clone)]
pub struct AddShape {
    pub page: i64,
    pub parent: Option<i64>,
    pub shape: Shape,
}

impl crate::Command for AddShape {
    fn touched(&self, _doc: &Document) -> crate::TouchList {
        // Added INTO a group: the group's content changed (Ink on its
        // root); added at top level: new membership.
        match self.parent {
            None => crate::TouchList {
                pages: vec![],
                shapes: vec![crate::Touched {
                    page: self.page,
                    shape: self.shape.id,
                    touch: crate::Touch::Membership,
                    sub: None,
                }],
            },
            Some(_) => crate::TouchList::page(self.page),
        }
    }

    fn label(&self) -> String {
        format!(
            "add shape {} to page:{}{}",
            self.shape.id,
            self.page,
            self.parent
                .map(|p| format!(" group:{p}"))
                .unwrap_or_default()
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let page = &mut doc.pages[pi];
        match self.parent {
            None => page.shapes.push(self.shape.clone()),
            Some(pid) => {
                let group = find_shape_mut(&mut page.shapes, pid).ok_or_else(|| {
                    anyhow::anyhow!("group shape {pid} not found on page {}", self.page)
                })?;
                group.sub_shapes.push(self.shape.clone());
            }
        }
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let page = &mut doc.pages[pi];
        match self.parent {
            None => {
                take_shape(&mut page.shapes, self.shape.id)
                    .ok_or_else(|| anyhow::anyhow!("shape {} vanished", self.shape.id))?;
            }
            Some(pid) => {
                let group = find_shape_mut(&mut page.shapes, pid)
                    .ok_or_else(|| anyhow::anyhow!("group shape {pid} not found"))?;
                take_shape(&mut group.sub_shapes, self.shape.id)
                    .ok_or_else(|| anyhow::anyhow!("shape {} vanished", self.shape.id))?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Master instancing and import (#84)
// ---------------------------------------------------------------------------

/// Next free master ID (max existing + 1, 1-based start).
pub fn next_master_id(doc: &Document) -> i64 {
    doc.masters.iter().map(|m| m.id).max().unwrap_or(0) + 1
}

/// First value of a masters-index attribute, by name.
fn master_attr<'a>(m: &'a vsdx::model::Master, name: &str) -> Option<&'a str> {
    m.attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// The document-local master a stencil master maps to, if it was
/// already imported: same non-empty `BaseID`, or — when the source
/// carries `MatchByName='1'` — same `NameU` (the VSDX reuse keys
/// Visio itself uses, #84).
pub fn find_imported(doc: &Document, src: &vsdx::model::Master) -> Option<i64> {
    if let Some(base) = master_attr(src, "BaseID").filter(|s| !s.is_empty()) {
        if let Some(m) = doc
            .masters
            .iter()
            .find(|m| master_attr(m, "BaseID") == Some(base))
        {
            return Some(m.id);
        }
    }
    if master_attr(src, "MatchByName") == Some("1") {
        if let Some(name) = src.name_u.as_deref() {
            if let Some(m) = doc
                .masters
                .iter()
                .find(|m| m.name_u.as_deref() == Some(name))
            {
                return Some(m.id);
            }
        }
    }
    None
}

/// Copy a master from an open stencil into the drawing's Masters
/// collection on first use (#84, Visio's self-contained-drawing rule).
///
/// The source master is cloned at construction — a `Command` cannot
/// hold a reference into another `Document`. The copy gets a fresh
/// document-local id and a document-unique part name; the borrowed
/// `<Rel>` index child is dropped (the write path assigns a fresh rId,
/// `vsdx::write` masters reconciliation). `BaseID`/`NameU` travel
/// verbatim, so re-drops dedupe through [`find_imported`] and reuse
/// the imported copy instead of duplicating.
pub struct ImportMaster {
    source: vsdx::model::Master,
    /// What apply did: a fresh copy (undo removes it) or a dedupe hit
    /// (undo is a no-op).
    outcome: Option<ImportOutcome>,
}

enum ImportOutcome {
    /// A compatible master was already present; undo is a no-op.
    Reused,
    /// A fresh copy was appended at `pos`; undo removes it.
    Fresh { pos: usize },
}

impl ImportMaster {
    pub fn new(source: vsdx::model::Master) -> ImportMaster {
        ImportMaster {
            source,
            outcome: None,
        }
    }
}

impl crate::Command for ImportMaster {
    fn touched(&self, _doc: &Document) -> crate::TouchList {
        // Master definitions carry no page ink; the instance placed
        // alongside this in the same macro reports its own membership.
        crate::TouchList::none()
    }

    fn label(&self) -> String {
        format!(
            "import master {}",
            self.source.name_u.as_deref().unwrap_or("-")
        )
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        if find_imported(doc, &self.source).is_some() {
            self.outcome = Some(ImportOutcome::Reused);
            return Ok(());
        }
        let id = next_master_id(doc);
        let mut m = self.source.clone();
        m.id = id;
        if let Some(slot) = m.attrs.iter_mut().find(|(k, _)| k == "ID") {
            slot.1 = id.to_string();
        } else {
            m.attrs.insert(0, ("ID".to_string(), id.to_string()));
        }
        // Document-unique part name: one past the highest existing
        // `master{N}.xml` in the model OR the retained package, under
        // OPC name equivalence — never a borrowed or stored part's name.
        let next_part = next_numbered_part(
            doc,
            "visio/masters/",
            "master",
            doc.masters.iter().map(|m| m.part.as_str()),
        );
        m.part = format!("visio/masters/master{next_part}.xml");
        // The stencil's rIds belong to the stencil's rels, not ours.
        m.children.retain(|c| !matches!(c, IndexChild::Rel(_)));
        doc.masters.push(m);
        self.outcome = Some(ImportOutcome::Fresh {
            pos: doc.masters.len() - 1,
        });
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        match self.outcome.take() {
            Some(ImportOutcome::Fresh { pos }) => {
                if pos < doc.masters.len() {
                    doc.masters.remove(pos);
                }
            }
            Some(ImportOutcome::Reused) | None => {}
        }
        Ok(())
    }
}

/// One undoable place-from-stencil step (#84): import the master into
/// the drawing if it is not already there (Visio first-use copy), then
/// place the instance — one undo removes both together. The instance's
/// master id is precomputed from `doc` (deterministic: the import
/// assigns `next_master_id` at apply time against the same state).
pub fn place_master_from_stencil(
    doc: &Document,
    page: i64,
    src: &vsdx::model::Master,
    pin: (f64, f64),
) -> Macro {
    let name = src.name_u.as_deref().unwrap_or("-");
    match find_imported(doc, src) {
        Some(id) => Macro::new(
            format!("place master {name}"),
            vec![Box::new(AddMasterInstance::new(page, id, pin))],
        ),
        None => Macro::new(
            format!("place master {name}"),
            vec![
                Box::new(ImportMaster::new(src.clone())),
                Box::new(AddMasterInstance::new(page, next_master_id(doc), pin)),
            ],
        ),
    }
}

/// #131 Change Shape: swap a shape's master, preserving text, shape
/// data, local formatting and position, and remapping every glued
/// connection by connection-point NAME (fallback: same row IX, else
/// ordinal). The new master must already live in the document (import
/// first — `find_imported`/`ImportMaster` — for stencil masters).
///
/// What carries over: the sheet's text fields (`text`/`text_raw` —
/// the label is not a section in this model), every `Property`
/// section (shape data), the `Character`/`Paragraph`/`Tabs` sections,
/// the local formatting cells the corpus authors on instances
/// (Fill/Line/Txt blocks), and the placement frame
/// (PinX/PinY/Width/Height/LocPin/Angle/Flip) — frame cells that were
/// only INHERITED from the old master are frozen at their resolved
/// values so the instance keeps the size it showed. What resets: the
/// Geometry section (the new master owns the art), the master
/// reference itself (`MasterShape` clears — the replacement's root
/// owns the art — and inline `sub_shapes` go with the old art), and
/// any Connection rows (the new master's points win).
///
/// The glue remap: every `<Connect to_part = 100 + IX>` names the
/// OLD shape's connection row — the same IX identity the glue
/// producer writes (`Connections.X{IX}` formulas) — resolved against
/// the instance's own rows first, else the old master's (the glue
/// workflow's precedence). The replacement row is the NEW master's
/// row with the same NAME (`Connections.Xn` rows carry the point
/// name as the row's `N` attribute — D-CA-2's name-keyed model),
/// else the same IX, else the same ordinal. Static-glue formulas on
/// the connectors (`PAR(PNT(Sheet.N!Connections.X<n>, ...))`) are
/// rewritten to the new row number — or, when the record drops,
/// released to their resolved literal point — in the SAME undoable
/// operation; a non-glue (user-authored) endpoint formula survives
/// untouched, matching the unglue rule.
pub struct ChangeShape {
    pub page: i64,
    pub shape: i64,
    pub new_master: i64,
    previous: Option<vsdx::model::Shape>,
    /// The pre-edit `<Connects>` raw element and its position in
    /// `contents_raw`: undo restores attrs, bytes AND place (a
    /// remap that drops the last record deletes the element; a
    /// typed-list-only restore would lose the wrapper attributes and
    /// re-append at the end).
    previous_connects_raw: Option<(usize, vsdx::model::RawEl)>,
    /// Connector endpoint cells this command rewrote (formula remap
    /// or glue release), with their previous local cells for undo.
    previous_endpoints: Vec<EndpointEdit>,
}

impl ChangeShape {
    pub fn new(page: i64, shape: i64, new_master: i64) -> ChangeShape {
        ChangeShape {
            page,
            shape,
            new_master,
            previous: None,
            previous_connects_raw: None,
            previous_endpoints: Vec::new(),
        }
    }
}

/// The carried-over cells: the instance-owned vocabulary. (Character
/// formatting is NOT here — it lives in `Character` section rows and
/// travels via `carried_sections`; a top-level `Char.*` cell name
/// never exists in the schema.)
const CARRY_CELLS: &[&str] = &[
    // Frame / placement.
    "PinX",
    "PinY",
    "Width",
    "Height",
    "LocPinX",
    "LocPinY",
    "Angle",
    "FlipX",
    "FlipY",
    // Local formatting (corpus instance-authored blocks).
    "FillForegnd",
    "FillBkgnd",
    "FillPattern",
    "FillForegndTrans",
    "LineWeight",
    "LineColor",
    "LinePattern",
    "LineCap",
    "BeginArrow",
    "EndArrow",
    // Text block.
    "TxtWidth",
    "TxtHeight",
    "TxtPinX",
    "TxtPinY",
    "TxtLocPinX",
    "TxtLocPinY",
    "HorizontalAlign",
    // Identity-ish cells the instance owns.
    "ObjType",
    "Name",
    // Layer membership: a layered target stays layered (visibility and
    // the ShapeSheet's Layer Membership display read this cell).
    "LayerMember",
];

/// The placement frame: cells with no local value still resolve
/// through the OLD master, and the instance keeps that shown value
/// instead of silently adopting the replacement master's frame.
const FRAME_CELLS: &[&str] = &[
    "PinX", "PinY", "Width", "Height", "LocPinX", "LocPinY", "Angle", "FlipX", "FlipY",
];

/// A connection row's NAME: the row's `N` attribute, else its row
/// name (the `n` field), else None — the ordinal fallback's domain.
fn connection_row_name(row: &vsdx::model::Row) -> Option<String> {
    row.n.clone().or_else(|| {
        row.attrs
            .iter()
            .find(|(k, _)| k == "N")
            .map(|(_, v)| v.clone())
    })
}

/// A sheet's live Connection rows as (row IX, NAME) pairs — the glue
/// identity: `to_part = 100 + IX` and `Connections.X{IX}` formulas
/// both key on the row's IX attribute, never its vector position.
fn connection_rows(sheet: &vsdx::model::Sheet) -> Vec<(i64, Option<String>)> {
    sheet
        .sections_named("Connection")
        .iter()
        .flat_map(|s| s.rows.iter())
        .filter(|r| !r.is_deleted())
        .map(|r| (r.ix, connection_row_name(r)))
        .collect()
}

/// The static-glue endpoint formula (the corpus form dc-ui's
/// `static_glue_formula` writes on both endpoint cells).
fn static_glue_formula(target: i64, row_ix: i64) -> String {
    format!("PAR(PNT(Sheet.{target}!Connections.X{row_ix},Sheet.{target}!Connections.Y{row_ix}))")
}

/// One connector-end repair, planned read-only and applied with the
/// shape swap. Static-glue ends only: dynamic `_WALKGLUE` records
/// carry `to_part < 100` and never enter the remap, and user-authored
/// endpoint formulas survive untouched (the unglue rule).
struct EndpointEdit {
    connector: i64,
    x_name: String,
    y_name: String,
    prev_x: Option<vsdx::model::Cell>,
    prev_y: Option<vsdx::model::Cell>,
    /// The end's trigger cell (BegTrigger/EndTrigger), for the
    /// dynamic-glue release.
    trigger_name: Option<String>,
    prev_trigger: Option<vsdx::model::Cell>,
    write: EndpointWrite,
}

enum EndpointWrite {
    /// The record moved to a replacement row: both endpoint cells
    /// rewrite to the new static-glue formula.
    Remap(String),
    /// The record dropped: both endpoint cells freeze at the end's
    /// resolved point (the connector does not move).
    Release(f64, f64),
}

/// Restore a cell's pre-edit local state: the previous cell EXACTLY
/// (restore_cell keeps its attribute list and order — set_cell would
/// rebuild them), or the absence of one.
fn restore_local_cell(sheet: &mut vsdx::model::Sheet, name: &str, prev: Option<vsdx::model::Cell>) {
    match prev {
        Some(c) => restore_cell(sheet, name, c),
        None => sheet
            .children
            .retain(|ch| !matches!(ch, vsdx::model::SheetChild::Cell(n, _) if n == name)),
    }
}

impl crate::Command for ChangeShape {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        // Sub-shape targets roll up to their top-level ancestor —
        // the canvas layer owns the subtree's ink, so a nested swap
        // must invalidate the ancestor, not just the member. The
        // CONNECTORS this command rewrites (endpoint formulas) need
        // their own layers invalidated too, or the canvas keeps
        // their old ink until something else repaints.
        let Some(root) = crate::scope::top_level_ancestor(doc, self.page, self.shape) else {
            return crate::TouchList::page(self.page);
        };
        let mut shapes = vec![crate::Touched {
            page: self.page,
            shape: root,
            touch: crate::Touch::Ink,
            sub: (root != self.shape).then_some(self.shape),
        }];
        if let Some(page) = doc.pages.iter().find(|p| p.id == self.page) {
            use crate::connects::ConnectsHost;
            let mut descendants: Vec<i64> = Vec::new();
            if let Some(sh) = vsdx::model::find_shape_by_id(&page.shapes, self.shape) {
                fn collect_ids(shapes: &[vsdx::model::Shape], out: &mut Vec<i64>) {
                    for sub in shapes {
                        out.push(sub.id);
                        collect_ids(&sub.sub_shapes, out);
                    }
                }
                collect_ids(&sh.sub_shapes, &mut descendants);
            }
            for c in page.connects().list.iter() {
                let aimed = c.to_sheet == self.shape || descendants.contains(&c.to_sheet);
                if !aimed || c.from_sheet == self.shape {
                    continue;
                }
                // A NESTED connector's ink belongs to its top-level
                // group's layer (the connector_touch rule): roll the
                // touch up to that ancestor, naming the connector in
                // `sub`; a connector already covered by an ancestor
                // touch (e.g. the target's own group) adds nothing.
                if let Some(conn_root) =
                    crate::scope::top_level_ancestor(doc, self.page, c.from_sheet)
                {
                    if !shapes.iter().any(|t| t.shape == conn_root) {
                        shapes.push(crate::Touched {
                            page: self.page,
                            shape: conn_root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(conn_root, c.from_sheet),
                        });
                    }
                }
            }
            // POST-apply the records are gone (released with the
            // swap) — the endpoints this command REWROTE still need
            // their layers invalidated; previous_endpoints is the
            // surviving record of them.
            for e in &self.previous_endpoints {
                if let Some(conn_root) =
                    crate::scope::top_level_ancestor(doc, self.page, e.connector)
                {
                    if !shapes.iter().any(|t| t.shape == conn_root) {
                        shapes.push(crate::Touched {
                            page: self.page,
                            shape: conn_root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(conn_root, e.connector),
                        });
                    }
                }
            }
        }
        crate::TouchList {
            pages: Vec::new(),
            shapes,
        }
    }

    fn label(&self) -> String {
        format!("change shape {} to master {}", self.shape, self.new_master)
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        use vsdx::model::SheetChild;
        // A missing replacement master must refuse BEFORE any state
        // changes (an empty connection table is a legitimate master
        // with no points, not evidence of absence).
        if doc.master(self.new_master).is_none() {
            anyhow::bail!("master {} not found", self.new_master);
        }
        // Read-only pass: snapshot, the row tables, the carry sets,
        // and the glue-repair plan.
        let page_ref = doc
            .pages
            .iter()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let sh = vsdx::model::find_shape_by_id(&page_ref.shapes, self.shape)
            .ok_or_else(|| anyhow::anyhow!("shape {} not found", self.shape))?;
        self.previous = Some(sh.clone());
        self.previous_connects_raw = page_ref
            .contents_raw
            .iter()
            .position(|r| r.name == "Connects")
            .map(|pos| (pos, page_ref.contents_raw[pos].clone()));
        // The OLD-side rows: the instance's own Connection rows
        // first (the glue workflow's precedence — glue_candidates
        // resolves local rows before master rows), else the rows of
        // the shape's INHERITED SOURCE — instance_source's rule, so a
        // bare group member (no master of its own, MasterShape into
        // the enclosing master's tree) keeps its inherited points.
        let old_rows: Vec<(i64, Option<String>)> = {
            let local = connection_rows(&sh.sheet);
            if !local.is_empty() {
                local
            } else {
                let chain =
                    crate::scope::shape_chain(doc, self.page, self.shape).unwrap_or_default();
                doc.instance_source(sh, &chain)
                    .map(|src| connection_rows(&src.sheet))
                    .unwrap_or_default()
            }
        };
        let new_rows: Vec<(i64, Option<String>)> = doc
            .master(self.new_master)
            .and_then(|m| m.shapes.first())
            .map(|root| connection_rows(&root.sheet))
            .unwrap_or_default();
        let carried_cells: Vec<(String, vsdx::model::Cell)> = CARRY_CELLS
            .iter()
            .filter_map(|name| sh.sheet.cell(name).map(|c| (name.to_string(), c.clone())))
            .collect();
        // The inherited frame freeze: local-absent frame cells keep
        // their RESOLVED values on the new instance.
        let frozen_frame: Vec<(&str, f64)> = {
            let chain = crate::scope::shape_chain(doc, self.page, self.shape).unwrap_or_default();
            FRAME_CELLS
                .iter()
                .filter_map(|name| {
                    if sh.sheet.cell(name).is_some() {
                        return None;
                    }
                    doc.resolve_cell(sh, &chain, name)
                        .and_then(|c| c.numeric())
                        .map(|v| (*name, v))
                })
                .collect()
        };
        // Both shape-data spellings carry (#433): `Property` is the
        // corpus and CLI-router name the dialog now writes too;
        // `Prop` is the legacy spelling dialog-authored documents
        // carry from before the unification. "User" rows are the
        // value source for carried text fields (User.Label). EVERY
        // matching section copies — a sheet can carry e.g. Property
        // at IX 0 and IX 2.
        let carried_sections: Vec<vsdx::model::Section> = [
            "Property",
            "Prop",
            "Character",
            "Paragraph",
            "Tabs",
            "Field",
            "User",
        ]
        .iter()
        .flat_map(|name| sh.sheet.sections_named(name).into_iter().cloned())
        .collect();
        // Inherited shape data materializes on the instance: rows the
        // instance showed through the OLD master stay visible after
        // the swap even when the replacement does not define them
        // (local overrides win by row name/IX).
        let inherited_prop_rows: Vec<vsdx::model::Row> = {
            let carried_ids = |name: &str| {
                sh.sheet
                    .sections_named(name)
                    .iter()
                    .flat_map(|s| s.rows.iter())
                    .filter(|r| !r.is_deleted())
                    .map(|r| (r.n.clone(), r.ix))
                    .collect::<Vec<_>>()
            };
            let mut taken = carried_ids("Property");
            taken.extend(carried_ids("Prop"));
            let chain = crate::scope::shape_chain(doc, self.page, self.shape).unwrap_or_default();
            doc.instance_source(sh, &chain)
                .map(|src| {
                    ["Property", "Prop"]
                        .iter()
                        .flat_map(|name| src.sheet.sections_named(name))
                        .flat_map(|s| s.rows.iter())
                        .filter(|r| {
                            !r.is_deleted()
                                && !taken.iter().any(|(n, ix)| {
                                    n.is_some() && *n == r.n || r.n.is_none() && *ix == r.ix
                                })
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        };
        let text = sh.sheet.text.clone();
        let text_raw = sh.sheet.text_raw.clone();
        // The inline children the swap deletes: their glued connectors
        // need the same release treatment as a dropped point.
        let removed_descendants: Vec<i64> = {
            fn collect_ids(shapes: &[vsdx::model::Shape], out: &mut Vec<i64>) {
                for sub in shapes {
                    out.push(sub.id);
                    collect_ids(&sub.sub_shapes, out);
                }
            }
            let mut ids = Vec::new();
            collect_ids(&sh.sub_shapes, &mut ids);
            ids
        };
        // The per-record outcomes and the endpoint repairs.
        let connects = page_ref.connects();
        let mut outcomes: Vec<Option<i64>> = Vec::new();
        let mut edits: Vec<EndpointEdit> = Vec::new();
        for c in connects.list.iter() {
            // A record glued to a REMOVED descendant drops (the child's
            // points vanish with the old art), and so does a record
            // whose CONNECTOR is a removed descendant (an inline
            // connector deleted with the group's old art); anything
            // else not aimed at the target is not ours.
            let from_removed = removed_descendants.contains(&c.from_sheet);
            let targets_self = c.to_sheet == self.shape && c.to_part >= 100;
            let targets_removed = !targets_self && removed_descendants.contains(&c.to_sheet);
            if from_removed {
                outcomes.push(None);
                continue;
            }
            if !targets_self && !targets_removed {
                continue;
            }
            // `to_part = 100 + IX`: the row's IX (0 for IX-less rows),
            // resolved by IX — never by subtracting positions (a
            // `to_part` of exactly 100 must not underflow).
            let want_ix = c.to_part - 100;
            let outcome = if targets_self {
                match old_rows.iter().position(|(ix, _)| *ix == want_ix) {
                    None => None, // stale record: no such row — drop
                    Some(p) => old_rows[p]
                        .1
                        .as_ref()
                        .and_then(|name| {
                            new_rows
                                .iter()
                                .find(|(_, n)| n.as_deref() == Some(name.as_str()))
                        })
                        .or_else(|| new_rows.iter().find(|(ix, _)| *ix == want_ix))
                        .or_else(|| new_rows.get(p))
                        .map(|(ix, _)| *ix),
                }
            }
            // A removed descendant has no replacement row by
            // construction.
            else {
                None
            };
            // The endpoint repair, when the connector end carries OUR
            // static-glue signature for THIS row — on BOTH cells (a
            // user-authored Y formula keeps the pair untouched, the
            // unglue rule).
            if let (Some(conn_sh), Some(y_name)) = (
                vsdx::model::find_shape_by_id(&page_ref.shapes, c.from_sheet),
                c.from_cell.strip_suffix('X').map(|b| format!("{b}Y")),
            ) {
                let conn_chain =
                    crate::scope::shape_chain(doc, self.page, c.from_sheet).unwrap_or_default();
                // EXACT match against the generated pair for THIS
                // record's target and row — a formula aimed at another
                // shape (Sheet.8!...X1) must survive a record for
                // Sheet.1 row 1 untouched.
                let generated = static_glue_formula(c.to_sheet, want_ix);
                let is_mine = |n: &str| {
                    effective_formula(doc, conn_sh, &conn_chain, n).as_deref()
                        == Some(generated.as_str())
                };
                let is_static = is_mine(&c.from_cell) && is_mine(&y_name);
                // Dynamic glue (_WALKGLUE) at a REMOVED descendant: the
                // walk formula and its _XFTRIGGER reference the deleted
                // child — freeze the end at its coordinates and clear
                // the obsolete trigger. Dynamic glue at surviving
                // targets is untouched.
                let trigger_name = match c.from_cell.as_str() {
                    "BeginX" => Some("BegTrigger".to_string()),
                    "EndX" => Some("EndTrigger".to_string()),
                    _ => None,
                };
                let is_dynamic_removed = !is_static
                    && targets_removed
                    && trigger_name.is_some()
                    && effective_formula(doc, conn_sh, &conn_chain, &c.from_cell)
                        .is_some_and(|f| f.contains("_WALKGLUE("))
                    && effective_formula(
                        doc,
                        conn_sh,
                        &conn_chain,
                        trigger_name.as_deref().unwrap(),
                    )
                    .is_some_and(|f| f.contains(&format!("_XFTRIGGER(Sheet.{}!", c.to_sheet)));
                if is_static || is_dynamic_removed {
                    let v = |n: &str| {
                        doc.resolve_cell(conn_sh, &conn_chain, n)
                            .and_then(|cell| cell.numeric())
                    };
                    let write = match outcome {
                        Some(nix) => EndpointWrite::Remap(static_glue_formula(self.shape, nix)),
                        None => match (v(&c.from_cell), v(&y_name)) {
                            (Some(x), Some(y)) => EndpointWrite::Release(x, y),
                            // Unresolvable end: leave the formula
                            // alone rather than freeze a wrong point.
                            _ => {
                                outcomes.push(outcome);
                                continue;
                            }
                        },
                    };
                    edits.push(EndpointEdit {
                        connector: c.from_sheet,
                        prev_x: conn_sh.sheet.cell(&c.from_cell).cloned(),
                        prev_y: conn_sh.sheet.cell(&y_name).cloned(),
                        x_name: c.from_cell.clone(),
                        y_name,
                        trigger_name: trigger_name.clone(),
                        prev_trigger: trigger_name
                            .as_deref()
                            .and_then(|n| conn_sh.sheet.cell(n).cloned()),
                        write,
                    });
                }
            }
            outcomes.push(outcome);
        }
        let shape_id = self.shape;

        // Mutating pass: rebuild the sheet, swap the master, repair glue.
        let page = doc
            .pages
            .iter_mut()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let sh = vsdx::model::find_shape_by_id_mut(&mut page.shapes, shape_id)
            .ok_or_else(|| anyhow::anyhow!("shape {} not found", shape_id))?;
        let mut new_sheet = vsdx::model::Sheet::default();
        for (n, c) in carried_cells {
            new_sheet.set_cell(&n, c);
        }
        for (n, v) in frozen_frame {
            new_sheet.set_cell(n, vsdx::model::Cell::value(format!("{v:.6}")));
        }
        for sec in carried_sections {
            new_sheet.children.push(SheetChild::Section(sec));
        }
        if !inherited_prop_rows.is_empty() {
            // Materialize under ONE Property section: the first
            // carried one if the instance had local shape data, else a
            // fresh section after the carried ones.
            let mut merged = false;
            for child in new_sheet.children.iter_mut() {
                if let SheetChild::Section(sec) = child {
                    if sec.name == "Property" {
                        sec.rows.extend(inherited_prop_rows.iter().cloned());
                        merged = true;
                        break;
                    }
                }
            }
            if !merged {
                new_sheet
                    .children
                    .push(SheetChild::Section(vsdx::model::Section {
                        name: "Property".into(),
                        ix: 0,
                        rows: inherited_prop_rows.clone(),
                        ..Default::default()
                    }));
            }
        }
        // The label is sheet state, not a section.
        new_sheet.text = text;
        new_sheet.text_raw = text_raw;
        sh.sheet = new_sheet;
        sh.master = Some(self.new_master);
        // The replacement's art: its ROOT (a stale MasterShape id can
        // point past the new master's tree) and its own subtree
        // (inline children belong to the old master's art).
        sh.master_shape = None;
        sh.sub_shapes.clear();
        // Remap the glued connections by the planned outcomes.
        use crate::connects::ConnectsHost;
        let mut connects = page.connects();
        let mut planned = outcomes.into_iter();
        for c in connects.list.iter_mut() {
            let aimed = (c.to_sheet == self.shape && c.to_part >= 100)
                || removed_descendants.contains(&c.to_sheet)
                || removed_descendants.contains(&c.from_sheet);
            if !aimed {
                continue;
            }
            match planned.next() {
                Some(Some(nix)) => {
                    c.to_cell = format!("Connections.X{nix}");
                    c.to_part = 100 + nix;
                }

                _ => {
                    // The point has no counterpart: drop the record
                    // (the endpoint formula above releases or stays).
                    c.to_part = -1; // marked; filtered below
                }
            }
        }
        connects.list.retain(|c| c.to_part != -1);
        page.set_connects(&connects);
        // The endpoint repairs.
        for e in &edits {
            let Some(conn) = vsdx::model::find_shape_by_id_mut(&mut page.shapes, e.connector)
            else {
                continue;
            };
            match &e.write {
                EndpointWrite::Remap(f) => {
                    // The formula changes but the NUMERIC CACHE stays:
                    // resolve_cell does not evaluate formulas, and the
                    // reroute candidate filter rejects endpoints with
                    // no numeric value — reroute refreshes the caches
                    // and geometry together.
                    let cell = |prev: &Option<vsdx::model::Cell>| vsdx::model::Cell {
                        v: prev.as_ref().and_then(|c| c.v.clone()),
                        f: Some(f.clone()),
                        ..vsdx::model::Cell::default()
                    };
                    conn.sheet.set_cell(&e.x_name, cell(&e.prev_x));
                    conn.sheet.set_cell(&e.y_name, cell(&e.prev_y));
                }
                EndpointWrite::Release(x, y) => {
                    conn.sheet
                        .set_cell(&e.x_name, vsdx::model::Cell::value(format!("{x:.6}")));
                    conn.sheet
                        .set_cell(&e.y_name, vsdx::model::Cell::value(format!("{y:.6}")));
                    // A released DYNAMIC end drops its obsolete
                    // trigger reference (the trigger's own value is a
                    // cache — keep it, drop the formula).
                    if let Some(t) = &e.trigger_name {
                        let prev_v = e
                            .prev_trigger
                            .as_ref()
                            .and_then(|c| c.v.clone())
                            .unwrap_or_else(|| "2".to_string());
                        conn.sheet.set_cell(
                            t,
                            vsdx::model::Cell {
                                v: Some(prev_v),
                                ..vsdx::model::Cell::default()
                            },
                        );
                    }
                }
            }
        }
        self.previous_endpoints = edits;
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let Some(prev) = self.previous.take() else {
            return Ok(());
        };
        let page = doc
            .pages
            .iter_mut()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        // The endpoint cells first — they live on connectors, not the
        // swapped shape.
        while let Some(e) = self.previous_endpoints.pop() {
            if let Some(conn) = vsdx::model::find_shape_by_id_mut(&mut page.shapes, e.connector) {
                restore_local_cell(&mut conn.sheet, &e.x_name, e.prev_x);
                restore_local_cell(&mut conn.sheet, &e.y_name, e.prev_y);
                if let Some(t) = &e.trigger_name {
                    restore_local_cell(&mut conn.sheet, t, e.prev_trigger.clone());
                }
            }
        }
        if let Some(sh) = vsdx::model::find_shape_by_id_mut(&mut page.shapes, self.shape) {
            *sh = prev;
        }
        // The exact `<Connects>` element — attrs, bytes, position.
        page.contents_raw.retain(|r| r.name != "Connects");
        if let Some((pos, el)) = self.previous_connects_raw.take() {
            let pos = pos.min(page.contents_raw.len());
            page.contents_raw.insert(pos, el);
        }
        Ok(())
    }
}

/// Place a new instance of a master onto a page at a pin position
/// (inches). Geometry/format inherit from the master, exactly like a
/// Visio drag-from-stencil drop. Lives in dc-core (not dc-ui) since
/// #84: it mutates the model like every other command here.
pub struct AddMasterInstance {
    pub page: i64,
    pub master: i64,
    pub pin: (f64, f64),
    id: Option<i64>,
}

impl AddMasterInstance {
    pub fn new(page: i64, master: i64, pin: (f64, f64)) -> AddMasterInstance {
        AddMasterInstance {
            page,
            master,
            pin,
            id: None,
        }
    }
}

impl crate::Command for AddMasterInstance {
    fn touched(&self, _doc: &Document) -> crate::TouchList {
        // A fresh top-level instance (#93): membership only — its
        // layer renders on demand.
        match self.id {
            Some(id) => crate::TouchList {
                pages: vec![],
                shapes: vec![crate::Touched {
                    page: self.page,
                    shape: id,
                    touch: crate::Touch::Membership,
                    sub: None,
                }],
            },
            None => crate::TouchList::page(self.page),
        }
    }

    fn label(&self) -> String {
        format!(
            "add master {} instance at ({:.3}, {:.3})",
            self.master, self.pin.0, self.pin.1
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let id = next_shape_id(doc, self.page);
        self.id = Some(id);
        let mut sheet = vsdx::model::Sheet::default();
        sheet.set_cell("PinX", Cell::value(format!("{:.6}", self.pin.0)));
        sheet.set_cell("PinY", Cell::value(format!("{:.6}", self.pin.1)));
        // A 1D master (line/connector: root shape carries Begin/End
        // cells) gets XForm1D snapshots on the instance — a horizontal
        // 1-inch line centered on the drop point — plus the derived
        // XForm literals the renderer reads, exactly like Visio's
        // instancing caches (GitHub #59).
        let one_d = doc.master(self.master).is_some_and(|m| {
            m.shapes
                .iter()
                .any(|s| s.sheet.cell("BeginX").is_some() && s.sheet.cell("EndX").is_some())
        });
        if one_d {
            let (bx, ex) = (self.pin.0 - 0.5, self.pin.0 + 0.5);
            let by = self.pin.1;
            let (w, h) = (ex - bx, 0.0f64);
            // The derived XForm cells are INSTANCING CACHES, not
            // masks (#248): a cell the master derives by FORMULA
            // (the chord SQRT/ATAN2 frames, the Width*0.5 loc pins,
            // GUARD bands) lands as an `F="Inh"` cache — the value
            // this pose evaluates to, the formula still the
            // master's. A literal `f=None` snapshot masked every
            // master formula from the drop onward: reroutes refused
            // glue on locked masters (the plan wrote a literal over
            // a master-owned dim) and chord frames rendered flat
            // (Height/Angle frozen at the drop pose). A cell the
            // master owns as a LITERAL is not written at all —
            // plain inheritance, exactly like Visio's save.
            let src = doc.master(self.master).and_then(|m| m.shapes.first());
            let master_f = |n: &str| -> Option<String> {
                src.and_then(|r| r.sheet.cell(n).and_then(|c| c.f.clone()))
                    .filter(|f| f != "Inh" && f != "No Formula")
            };
            let master_v = |n: &str| -> Option<f64> {
                src.and_then(|r| r.sheet.cell(n).and_then(|c| c.numeric()))
            };
            // Width/Height track the endpoints when their master
            // formulas reference them; otherwise (a chord master's
            // band Height, a controls-driven value) the master's
            // own cached value IS the instance's.
            let tracks = |f: &Option<String>| {
                f.as_deref()
                    .map(|f| {
                        let u = f.to_uppercase();
                        ["BEGINX", "ENDX", "BEGINY", "ENDY"]
                            .iter()
                            .any(|k| u.contains(k))
                    })
                    .unwrap_or(false)
            };
            let wf = master_f("Width");
            let hf = master_f("Height");
            // Width always spans the drop (Begin/End own it); the
            // tracks() test only decides Height's value.
            let width_v = w;
            let height_v = if tracks(&hf) {
                h
            } else {
                master_v("Height").unwrap_or(h)
            };
            // LocPinX derives from the width the instance will RESOLVE
            // to after this pose (#218 review): a master that owns
            // Width as a literal INHERITS it (the Box callout's zero
            // band — the write skips, the cache must not carry the
            // drop span under its Width*0.5 formula). Master formula
            // or master-less: the written/local width.
            let width_res = if src.and_then(|r| r.sheet.cell("Width")).is_some()
                && master_f("Width").is_none()
            {
                master_v("Width").unwrap_or(w)
            } else {
                w
            };
            let locpinx_v = width_res / 2.0;
            let locpiny_v = height_v / 2.0;
            // The three-way instancing write (#248, #218 review):
            // master FORMULA → an F="Inh" cache of this pose's value
            // (never a copy of the formula text — that would mask the
            // master's own); master LITERAL → nothing local, plain
            // inheritance; master lacks the cell → the instance owns
            // it as a local value.
            // The endpoints are the instance's own (glue owns them)
            // — written before the cache closure takes the sheet
            // borrow.
            for (n, v) in [("BeginX", bx), ("BeginY", by), ("EndX", ex), ("EndY", by)] {
                sheet.set_cell(n, Cell::value(format!("{v:.6}")));
            }
            let mut cache = |n: &str, v: f64| {
                let owned = src.and_then(|r| r.sheet.cell(n)).is_some();
                match (owned, master_f(n).is_some()) {
                    (true, true) => sheet.set_cell(
                        n,
                        Cell {
                            v: Some(format!("{v:.6}")),
                            f: Some("Inh".into()),
                            ..Cell::default()
                        },
                    ),
                    // A master literal stays the master's (#226: a
                    // local snapshot over the Line master's Height=0
                    // corrupted the first endpoint drag).
                    (true, false) => {}
                    (false, _) => {
                        sheet.set_cell(n, Cell::value(format!("{v:.6}")));
                    }
                }
            };
            let _ = (wf, hf);
            cache("Width", width_v);
            cache("Height", height_v);
            cache("LocPinX", locpinx_v);
            cache("LocPinY", locpiny_v);
            cache("Angle", 0.0);
        }
        let shape = Shape {
            id,
            type_: Some("Shape".to_string()),
            master: Some(self.master),
            line_style: Some(0),
            fill_style: Some(0),
            text_style: Some(0),
            attrs: vec![
                ("ID".to_string(), id.to_string()),
                ("Type".to_string(), "Shape".to_string()),
                ("Master".to_string(), self.master.to_string()),
                ("LineStyle".to_string(), "0".to_string()),
                ("FillStyle".to_string(), "0".to_string()),
                ("TextStyle".to_string(), "0".to_string()),
            ],
            sheet,
            ..Shape::default()
        };
        let page = doc
            .pages
            .iter_mut()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        page.shapes.push(shape);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let Some(id) = self.id else { return Ok(()) };
        let page = doc
            .pages
            .iter_mut()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        if let Some(pos) = page.shapes.iter().position(|s| s.id == id) {
            page.shapes.remove(pos);
        }
        Ok(())
    }
}

/// Remove one row from a sheet section (GitHub #28: deleting a
/// Hyperlink row). Undo reinserts it at its original position.
#[derive(Debug, Clone)]
pub struct RemoveSectionRow {
    pub scope: Scope,
    pub section: String,
    pub section_ix: i64,
    pub row: RowSel,
    removed: Option<(vsdx::model::Row, usize)>,
}

impl RemoveSectionRow {
    pub fn new(
        scope: Scope,
        section: impl Into<String>,
        section_ix: i64,
        row: RowSel,
    ) -> RemoveSectionRow {
        RemoveSectionRow {
            scope,
            section: section.into(),
            section_ix,
            row,
            removed: None,
        }
    }
}

impl crate::Command for RemoveSectionRow {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                }
            }
            Scope::PageSheet { page } => crate::TouchList::page(*page),
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!(
            "remove {} row {:?} on {}",
            self.section, self.row, self.scope
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            })
            .ok_or_else(|| {
                anyhow::anyhow!("section {}:{} not found", self.section, self.section_ix)
            })?;
        let ri = row_index(&sec.rows, &self.row)
            .with_context(|| format!("row {:?} not found", self.row))?;
        self.removed = Some((sec.rows.remove(ri), ri));
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let (row, pos) = self
            .removed
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let s = sheet_mut(doc, &self.scope)?;
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            })
            .ok_or_else(|| anyhow::anyhow!("section vanished before undo"))?;
        let at = pos.min(sec.rows.len());
        sec.rows.insert(at, row);
        Ok(())
    }
}

/// Replace ALL rows of one sheet section in one undoable step (the
/// #303 connector work: growing a rerouted connector's Geometry to
/// the full route — Visio adds the row rather than bending the last
/// one into a diagonal — and rewriting a connector's rows with hops
/// at the current crossings, or straightening stale ones; both change
/// the row COUNT, so per-cell writes cannot express them). Undo
/// restores the previous row vector as a whole.
#[derive(Debug, Clone)]
pub struct SetSectionRows {
    pub scope: Scope,
    pub section: String,
    pub section_ix: i64,
    pub rows: Vec<vsdx::model::Row>,
    previous: Option<Vec<vsdx::model::Row>>,
}

impl SetSectionRows {
    pub fn new(
        scope: Scope,
        section: impl Into<String>,
        section_ix: i64,
        rows: Vec<vsdx::model::Row>,
    ) -> SetSectionRows {
        SetSectionRows {
            scope,
            section: section.into(),
            section_ix,
            rows,
            previous: None,
        }
    }
}

impl crate::Command for SetSectionRows {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                }
            }
            Scope::PageSheet { page } => crate::TouchList::page(*page),
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!(
            "set {} rows ({} rows) on {}",
            self.section,
            self.rows.len(),
            self.scope
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            })
            .ok_or_else(|| {
                anyhow::anyhow!("section {}:{} not found", self.section, self.section_ix)
            })?;
        // Keep the FIRST pre-state until undo succeeds (CodeRabbit on
        // the #303 batch): a re-apply must not overwrite the snapshot
        // undo restores — the original rows, not the intermediate
        // ones. A redo after undo re-captures the restored set.
        if self.previous.is_none() {
            self.previous = Some(std::mem::replace(&mut sec.rows, self.rows.clone()));
        } else {
            sec.rows = self.rows.clone();
        }
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        // Resolve the target FIRST and consume the snapshot only once
        // it exists (review on the #303 batch): a failed undo that
        // changed nothing must keep `previous` — a holder that retries
        // after the section is restored still gets the original rows,
        // where `take()` before resolution burned the pre-state and
        // the retry hit "not yet applied".
        let s = sheet_mut(doc, &self.scope)?;
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            })
            .ok_or_else(|| anyhow::anyhow!("section vanished before undo"))?;
        let prev = self
            .previous
            .take()
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        sec.rows = prev;
        Ok(())
    }
}

/// Change one section row's TYPE (`Row.t`), keeping its cells —
/// #108's curved routing turns a route's `LineTo` row into a
/// `CubicBezTo` (and back). Undo restores the prior type.
#[derive(Debug, Clone)]
pub struct SetSectionRowType {
    pub scope: Scope,
    pub section: String,
    pub section_ix: i64,
    pub row: RowSel,
    pub t: Option<String>,
    old: Option<Option<String>>,
}

impl SetSectionRowType {
    pub fn new(
        scope: Scope,
        section: impl Into<String>,
        section_ix: i64,
        row: RowSel,
        t: Option<String>,
    ) -> SetSectionRowType {
        SetSectionRowType {
            scope,
            section: section.into(),
            section_ix,
            row,
            t,
            old: None,
        }
    }
}

impl crate::Command for SetSectionRowType {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match &self.scope {
            Scope::Shape { page, shape } => {
                match crate::scope::top_level_ancestor(doc, *page, *shape) {
                    Some(root) => crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: *page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: sub_shape(root, *shape),
                        }],
                    },
                    None => crate::TouchList::page(*page),
                }
            }
            Scope::PageSheet { page } => crate::TouchList::page(*page),
            _ => crate::TouchList::all_pages(doc),
        }
    }

    fn label(&self) -> String {
        format!(
            "set {} row {:?} type to {:?} on {}",
            self.section, self.row, self.t, self.scope
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let s = sheet_mut(doc, &self.scope)?;
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            })
            .ok_or_else(|| {
                anyhow::anyhow!("section {}:{} not found", self.section, self.section_ix)
            })?;
        let ri = row_index(&sec.rows, &self.row)
            .with_context(|| format!("row {:?} not found", self.row))?;
        self.old = Some(sec.rows[ri].t.clone());
        sec.rows[ri].t = self.t.clone();
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let old = self
            .old
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let s = sheet_mut(doc, &self.scope)?;
        let sec = s
            .children
            .iter_mut()
            .find_map(|c| match c {
                vsdx::model::SheetChild::Section(sec)
                    if sec.name == self.section && sec.ix == self.section_ix =>
                {
                    Some(sec)
                }
                _ => None,
            })
            .ok_or_else(|| anyhow::anyhow!("section vanished before undo"))?;
        let ri = row_index(&sec.rows, &self.row)
            .with_context(|| format!("row {:?} vanished before undo", self.row))?;
        sec.rows[ri].t = old;
        Ok(())
    }
}

/// Remove a shape (any depth), storing it with its position for undo.
#[derive(Debug, Clone)]
pub struct RemoveShape {
    pub page: i64,
    pub shape: i64,
    removed: Option<(Shape, Vec<usize>)>, // (shape, index path)
}

impl RemoveShape {
    pub fn new(page: i64, shape: i64) -> RemoveShape {
        RemoveShape {
            page,
            shape,
            removed: None,
        }
    }
}

impl crate::Command for RemoveShape {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        // `removed`'s index path says where the shape lived. shape_path
        // numbers EVERY level (its doc: "the last element is the
        // shape's slot"), so a top-level shape is path.len() == 1 and a
        // nested one is longer. A len-1 path used to fall into the
        // nested walk below, which read page.shapes[path[0]] AFTER the
        // removal — the slot now holds the successor — so a top-level
        // removal touched an unrelated sibling's Ink and never emitted
        // the removed shape's own Membership.
        let path = self
            .removed
            .as_ref()
            .map(|(_, p)| p.clone())
            .unwrap_or_default();
        if path.len() == 1 {
            return crate::TouchList {
                pages: vec![],
                shapes: vec![crate::Touched {
                    page: self.page,
                    shape: self.shape,
                    touch: crate::Touch::Membership,
                    sub: None,
                }],
            };
        }
        // Empty path: nothing captured yet (touched before apply).
        // Name a NESTED target so the layer store can harvest its
        // pre-edit bounds — the removal's damage half (#236). The
        // store pairs those bounds with the post-apply absence and
        // patches just the removed shape's old region. Top-level
        // targets stay conservative (page).
        if path.is_empty() {
            if let Some(root) = crate::scope::top_level_ancestor(doc, self.page, self.shape) {
                if root != self.shape {
                    return crate::TouchList {
                        pages: vec![],
                        shapes: vec![crate::Touched {
                            page: self.page,
                            shape: root,
                            touch: crate::Touch::Ink,
                            sub: Some(self.shape),
                        }],
                    };
                }
            }
            return crate::TouchList::page(self.page);
        }
        // Post-apply the shape is gone; walk to its former container
        // to confirm the path resolves, then roll up to the top-level
        // root at path[0]. The sub names the REMOVED shape: its post
        // bounds resolve to absent, and the store patches the old
        // ink's region (#236).
        if let Some(page) = doc.pages.iter().find(|p| p.id == self.page) {
            let mut node = page.shapes.get(path[0]);
            for ix in path.iter().take(path.len().saturating_sub(1)).skip(1) {
                node = node.and_then(|n| n.sub_shapes.get(*ix));
            }
            if node.is_some() {
                return crate::TouchList {
                    pages: vec![],
                    shapes: vec![crate::Touched {
                        page: self.page,
                        shape: path_root(page, &path),
                        touch: crate::Touch::Ink,
                        sub: Some(self.shape),
                    }],
                };
            }
        }
        crate::TouchList::page(self.page)
    }

    fn label(&self) -> String {
        format!("remove shape {} from page:{}", self.shape, self.page)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let shapes = &mut doc.pages[pi].shapes;
        let mut path = Vec::new();
        if !shape_path(shapes, self.shape, &mut path) {
            bail!("shape {} not found on page {}", self.shape, self.page);
        }
        let taken = take_shape(shapes, self.shape).expect("path found");
        self.removed = Some((taken, path));
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let (shape, path) = self
            .removed
            .clone()
            .ok_or_else(|| anyhow::anyhow!("nothing to undo"))?;
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let (last, container) = path
            .split_last()
            .ok_or_else(|| anyhow::anyhow!("corrupt undo path"))?;
        let mut cur: &mut Vec<Shape> = &mut doc.pages[pi].shapes;
        for i in container {
            cur = &mut cur[*i].sub_shapes;
        }
        let at = (*last).min(cur.len());
        cur.insert(at, shape);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Duplicate / z-order commands
// ---------------------------------------------------------------------------

/// Duplicate a top-level shape on a page: a deep clone with a fresh ID,
/// offset by `offset` inches (Visio nudges duplicates right and down).
/// The clone lands at the end of the shape list (top of the z-order).
#[derive(Debug, Clone)]
pub struct DuplicateShape {
    pub page: i64,
    pub shape: i64,
    pub offset: (f64, f64),
    clone: Option<Shape>,
}

impl DuplicateShape {
    pub fn new(page: i64, shape: i64, offset: (f64, f64)) -> DuplicateShape {
        DuplicateShape {
            page,
            shape,
            offset,
            clone: None,
        }
    }
}

impl crate::Command for DuplicateShape {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match crate::scope::top_level_ancestor(doc, self.page, self.shape) {
            // Top-level original ⇒ top-level clone: new membership.
            Some(root) if root == self.shape => crate::TouchList {
                pages: vec![],
                shapes: vec![crate::Touched {
                    page: self.page,
                    shape: self.clone.as_ref().map(|c| c.id).unwrap_or(self.shape),
                    touch: crate::Touch::Membership,
                    sub: None,
                }],
            },
            // Duplicating a nested member: apply pushes the clone
            // TOP-LEVEL (page.shapes), so the containing group's ink
            // never changes — the truthful touch is the clone's new
            // membership, not Ink on the group (#236; the old
            // sub-less Ink forced a pointless full re-render of the
            // group's layer). Pre-apply (no clone yet) stays
            // conservative.
            Some(_) => self
                .clone
                .as_ref()
                .map(|c| crate::TouchList {
                    pages: vec![],
                    shapes: vec![crate::Touched {
                        page: self.page,
                        shape: c.id,
                        touch: crate::Touch::Membership,
                        sub: None,
                    }],
                })
                .unwrap_or_else(|| crate::TouchList::page(self.page)),
            None => crate::TouchList::page(self.page),
        }
    }

    fn label(&self) -> String {
        format!("duplicate shape {} on page:{}", self.shape, self.page)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let new_id = next_shape_id(doc, self.page);
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let mut path = Vec::new();
        if !shape_path(&doc.pages[pi].shapes, self.shape, &mut path) {
            bail!("shape {} not found on page {}", self.shape, self.page);
        }
        // #637 review: enforce the no-source sentinel's "never
        // resolves" claim BEFORE any mutation — see
        // `check_no_master_source_collision`.
        {
            let shapes = &doc.pages[pi].shapes;
            let mut chain: Vec<&Shape> = Vec::new();
            let mut cur: &[Shape] = shapes;
            for idx in &path[..path.len() - 1] {
                chain.push(&cur[*idx]);
                cur = &cur[*idx].sub_shapes;
            }
            if let Some(last) = path.last() {
                let source: &Shape = &cur[*last];
                chain.push(source);
                check_no_master_source_collision(doc, &source.sub_shapes, &chain)?;
            }
        }
        let src = take_shape(&mut doc.pages[pi].shapes, self.shape)
            .ok_or_else(|| anyhow::anyhow!("shape {} vanished", self.shape))?;
        let mut copy = src.clone();
        let old_root = copy.id;
        // The serialized attribute list is what the writer emits when
        // non-empty — keep the root's `ID` in step with the parsed
        // field, or a saved clone would carry the OLD root ID while
        // everything inside names the fresh one. The root's fresh ID
        // lands AFTER the #637 pins and the #642 materialization (the
        // descendants keep their original IDs until the renumbering
        // below): both probe master sources by ID, and the root is
        // one of the probed shapes.
        // #637 review: pin each bare member's resolved master child
        // BEFORE renumbering — a sub-shape without `MasterShape` finds
        // its master source by its own ID, which the fresh IDs would
        // break (losing inherited cells, or silently inheriting an
        // unrelated master child). Runs while the clone's IDs still
        // equal the source's.
        pin_bare_master_sources(doc, &mut copy);
        // #642: a subtree duplicated out from under master-backed
        // ancestors loses their lookup context at the top-level push —
        // the #637 pins record each bare shape's resolved source, but
        // `instance_source` needs a master-bearing ANCESTOR to consult
        // them, and the clone has none. Materialize instead: resolve
        // every bare shape's inheritance through the ORIGINAL chain
        // and write it on as local content, so the copy renders
        // identically everywhere. Runs BEFORE the renumbering (the
        // resolution is ID-keyed on the still-original IDs) and while
        // `copy` is still a local — the ancestors borrow the page,
        // the mutations hit only the clone.
        materialize_lost_master_context(doc, pi, &path, &mut copy);
        copy.id = new_id;
        sync_shape_attr(&mut copy.attrs, "ID", &new_id.to_string());
        // #637: the deep clone kept the source's descendant IDs — two
        // live trees would share them, and every ID-based lookup
        // (`find_shape_by_id` returns the FIRST match) would resolve
        // the copy's members into the original. Renumber the whole
        // subtree (fresh IDs from `new_id + 1`, above every ID on the
        // page), then rewrite the clone's formulas so its internal
        // wiring follows the copy: `Sheet.<old>!` references to shapes
        // INSIDE the subtree name the fresh IDs, references to shapes
        // OUTSIDE keep pointing at the originals (the duplicate stays
        // glued where the original was glued).
        let mut map: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
        map.insert(old_root, new_id);
        let mut next = new_id + 1;
        assign_fresh_ids(&mut copy.sub_shapes, &mut map, &mut next);
        remap_sheet_refs(&mut copy.sheet, &map);
        remap_tree_sheet_refs(&mut copy.sub_shapes, &map);
        // Offset the pin; strip the instance name suffix so the copy reads
        // as a fresh instance (NameU stays, Visio appends .N itself).
        for (name, dv) in [("PinX", self.offset.0), ("PinY", self.offset.1)] {
            let v = copy
                .sheet
                .cell(name)
                .and_then(|c| c.numeric())
                .unwrap_or(0.0)
                + dv;
            copy.sheet.set_cell(name, Cell::value(format!("{v}")));
        }
        // Restore the source first, then push the copy (top of z-order).
        let (last, container) = path
            .split_last()
            .ok_or_else(|| anyhow::anyhow!("corrupt path"))?;
        let page = &mut doc.pages[pi];
        let mut cur: &mut Vec<Shape> = &mut page.shapes;
        for i in container {
            cur = &mut cur[*i].sub_shapes;
        }
        cur.insert((*last).min(cur.len()), src);
        page.shapes.push(copy.clone());
        self.clone = Some(copy);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let Some(clone) = self.clone.as_ref() else {
            bail!("nothing to undo");
        };
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let page = &mut doc.pages[pi];
        let removed = take_shape(&mut page.shapes, clone.id);
        if removed.is_none() {
            bail!("duplicate shape {} vanished", clone.id);
        }
        Ok(())
    }
}

/// #637: stamp fresh IDs (depth-first, document order) on every
/// descendant of a cloned subtree, recording `old → new` in `map`.
/// Callers hand out IDs from a counter that starts above every ID on
/// the page, so the fresh set cannot collide with anything live. The
/// serialized `ID` attribute rides along — the writer emits the
/// original attribute list verbatim whenever it is non-empty, so a
/// parsed clone that skipped this would SAVE the old descendant IDs
/// and collide with the original on reopen.
fn assign_fresh_ids(
    shapes: &mut [Shape],
    map: &mut std::collections::HashMap<i64, i64>,
    next: &mut i64,
) {
    for s in shapes {
        map.insert(s.id, *next);
        s.id = *next;
        sync_shape_attr(&mut s.attrs, "ID", &s.id.to_string());
        *next += 1;
        assign_fresh_ids(&mut s.sub_shapes, map, next);
    }
}

/// Keep one shape attribute in `attrs` in step with its parsed field.
/// The writer emits a non-empty attribute list verbatim, so two rules
/// apply: an EXISTING entry is updated in place, and a MISSING entry
/// is appended only when the list is already non-empty (a parsed bare
/// member has no `MasterShape` attribute — without the append the pin
/// would be lost on save). An EMPTY list stays empty: appending would
/// flip it non-empty and drop every field the writer otherwise
/// synthesizes from the parsed fields (`Type`, `Master`, `NameU`, …
/// — including the very attribute being set).
fn sync_shape_attr(attrs: &mut Attrs, name: &str, value: &str) {
    if let Some(slot) = attrs.iter_mut().find(|(k, _)| k == name) {
        slot.1 = value.to_string();
    } else if !attrs.is_empty() {
        attrs.push((name.to_string(), value.to_string()));
    }
}

/// #637 review: pin each bare member's master resolution BEFORE the
/// renumbering changes the ID-keyed lookup. A sub-shape without
/// `MasterShape` finds its master source by its own ID (NameU-base
/// fallback); the fresh IDs would break a match — losing inherited
/// cells — or CREATE one, silently inheriting an UNRELATED master
/// child when a fresh ID happens to collide with a master source.
/// Members whose lookup resolves get the resolved source recorded as
/// `MasterShape`; members under a master-backed group whose lookup
/// resolves to NOTHING get [`NO_MASTER_SOURCE`], the explicit none
/// (no master child ever carries that ID, so the fresh IDs can never
/// bind them). Members that already carry `MasterShape` (their lookup
/// never used their own ID) and groups outside any master stay as
/// they are. `copy`'s IDs still equal the source's at call time.
fn pin_bare_master_sources(doc: &Document, copy: &mut Shape) {
    let mut pins: Vec<(Vec<usize>, i64)> = Vec::new();
    let root: &Shape = copy;
    collect_bare_pins(doc, &copy.sub_shapes, &[root], &[], &mut pins);
    for (path, msid) in pins {
        apply_master_pin(&mut copy.sub_shapes, &path, msid);
    }
}

/// The explicit "no master source" pin for a bare member of a
/// master-backed group whose lookup resolved to nothing: no master
/// child ever carries this ID, so the renumbered member can never
/// silently bind an unrelated master child by its fresh ID. The value
/// is the top of the schema's `MasterShape` domain (`xsd:unsignedInt`)
/// — a serialized pin stays format-valid while remaining unresolvable.
const NO_MASTER_SOURCE: i64 = u32::MAX as i64;

/// Enforce the sentinel's "never resolves" claim before a duplicate
/// mutates anything: if a master a bare member of `subtree` would pin
/// against really carries a child with the sentinel ID, the pin would
/// silently bind it — refuse the duplicate instead. No real file has
/// such an ID (master IDs are sequential and tiny), but the claim is
/// enforced, not assumed.
fn check_no_master_source_collision(
    doc: &Document,
    subtree: &[Shape],
    ancestors: &[&Shape],
) -> Result<()> {
    for s in subtree {
        if s.master_shape.is_none() && s.master.is_none() {
            if let Some(a) = ancestors.iter().rev().find(|a| a.master.is_some()) {
                if doc.instance_source(s, ancestors).is_none() {
                    let m = doc.master(a.master.unwrap_or(0));
                    if m.is_some_and(|m| {
                        vsdx::model::find_shape_by_id(&m.shapes, NO_MASTER_SOURCE).is_some()
                    }) {
                        bail!(
                            "cannot duplicate: master {} carries a shape with the reserved \
                             no-source ID {NO_MASTER_SOURCE}",
                            a.master.unwrap_or(0)
                        );
                    }
                }
            }
        }
        let mut chain: Vec<&Shape> = ancestors.to_vec();
        chain.push(s);
        check_no_master_source_collision(doc, &s.sub_shapes, &chain)?;
    }
    Ok(())
}

/// Walk a cloned subtree immutably, recording `(index path, master
/// child ID — or [`NO_MASTER_SOURCE`])` for every bare member.
fn collect_bare_pins(
    doc: &Document,
    shapes: &[Shape],
    ancestors: &[&Shape],
    prefix: &[usize],
    out: &mut Vec<(Vec<usize>, i64)>,
) {
    for (i, s) in shapes.iter().enumerate() {
        if s.master_shape.is_none() && s.master.is_none() {
            let source = match doc.instance_source(s, ancestors) {
                Some(src) => Some(src.id),
                // Only master-BACKED groups need the none-pin; a plain
                // group has no master to collide with.
                None if ancestors.iter().any(|a| a.master.is_some()) => Some(NO_MASTER_SOURCE),
                None => None,
            };
            if let Some(id) = source {
                let mut path = prefix.to_vec();
                path.push(i);
                out.push((path, id));
            }
        }
        let mut chain: Vec<&Shape> = ancestors.to_vec();
        chain.push(s);
        let mut path = prefix.to_vec();
        path.push(i);
        collect_bare_pins(doc, &s.sub_shapes, &chain, &path, out);
    }
}

/// Set `MasterShape` (field and serialized attribute) on the shape at
/// `path` in a cloned subtree.
fn apply_master_pin(shapes: &mut [Shape], path: &[usize], msid: i64) {
    let s = &mut shapes[path[0]];
    if path.len() == 1 {
        s.master_shape = Some(msid);
        sync_shape_attr(&mut s.attrs, "MasterShape", &msid.to_string());
    } else {
        apply_master_pin(&mut s.sub_shapes, &path[1..], msid);
    }
}

/// #642: write onto every bare shape of the cloned subtree the
/// inheritance it would lose with its master-backed ancestors. A shape
/// that instantiates a master resolves itself (`instance_source`
/// ignores ancestors for it) and a shape whose nearest master-bearing
/// ancestor is INSIDE the subtree moves along with that ancestor —
/// both keep resolving after the #236 top-level push, and neither is
/// materialized. Only the shapes whose nearest master-bearing ancestor
/// sits ABOVE the subtree lose their lookup context at the push; for
/// them the resolved source is materialized as local content
/// (`Document::materialize_inheritance`). Paths are relative to the
/// subtree root (the root itself is `[]`), and the plan walks the
/// CLONE whose fields still equal the source's — pre-renumber, so the
/// ID-keyed lookup answers what the original answered.
fn materialize_lost_master_context(doc: &Document, pi: usize, path: &[usize], copy: &mut Shape) {
    // The ancestors above the subtree — the context the push removes.
    // Built from the page AFTER the take: the walk crosses ancestor
    // indexes only, which removing the subtree does not disturb.
    let outside: Vec<&Shape> = {
        let mut chain = Vec::new();
        let mut cur: &[Shape] = &doc.pages[pi].shapes;
        for idx in &path[..path.len().saturating_sub(1)] {
            chain.push(&cur[*idx]);
            cur = &cur[*idx].sub_shapes;
        }
        chain
    };
    if outside.iter().all(|a| a.master.is_none()) {
        // No master-bearing ancestors above the subtree: the pins (if
        // any were made) ride the ordinary #637 path and nothing is
        // lost with the push.
        return;
    }
    let mut plans: Vec<Vec<usize>> = Vec::new();
    {
        // The clone root opens the INSIDE chain: a bare child under a
        // master-backed root keeps live inheritance through it after
        // the push, and must not be materialized from an outside
        // master (#642 review).
        let root: &Shape = &*copy;
        plan_lost_context(&copy.sub_shapes, &[], &outside, &[root], &mut plans);
    }
    if copy.master.is_none() && outside.iter().any(|a| a.master.is_some()) {
        // The subtree root itself is bare: its own inheritance ran
        // through the lost ancestors too.
        plans.push(Vec::new());
    }
    for p in plans {
        let source = if p.is_empty() {
            doc.instance_source(&*copy, &outside)
        } else {
            doc.instance_source(shape_at(&copy.sub_shapes, &p), &outside)
        };
        let Some(source) = source else {
            // A lookup that resolved to nothing before the duplicate
            // (the #637 sentinel case) has nothing to materialize.
            continue;
        };
        // Snapshot the source: `instance_source`'s returned reference
        // unifies its lifetime with the probed shape (`copy`), and the
        // materialization below mutates the clone. Master children are
        // small sheets — the clone is trivial.
        let source = source.clone();
        let target: &mut Shape = if p.is_empty() {
            &mut *copy
        } else {
            shape_at_mut(&mut copy.sub_shapes, &p)
        };
        // The landing page decides the themed arm: a resolving page
        // theme makes a local themed cache a value before the master
        // step runs; theme-less, the master step won it.
        doc.materialize_inheritance(target, &source, &doc.pages[pi]);
    }
}

/// Collect the subtree-relative paths of every bare shape whose
/// nearest master-bearing ancestor lies in `outside` (above the
/// subtree). `inside` carries the ancestors within the subtree so far.
fn plan_lost_context(
    shapes: &[Shape],
    prefix: &[usize],
    outside: &[&Shape],
    inside: &[&Shape],
    out: &mut Vec<Vec<usize>>,
) {
    for (i, s) in shapes.iter().enumerate() {
        let mut path = prefix.to_vec();
        path.push(i);
        if s.master.is_none() {
            let full: Vec<&Shape> = outside.iter().chain(inside.iter()).copied().collect();
            if let Some(idx) = full.iter().rposition(|a| a.master.is_some()) {
                if idx < outside.len() {
                    out.push(path.clone());
                }
            }
        }
        let mut deeper = inside.to_vec();
        deeper.push(s);
        plan_lost_context(&s.sub_shapes, &path, outside, &deeper, out);
    }
}

/// The shape at a subtree-relative index path (non-empty; the root is
/// handled by the caller).
fn shape_at<'a>(shapes: &'a [Shape], path: &[usize]) -> &'a Shape {
    let mut cur = &shapes[path[0]];
    for idx in &path[1..] {
        cur = &cur.sub_shapes[*idx];
    }
    cur
}

fn shape_at_mut<'a>(shapes: &'a mut [Shape], path: &[usize]) -> &'a mut Shape {
    let mut cur = &mut shapes[path[0]];
    for idx in &path[1..] {
        cur = &mut cur.sub_shapes[*idx];
    }
    cur
}

/// Rewrite `Sheet.<old>!` → `Sheet.<new>!` in EVERY formula of one
/// sheet — top-level cells and every section row — for old IDs in
/// `map`. Only formulas carry live sheet references: the corpus audit
/// (685 shipped packages + the committed drawings; 528 carry
/// references, 428k+ occurrences) found every one in a cell `F` —
/// glue (`BeginX`/`EndX`/`BegTrigger`/…), theme and guard formulas
/// alike — never in a `V`, and `RefBy` only ever names pages. The
/// match is case-insensitive (real files write `sheet.7!` inside
/// quoted arguments) and re-emits the canonical `Sheet.<new>!` form.
/// The lossless attribute list is kept in lockstep with `f`: the
/// writer emits the attribute list verbatim whenever it is non-empty.
///
/// Two scope rules keep the rewrite faithful (both corpus-verified):
/// cross-page/master-QUALIFIED references (`Pages[X]!Sheet.N!`) are
/// left alone — their ID resolves on the NAMED page's namespace,
/// never on this subtree's (zero occurrences in the corpus, but the
/// documented syntax allows them); quoted strings are rewritten only
/// under a live-target context — the innermost enclosing function is
/// `SETF` or `GETREF`. The corpus's 122 quoted occurrences are all
/// exactly that (SETF targets and formulas-to-install, GETREF
/// references); anything else is display text — the Fields dialog's
/// custom-formula literal writes plain strings a user sees, and a
/// label must not move with the renumber. The one corpus form this
/// leaves is the deferred-trigger idiom `IF("sheet.7!user.error",2,0)`
/// (its target is glue outside any cloned subtree; under-rewriting
/// degrades to the resolvable original, never to a dangling ID).
fn remap_sheet_refs(sheet: &mut vsdx::model::Sheet, map: &std::collections::HashMap<i64, i64>) {
    let fix = |c: &mut Cell| {
        if let Some(f) = &mut c.f {
            if let Some(nf) = remap_formula(f, map) {
                *f = nf;
            }
        }
        for (k, v) in &mut c.attrs {
            if k == "F" {
                if let Some(nv) = remap_formula(v, map) {
                    *v = nv;
                }
            }
        }
    };
    for child in &mut sheet.children {
        match child {
            vsdx::model::SheetChild::Cell(_, c) => fix(c),
            vsdx::model::SheetChild::Section(sec) => {
                // Section-level cells (e.g. Geometry `NoShow` flags)
                // carry formulas of their own, beside the rows'.
                for (_, c) in &mut sec.cells {
                    fix(c);
                }
                for row in &mut sec.rows {
                    for (_, c) in &mut row.cells {
                        fix(c);
                    }
                }
            }
            vsdx::model::SheetChild::Raw(_) => {}
        }
    }
}

/// Whether `b` is an identifier character: a ShapeSheet name may
/// carry letters, digits, underscores and dots, so a reference token
/// must not start right after one.
fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.'
}

/// Whether `b` ends with a `]!` qualifier (ignoring spaces) — the
/// `Pages[name]!` / `Masters[name]!` cross-scope prefix of a sheet
/// reference. Such references resolve their ID on the named page's
/// namespace, which a same-page subtree renumber must not touch.
fn ends_with_qualifier(b: &[u8]) -> bool {
    let mut i = b.len();
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i == 0 || b[i - 1] != b'!' {
        return false;
    }
    i -= 1;
    while i > 0 && b[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i > 0 && b[i - 1] == b']'
}

/// [`remap_sheet_refs`] over a whole cloned subtree (depth-first).
fn remap_tree_sheet_refs(shapes: &mut [Shape], map: &std::collections::HashMap<i64, i64>) {
    for s in shapes {
        remap_sheet_refs(&mut s.sheet, map);
        remap_tree_sheet_refs(&mut s.sub_shapes, map);
    }
}

/// One formula's `Sheet.<old>!` rewrite: `None` when nothing maps.
/// A hand-rolled scan (no `regex` dependency), quote-aware:
///
/// - UNQUOTED text: find the word case-insensitively as a STANDALONE
///   token — an identifier character immediately before it
///   (`MySheet.2!Width`, a NameU reference) means it is a suffix of a
///   longer name, not a `Sheet.` token — parse the decimal ID,
///   require the `!` (so `Sheet.12!` never matches `Sheet.2!`), and
///   rewrite only IDs in the map (targets outside the cloned subtree
///   pass through untouched). A `]!`-qualified word (`Pages[X]!Sheet.N!`)
///   is skipped — see [`remap_sheet_refs`] for the scope rules.
/// - QUOTED strings: rewritten only under a live-target context — the
///   innermost enclosing function is `SETF` or `GETREF` (the string
///   carries the target cell or the formula to install). Any other
///   string is display text (the Fields dialog's custom-formula
///   literal) and must not move with the renumber.
/// - SINGLE-QUOTED identifiers: a shape name may be `'...'`-quoted,
///   and `Sheet.N!` can be part of the NAME — the whole span is a
///   name, never a reference token, and stays verbatim.
fn remap_formula(f: &str, map: &std::collections::HashMap<i64, i64>) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    let b = f.as_bytes();
    let mut out = String::with_capacity(f.len());
    let mut copied = 0usize;
    let mut changed = false;
    // Function-call stack: (name start, name end, paren depth AFTER
    // the call's `(`). Nested non-call parens increment `depth`
    // without pushing, so each call pops exactly at its own `)`.
    let mut fns: Vec<(usize, usize, usize)> = Vec::new();
    let mut depth = 0usize;
    let mut i = 0usize;

    // One `Sheet.<old>!` token attempt at `k` (relative to the whole
    // formula, `from` the scan-region start for boundary checks).
    // Advances `k` past the word on any non-match; on a match pushes
    // the rewrite and returns the next position.
    macro_rules! try_token {
        ($k:expr, $from:expr) => {{
            let k: &mut usize = &mut $k;
            let from: usize = $from;
            let mut matched_next: Option<usize> = None;
            if *k + 6 <= b.len() && b[*k..*k + 6].eq_ignore_ascii_case(b"sheet.") {
                let boundary_ok = *k == from || !is_ident_byte(b[*k - 1]);
                if boundary_ok && !ends_with_qualifier(&b[from..*k]) {
                    let mut j = *k + 6;
                    let mut id: i64 = 0;
                    let mut digits = 0;
                    while j < b.len() && b[j].is_ascii_digit() && digits < 10 {
                        id = id.saturating_mul(10).saturating_add((b[j] - b'0') as i64);
                        digits += 1;
                        j += 1;
                    }
                    if digits > 0 && j < b.len() && b[j] == b'!' {
                        if let Some(new) = map.get(&id).copied() {
                            out.push_str(&f[copied..*k]);
                            out.push_str("Sheet.");
                            out.push_str(&new.to_string());
                            out.push('!');
                            copied = j + 1;
                            changed = true;
                            matched_next = Some(j + 1);
                        }
                    }
                }
                if matched_next.is_none() {
                    *k += 6;
                }
            }
            matched_next
        }};
    }

    while i < b.len() {
        if b[i] == b'\'' {
            // A single-quoted identifier — a shape NAME (spaces and
            // token-like text allowed), possibly carrying `Sheet.N!`
            // as part of the name. Everything to the closing quote
            // (`''` escapes inside) is the name, never a reference
            // token: append verbatim.
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == b'\'' {
                    if j + 1 < b.len() && b[j + 1] == b'\'' {
                        j += 2;
                        continue;
                    }
                    break;
                }
                j += 1;
            }
            let close = j.min(b.len());
            out.push_str(&f[copied..close]);
            if close < b.len() {
                out.push('\'');
                copied = close + 1;
                i = close + 1;
            } else {
                copied = close;
                i = close;
            }
            continue;
        }
        if b[i] == b'"' {
            // The quoted span: content up to the closing quote
            // (doubled `""` escapes stay inside the content).
            let start = i + 1;
            let mut j = start;
            while j < b.len() {
                if b[j] == b'"' {
                    if j + 1 < b.len() && b[j + 1] == b'"' {
                        j += 2;
                        continue;
                    }
                    break;
                }
                j += 1;
            }
            let close = j.min(b.len());
            out.push_str(&f[copied..start]);
            copied = start;
            // Live-target context: the innermost enclosing function
            // consumes the string as a reference (SETF's target or
            // formula-to-install, GETREF's reference). The content is
            // then a FORMULA at its own quoting level: decode the
            // `""` escapes and scan it with THESE SAME RULES — the
            // recursion handles its strings, its function contexts
            // (a nested `GETREF("Sheet.3!W")` target follows the
            // clone; an `IF` branch string stays display text) and
            // single-quoted names — and the result is re-escaped.
            let live = fns.last().is_some_and(|(s, e, _)| {
                f[*s..*e].eq_ignore_ascii_case("SETF") || f[*s..*e].eq_ignore_ascii_case("GETREF")
            });
            if live {
                let decoded = f[start..close].replace("\"\"", "\"");
                if let Some(installed) = remap_formula(&decoded, map) {
                    out.push_str(&f[copied..start]);
                    out.push_str(&installed.replace('"', "\"\""));
                    copied = close;
                    changed = true;
                }
            }
            out.push_str(&f[copied..close]);
            copied = close;
            if close < b.len() {
                out.push('"');
                copied = close + 1;
                i = close + 1;
            } else {
                i = close;
            }
            continue;
        }
        // An unquoted `Sheet.<old>!` token attempt. A non-match after
        // a prefix hit advanced `i` past the word — possibly to the
        // very end (a truncated `Sheet.`), so re-check the bound
        // before falling through to the byte classification.
        if i + 6 <= b.len() && b[i..i + 6].eq_ignore_ascii_case(b"sheet.") {
            if let Some(next) = try_token!(i, 0) {
                i = next;
                continue;
            }
            if i >= b.len() {
                break;
            }
        }
        match b[i] {
            _ if b[i].is_ascii_alphabetic() || b[i] == b'_' => {
                let s0 = i;
                while i < b.len() && is_ident_byte(b[i]) {
                    i += 1;
                }
                // The formula lexer accepts whitespace between the
                // function name and its `(` (`SETF ("…",1)`) — skip
                // it before the call test, keeping the recorded name
                // range on the name alone.
                let mut j = i;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < b.len() && b[j] == b'(' {
                    fns.push((s0, i, depth + 1));
                    i = j;
                }
            }
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                while let Some((_, _, d)) = fns.last() {
                    if *d == depth {
                        fns.pop();
                    } else {
                        break;
                    }
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }
    if !changed {
        return None;
    }
    out.push_str(&f[copied..]);
    Some(out)
}

/// A plain container around the given members (GitHub #27): a
/// rectangle frame shape with a top-left heading text block, inserted
/// at the BACK of the z-order, with membership recorded the Visio way
/// — each member carries `User.msvSDContainerShape` = the container's
/// shape ID. Returned as one Macro (one undo step); `id` comes from
/// [`next_shape_id`] at the call site.
pub fn add_container(
    page: i64,
    id: i64,
    members: &[i64],
    rect: (f64, f64, f64, f64), // x0, y0, w, h (page coords, y-up)
    heading: &str,
) -> Macro {
    let mut sheet = vsdx::model::Sheet::default();
    let set = |sh: &mut vsdx::model::Sheet, n: &str, v: &str| {
        sh.set_cell(n, vsdx::model::Cell::value(v.to_string()));
    };
    set(&mut sheet, "PinX", &fmt_num(rect.0));
    set(&mut sheet, "PinY", &fmt_num(rect.1));
    set(&mut sheet, "Width", &fmt_num(rect.2));
    set(&mut sheet, "Height", &fmt_num(rect.3));
    set(&mut sheet, "LocPinX", "0");
    set(&mut sheet, "LocPinY", "0");
    // Heading text: the standard text block, pinned into the top-left
    // corner strip (Visio's Plain container look).
    // #138 §2 — the styled heading band: the heading sits in a filled
    // strip across the container's top (the highlight blue, white
    // text), the body below is outline-only. Geometry rows are
    // FORMULA-authored (Width/Height references) so the band and body
    // track container resizes; the band's height is the member pad.
    set(&mut sheet, "TxtPinX", "0.2");
    set(&mut sheet, "TxtLocPinX", "0");
    // The text block is the BAND (0.25 in tall), its pin at the band
    // center: TxtHeight defaults to the shape's full Height otherwise,
    // and the block would tower a whole container-height above the
    // band — the white heading rendered off the container, invisible
    // (#138 branch review).
    set(&mut sheet, "TxtHeight", "0.25");
    sheet.set_cell(
        "TxtPinY",
        vsdx::model::Cell {
            v: None,
            // Band center: the top 0.25 in strip (PAD below).
            f: Some("Height-0.125".into()),
            ..vsdx::model::Cell::default()
        },
    );
    set(&mut sheet, "TxtLocPinY", "0.125");
    set(&mut sheet, "FillForegnd", "#2e74b5");
    // (Geometry rows are formula-authored below — the literal w/h the
    // old plain-frame rows used are gone.)
    // Heading text in the band is white.
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Character".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                cells: vec![(
                    "Color".into(),
                    vsdx::model::Cell::value("#FFFFFF".to_string()),
                )],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    let container = Shape {
        id,
        name_u: Some(format!("Container.{id}")),
        type_: Some("Shape".into()),
        sheet,
        ..Shape::default()
    };
    let mut container = container;
    let heading_with_count = format!("{heading} ({})", members.len());
    container.sheet.text = Some(heading_with_count.clone());
    // The writer emits <Text> from text_raw (verbatim), so seed the
    // escaped form too — the SetText convention.
    container.sheet.text_raw = Some(
        heading_with_count
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
    );
    // Section 0 — the heading band (filled). Formula rows keep it
    // glued to the container's live Width/Height.
    let fcell = |f: &str| vsdx::model::Cell {
        v: None,
        f: Some(f.to_string()),
        ..vsdx::model::Cell::default()
    };
    let frow = |ix: i64, t: &str, x: &str, y: &str| vsdx::model::Row {
        ix,
        t: Some(t.into()),
        cells: vec![("X".into(), fcell(x)), ("Y".into(), fcell(y))],
        ..vsdx::model::Row::default()
    };
    container
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![
                frow(1, "MoveTo", "0", "Height-0.25"),
                frow(2, "LineTo", "Width*1", "Height-0.25"),
                frow(3, "LineTo", "Width*1", "Height*1"),
                frow(4, "LineTo", "0", "Height*1"),
                frow(5, "LineTo", "0", "Height-0.25"),
            ],
            ..vsdx::model::Section::default()
        }));
    // Section 1 — the body: outline only (NoFill), same live frame.
    container
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Geometry".into(),
            ix: 1,
            cells: vec![("NoFill".into(), vsdx::model::Cell::value("1"))],
            rows: vec![
                frow(1, "MoveTo", "0", "0"),
                frow(2, "LineTo", "Width*1", "0"),
                frow(3, "LineTo", "Width*1", "Height*1"),
                frow(4, "LineTo", "0", "Height*1"),
                frow(5, "LineTo", "0", "0"),
            ],
            ..vsdx::model::Section::default()
        }));
    // The base title rides on the sheet (#138: the heading text is
    // re-derived as "{title} ({member count})" by membership flows.
    container
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "User".into(),
            ix: 0,
            rows: vec![vsdx::model::Row {
                n: Some("msvSDContainerTitle".into()),
                cells: vec![(
                    "Value".into(),
                    vsdx::model::Cell::value(heading.to_string()),
                )],
                ..vsdx::model::Row::default()
            }],
            ..vsdx::model::Section::default()
        }));
    let mut cmds: Vec<Box<dyn crate::Command>> = vec![
        Box::new(AddShape {
            page,
            parent: None,
            shape: container,
        }),
        Box::new(ReorderShape::new(page, id, false)),
    ];
    for m in members {
        cmds.push(Box::new(SetRowCell::new(
            Scope::Shape { page, shape: *m },
            "User",
            0,
            RowSel::Named("msvSDContainerShape".into()),
            "Value",
            vsdx::model::Cell::value(id.to_string()),
        )));
    }
    Macro::new(
        format!("add container around {} shape(s)", members.len()),
        cmds,
    )
}

/// #138: membership-row cleanup for shapes being removed — every
/// shape whose `User.msvSDContainerShape` names one of `removed` loses
/// that row, so a deleted container leaves no dangling rows in the
/// saved file. Pure command list; the caller folds it into the same
/// delete Macro (one undo restores container and rows together).
pub fn container_membership_cleanup(
    doc: &Document,
    page: i64,
    removed: &[i64],
) -> Vec<Box<dyn crate::Command>> {
    let gone: std::collections::HashSet<i64> = removed.iter().copied().collect();
    let Some(p) = doc.pages.iter().find(|p| p.id == page) else {
        return Vec::new();
    };
    let mut cmds = Vec::new();
    for s in &p.shapes {
        // A shape the same delete removes carries its rows away with
        // it (undo restores them verbatim) — emitting a row removal
        // for it would error the whole Macro after the removal
        // already ran (#138 branch review).
        if gone.contains(&s.id) {
            continue;
        }
        let hits = s.sheet.sections_named("User").iter().any(|sec| {
            sec.named_row("msvSDContainerShape")
                .and_then(|r| r.cell("Value"))
                .and_then(|c| c.numeric())
                .map(|v| gone.contains(&(v as i64)))
                .unwrap_or(false)
        });
        if hits {
            cmds.push(Box::new(RemoveSectionRow::new(
                Scope::Shape { page, shape: s.id },
                "User",
                0,
                RowSel::Named("msvSDContainerShape".into()),
            )) as Box<dyn crate::Command>);
        }
    }
    cmds
}

/// Undo payload for [`GroupShapes`]: member id, original z-position, and
/// the pre-group cells of every Xform cell grouping rewrote (PinX/PinY,
/// plus a 1D member's endpoints).
type GroupUndo = Vec<(i64, usize, Vec<(&'static str, Option<vsdx::model::Cell>)>)>;

/// Group top-level shapes into one `Type='Group'` shape (GitHub #26).
/// The group's XForm is the members' union bbox with `LocPin` at its
/// bottom-left, and each member's Pin is rewritten into the group's
/// local frame — the renderer places sub-shapes relative to the
/// group's LocPin origin, so the drawing renders identically and the
/// members follow the group's moves. A 1D member's endpoints
/// (BeginX/BeginY/EndX/EndY) are parent-frame points too and are
/// offset alongside the Pin; an endpoint a formula owns cannot be
/// offset safely, so grouping a member with formula-driven endpoints
/// is refused.
#[derive(Debug, Clone)]
pub struct GroupShapes {
    pub page: i64,
    /// Member ids, any order; the group preserves ascending z-order.
    pub members: Vec<i64>,
    /// Nesting target (#95): the new group is inserted into this
    /// top-level group's `sub_shapes` instead of the page, pinned at
    /// `parent_local_pin` (the bbox origin converted into the parent's
    /// local frame — computed by the UI through the renderer's affine,
    /// which dc-core cannot reach).
    pub parent: Option<i64>,
    parent_local_pin: (f64, f64),
    id: Option<i64>,
    /// (member id, original z-position, rewritten cells with their
    /// originals) for undo.
    undo: Option<GroupUndo>,
}

impl GroupShapes {
    pub fn new(page: i64, members: Vec<i64>) -> GroupShapes {
        GroupShapes {
            page,
            members,
            parent: None,
            parent_local_pin: (0.0, 0.0),
            id: None,
            undo: None,
        }
    }

    /// Nest the new group inside `parent` (a top-level Group), pinned
    /// at `parent_local_pin` — the members' page-space bbox origin
    /// mapped into the parent's local frame (#95). The members stay
    /// top-level-resolved and are re-pinned into the NEW group's
    /// frame exactly as the top-level variant; only where the new
    /// group lands differs.
    pub fn into_group(
        page: i64,
        members: Vec<i64>,
        parent: i64,
        parent_local_pin: (f64, f64),
    ) -> GroupShapes {
        GroupShapes {
            page,
            members,
            parent: Some(parent),
            parent_local_pin,
            id: None,
            undo: None,
        }
    }
}

impl crate::Command for GroupShapes {
    fn label(&self) -> String {
        format!("group {} shapes on page {}", self.members.len(), self.page)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        // Resolve members (top-level only) with their z-positions.
        let mut found: Vec<(usize, i64)> = self
            .members
            .iter()
            .filter_map(|id| {
                doc.pages[pi]
                    .shapes
                    .iter()
                    .position(|s| s.id == *id)
                    .map(|p| (p, *id))
            })
            .collect();
        // Top-level grouping needs two members (a lone group is a
        // no-op); NESTING accepts one — dropping a single shape into
        // an existing group as its own sub-group is the #95 flow.
        if found.len() < 2 && self.parent.is_none() {
            bail!("grouping needs at least two member shapes");
        }
        if found.is_empty() {
            bail!("grouping needs at least one member shape");
        }
        found.sort();
        // #95 branch review: validate the nest target before ANY
        // mutation — the members detach below, so a late bail would
        // strand them in a dropped value.
        if let Some(pid) = self.parent {
            if self.members.contains(&pid) {
                bail!("nest target {pid} cannot be its own member");
            }
            match doc.pages[pi].shapes.iter().find(|s| s.id == pid) {
                Some(p) if p.type_.as_deref() == Some("Group") => {}
                Some(_) => bail!("nest target {pid} is not a group"),
                None => bail!("parent group {pid} not found"),
            }
        }
        // Union bbox from each member's absolute rect.
        let num = |s: &Shape, n: &str| -> f64 {
            doc.resolve_cell(s, &[], n)
                .and_then(|c| c.numeric())
                .unwrap_or(0.0)
        };
        let mut x0 = f64::MAX;
        let mut y0 = f64::MAX;
        let mut x1 = f64::MIN;
        let mut y1 = f64::MIN;
        for (_, id) in &found {
            let s = doc.pages[pi].shapes.iter().find(|s| s.id == *id).unwrap();
            let (px, py) = (num(s, "PinX"), num(s, "PinY"));
            let (w, h) = (num(s, "Width"), num(s, "Height"));
            let (lx, ly) = (num(s, "LocPinX"), num(s, "LocPinY"));
            x0 = x0.min(px - lx);
            y0 = y0.min(py - ly);
            x1 = x1.max(px - lx + w);
            y1 = y1.max(py - ly + h);
        }
        let gid = next_shape_id(doc, self.page);
        self.id = Some(gid);
        let mut undo = Vec::new();
        // Rewrite members' Pins into the group frame and detach. A 1D
        // member's endpoints are parent-frame points as well (Visio
        // keeps sub-shape cells in the group's coordinate system):
        // offset them alongside the Pin, or the next endpoint drag or
        // derivation would snap the shape back to its pre-grouping page
        // position. An endpoint a formula owns cannot be offset safely
        // — refuse grouping that member (nothing has been mutated yet).
        let mut members: Vec<Shape> = Vec::new();
        for (pos, id) in &found {
            let s = doc.pages[pi].shapes.iter().find(|s| s.id == *id).unwrap();
            let (px, py) = (num(s, "PinX"), num(s, "PinY"));
            let mut undo_cells: Vec<(&'static str, Option<vsdx::model::Cell>)> = vec![
                ("PinX", s.sheet.cell("PinX").cloned()),
                ("PinY", s.sheet.cell("PinY").cloned()),
            ];
            let mut m = s.clone();
            m.sheet
                .set_cell("PinX", vsdx::model::Cell::value(fmt_num(px - x0)));
            m.sheet
                .set_cell("PinY", vsdx::model::Cell::value(fmt_num(py - y0)));
            for name in ["BeginX", "BeginY", "EndX", "EndY"] {
                let Some(c) = doc.resolve_cell(s, &[], name) else {
                    continue;
                };
                if c.f
                    .as_deref()
                    .is_some_and(|f| !f.is_empty() && f != "Inh" && f != "No Formula")
                {
                    bail!("cannot group shape {id}: {name} is formula-driven");
                }
                let Some(v) = c.numeric() else {
                    bail!("cannot group shape {id}: {name} has no numeric value");
                };
                undo_cells.push((name, s.sheet.cell(name).cloned()));
                let off = if name.ends_with('X') { x0 } else { y0 };
                m.sheet
                    .set_cell(name, vsdx::model::Cell::value(fmt_num(v - off)));
            }
            undo.push((*id, *pos, undo_cells));
            members.push(m);
        }
        self.undo = Some(undo);
        // Remove back-to-front so earlier positions stay valid.
        for (pos, _) in found.iter().rev() {
            doc.pages[pi].shapes.remove(*pos);
        }
        // #95: nested groups are pinned in the PARENT's local frame
        // (the converted bbox origin); the group stays axis-aligned in
        // page space at creation, so a rotated parent skews the frame
        // v1 accepts.
        let (gpx, gpy) = match self.parent {
            Some(_) => self.parent_local_pin,
            None => (x0, y0),
        };
        let group = Shape {
            id: gid,
            name_u: Some(format!("Group.{gid}")),
            type_: Some("Group".into()),
            sheet: {
                let mut sh = vsdx::model::Sheet::default();
                sh.set_cell("PinX", vsdx::model::Cell::value(fmt_num(gpx)));
                sh.set_cell("PinY", vsdx::model::Cell::value(fmt_num(gpy)));
                sh.set_cell("Width", vsdx::model::Cell::value(fmt_num(x1 - x0)));
                sh.set_cell("Height", vsdx::model::Cell::value(fmt_num(y1 - y0)));
                sh.set_cell("LocPinX", vsdx::model::Cell::value("0"));
                sh.set_cell("LocPinY", vsdx::model::Cell::value("0"));
                sh
            },
            sub_shapes: members,
            flow: vec![vsdx::model::ShapeFlow::Shapes],
            ..Shape::default()
        };
        match self.parent {
            Some(pid) => {
                let parent = doc.pages[pi]
                    .shapes
                    .iter_mut()
                    .find(|s| s.id == pid)
                    .ok_or_else(|| anyhow::anyhow!("parent group {pid} vanished"))?;
                if parent.type_.as_deref() != Some("Group") {
                    bail!("nest target {pid} is not a group");
                }
                parent.sub_shapes.push(group);
            }
            None => {
                let at = found.first().unwrap().0.min(doc.pages[pi].shapes.len());
                doc.pages[pi].shapes.insert(at, group);
            }
        }
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let gid = self.id.ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let undo = self
            .undo
            .take()
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let mut extracted = match self.parent {
            Some(pid) => {
                let parent = doc.pages[pi]
                    .shapes
                    .iter_mut()
                    .find(|s| s.id == pid)
                    .ok_or_else(|| anyhow::anyhow!("parent group {pid} vanished"))?;
                let gpos = parent
                    .sub_shapes
                    .iter()
                    .position(|s| s.id == gid)
                    .ok_or_else(|| anyhow::anyhow!("group {gid} vanished from parent"))?;
                parent.sub_shapes.remove(gpos).sub_shapes
            }
            None => {
                let gpos = doc.pages[pi]
                    .shapes
                    .iter()
                    .position(|s| s.id == gid)
                    .ok_or_else(|| anyhow::anyhow!("group {gid} vanished"))?;
                doc.pages[pi].shapes.remove(gpos).sub_shapes
            }
        };
        // Restore original absolute Xform cells and z-positions.
        for (id, pos, cells) in &undo {
            let m = extracted
                .iter_mut()
                .find(|s| s.id == *id)
                .ok_or_else(|| anyhow::anyhow!("member {id} vanished from group"))?;
            for (name, old) in cells {
                match old {
                    Some(c) => m.sheet.set_cell(name, c.clone()),
                    None => m.sheet.children.retain(|c| {
                        !matches!(c, vsdx::model::SheetChild::Cell(k, _) if k.as_str() == *name)
                    }),
                }
            }
            let at = (*pos).min(doc.pages[pi].shapes.len());
            doc.pages[pi].shapes.insert(at, m.clone());
        }
        Ok(())
    }
}

/// Dissolve a group one level (GitHub #26): members are promoted to
/// the group's z-position with their Pins — and a 1D member's
/// endpoints — translated back to absolute page coordinates using the
/// group's live Xform.
#[derive(Debug, Clone)]
pub struct UngroupShape {
    pub page: i64,
    pub group: i64,
    /// The removed group (members still in local-frame state) — undo
    /// reinserts it verbatim.
    removed: Option<Shape>,
    old_pos: Option<usize>,
}

impl UngroupShape {
    pub fn new(page: i64, group: i64) -> UngroupShape {
        UngroupShape {
            page,
            group,
            removed: None,
            old_pos: None,
        }
    }
}

impl crate::Command for UngroupShape {
    fn label(&self) -> String {
        format!("ungroup shape {} on page {}", self.group, self.page)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let pos = doc.pages[pi]
            .shapes
            .iter()
            .position(|s| s.id == self.group)
            .ok_or_else(|| anyhow::anyhow!("shape {} not found", self.group))?;
        if doc.pages[pi].shapes[pos].sub_shapes.is_empty() {
            bail!("shape {} has no members to ungroup", self.group);
        }
        let num = |s: &Shape, n: &str| -> f64 {
            doc.resolve_cell(s, &[], n)
                .and_then(|c| c.numeric())
                .unwrap_or(0.0)
        };
        // The group's live Xform maps member-local points to the page:
        // Pin + R(Angle)·(p − LocPin). Angle 0 (every group
        // GroupShapes builds) reduces to the plain Pin−LocPin offset;
        // a rotated group promotes its members around the arc.
        let (gpx, gpy, glx, gly, ang) = {
            let g = &doc.pages[pi].shapes[pos];
            (
                num(g, "PinX"),
                num(g, "PinY"),
                num(g, "LocPinX"),
                num(g, "LocPinY"),
                num(g, "Angle"),
            )
        };
        let (sin, cos) = ang.sin_cos();
        let to_page = |x: f64, y: f64| -> (f64, f64) {
            let (dx, dy) = (x - glx, y - gly);
            (gpx + dx * cos - dy * sin, gpy + dx * sin + dy * cos)
        };
        let group_shape = doc.pages[pi].shapes.remove(pos);
        self.old_pos = Some(pos);
        self.removed = Some(group_shape.clone());
        let mut promoted = group_shape.sub_shapes;
        for m in promoted.iter_mut() {
            let (px, py) = (
                m.sheet
                    .cell("PinX")
                    .and_then(|c| c.numeric())
                    .unwrap_or(0.0),
                m.sheet
                    .cell("PinY")
                    .and_then(|c| c.numeric())
                    .unwrap_or(0.0),
            );
            let (ppx, ppy) = to_page(px, py);
            m.sheet
                .set_cell("PinX", vsdx::model::Cell::value(fmt_num(ppx)));
            m.sheet
                .set_cell("PinY", vsdx::model::Cell::value(fmt_num(ppy)));
            // A 1D member's endpoints are points in the group frame —
            // map them back with the same transform so they stay
            // consistent with the promoted Pin.
            for (xn, yn) in [("BeginX", "BeginY"), ("EndX", "EndY")] {
                if let (Some(x), Some(y)) = (
                    m.sheet.cell(xn).and_then(|c| c.numeric()),
                    m.sheet.cell(yn).and_then(|c| c.numeric()),
                ) {
                    let (ex, ey) = to_page(x, y);
                    m.sheet.set_cell(xn, vsdx::model::Cell::value(fmt_num(ex)));
                    m.sheet.set_cell(yn, vsdx::model::Cell::value(fmt_num(ey)));
                }
            }
            // Compose the group's rotation into the member's own Angle:
            // a member's page orientation is the group angle plus its
            // own (the nested render transforms compose), so skipping
            // this would orbit a rotated group's members into position
            // but leave them pointing the old way.
            if ang != 0.0 {
                let a = m
                    .sheet
                    .cell("Angle")
                    .and_then(|c| c.numeric())
                    .unwrap_or(0.0);
                m.sheet
                    .set_cell("Angle", vsdx::model::Cell::value(fmt_num(a + ang)));
            }
        }
        let at = pos.min(doc.pages[pi].shapes.len());
        doc.pages[pi].shapes.splice(at..at, promoted);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let removed = self
            .removed
            .take()
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let pos = self
            .old_pos
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let ids: Vec<i64> = removed.sub_shapes.iter().map(|s| s.id).collect();
        doc.pages[pi].shapes.retain(|s| !ids.contains(&s.id));
        let at = pos.min(doc.pages[pi].shapes.len());
        doc.pages[pi].shapes.insert(at, removed);
        Ok(())
    }
}

/// Move a top-level shape to the front or back of its page's z-order
/// (Visio Bring to Front / Send to Back).
#[derive(Debug, Clone)]
pub struct ReorderShape {
    pub page: i64,
    pub shape: i64,
    pub to_front: bool,
    old_index: Option<usize>,
}

impl ReorderShape {
    pub fn new(page: i64, shape: i64, to_front: bool) -> ReorderShape {
        ReorderShape {
            page,
            shape,
            to_front,
            old_index: None,
        }
    }
}

impl crate::Command for ReorderShape {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        match crate::scope::top_level_ancestor(doc, self.page, self.shape) {
            // Z-order among top-level shapes: nothing cached depends
            // on it. Within a group the subtree's paint order is baked
            // into the group's texture — ink.
            Some(root) if root == self.shape => crate::TouchList {
                pages: vec![],
                shapes: vec![crate::Touched {
                    page: self.page,
                    shape: root,
                    touch: crate::Touch::Order,
                    sub: None,
                }],
            },
            Some(root) => crate::TouchList {
                pages: vec![],
                shapes: vec![crate::Touched {
                    page: self.page,
                    shape: root,
                    touch: crate::Touch::Ink,
                    // #236: the reordered member paints over (or
                    // under) the siblings it swaps with — the changed
                    // pixels all lie inside the member's own ink
                    // bounds, so its old∪new (identical) focused
                    // bounds pin the damage region. The position never
                    // moves; only what shows behind it.
                    sub: (root != self.shape).then_some(self.shape),
                }],
            },
            None => crate::TouchList::page(self.page),
        }
    }

    fn label(&self) -> String {
        format!(
            "{} shape {} on page:{}",
            if self.to_front {
                "bring to front"
            } else {
                "send to back"
            },
            self.shape,
            self.page
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let shapes = &mut doc.pages[pi].shapes;
        let idx = shapes
            .iter()
            .position(|s| s.id == self.shape)
            .ok_or_else(|| {
                anyhow::anyhow!("shape {} not found on page {}", self.shape, self.page)
            })?;
        self.old_index = Some(idx);
        let s = shapes.remove(idx);
        if self.to_front {
            shapes.push(s);
        } else {
            shapes.insert(0, s);
        }
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let old = self
            .old_index
            .ok_or_else(|| anyhow::anyhow!("nothing to undo"))?;
        let pi = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        let shapes = &mut doc.pages[pi].shapes;
        let cur = shapes
            .iter()
            .position(|s| s.id == self.shape)
            .ok_or_else(|| anyhow::anyhow!("shape {} vanished", self.shape))?;
        let s = shapes.remove(cur);
        let at = old.min(shapes.len());
        shapes.insert(at, s);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Page commands
// ---------------------------------------------------------------------------

/// Next free page ID (max existing + 1; Visio page IDs start at 0).
pub fn next_page_id(doc: &Document) -> i64 {
    doc.pages
        .iter()
        .map(|p| p.id)
        .max()
        .map(|m| m + 1)
        .unwrap_or(0)
}

/// The `{stem}{N}.xml` number a part name carries, under OPC name
/// equivalence: `PAGE2.XML` holds the name `page2.xml` does.
fn numbered_part(name: &str, stem: &str) -> Option<usize> {
    let last = name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase();
    last.strip_prefix(stem)?.strip_suffix(".xml")?.parse().ok()
}

/// One past the highest `{dir}/{stem}{N}.xml` among the modeled parts
/// and the parts already present in the retained package — names
/// comparing under OPC equivalence, so a stored `PAGE2.XML` reserves
/// `page2.xml` whether anything models it or not. Checked: a hand-made
/// part whose number is `usize::MAX` leaves no room above the
/// maximum, so the allocator falls back to the first free number
/// under the same stem (scanning from 1, where this numbering
/// starts) instead of wrapping.
fn next_numbered_part<'a>(
    doc: &Document,
    dir: &str,
    stem: &str,
    modeled: impl Iterator<Item = &'a str>,
) -> usize {
    let mut max = 0usize;
    let mut numbers = Vec::new();
    for part in modeled {
        if let Some(n) = numbered_part(part, stem) {
            max = max.max(n);
            numbers.push(n);
        }
    }
    if let Some(pkg) = &doc.package {
        for name in pkg.part_names() {
            let lower = name.to_ascii_lowercase();
            if lower.starts_with(dir) && lower.ends_with(".xml") && !lower.contains("_rels") {
                if let Some(n) = numbered_part(name, stem) {
                    max = max.max(n);
                    numbers.push(n);
                }
            }
        }
    }
    if max == usize::MAX {
        // Exhausted: every number this allocator could hand out above
        // the maximum is gone, so hand out the first free one — the
        // taken set is bounded by the part count, so the scan
        // terminates.
        let taken: std::collections::HashSet<usize> = numbers.into_iter().collect();
        return (1..)
            .find(|n| !taken.contains(n))
            .expect("the taken set is finite, so a free number exists");
    }
    max + 1
}

/// Next free page part name (`visio/pages/pageN.xml`), considering both
/// modeled pages and parts already present in the retained package,
/// under OPC name equivalence.
pub fn next_page_part(doc: &Document) -> String {
    let next = next_numbered_part(
        doc,
        "visio/pages/",
        "page",
        doc.pages.iter().map(|p| p.part.as_str()),
    );
    format!("visio/pages/page{next}.xml")
}

/// Next free relationship ID for the pages index (`rIdN`), considering
/// the index entries' `<Rel r:id>` children and the retained package's
/// pages rels part.
pub fn next_page_rid(doc: &Document) -> String {
    let mut max = 0usize;
    let bump = |v: &str, max: &mut usize| {
        if let Some(n) = v.strip_prefix("rId").and_then(|s| s.parse::<usize>().ok()) {
            if n > *max {
                *max = n;
            }
        }
    };
    for p in &doc.pages {
        for c in &p.children {
            if let IndexChild::Rel(attrs) = c {
                for (k, v) in attrs {
                    if k == "r:id" || k.ends_with(":id") {
                        bump(v, &mut max);
                    }
                }
            }
        }
    }
    if let Some(pkg) = &doc.package {
        let dir = match doc.pages_part.rfind('/') {
            Some(i) => &doc.pages_part[..i],
            None => "",
        };
        let file = &doc.pages_part[dir.len() + if dir.is_empty() { 0 } else { 1 }..];
        let rels = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        if let Some(bytes) = pkg.part(&rels) {
            if let Ok(text) = std::str::from_utf8(bytes) {
                for (k, v) in scan_attrs(text, "Relationship") {
                    if k == "Id" {
                        bump(&v, &mut max);
                    }
                }
            }
        }
    }
    format!("rId{}", max + 1)
}

/// Minimal attribute scanner for writer- and corpus-shaped XML fragments
/// (`<Tag k='v' k2='v2'/>`): returns every attribute of every matching
/// element.
fn scan_attrs(xml: &str, tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let needle = format!("<{tag}");
    let mut rest = xml;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos + needle.len()..];
        if let Some(end) = after.find('>') {
            let body = &after[..end];
            let mut i = 0;
            let b = body.as_bytes();
            while i < b.len() {
                while i < b.len() && (b[i] as char).is_whitespace() {
                    i += 1;
                }
                let ks = i;
                while i < b.len() && b[i] != b'=' && !(b[i] as char).is_whitespace() {
                    i += 1;
                }
                if i >= b.len() || b[i] != b'=' {
                    break;
                }
                let key = body[ks..i].to_string();
                i += 1; // '='
                while i < b.len() && (b[i] as char).is_whitespace() {
                    i += 1;
                }
                if i >= b.len() {
                    break;
                }
                let quote = b[i];
                i += 1;
                let vs = i;
                while i < b.len() && b[i] != quote {
                    i += 1;
                }
                let val = body[vs..i].to_string();
                i += 1;
                out.push((key, val));
            }
        }
        rest = &rest[pos + needle.len()..];
    }
    out
}

/// A constructed page for [`AddPage`]: index entry with a fresh `r:id`,
/// an assigned part, a `PageSheet` (every real page has one; it is the
/// layer-section host), and standard attributes.
/// A4 landscape, Visio's inches — the no-source fallback for a page
/// added to a document with no pages (#68; a fresh metric drawing's
/// first sheet). 297×210 mm.
const A4_LANDSCAPE_IN: (f64, f64) = (297.0 / 25.4, 210.0 / 25.4);

/// The PageSheet setup cells a new page inherits from its source page
/// (#68 — Visio's Insert Page defaults to "Copy settings from
/// <current page>"): the sheet size always, the scale pair and its
/// type when the source carries them, so scaled drawings behave.
const PAGE_SEED_CELLS: [&str; 5] = [
    "PageWidth",
    "PageHeight",
    "PageScale",
    "DrawingScale",
    "DrawingSizeType",
];

/// The setup cells for a page with no usable source: the A4-landscape
/// size.
fn a4_page_cells() -> Vec<vsdx::model::SheetChild> {
    let (w, h) = A4_LANDSCAPE_IN;
    vec![
        vsdx::model::SheetChild::Cell("PageWidth".into(), Cell::value(format!("{w}"))),
        vsdx::model::SheetChild::Cell("PageHeight".into(), Cell::value(format!("{h}"))),
    ]
}

/// Build a new page whose PageSheet setup is seeded from `source`
/// (#68): the source page's size and scale cells, the document's last
/// page when `source` is None, A4 landscape when there is no usable
/// source at all (no pages yet, or a source lacking the size cells —
/// itself a pre-#68 inserted sliver). IDs, the relationship, and the
/// part name are allocated fresh.
pub fn new_page(doc: &Document, name: &str, source: Option<&Page>) -> Page {
    let setup = match source.or_else(|| doc.pages.last()).and_then(|p| p.sheet()) {
        Some(sheet) => {
            let cells: Vec<vsdx::model::SheetChild> = PAGE_SEED_CELLS
                .iter()
                .filter_map(|n| {
                    sheet
                        .cell(n)
                        .map(|c| vsdx::model::SheetChild::Cell(n.to_string(), c.clone()))
                })
                .collect();
            let sized = cells
                .iter()
                .any(|c| matches!(c, vsdx::model::SheetChild::Cell(n, _) if n == "PageWidth"))
                && cells
                    .iter()
                    .any(|c| matches!(c, vsdx::model::SheetChild::Cell(n, _) if n == "PageHeight"));
            if sized {
                cells
            } else {
                a4_page_cells()
            }
        }
        None => a4_page_cells(),
    };
    Page {
        id: next_page_id(doc),
        name: name.to_string(),
        attrs: vec![
            ("ID".to_string(), next_page_id(doc).to_string()),
            ("NameU".to_string(), name.to_string()),
            ("Name".to_string(), name.to_string()),
        ],
        children: vec![
            IndexChild::Sheet {
                tag: "PageSheet".to_string(),
                sheet: vsdx::model::Sheet {
                    attrs: vec![
                        ("LineStyle".to_string(), "0".to_string()),
                        ("FillStyle".to_string(), "0".to_string()),
                        ("TextStyle".to_string(), "0".to_string()),
                    ],
                    children: setup,
                    ..vsdx::model::Sheet::default()
                },
            },
            IndexChild::Rel(vec![("r:id".to_string(), next_page_rid(doc))]),
        ],
        part: next_page_part(doc),
        ..Page::default()
    }
}

/// Append a page. The part name, relationship ID, and page ID are
/// allocated at apply time (and captured, so redo reuses them). The
/// new page's PageSheet setup is seeded from a source page (#68), and
/// the seeded cells are captured at the first apply so redo replays
/// them exactly even if the source's setup moved on in between.
#[derive(Debug, Clone)]
pub struct AddPage {
    pub name: String,
    /// Page whose setup seeds the new PageSheet (#68, Visio's "Copy
    /// settings from: <current page>"); None uses the document's last
    /// page at apply time (the CLI's append).
    pub source: Option<i64>,
    id: Option<i64>,
    /// The seeded setup cells captured at the first apply.
    seeded: Option<Vec<vsdx::model::SheetChild>>,
}

impl AddPage {
    pub fn new(name: impl Into<String>) -> AddPage {
        AddPage {
            name: name.into(),
            source: None,
            id: None,
            seeded: None,
        }
    }
    /// Seed the new page's setup from `source` (the GUI's active
    /// page).
    pub fn seeded_from(name: impl Into<String>, source: i64) -> AddPage {
        AddPage {
            name: name.into(),
            source: Some(source),
            id: None,
            seeded: None,
        }
    }
}

impl crate::Command for AddPage {
    fn label(&self) -> String {
        match self.id {
            Some(id) => format!("add page {id} {:?}", self.name),
            None => format!("add page {:?}", self.name),
        }
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        if let Some(reason) = xml_text_refusal("the page name", &self.name) {
            bail!("{reason}");
        }
        // An EXPLICIT source must resolve — falling back to the last
        // page on a stale id would silently seed the wrong setup
        // (#68 review); the fallback belongs to `source: None` only.
        let src = match self.source {
            Some(id) => Some(
                doc.pages
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or_else(|| anyhow::anyhow!("source page {id} not found"))?,
            ),
            None => None,
        };
        let mut page = new_page(doc, &self.name, src);
        if let Some(sheet) = page.children.iter_mut().find_map(|c| match c {
            IndexChild::Sheet { sheet, .. } => Some(sheet),
            _ => None,
        }) {
            match &self.seeded {
                // Redo: replay the first apply's setup exactly.
                Some(seeded) => sheet.children = seeded.clone(),
                None => self.seeded = Some(sheet.children.clone()),
            }
        }
        self.id = Some(page.id);
        doc.pages.push(page);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let id = self
            .id
            .ok_or_else(|| anyhow::anyhow!("page not yet applied"))?;
        let pos = doc.pages.iter().position(|p| p.id == id);
        match pos {
            Some(pos) => {
                doc.pages.remove(pos);
                Ok(())
            }
            None => bail!("page {id} vanished"),
        }
    }
}

/// Remove a page by ID, storing it (with its index position) for undo.
/// Refuses on the last page (#618): a document keeps at least one
/// page — the GUI contract (#54's page-tab menu) now enforced at the
/// command door, where every `Editor` consumer meets it, instead of
/// silently producing a zero-page package.
#[derive(Debug, Clone)]
pub struct RemovePage {
    pub page: i64,
    removed: Option<(Page, usize)>,
}

impl RemovePage {
    pub fn new(page: i64) -> RemovePage {
        RemovePage {
            page,
            removed: None,
        }
    }
}

impl crate::Command for RemovePage {
    fn label(&self) -> String {
        format!("remove page {}", self.page)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pos = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        // #618: the last page never removes — the GUI already never
        // issues the command there; the command layer now refuses it
        // for every other consumer (the `dc edit` CLI included), so no
        // zero-page package can be saved.
        if doc.pages.len() == 1 {
            bail!("a document keeps at least one page — Visio refuses to delete the last page");
        }
        self.removed = Some((doc.pages.remove(pos), pos));
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let (page, pos) = self
            .removed
            .clone()
            .ok_or_else(|| anyhow::anyhow!("page not yet applied"))?;
        let at = pos.min(doc.pages.len());
        doc.pages.insert(at, page);
        Ok(())
    }
}

/// Rename a page (`NameU` and `Name` attributes plus the model field).
#[derive(Debug, Clone)]
pub struct RenamePage {
    pub page: i64,
    pub new_name: String,
    old: Option<(String, Attrs)>,
}

impl RenamePage {
    pub fn new(page: i64, new_name: impl Into<String>) -> RenamePage {
        RenamePage {
            page,
            new_name: new_name.into(),
            old: None,
        }
    }
}

impl crate::Command for RenamePage {
    fn label(&self) -> String {
        format!("rename page {} to {:?}", self.page, self.new_name)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        if let Some(reason) = xml_text_refusal("the page name", &self.new_name) {
            bail!("{reason}");
        }
        let p = doc
            .pages
            .iter_mut()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        self.old = Some((p.name.clone(), p.attrs.clone()));
        for key in ["NameU", "Name"] {
            match p.attrs.iter_mut().find(|(k, _)| k == key) {
                Some(slot) => slot.1 = self.new_name.clone(),
                None => p.attrs.push((key.to_string(), self.new_name.clone())),
            }
        }
        p.name = self.new_name.clone();
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let (name, attrs) = self
            .old
            .clone()
            .ok_or_else(|| anyhow::anyhow!("page not yet applied"))?;
        let p = doc
            .pages
            .iter_mut()
            .find(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        p.name = name;
        p.attrs = attrs;
        Ok(())
    }
}

/// Move a page (0-based positions; the pages index order is the only
/// thing that changes — relationships follow their pages).
#[derive(Debug, Clone)]
pub struct MovePage {
    pub from: usize,
    pub to: usize,
}

impl crate::Command for MovePage {
    fn label(&self) -> String {
        format!("move page {} → {}", self.from + 1, self.to + 1)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        move_page(doc, self.from, self.to)
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        // remove(f).insert(t) is undone by the symmetric remove(t).insert(f):
        // the moved element sits at `to`, and re-inserting it at `from`
        // restores the original order.
        move_page(doc, self.to, self.from)
    }
}

fn move_page(doc: &mut Document, from: usize, to: usize) -> Result<()> {
    if from >= doc.pages.len() || to >= doc.pages.len() {
        bail!(
            "page position out of range (have {} pages): {from} → {to}",
            doc.pages.len()
        );
    }
    let page = doc.pages.remove(from);
    doc.pages.insert(to, page);
    Ok(())
}

/// Duplicate a page by ID (#54): a deep clone (shapes, sheet, index
/// children) inserted directly after the source, carrying a fresh page
/// ID, part name, and relationship ID so the writer materializes it as
/// its own part. The name is kept from the source; the caller renames
/// (Visio's UI assigns the next sequential name).
#[derive(Debug, Clone)]
pub struct DuplicatePage {
    pub page: i64,
    id: Option<i64>,
}

impl DuplicatePage {
    pub fn new(page: i64) -> DuplicatePage {
        DuplicatePage { page, id: None }
    }
}

impl crate::Command for DuplicatePage {
    fn label(&self) -> String {
        format!("duplicate page {}", self.page)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let pos = doc
            .pages
            .iter()
            .position(|p| p.id == self.page)
            .ok_or_else(|| anyhow::anyhow!("page {} not found", self.page))?;
        // Fresh identity for the copy; allocations consider the doc
        // before insertion, exactly like AddPage.
        let id = next_page_id(doc);
        let rid = next_page_rid(doc);
        let mut copy = doc.pages[pos].clone();
        copy.id = id;
        copy.part = next_page_part(doc);
        match copy.attrs.iter_mut().find(|(k, _)| k == "ID") {
            Some(slot) => slot.1 = id.to_string(),
            None => copy.attrs.insert(0, ("ID".to_string(), id.to_string())),
        }
        for child in copy.children.iter_mut() {
            if let IndexChild::Rel(attrs) = child {
                for (k, v) in attrs.iter_mut() {
                    if k == "r:id" {
                        *v = rid.clone();
                    }
                }
            }
        }
        self.id = Some(id);
        doc.pages.insert(pos + 1, copy);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let id = self
            .id
            .ok_or_else(|| anyhow::anyhow!("page not yet applied"))?;
        match doc.pages.iter().position(|p| p.id == id) {
            Some(pos) => {
                doc.pages.remove(pos);
                Ok(())
            }
            None => bail!("duplicate page {id} vanished"),
        }
    }
}

// ---------------------------------------------------------------------------
// Connection commands
// ---------------------------------------------------------------------------

/// Add a connection record (glue) to a page or master's `<Connects>`.
#[derive(Debug, Clone)]
pub struct AddConnect {
    pub owner: ConnectsOwner,
    pub connect: Connect,
}

/// The #236 connector touch: Ink on `conn`'s top-level ancestor, with
/// `sub` naming the connector when it is nested — the layer store
/// pairs the connector's own old∪new focused bounds and patches just
/// that region of the group's texture instead of re-rendering it (or
/// the page). Falls back to the page touch when the record's connector
/// does not resolve (stale glue).
fn connector_touch(doc: &Document, page: i64, conn: i64) -> crate::TouchList {
    match crate::scope::top_level_ancestor(doc, page, conn) {
        Some(root) => crate::TouchList {
            pages: vec![],
            shapes: vec![crate::Touched {
                page,
                shape: root,
                touch: crate::Touch::Ink,
                sub: sub_shape(root, conn),
            }],
        },
        None => crate::TouchList::page(page),
    }
}

impl crate::Command for AddConnect {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        // A glue record rides its connector (the record itself never
        // repaints — the route reads it — so the conservative
        // shape-level touch stays). Master-owned records affect every
        // instance of the master; keep the doc-wide default there.
        // The trait default used to dirty every page on every
        // connector authoring step (#236).
        match &self.owner {
            crate::ConnectsOwner::Page(pid) => connector_touch(doc, *pid, self.connect.from_sheet),
            crate::ConnectsOwner::Master(_) => crate::TouchList::all_pages(doc),
        }
    }
    fn label(&self) -> String {
        format!(
            "connect {}:{} → {}:{} on {}",
            self.connect.from_sheet,
            self.connect.from_cell,
            self.connect.to_sheet,
            self.connect.to_cell,
            self.owner
        )
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let mut list = self.owner.read_connects_editable(doc)?;
        // #619: both endpoints must resolve against the owner's
        // shapes — an unresolvable `<Connect>` row is refused where
        // it is authored (the ref-master-missing stance), never saved
        // for the validator to diagnose later (#497). The owner check
        // above keeps this message from masking a missing owner.
        if let Some((name, id)) = self.owner.missing_connect_endpoint(doc, &self.connect) {
            bail!("{name} {id} not found on {}", self.owner);
        }
        list.list.push(self.connect.clone());
        self.owner.host(doc)?.set_connects(&list);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let mut list = self.owner.read_connects_editable(doc)?;
        if let Some(pos) = list.list.iter().position(|c| c == &self.connect) {
            list.list.remove(pos);
        }
        self.owner.host(doc)?.set_connects(&list);
        Ok(())
    }
}

/// Remove the connection at `index` from a page or master's `<Connects>`.
#[derive(Debug, Clone)]
pub struct RemoveConnect {
    pub owner: ConnectsOwner,
    pub index: usize,
    removed: Option<Connect>,
}

impl RemoveConnect {
    pub fn new(owner: ConnectsOwner, index: usize) -> RemoveConnect {
        RemoveConnect {
            owner,
            index,
            removed: None,
        }
    }
}

impl crate::Command for RemoveConnect {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        // Same connector-scoped touch as AddConnect (#236): the
        // removed record rides its connector. The record is known
        // statically pre-apply (read at `index`) and captured at apply.
        let conn = self.removed.clone().or_else(|| {
            self.owner
                .read_connects(doc)
                .ok()
                .and_then(|l| l.list.get(self.index).cloned())
        });
        match (&self.owner, conn) {
            (crate::ConnectsOwner::Page(pid), Some(c)) => connector_touch(doc, *pid, c.from_sheet),
            _ => crate::TouchList::all_pages(doc),
        }
    }
    fn label(&self) -> String {
        format!("remove connection {} from {}", self.index, self.owner)
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let mut list = self.owner.read_connects_editable(doc)?;
        if self.index >= list.list.len() {
            bail!(
                "connection index {} out of range ({} entries)",
                self.index,
                list.list.len()
            );
        }
        self.removed = Some(list.list.remove(self.index));
        self.owner.host(doc)?.set_connects(&list);
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let removed = self
            .removed
            .clone()
            .ok_or_else(|| anyhow::anyhow!("not yet applied"))?;
        let mut list = self.owner.read_connects_editable(doc)?;
        let at = self.index.min(list.list.len());
        list.list.insert(at, removed);
        self.owner.host(doc)?.set_connects(&list);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// ShapeSheet Actions execution (GitHub #25)
// ---------------------------------------------------------------------------

/// Split a formula on top-level `&` (Visio's action chaining),
/// respecting parentheses and double-quoted strings.
fn split_top_level_amp(expr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut cur = String::new();
    for ch in expr.chars() {
        match ch {
            '"' => {
                in_str = !in_str;
                cur.push(ch);
            }
            '(' if !in_str => {
                depth += 1;
                cur.push(ch);
            }
            ')' if !in_str => {
                depth -= 1;
                cur.push(ch);
            }
            '&' if !in_str && depth == 0 => {
                out.push(cur.clone());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

/// Format a numeric cell value the way Visio writes flags and small
/// numbers: integral → no decimal point.
fn fmt_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

/// Build the commands for one ShapeSheet `Actions` row's `Action`
/// formula (GitHub #25): a `SETF(GetRef(target), value)` chain, each
/// term becoming one `SetCell`/`SetRowCell` against `scope` (the
/// instance — masters are never mutated). Values evaluate against
/// `env` (the instance's effective cells). `No Formula` and empty
/// actions return an empty vec (display-only rows); anything else
/// (RUNADDON, RUNMACRO, …) returns `Err` so the caller can defer with
/// a status note.
pub fn shape_action_commands(
    scope: Scope,
    formula: &str,
    env: &vsdx::formula::Env,
) -> Result<Vec<Box<dyn crate::Command>>, String> {
    let f = formula.trim();
    if f.is_empty() || f.eq_ignore_ascii_case("no formula") {
        return Ok(Vec::new());
    }
    let mut cmds: Vec<Box<dyn crate::Command>> = Vec::new();
    for term in split_top_level_amp(f) {
        let term = term.trim();
        let Some(inner) = term
            .strip_prefix("SETF(")
            .or_else(|| term.strip_prefix("setf("))
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            return Err(format!("unsupported action term {term:?}"));
        };
        // First top-level comma splits target from value; the target
        // is GetRef(<cell>) or a bare cell name.
        let inner = inner.trim();
        let (first, rest) = split_top_level_comma(inner);
        let Some(value_str) = rest else {
            return Err(format!("action term has no value: {term:?}"));
        };
        let first = first.trim();
        let target = if let Some(g) = first
            .strip_prefix("GetRef(")
            .or_else(|| first.strip_prefix("getref("))
            .and_then(|rest| rest.strip_suffix(')'))
        {
            g.trim().to_string()
        } else {
            first.to_string()
        };
        let value = match vsdx::formula::eval(value_str.trim(), env) {
            Ok(vsdx::formula::Value::Num(n)) if n.is_finite() => fmt_num(n),
            Ok(vsdx::formula::Value::Str(s)) => s,
            _ => {
                // Only a plain quoted string literal may be stored as a
                // value (quotes stripped); anything else would persist
                // formula text into the cell's V — defer instead.
                let t = value_str.trim();
                t.strip_prefix('"')
                    .and_then(|r| r.strip_suffix('"'))
                    .map(str::to_string)
                    .ok_or_else(|| format!("unsupported action value {t:?}"))?
            }
        };
        let cell = vsdx::model::Cell::value(value.clone());
        // Map the reference spelling to a command. Named-row sections:
        // User/Prop/Scratch — the bare row name (`User.Style`) is the
        // row's Value cell; a trailing cell suffix (`User.Style.Prompt`)
        // targets that row's named cell. Row-0 sections: Para→Paragraph,
        // Char→Character. Anything else is a plain sheet cell
        // (VerticalAlign, Width, …); a dotted or sheet-qualified target
        // (`Actions.Menu`, `ThePage!PageWidth`) no branch maps defers
        // instead of writing a bogus cell name.
        let named_target = |rest: &str| -> Result<(String, String), String> {
            // Row names carry no dots: `Row.Cell`, defaulting the cell
            // to Value. Anything else is not a row we can name.
            match rest.rsplit_once('.') {
                Some((row, cellname)) => {
                    if row.is_empty() || cellname.is_empty() || row.contains('.') {
                        Err(format!("unsupported action target {target:?}"))
                    } else {
                        Ok((row.to_string(), cellname.to_string()))
                    }
                }
                None => Ok((rest.to_string(), "Value".to_string())),
            }
        };
        let cmd: Box<dyn crate::Command> = (|| -> Result<Box<dyn crate::Command>, String> {
            if let Some(rest) = target.strip_prefix("User.") {
                let (row, cellname) = named_target(rest)?;
                Ok(Box::new(SetRowCell::new(
                    scope.clone(),
                    "User",
                    0,
                    RowSel::Named(row),
                    cellname,
                    cell,
                )) as Box<dyn crate::Command>)
            } else if let Some(rest) = target.strip_prefix("Prop.") {
                let (row, cellname) = named_target(rest)?;
                Ok(Box::new(SetRowCell::new(
                    scope.clone(),
                    "Property",
                    0,
                    RowSel::Named(row),
                    cellname,
                    cell,
                )))
            } else if let Some(rest) = target.strip_prefix("Scratch.") {
                let (row, cellname) = named_target(rest)?;
                Ok(Box::new(SetRowCell::new(
                    scope.clone(),
                    "Scratch",
                    0,
                    RowSel::Named(row),
                    cellname,
                    cell,
                )))
            } else if let Some(cellname) = target.strip_prefix("Para.") {
                Ok(Box::new(SetRowCell::new(
                    scope.clone(),
                    "Paragraph",
                    0,
                    RowSel::Ix(0),
                    cellname.to_string(),
                    cell,
                )))
            } else if let Some(cellname) = target.strip_prefix("Char.") {
                Ok(Box::new(SetRowCell::new(
                    scope.clone(),
                    "Character",
                    0,
                    RowSel::Ix(0),
                    cellname.to_string(),
                    cell,
                )))
            } else if target.contains('.') || target.contains('!') {
                Err(format!("unsupported action target {target:?}"))
            } else {
                Ok(Box::new(SetCell::new(scope.clone(), target.clone(), cell)))
            }
        })()?;
        cmds.push(cmd);
    }
    Ok(cmds)
}

/// Split `a,b` on the first top-level comma (parens/quotes respected).
fn split_top_level_comma(s: &str) -> (String, Option<&str>) {
    let mut depth = 0i32;
    let mut in_str = false;
    for (i, ch) in s.char_indices() {
        match ch {
            '"' => in_str = !in_str,
            '(' if !in_str => depth += 1,
            ')' if !in_str => depth -= 1,
            ',' if !in_str && depth == 0 => {
                return (s[..i].to_string(), Some(&s[i + 1..]));
            }
            _ => {}
        }
    }
    (s.to_string(), None)
}

// ---------------------------------------------------------------------------
// Layer commands (live in layers.rs)
// ---------------------------------------------------------------------------

pub use crate::layers::{AddLayer, RemoveLayer, RenameLayer};

// ---------------------------------------------------------------------------
// Composite command
// ---------------------------------------------------------------------------

/// A named group of commands applied as one undo step (Visio's macro
/// analog): a multi-shape move, a resize (four cell edits), a marquee
/// delete.
pub struct Macro {
    pub label: String,
    pub cmds: Vec<Box<dyn crate::Command>>,
    /// How many of the TRAILING children are already undone. A
    /// command whose undo failed part-way is retained for retry
    /// (History keeps it on the undo stack), and the retry must
    /// resume at the child that failed — a completed child's undo
    /// is not always safe to repeat (`SetRowCell::undo` removes a
    /// section it materialized; the rerun finds nothing and
    /// errors). `apply` resets it: applying is transactional, so a
    /// retried apply starts every child from scratch.
    undone: usize,
}

impl Macro {
    pub fn new(label: impl Into<String>, cmds: Vec<Box<dyn crate::Command>>) -> Macro {
        Macro {
            label: label.into(),
            cmds,
            undone: 0,
        }
    }
}

impl crate::Command for Macro {
    fn touched(&self, doc: &Document) -> crate::TouchList {
        let mut all = crate::TouchList::none();
        for cmd in &self.cmds {
            all.merge(cmd.touched(doc));
        }
        all
    }

    fn label(&self) -> String {
        self.label.clone()
    }
    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        // Transactional: a failing child rolls back the children that
        // already ran (reverse order), so no partial changes stick
        // outside the undo history — and a retry of the whole apply
        // starts every child from scratch.
        self.undone = 0;
        for i in 0..self.cmds.len() {
            if let Err(e) = self.cmds[i].apply(doc) {
                for c in self.cmds[..i].iter_mut().rev() {
                    let _ = c.undo(doc);
                }
                return Err(e);
            }
        }
        Ok(())
    }
    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        // Reverse order: later commands may depend on earlier state.
        // The trailing `undone` children are skipped, so an undo
        // retried after a failure resumes at the child that failed
        // instead of rerunning child undos that already ran.
        for i in (0..self.cmds.len() - self.undone).rev() {
            self.cmds[i].undo(doc)?;
            self.undone = self.cmds.len() - i;
        }
        Ok(())
    }
}

/// The top-level shape a sub-shape index path lives under: `path[0]`
/// indexes the page's top-level list (the same convention RemoveShape
/// captures).
fn path_root(page: &vsdx::model::Page, path: &[usize]) -> i64 {
    page.shapes.get(path[0]).map(|s| s.id).unwrap_or(-1)
}
