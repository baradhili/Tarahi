//! Data linking (#32 W2.4): the binding commands. One recordset row
//! links onto one shape as ONE undoable batch with two halves —
//!
//! - the **shape side**: one minted `Row N='_VisDM_<ColumnNameID>'`
//!   per recordset column in the shape's `Property` section, built
//!   from [`SetRowCell`] writes so the whole #196/#433 materialization
//!   and exact-restore machinery (inherited-section seeding, either
//!   shape-data spelling, tombstones, row addressing) is the same
//!   machinery the Shape Data dialog rides;
//! - the **container side**: the `RowMap{RowID, PageID, ShapeID}`
//!   binding record and the placed row's
//!   `RowKeyValue{RowID, Value}` on the `PrimaryKey` — the
//!   witness's placed-row asymmetry (both list placed rows only;
//!   the ADO cache holds every row).
//!
//! The row is identified by its **primary-key value**, resolved
//! against the recordset's `PrimaryKey` column through the ADO
//! snapshot cache: linking is keyed, not positional, so a refresh
//! (W2.6) re-resolves the same row after row add/remove. The
//! evidence base is `Analysis/data-linking-parts.md` (outer repo);
//! every cell value and the minted-row anatomy below are the
//! witnessed ones, with this crate's authored decisions recorded
//! where the witness could not discriminate.

use anyhow::{bail, Context as _, Result};
use vsdx::model::{AdoCache, CacheRow, Cell, DataParts, Document, RowKeyValue, RowMap};

use crate::commands::{Macro, RowSel, SetRowCell};
use crate::scope::Scope;

/// The synthetic RowID attribute every ADO cache schema leads with
/// (`c0` under the internal name `_Visio_RowID_`, witnessed) — the
/// attribute a cached `z:row` carries its RowID in.
const ROWID_ATTR: &str = "c0";

/// One attribute of a cached row or a modeled element.
fn attr_of<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// Build one row→shape link as a single undoable batch (#32 W2.4).
///
/// `recordset_id` selects the `DataRecordSet` in the document's data
/// parts; `key_value` is the row's primary-key value, matched exactly
/// (text equality — the cache stores the rendered form, and that
/// rendered text is what a key IS to this model) against the
/// `PrimaryKey` column; `scope` must address a shape
/// (`page:N/shape:M` — its page and shape IDs land in the `RowMap`).
///
/// The batch mints/refreshes one `_VisDM_<ColumnNameID>` Property row
/// per column (all of them — Visio links every column of the
/// recordset, the witness's six linked shapes each carry all five
/// minted rows) and writes the container records. Applying it twice
/// or re-linking the same row is idempotent: the minted cells replace
/// in place, and no duplicate `RowMap`/`RowKeyValue` lands. Linking a
/// DIFFERENT row onto a shape that already holds one binding of this
/// recordset REPLACES it — the cardinality rule runs one row → many
/// shapes, never many rows → one shape.
///
/// The same-name reuse the witness recorded (the `Owner` column
/// landing on an unprefixed `Row N='Owner'`) stays UNimplemented:
/// one sample cannot discriminate a pre-existing-row match from a
/// linking-time rule, and the W0 note defers the call to a second
/// corpus file or an oracle round. This path mints `_VisDM_` rows
/// always, the D1 commitment.
pub fn link_data_row(
    doc: &Document,
    recordset_id: i64,
    key_value: &str,
    scope: Scope,
) -> Result<Macro> {
    let Scope::Shape { page, shape } = scope else {
        bail!("a data link targets a shape — use page:N/shape:M, not {scope}");
    };
    let (row_id, minted) = resolve_row(doc, recordset_id, key_value)?;
    let mut cmds: Vec<Box<dyn crate::Command>> = vec![Box::new(LinkRowRecords::new(
        recordset_id,
        row_id,
        page,
        shape,
        key_value.to_string(),
    ))];
    for (row_name, cells) in minted {
        for (cell_name, cell) in cells {
            cmds.push(Box::new(SetRowCell::new(
                scope.clone(),
                "Property",
                0,
                RowSel::Named(row_name.clone()),
                cell_name,
                cell,
            )));
        }
    }
    Ok(Macro::new(
        format!("link recordset {recordset_id} row {row_id} (key {key_value:?}) onto {scope}"),
        cmds,
    ))
}

/// One minted row's cells: the row name and its (cell name, cell)
/// pairs in the witnessed order.
type MintedRow = (String, Vec<(&'static str, Cell)>);

/// The linkage inputs every linking path shares (W2.4's one-row
/// resolver and W2.5's matcher below): the recordset, its columns,
/// its `PrimaryKey` column name, and the modeled snapshot cache —
/// with the same refusals (no data parts, unknown recordset, no
/// DataColumns, keyless recordset, foreign key column, unresolved
/// cache part, duplicate column names).
fn recordset_link_inputs<'a>(
    doc: &'a Document,
    recordset_id: i64,
) -> Result<(
    &'a vsdx::model::DataRecordSet,
    &'a vsdx::model::DataColumns,
    &'a str,
    &'a AdoCache,
)> {
    let data = doc.data_parts.as_ref().ok_or_else(|| {
        anyhow::anyhow!("the document carries no data-linking parts — import a recordset first")
    })?;
    let rs = data
        .recordsets
        .iter()
        .find(|r| r.id == recordset_id)
        .ok_or_else(|| anyhow::anyhow!("no data recordset with ID {recordset_id}"))?;
    let columns = rs
        .columns
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("recordset {recordset_id} carries no DataColumns"))?;
    // Borrows straight from the recordset so the name lives as long
    // as the inputs do.
    let key_col: &'a str = rs
        .primary_key
        .as_ref()
        .and_then(|k| k.column_name_id.as_deref())
        .ok_or_else(|| {
            anyhow::anyhow!("recordset {recordset_id} carries no PrimaryKey — linking requires one")
        })?;
    if !columns.columns.iter().any(|c| c.column_name_id == key_col) {
        bail!("the PrimaryKey column {key_col:?} is not among the recordset's columns");
    }
    let cache_part = rs.cache_part.as_deref().ok_or_else(|| {
        anyhow::anyhow!("recordset {recordset_id}'s snapshot cache did not resolve")
    })?;
    let cache = data
        .caches
        .iter()
        .find(|c| c.part == cache_part)
        .ok_or_else(|| anyhow::anyhow!("the snapshot cache {cache_part} is not modeled"))?;
    // Duplicate column names would mint two rows of one name — the
    // second write silently landing in the first's row. Import-time
    // authoring rejects them; a foreign package carrying them is
    // refused here rather than merged.
    let mut seen: Vec<&str> = Vec::new();
    for column in &columns.columns {
        if seen.contains(&column.column_name_id.as_str()) {
            bail!(
                "the recordset carries duplicate column name {:?} — \
                 columns must be distinct to link",
                column.column_name_id
            );
        }
        seen.push(&column.column_name_id);
    }
    Ok((rs, columns, key_col, cache))
}

/// Resolve `key_value` against recordset `recordset_id`'s
/// `PrimaryKey` column and read the matched cache row — the row's
/// RowID plus the minted-row cells per column.
fn resolve_row(
    doc: &Document,
    recordset_id: i64,
    key_value: &str,
) -> Result<(i64, Vec<MintedRow>)> {
    let (_rs, columns, key_col, cache) = recordset_link_inputs(doc, recordset_id)?;
    // The keyed lookup: rows whose key-column attribute is exactly
    // the asked value. Zero is a miss, two-plus a broken key.
    let matches: Vec<&CacheRow> = cache
        .rows
        .iter()
        .filter(|row| attr_of(&row.attrs, key_col) == Some(key_value))
        .collect();
    let row = match matches.as_slice() {
        [one] => *one,
        [] => bail!("no cached row of recordset {recordset_id} keys {key_col}={key_value:?}"),
        many => bail!(
            "{} cached rows of recordset {recordset_id} key {key_col}={key_value:?} \
             — the PrimaryKey column is not unique",
            many.len()
        ),
    };
    let row_id: i64 = attr_of(&row.attrs, ROWID_ATTR)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "a cached row keying {key_col}={key_value:?} carries no readable \
                 RowID attribute ({ROWID_ATTR})"
            )
        })?;
    let minted = columns
        .columns
        .iter()
        .map(|column| {
            let value = attr_of(&row.attrs, &column.column_name_id);
            (
                format!("_VisDM_{}", column.column_name_id),
                minted_cells(&column.column_name_id, column.data_type.as_deref(), value),
            )
        })
        .collect();
    Ok((row_id, minted))
}

/// The minted row's cells, in the witnessed order — Value, Prompt,
/// Label, Format, SortKey, Type, Invisible, Verify, DataLinked,
/// LangID, Calendar (`page1.xml` of the corpus fixture, identical on
/// all six linked shapes). Authored decisions where the witness
/// carried author state or nothing at all:
///
/// - **`LangID` `en-US`** — the crate's fixed locale (W2.2's decision
///   on the same field; the witness's `en-AU` was its author's).
/// - **An absent cache cell** (the ADO null) mints `V=''` — keeping
///   the column's unit convention (`U='STR'` on strings). No witness
///   carries an empty linked value; recorded as this path's call.
/// - `Type` mirrors the `DataColumn@DataType`: `"2"` numeric, `"0"`
///   string — and only the STRING spelling carries `F='No Formula'`,
///   exactly as witnessed.
fn minted_cells(
    column_name: &str,
    data_type: Option<&str>,
    value: Option<&str>,
) -> Vec<(&'static str, Cell)> {
    let numeric = data_type == Some("2");
    let plain = |v: &str| Cell {
        v: Some(v.to_string()),
        ..Cell::default()
    };
    let no_formula = |v: &str| Cell {
        v: Some(v.to_string()),
        f: Some("No Formula".to_string()),
        ..Cell::default()
    };
    // Value: the cached text as-is — numbers bare, strings `U='STR'`
    // (witnessed on every linked row).
    let value_cell = Cell {
        v: Some(value.unwrap_or_default().to_string()),
        u: if numeric {
            None
        } else {
            Some("STR".to_string())
        },
        ..Cell::default()
    };
    vec![
        ("Value", value_cell),
        ("Prompt", no_formula("")),
        // Label keeps the human name — what the Shape Data dialog
        // shows; the `_VisDM_` spelling is the row's identity, not
        // its display.
        ("Label", plain(column_name)),
        ("Format", no_formula("")),
        ("SortKey", no_formula("")),
        ("Type", if numeric { plain("2") } else { no_formula("0") }),
        ("Invisible", no_formula("0")),
        ("Verify", no_formula("0")),
        ("DataLinked", plain("1")),
        ("LangID", plain("en-US")),
        ("Calendar", no_formula("0")),
    ]
}

/// One matched shape of an [`auto_link`] run: the (page, shape) pair
/// and the cached row its field value keyed.
pub struct AutoLinkHit {
    pub page: i64,
    pub shape: i64,
    pub row_id: i64,
    pub key_value: String,
}

/// What [`auto_link`] planned: the one batch to apply and the match
/// report the driver prints (#32 W2.5).
pub struct AutoLink {
    /// ONE undoable batch — every matched shape's [`link_data_row`]
    /// batch, in document order. Visio's Automatically Link is one
    /// operation, so one undo unlinks every shape it linked.
    pub cmd: Macro,
    /// The `PrimaryKey` column the match ran by.
    pub key_column: String,
    /// Matched shapes, in document order.
    pub linked: Vec<AutoLinkHit>,
    /// Shapes examined but not linked, with the field value read:
    /// `None` when the shape carries no live row of the matched name,
    /// `Some("")` when the row's Value is empty — neither is a key.
    pub unmatched: Vec<(i64, i64, Option<String>)>,
}

/// The Automatic Link analog (#32 W2.5): key-based match of
/// recordset rows against existing shapes, applying W2.4. Every
/// shape — every page, sub-shapes included, document order — whose
/// shape-data row `row_name` carries a `Value` exactly equal to one
/// cached row's `PrimaryKey` value gets the full [`link_data_row`]
/// batch (minted `_VisDM_` rows, `RowMap`, `RowKeyValue`).
///
/// The match is text equality, the same keying W2.4 resolves rows
/// by; a shape whose field matches no row, or carries no live row of
/// the name, or an empty Value, is reported unmatched — never
/// silently skipped (the spec's Visio risk). Rows whose key cell is
/// the ADO null or empty do not participate: an empty value is not a
/// key, and matching valueless shapes against keyless rows would
/// link by nothing. A key value keying MORE than one row refuses the
/// whole match — the PrimaryKey is the recordset's identity, and an
/// ambiguous one is broken for every consumer (refresh included,
/// W2.6), not just the shapes that happened to hit it.
pub fn auto_link(doc: &Document, recordset_id: i64, row_name: &str) -> Result<AutoLink> {
    let (_rs, _columns, key_col, cache) = recordset_link_inputs(doc, recordset_id)?;
    // The key map: rendered key text → (RowID, occurrences). Built in
    // row order so the duplicate refusal names the FIRST duplicated
    // value deterministically.
    let mut key_map: std::collections::HashMap<&str, (i64, usize)> =
        std::collections::HashMap::with_capacity(cache.rows.len());
    for row in &cache.rows {
        let Some(value) = attr_of(&row.attrs, key_col) else {
            continue; // the ADO null — the row carries no key
        };
        if value.is_empty() {
            continue;
        }
        let entry = key_map.entry(value).or_insert((0, 0));
        if entry.1 == 0 {
            let row_id: i64 = attr_of(&row.attrs, ROWID_ATTR)
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "a cached row keying {key_col}={value:?} carries no readable \
                         RowID attribute ({ROWID_ATTR})"
                    )
                })?;
            entry.0 = row_id;
        }
        entry.1 += 1;
    }
    if let Some((_, value)) = cache
        .rows
        .iter()
        .filter_map(|row| attr_of(&row.attrs, key_col).map(|v| (row, v)))
        .find(|(_, v)| key_map.get(v).is_some_and(|(_, n)| *n > 1))
    {
        let &(_, n) = key_map.get(value).expect("the counting pass entered it");
        bail!(
            "{n} cached rows of recordset {recordset_id} key {key_col}={value:?} \
             — the PrimaryKey column is not unique"
        );
    }
    // The candidates: every shape of every page's tree, pre-order.
    let mut targets: Vec<(i64, &vsdx::model::Shape)> = Vec::new();
    for page in &doc.pages {
        collect_shapes(&page.shapes, page.id, &mut targets);
    }
    let mut cmds: Vec<Box<dyn crate::Command>> = Vec::new();
    let mut linked = Vec::new();
    let mut unmatched = Vec::new();
    for (page_id, shape) in targets {
        let value = shape_field_value(doc, page_id, shape, row_name);
        if let Some(key_value) = value.as_deref().filter(|v| !v.is_empty()) {
            // Every count is 1 here — duplicates refused the whole
            // match above.
            if let Some(&(row_id, _count)) = key_map.get(key_value) {
                let scope = Scope::Shape {
                    page: page_id,
                    shape: shape.id,
                };
                cmds.push(Box::new(link_data_row(
                    doc,
                    recordset_id,
                    key_value,
                    scope,
                )?));
                linked.push(AutoLinkHit {
                    page: page_id,
                    shape: shape.id,
                    row_id,
                    key_value: key_value.to_string(),
                });
                continue;
            }
        }
        unmatched.push((page_id, shape.id, value));
    }
    Ok(AutoLink {
        cmd: Macro::new(
            format!(
                "automatic link recordset {recordset_id} by {row_name} \
                 onto {} shape(s)",
                linked.len()
            ),
            cmds,
        ),
        key_column: key_col.to_string(),
        linked,
        unmatched,
    })
}

/// Every shape of a page's tree in document order, sub-shapes
/// included (pre-order) — the automatic link's candidate set. Master
/// shapes are not candidates: they are not page shapes, and Visio
/// links instances, not definitions.
fn collect_shapes<'a>(
    shapes: &'a [vsdx::model::Shape],
    page: i64,
    out: &mut Vec<(i64, &'a vsdx::model::Shape)>,
) {
    for shape in shapes {
        out.push((page, shape));
        collect_shapes(&shape.sub_shapes, page, out);
    }
}

/// The shape's `Value` for one shape-data row NAME — the match side
/// of the automatic link.
fn shape_field_value(
    doc: &Document,
    page: i64,
    shape: &vsdx::model::Shape,
    name: &str,
) -> Option<String> {
    claimed_row(doc, page, shape, name)?
        .cell("Value")
        .and_then(|c| c.v.clone())
}

/// The row of `name` the claim order resolves to — the order the
/// Shape Data dialog reads (#433): the instance's own rows before
/// its inherited master-side ones, canonical `Property` before
/// legacy `Prop`, the FIRST row of the name claiming it whether
/// live or deleted (a canonical tombstone hides a lower-precedence
/// live row, Find's order, #293). `None` when nothing carries the
/// name or the claiming row is deleted.
///
/// The master side: `MasterShape` set names the exact master
/// sub-shape ([`Document::instance_source`] resolves it, including
/// the grouped-child chain where only the enclosing group carries
/// `Master` — the corpus witness's sub-shape layout); `Master` set
/// WITHOUT `MasterShape` claims through EVERY root/sibling shape of
/// the master, in order — the dialog's flat collect, so a row on a
/// later root reads like one on the first (CodeRabbit round on
/// PR #607); neither attribute walks the enclosing-group chain.
fn claimed_row<'a>(
    doc: &'a Document,
    page: i64,
    shape: &'a vsdx::model::Shape,
    name: &str,
) -> Option<&'a vsdx::model::Row> {
    match claimed_row_full(doc, page, shape, name) {
        SheetClaim::Live(row) => Some(row),
        // The first row of the name in the walk claims it whether
        // live or deleted — a tombstone HIDES the name from every
        // lower-precedence sheet instead of letting their rows
        // resurface (#293).
        SheetClaim::Dead | SheetClaim::Missing => None,
    }
}

/// What one ordered sheet-walk found for a row name — the walk's
/// unit, so a DEAD claim stops it where a missing one continues.
enum SheetClaim<'a> {
    /// The first row of the name, live.
    Live(&'a vsdx::model::Row),
    /// The first row of the name is deleted — the name is claimed
    /// dead; lower-precedence sheets do not get a turn.
    Dead,
    /// No sheet in this stretch carries the name.
    Missing,
}

/// [`claimed_row`]'s walk: the instance sheet first, then the master
/// side by shape attributes (see [`claimed_row`]'s doc comment for
/// the precedence rules).
fn claimed_row_full<'a>(
    doc: &'a Document,
    page: i64,
    shape: &'a vsdx::model::Shape,
    name: &str,
) -> SheetClaim<'a> {
    let of_sheet = |sheet: &'a vsdx::model::Sheet| -> SheetClaim<'a> {
        match sheet
            .shape_data_sections()
            .iter()
            .flat_map(|sec| sec.rows.iter())
            .find(|r| r.n.as_deref() == Some(name))
        {
            Some(row) if !row.is_deleted() => SheetClaim::Live(row),
            Some(_) => SheetClaim::Dead,
            None => SheetClaim::Missing,
        }
    };
    match of_sheet(&shape.sheet) {
        SheetClaim::Missing => {}
        found => return found,
    }
    match (shape.master, shape.master_shape) {
        // `instance_source` only consults the ancestor chain for a
        // shape with no Master of its own — pass an empty one here
        // (the bare unit-test shapes live on no page). An unresolvable
        // source is a Missing claim, not an error: nothing carried
        // the name.
        (Some(_), Some(_)) => doc
            .instance_source(shape, &[])
            .map(|src| of_sheet(&src.sheet))
            .unwrap_or(SheetClaim::Missing),
        (Some(mid), None) => {
            // Every root/sibling shape in order; the FIRST to carry
            // the name claims it — live or dead.
            let mut claim = SheetClaim::Missing;
            if let Some(master) = doc.master(mid) {
                for root in &master.shapes {
                    claim = of_sheet(&root.sheet);
                    if !matches!(claim, SheetClaim::Missing) {
                        break;
                    }
                }
            }
            claim
        }
        (None, _) => crate::scope::shape_chain(doc, page, shape.id)
            .ok()
            .and_then(|chain| doc.instance_source(shape, &chain))
            .map(|src| of_sheet(&src.sheet))
            .unwrap_or(SheetClaim::Missing),
    }
}

/// The container-side half of one link (#32 W2.4): the `RowMap`
/// binding record and the placed row's `RowKeyValue` on the
/// `PrimaryKey`. Both append only when absent — the cardinality rule
/// is one row → many shapes (a second shape linking the same row adds
/// a `RowMap`, never a second `RowKeyValue`), and re-linking the same
/// pair adds nothing; a link of a different row onto this shape
/// replaces its prior binding (see [`Self::apply`]).
struct LinkRowRecords {
    recordset_id: i64,
    row_id: i64,
    page_id: i64,
    shape_id: i64,
    key_value: String,
    /// What THIS apply changed, captured at first apply for exact
    /// restore — a delta, never a snapshot of the whole tables: an
    /// automatic link (W2.5) stacks one `LinkRowRecords` per matched
    /// shape inside one Macro, and per-command full-table clones
    /// would retain N(N−1)/2 copies of the growing binding tables
    /// (CodeRabbit round on PR #607). Redo reuses the delta — undo
    /// restores exactly the pre-apply state, so the re-apply repeats
    /// the same changes.
    undo: Option<LinkUndoDelta>,
}

/// The undo half of [`LinkRowRecords`]: only the rows this one
/// command removed (at their original indices, for exact-order
/// reinsertion) and whether it appended its own `RowMap` /
/// `RowKeyValue` (idempotent re-applies push neither).
struct LinkUndoDelta {
    /// The replaced bindings this apply removed, at their original
    /// indices (ascending).
    dropped_maps: Vec<(usize, RowMap)>,
    /// The orphaned `RowKeyValue`s removed with them, at their
    /// original indices (ascending).
    dropped_values: Vec<(usize, RowKeyValue)>,
    /// Whether this apply appended the binding's own `RowMap` /
    /// `RowKeyValue`.
    pushed_map: bool,
    pushed_value: bool,
}

impl LinkRowRecords {
    fn new(
        recordset_id: i64,
        row_id: i64,
        page_id: i64,
        shape_id: i64,
        key_value: String,
    ) -> LinkRowRecords {
        LinkRowRecords {
            recordset_id,
            row_id,
            page_id,
            shape_id,
            key_value,
            undo: None,
        }
    }

    /// The recordset the command writes, with a shared error shape.
    fn recordset(data: &mut DataParts, id: i64) -> Result<&mut vsdx::model::DataRecordSet> {
        data.recordsets
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("no data recordset with ID {id}"))
    }
}

impl crate::Command for LinkRowRecords {
    fn label(&self) -> String {
        format!(
            "link recordset {} row {} records (RowMap/RowKeyValue)",
            self.recordset_id, self.row_id
        )
    }

    /// The records change no ink — the minted Property rows (the
    /// batch's other half) are what the canvas sees. A consumer that
    /// renders from the binding records directly (#116's data
    /// graphics) will refine this then.
    fn touched(&self, _doc: &Document) -> crate::TouchList {
        crate::TouchList::none()
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let data = doc
            .data_parts
            .as_mut()
            .context("the document carries no data-linking parts")?;
        let rs = Self::recordset(data, self.recordset_id)?;
        let key = rs.primary_key.as_mut().ok_or_else(|| {
            anyhow::anyhow!("recordset {} carries no PrimaryKey", self.recordset_id)
        })?;
        // The cardinality rule's other half: many rows ↛ one shape.
        // A link of a DIFFERENT row onto this shape REPLACES the
        // shape's existing binding (CodeRabbit round 1) — the minted
        // Property rows this batch writes already carry the new
        // row's values, so keeping the old RowMap would claim a
        // binding the shape no longer shows and a later refresh
        // (W2.6) would fight over the same rows. The removed rows
        // are captured at their ORIGINAL INDICES so undo can
        // reinsert them exactly where they lived.
        let dropped_maps: Vec<(usize, RowMap)> = rs
            .row_maps
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                m.page_id == self.page_id && m.shape_id == self.shape_id && m.row_id != self.row_id
            })
            .map(|(i, m)| (i, m.clone()))
            .collect();
        let replaced: Vec<i64> = dropped_maps.iter().map(|(_, m)| m.row_id).collect();
        let mut dropped_values: Vec<(usize, RowKeyValue)> = Vec::new();
        if !replaced.is_empty() {
            rs.row_maps.retain(|m| {
                !(m.page_id == self.page_id
                    && m.shape_id == self.shape_id
                    && m.row_id != self.row_id)
            });
            // A replaced row's RowKeyValue goes with its binding —
            // the witness lists placed rows only — unless another
            // shape still holds the row. Only the replaced rows are
            // touched: a foreign RowKeyValue nothing maps is not
            // ours to drop.
            //
            // The orphans are captured in ONE ascending pass over
            // the ORIGINAL list — every record of every orphaned row: a
            // foreign package can bind one shape to several rows
            // and can repeat a RowKeyValue (the parser keeps both),
            // and a capture that walked the shortening list recorded
            // shifted indices (an undo panic) while a first-match
            // lookup dropped the repeat records (CodeRabbit round
            // on PR #607).
            let orphaned: Vec<i64> = replaced
                .into_iter()
                .filter(|old| !rs.row_maps.iter().any(|m| m.row_id == *old))
                .collect();
            dropped_values = key
                .row_values
                .iter()
                .enumerate()
                .filter(|(_, v)| orphaned.contains(&v.row_id))
                .map(|(i, v)| (i, v.clone()))
                .collect();
            key.row_values.retain(|v| !orphaned.contains(&v.row_id));
        }
        let pushed_map = !rs.row_maps.iter().any(|m| {
            m.row_id == self.row_id && m.page_id == self.page_id && m.shape_id == self.shape_id
        });
        if pushed_map {
            rs.row_maps.push(RowMap {
                row_id: self.row_id,
                page_id: self.page_id,
                shape_id: self.shape_id,
                attrs: Vec::new(),
            });
        }
        let pushed_value = !key.row_values.iter().any(|v| v.row_id == self.row_id);
        if pushed_value {
            key.row_values.push(RowKeyValue {
                row_id: self.row_id,
                value: self.key_value.clone(),
                attrs: Vec::new(),
            });
        }
        self.undo.get_or_insert(LinkUndoDelta {
            dropped_maps,
            dropped_values,
            pushed_map,
            pushed_value,
        });
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let Some(delta) = self.undo.take() else {
            return Ok(());
        };
        let data = doc
            .data_parts
            .as_mut()
            .context("the document carries no data-linking parts")?;
        let rs = Self::recordset(data, self.recordset_id)?;
        // This command's own records are the LAST entries when its
        // undo runs — Macro and History both undo in reverse order,
        // so every later command's effects are already gone and the
        // state is exactly this command's post-apply one. Pop ours,
        // then reinsert what we dropped at the original index,
        // ascending — removing at recorded indices and reinserting
        // ascending restores the original order exactly.
        if delta.pushed_map {
            rs.row_maps.pop();
        }
        for (i, m) in delta.dropped_maps {
            rs.row_maps.insert(i, m);
        }
        if let Some(key) = rs.primary_key.as_mut() {
            if delta.pushed_value {
                key.row_values.pop();
            }
            for (i, v) in delta.dropped_values {
                key.row_values.insert(i, v);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command as _;
    use vsdx::model::{AdoCache, DataColumn, DataColumns, DataRecordSet, PrimaryKey};

    /// A two-column recordset (one numeric, one string) with two
    /// cached rows, built in code — the resolver's whole input
    /// surface without a package.
    fn doc_with_parts() -> Document {
        Document {
            data_parts: Some(DataParts {
                recordsets: vec![DataRecordSet {
                    id: 1,
                    columns: Some(DataColumns {
                        columns: vec![
                            DataColumn {
                                column_name_id: "Step_ID".into(),
                                data_type: Some("2".into()),
                                ..Default::default()
                            },
                            DataColumn {
                                column_name_id: "Name".into(),
                                ..Default::default()
                            },
                        ],
                        ..Default::default()
                    }),
                    primary_key: Some(PrimaryKey {
                        column_name_id: Some("Step_ID".into()),
                        ..Default::default()
                    }),
                    cache_part: Some("visio/data/recordset1.xml".into()),
                    ..Default::default()
                }],
                caches: vec![AdoCache {
                    part: "visio/data/recordset1.xml".into(),
                    rows: vec![
                        CacheRow {
                            attrs: vec![
                                ("c0".into(), "1".into()),
                                ("Step_ID".into(), "100".into()),
                                ("Name".into(), "Draft".into()),
                            ],
                        },
                        CacheRow {
                            attrs: vec![
                                ("c0".into(), "2".into()),
                                ("Step_ID".into(), "200".into()),
                                // The Name cell is the ADO null — absent.
                            ],
                        },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn resolution_reads_the_keyed_row_and_columns() {
        let doc = doc_with_parts();
        let (row_id, minted) = resolve_row(&doc, 1, "200").unwrap();
        assert_eq!(row_id, 2);
        assert_eq!(minted.len(), 2);
        assert_eq!(minted[0].0, "_VisDM_Step_ID");
        assert_eq!(minted[1].0, "_VisDM_Name");
        // Numeric column bare, string column STR — including on the
        // absent (ADO null) cell.
        let (_, value) = minted[1].1.iter().find(|(n, _)| *n == "Value").unwrap();
        assert_eq!(value.v.as_deref(), Some(""));
        assert_eq!(value.u.as_deref(), Some("STR"));
    }

    #[test]
    fn resolution_errors_carry_the_miss() {
        let doc = doc_with_parts();
        // No data parts at all.
        let bare = Document::default();
        assert!(resolve_row(&bare, 1, "200").is_err());
        // Unknown recordset.
        assert!(resolve_row(&doc, 9, "200").is_err());
        // Key miss and key ambiguity.
        assert!(resolve_row(&doc, 1, "999").is_err());
        let mut ambiguous = doc_with_parts();
        let data = ambiguous.data_parts.as_mut().unwrap();
        data.caches[0].rows.push(CacheRow {
            attrs: vec![("c0".into(), "3".into()), ("Step_ID".into(), "200".into())],
        });
        assert!(resolve_row(&ambiguous, 1, "200").is_err());
        // No PrimaryKey, key column not among the columns, no cache
        // part, a row without its c0, and duplicate column names.
        let mut no_key = doc_with_parts();
        no_key.data_parts.as_mut().unwrap().recordsets[0].primary_key = None;
        assert!(resolve_row(&no_key, 1, "200").is_err());
        let mut foreign_key = doc_with_parts();
        foreign_key.data_parts.as_mut().unwrap().recordsets[0]
            .primary_key
            .as_mut()
            .unwrap()
            .column_name_id = Some("Nope".into());
        assert!(resolve_row(&foreign_key, 1, "200").is_err());
        let mut no_cache = doc_with_parts();
        no_cache.data_parts.as_mut().unwrap().recordsets[0].cache_part = None;
        assert!(resolve_row(&no_cache, 1, "200").is_err());
        let mut no_c0 = doc_with_parts();
        no_c0.data_parts.as_mut().unwrap().caches[0].rows[0]
            .attrs
            .retain(|(k, _)| k != "c0");
        assert!(resolve_row(&no_c0, 1, "100").is_err());
        let mut dup = doc_with_parts();
        dup.data_parts.as_mut().unwrap().recordsets[0]
            .columns
            .as_mut()
            .unwrap()
            .columns
            .push(DataColumn {
                column_name_id: "Name".into(),
                ..Default::default()
            });
        assert!(resolve_row(&dup, 1, "200").is_err());
    }

    #[test]
    fn minted_anatomy_matches_the_witness() {
        // Numeric: Value bare, Type '2' WITHOUT F (the witnessed
        // asymmetry).
        let cells = minted_cells("Step_ID", Some("2"), Some("700"));
        let names: Vec<_> = cells.iter().map(|(n, _)| *n).collect();
        assert_eq!(
            names,
            vec![
                "Value",
                "Prompt",
                "Label",
                "Format",
                "SortKey",
                "Type",
                "Invisible",
                "Verify",
                "DataLinked",
                "LangID",
                "Calendar"
            ]
        );
        let get = |n: &str| cells.iter().find(|(k, _)| *k == n).unwrap().1.clone();
        assert_eq!(get("Value").v.as_deref(), Some("700"));
        assert_eq!(get("Value").u, None);
        assert_eq!(get("Label").v.as_deref(), Some("Step_ID"));
        assert_eq!(get("Type").v.as_deref(), Some("2"));
        assert_eq!(get("Type").f, None);
        assert_eq!(get("Prompt").v.as_deref(), Some(""));
        assert_eq!(get("Prompt").f.as_deref(), Some("No Formula"));
        assert_eq!(get("DataLinked").v.as_deref(), Some("1"));
        assert_eq!(get("LangID").v.as_deref(), Some("en-US"));
        // String: Value carries STR, Type '0' WITH F.
        let cells = minted_cells("Name", None, Some("Draft"));
        let get = |n: &str| cells.iter().find(|(k, _)| *k == n).unwrap().1.clone();
        assert_eq!(get("Value").v.as_deref(), Some("Draft"));
        assert_eq!(get("Value").u.as_deref(), Some("STR"));
        assert_eq!(get("Type").v.as_deref(), Some("0"));
        assert_eq!(get("Type").f.as_deref(), Some("No Formula"));
    }

    #[test]
    fn container_records_apply_undo_and_stay_idempotent() {
        let mut doc = doc_with_parts();
        let mut cmd = LinkRowRecords::new(1, 2, 0, 5, "200".into());
        cmd.apply(&mut doc).unwrap();
        {
            let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
            assert_eq!(rs.row_maps.len(), 1);
            assert_eq!(
                (
                    rs.row_maps[0].row_id,
                    rs.row_maps[0].page_id,
                    rs.row_maps[0].shape_id
                ),
                (2, 0, 5)
            );
            assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 1);
            assert_eq!(rs.primary_key.as_ref().unwrap().row_values[0].value, "200");
        }
        // Idempotent: a second apply adds no duplicates (the
        // one-row-many-shapes rule keeps RowKeyValue singleton).
        cmd.apply(&mut doc).unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps.len(), 1);
        assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 1);
        // Another shape linking the SAME row: a second RowMap, still
        // one RowKeyValue.
        let mut other = LinkRowRecords::new(1, 2, 0, 6, "200".into());
        other.apply(&mut doc).unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps.len(), 2);
        assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 1);
        // Undo in reverse order restores the empty lists exactly.
        other.undo(&mut doc).unwrap();
        cmd.undo(&mut doc).unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        assert!(rs.row_maps.is_empty());
        assert!(rs.primary_key.as_ref().unwrap().row_values.is_empty());
        // A redo-shaped re-apply works after undo.
        cmd.apply(&mut doc).unwrap();
        assert_eq!(
            doc.data_parts.as_ref().unwrap().recordsets[0]
                .row_maps
                .len(),
            1
        );
    }

    #[test]
    fn linking_another_row_replaces_the_shapes_binding() {
        // Many rows ↛ one shape: shape 5 linked to row 2, then row 1
        // — the RowMap is REPLACED, and the orphaned row's
        // RowKeyValue goes with it (CodeRabbit round 1).
        let mut doc = doc_with_parts();
        LinkRowRecords::new(1, 2, 0, 5, "200".into())
            .apply(&mut doc)
            .unwrap();
        LinkRowRecords::new(1, 1, 0, 5, "100".into())
            .apply(&mut doc)
            .unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps.len(), 1);
        assert_eq!(rs.row_maps[0].row_id, 1);
        let values: Vec<_> = rs
            .primary_key
            .as_ref()
            .unwrap()
            .row_values
            .iter()
            .map(|v| (v.row_id, v.value.as_str()))
            .collect();
        assert_eq!(values, vec![(1, "100")], "the orphaned row 2 value dropped");
        // The same replacement with another shape STILL holding row 2:
        // its RowKeyValue stays (the row remains placed).
        let mut doc = doc_with_parts();
        LinkRowRecords::new(1, 2, 0, 5, "200".into())
            .apply(&mut doc)
            .unwrap();
        LinkRowRecords::new(1, 2, 0, 6, "200".into())
            .apply(&mut doc)
            .unwrap();
        LinkRowRecords::new(1, 1, 0, 5, "100".into())
            .apply(&mut doc)
            .unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps.len(), 2);
        assert!(rs.row_maps.iter().any(|m| m.row_id == 1 && m.shape_id == 5));
        assert!(rs.row_maps.iter().any(|m| m.row_id == 2 && m.shape_id == 6));
        assert_eq!(rs.primary_key.as_ref().unwrap().row_values.len(), 2);
    }

    /// The delta undo restores the tables' original ORDER, not just
    /// their membership: a replacement that removed a mid-list
    /// binding puts it back at its own index (CodeRabbit round on
    /// PR #607 — the quadratic full-table snapshots this replaces
    /// were the memory finding; this pins the exactness they
    /// provided).
    #[test]
    fn replacement_undo_restores_the_original_order() {
        let mut doc = doc_with_parts();
        // Pre-seed: row 9 on shape 8, row 2 on shape 5 — then
        // replace shape 5's binding with row 1 and undo.
        let rs = doc.data_parts.as_mut().unwrap();
        let recordset = &mut rs.recordsets[0];
        recordset.row_maps = vec![
            RowMap {
                row_id: 9,
                page_id: 0,
                shape_id: 8,
                attrs: vec![("Kept".into(), "verbatim".into())],
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        recordset.primary_key.as_mut().unwrap().row_values = vec![
            RowKeyValue {
                row_id: 9,
                value: "900".into(),
                attrs: Vec::new(),
            },
            RowKeyValue {
                row_id: 2,
                value: "200".into(),
                attrs: Vec::new(),
            },
        ];
        let mut cmd = LinkRowRecords::new(1, 1, 0, 5, "100".into());
        cmd.apply(&mut doc).unwrap();
        {
            let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
            let maps: Vec<(i64, i64)> =
                rs.row_maps.iter().map(|m| (m.row_id, m.shape_id)).collect();
            assert_eq!(maps, vec![(9, 8), (1, 5)], "the replacement applied");
        }
        cmd.undo(&mut doc).unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        let maps: Vec<(i64, i64, &str)> = rs
            .row_maps
            .iter()
            .map(|m| {
                (
                    m.row_id,
                    m.shape_id,
                    m.attrs.first().map(|(_, v)| v.as_str()).unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            maps,
            vec![(9, 8, "verbatim"), (2, 5, "")],
            "undo restored the original order AND the kept attrs"
        );
        let values: Vec<(i64, &str)> = rs
            .primary_key
            .as_ref()
            .unwrap()
            .row_values
            .iter()
            .map(|v| (v.row_id, v.value.as_str()))
            .collect();
        assert_eq!(values, vec![(9, "900"), (2, "200")]);
    }

    /// A FOREIGN table can bind one shape to several rows and can
    /// repeat a `RowKeyValue` (the parser keeps both verbatim). The
    /// replacement's orphan capture must record every removed record
    /// at its ORIGINAL index — captured while the list shortens, the
    /// indices shift (undo panics or reorders) and a first-match
    /// lookup drops the repeats (CodeRabbit round on PR #607).
    #[test]
    fn multi_binding_imports_undo_exactly() {
        let mut doc = doc_with_parts();
        // Shape 5 bound to BOTH rows 2 and 3; the key values are in
        // descending order and row 2 carries a REPEAT record — the
        // worst case for an incremental capture.
        let rs = doc.data_parts.as_mut().unwrap();
        let recordset = &mut rs.recordsets[0];
        recordset.row_maps = vec![
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 3,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        recordset.primary_key.as_mut().unwrap().row_values = vec![
            RowKeyValue {
                row_id: 3,
                value: "300".into(),
                attrs: vec![("Foreign".into(), "kept-3".into())],
            },
            RowKeyValue {
                row_id: 2,
                value: "200".into(),
                attrs: Vec::new(),
            },
            RowKeyValue {
                row_id: 2,
                value: "200".into(),
                attrs: vec![("Repeat".into(), "kept-2b".into())],
            },
        ];
        let mut cmd = LinkRowRecords::new(1, 1, 0, 5, "100".into());
        cmd.apply(&mut doc).unwrap();
        {
            let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
            assert_eq!(rs.row_maps.len(), 1, "the shape's bindings replaced");
            let values: Vec<(i64, &str)> = rs
                .primary_key
                .as_ref()
                .unwrap()
                .row_values
                .iter()
                .map(|v| (v.row_id, v.value.as_str()))
                .collect();
            assert_eq!(values, vec![(1, "100")], "every orphaned record removed");
        }
        // Undo restores ALL THREE records, in the original order,
        // with their attrs — and does not panic on shifted indices.
        cmd.undo(&mut doc).unwrap();
        let rs = &doc.data_parts.as_ref().unwrap().recordsets[0];
        let maps: Vec<(i64, i64)> = rs.row_maps.iter().map(|m| (m.row_id, m.shape_id)).collect();
        assert_eq!(maps, vec![(2, 5), (3, 5)]);
        let values: Vec<(i64, &str, &str)> = rs
            .primary_key
            .as_ref()
            .unwrap()
            .row_values
            .iter()
            .map(|v| {
                (
                    v.row_id,
                    v.value.as_str(),
                    v.attrs.first().map(|(_, v)| v.as_str()).unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            values,
            vec![(3, "300", "kept-3"), (2, "200", ""), (2, "200", "kept-2b")],
            "every record back, original order, attrs intact"
        );
    }

    /// A shape-data row for the claim-order tests: name, Value cell,
    /// optional `Del="1"` tombstone, in the given section spelling.
    fn prop_row(name: &str, value: &str, deleted: bool) -> vsdx::model::Row {
        let mut attrs: Vec<(String, String)> = vec![("N".into(), name.into())];
        if deleted {
            attrs.push(("Del".into(), "1".into()));
        }
        vsdx::model::Row {
            n: Some(name.into()),
            attrs,
            cells: vec![(
                "Value".into(),
                Cell {
                    v: Some(value.into()),
                    ..Cell::default()
                },
            )],
            ..Default::default()
        }
    }

    /// A shape whose sheet carries the given shape-data sections
    /// (`(spelling, rows)` pairs), optionally instantiating `master`.
    fn shape_with(
        id: i64,
        master: Option<i64>,
        sections: &[(&str, Vec<vsdx::model::Row>)],
    ) -> vsdx::model::Shape {
        let mut sheet = vsdx::model::Sheet::default();
        for (name, rows) in sections {
            sheet
                .children
                .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                    name: (*name).into(),
                    rows: rows.clone(),
                    ..Default::default()
                }));
        }
        vsdx::model::Shape {
            id,
            master,
            sheet,
            ..Default::default()
        }
    }

    #[test]
    fn claimed_row_follows_the_dialog_claim_order() {
        // Canonical before legacy, on the instance…
        let doc = Document::default();
        let shape = shape_with(
            1,
            None,
            &[
                ("Property", vec![prop_row("K", "canonical", false)]),
                ("Prop", vec![prop_row("K", "legacy", false)]),
            ],
        );
        assert_eq!(
            shape_field_value(&doc, 0, &shape, "K").as_deref(),
            Some("canonical")
        );
        // …legacy alone still reads…
        let shape = shape_with(1, None, &[("Prop", vec![prop_row("K", "legacy", false)])]);
        assert_eq!(
            shape_field_value(&doc, 0, &shape, "K").as_deref(),
            Some("legacy")
        );
        // …and a canonical TOMBSTONE claims the name and hides the
        // legacy row (#293) instead of letting it resurface.
        let shape = shape_with(
            1,
            None,
            &[
                ("Property", vec![prop_row("K", "dead", true)]),
                ("Prop", vec![prop_row("K", "legacy", false)]),
            ],
        );
        assert_eq!(shape_field_value(&doc, 0, &shape, "K"), None);
        // Instance before master; a deleted instance row hides the
        // master's live one the same way.
        let mut doc = Document::default();
        doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![shape_with(
                0,
                None,
                &[("Property", vec![prop_row("K", "master", false)])],
            )],
            ..Default::default()
        });
        let shape = shape_with(1, Some(7), &[]);
        assert_eq!(
            shape_field_value(&doc, 0, &shape, "K").as_deref(),
            Some("master")
        );
        let shape = shape_with(
            1,
            Some(7),
            &[("Property", vec![prop_row("K", "dead", true)])],
        );
        assert_eq!(shape_field_value(&doc, 0, &shape, "K"), None);
        // No row of the name, and a row with no Value cell: nothing
        // to match on.
        let shape = shape_with(
            1,
            None,
            &[("Property", vec![prop_row("Other", "x", false)])],
        );
        assert_eq!(shape_field_value(&doc, 0, &shape, "K"), None);
        let mut bare = prop_row("K", "", false);
        bare.cells.clear();
        let shape = shape_with(1, None, &[("Property", vec![bare])]);
        assert_eq!(shape_field_value(&doc, 0, &shape, "K"), None);
    }

    /// A group instance's child carrying only `MasterShape` (no
    /// `Master` of its own — the corpus witness's sub-shapes all look
    /// like this) inherits its shape data from that sub-shape of the
    /// ENCLOSING group's master, through `instance_source`
    /// (CodeRabbit round on W2.5) — and the matcher reads through
    /// the same chain.
    #[test]
    fn grouped_child_inherits_its_master_child_rows() {
        let mut doc = doc_with_parts();
        // Master 7: a root shape (id 0) and a child (id 5) whose
        // Property row is what the instance's grouped child inherits.
        let master_child = shape_with(
            5,
            None,
            &[("Property", vec![prop_row("Step_ID", "200", false)])],
        );
        let master_root = shape_with(0, None, &[]);
        doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![master_root, master_child],
            ..Default::default()
        });
        // The page: a group instantiating master 7, its child
        // carrying only MasterShape=5.
        let mut child = shape_with(2, None, &[]);
        child.master_shape = Some(5);
        let mut group = shape_with(1, Some(7), &[]);
        group.sub_shapes.push(child);
        doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![group],
            ..Default::default()
        });
        // The child reads the master child's row — and the matcher
        // links it onto the row that value keys.
        let linked = &doc.pages[0].shapes[0].sub_shapes[0];
        assert_eq!(
            shape_field_value(&doc, 0, linked, "Step_ID").as_deref(),
            Some("200")
        );
        let plan = auto_link(&doc, 1, "Step_ID").unwrap();
        // BOTH the child and the group match: the child through its
        // MasterShape chain, the group (Master set, no MasterShape)
        // through the dialog's flat every-root collect — a master
        // child's row reads on the group instance too (CodeRabbit
        // round on PR #607).
        assert_eq!(plan.linked.len(), 2);
        assert_eq!(plan.linked[0].shape, 1);
        assert_eq!(plan.linked[1].shape, 2);
        assert_eq!(plan.linked[1].key_value, "200");

        // The explicit-MasterShape branch resolves a NESTED master
        // child as well — `find_shape_by_id` is recursive, so
        // Master=9 + MasterShape=5 names the shape 5 INSIDE master
        // 9's root, not a top-level sibling (the local round's
        // question; pinned here so the evidence lives in the
        // harness).
        let mut nested_root = shape_with(0, None, &[]);
        nested_root.sub_shapes.push(shape_with(
            5,
            None,
            &[("Property", vec![prop_row("Step_ID", "200", false)])],
        ));
        doc.masters.push(vsdx::model::Master {
            id: 9,
            shapes: vec![nested_root],
            ..Default::default()
        });
        let mut instance = shape_with(4, Some(9), &[]);
        instance.master_shape = Some(5);
        doc.pages[0].shapes.push(instance);
        let plan = auto_link(&doc, 1, "Step_ID").unwrap();
        assert!(plan
            .linked
            .iter()
            .any(|h| h.shape == 4 && h.key_value == "200"));
    }

    /// A top-level instance with `Master` but no `MasterShape` claims
    /// through EVERY root/sibling shape of the master, in order —
    /// the dialog's flat collect: a row on the second root reads
    /// like one on the first, and a deleted first-root row hides
    /// the name instead of letting the second root's resurface
    /// (CodeRabbit round on PR #607).
    #[test]
    fn a_masterless_mastershape_instance_reads_every_root() {
        let mut doc = doc_with_parts();
        let first_root = shape_with(0, None, &[]);
        let second_root = shape_with(
            1,
            None,
            &[("Property", vec![prop_row("Step_ID", "100", false)])],
        );
        doc.masters.push(vsdx::model::Master {
            id: 8,
            shapes: vec![first_root, second_root],
            ..Default::default()
        });
        doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(3, Some(8), &[])],
            ..Default::default()
        });
        let shape = &doc.pages[0].shapes[0];
        assert_eq!(
            shape_field_value(&doc, 0, shape, "Step_ID").as_deref(),
            Some("100"),
            "the second root's row reads through a no-MasterShape instance"
        );

        // A deleted row on the FIRST root claims the name and hides
        // the second root's live one.
        doc.masters[0].shapes[0] = shape_with(
            0,
            None,
            &[("Property", vec![prop_row("Step_ID", "9", true)])],
        );
        assert_eq!(
            shape_field_value(&doc, 0, shape, "Step_ID"),
            None,
            "the first root's tombstone hides the name"
        );
    }

    #[test]
    fn auto_link_key_map_refuses_duplicated_keys() {
        // Two cached rows keying the same value: the whole match
        // refuses, naming the value and its count — the map must be a
        // function before any shape is examined.
        let mut doc = doc_with_parts();
        doc.data_parts.as_mut().unwrap().caches[0]
            .rows
            .push(CacheRow {
                attrs: vec![
                    ("c0".into(), "3".into()),
                    ("Step_ID".into(), "100".into()),
                    ("Name".into(), "Twin".into()),
                ],
            });
        doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                1,
                None,
                &[("Property", vec![prop_row("Step_ID", "100", false)])],
            )],
            ..Default::default()
        });
        let err = auto_link(&doc, 1, "Step_ID").err().unwrap().to_string();
        assert!(
            err.contains("2 cached rows of recordset 1 key Step_ID=\"100\""),
            "{err}"
        );
        assert!(err.contains("not unique"), "{err}");
    }
}
