//! Data linking (#32): the binding commands (W2.4's link batch,
//! W2.5's automatic-link match), the keyed-diff refresh (W2.6), and
//! its conflict modes (W2.7 — `RefreshOverwriteAll` vs reconcile,
//! `RefreshConflict` records), plus the recordset import (#604
//! W2.9a — one authored recordset grafted into the OPEN package, as
//! one undoable batch). One recordset row links onto one
//! shape as ONE undoable batch with two halves —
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
use vsdx::model::{
    AdoCache, Attrs, CacheRow, Cell, DataParts, Document, RefreshConflict, RowKeyValue, RowMap,
};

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

/// Import one authored recordset into the OPEN package as a single
/// undoable batch (#604 W2.9a). `staged` is the parsed model of a
/// standalone W2.2 authoring (the `dc data import -o` output,
/// re-parsed — the UI reaches it through `dc::data::author_data_parts`
/// so this crate never touches dc-data): the graft lands the model
/// on the document and the container/cache parts in its package,
/// serialized from the model — the same canonical text a save
/// writes — with the relationship and manifest wiring the W2.2
/// embed does.
///
/// Refuses a document that already carries data parts: merging a
/// second recordset into an existing set is the exchange layer's
/// (#605), and a silent overwrite would strand the standing
/// recordset's bindings and cache. One undo removes the batch —
/// the parts, their wiring, and the model — exactly.
pub fn import(doc: &Document, staged: &DataParts) -> Result<Macro> {
    if doc.data_parts.is_some() {
        bail!(
            "the document already carries a data recordset; merging a second \
             is the exchange layer's (#605)"
        );
    }
    let [one] = staged.recordsets.as_slice() else {
        bail!(
            "the staged parts carry {} recordsets; the import grafts one",
            staged.recordsets.len()
        );
    };
    if one.cache_part.is_none() {
        bail!("the staged recordset names no cache part");
    }
    let rows = staged
        .caches
        .iter()
        .find(|c| Some(&c.part) == one.cache_part.as_ref())
        .map(|c| c.rows.len())
        .unwrap_or(0);
    let name = one.name.clone().unwrap_or_else(|| "(unnamed)".into());
    Ok(Macro::new(
        format!("import recordset {name} ({rows} rows)"),
        vec![Box::new(ImportRecordset {
            staged: staged.clone(),
            undo: None,
        })],
    ))
}

/// #604 W2.9a's import batch: graft the staged model in (apply),
/// ungraft it (undo) — the vsdx graft pair owns the package surgery;
/// the command owns the undo record between them, handing the staged
/// model back on undo for the redo.
struct ImportRecordset {
    staged: DataParts,
    undo: Option<vsdx::write::DataGraftUndo>,
}

impl crate::Command for ImportRecordset {
    fn label(&self) -> String {
        let name = self
            .staged
            .recordsets
            .first()
            .and_then(|r| r.name.clone())
            .unwrap_or_else(|| "(unnamed)".into());
        format!("import recordset {name}")
    }

    /// The import changes no ink — no shape is touched. The External
    /// Data window reads the model directly.
    fn touched(&self, _doc: &Document) -> crate::TouchList {
        crate::TouchList::none()
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        let staged = std::mem::take(&mut self.staged);
        self.undo = Some(vsdx::write::graft_data_parts(doc, staged)?);
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let undo = self
            .undo
            .take()
            .context("the import batch was undone before it applied")?;
        self.staged = vsdx::write::ungraft_data_parts(doc, undo)?;
        Ok(())
    }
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
/// resolver, W2.5's matcher, and W2.6's refresh differ below): the
/// recordset, its columns, its `PrimaryKey` column name, and the
/// modeled snapshot cache — with the same refusals (no data parts,
/// unknown recordset, no DataColumns, keyless recordset, foreign key
/// column, unresolved cache part, duplicate column names).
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
    // refused here rather than merged. A `DataColumn@Name` other
    // than the canonical `_VisDM_<ColumnNameID>` spelling is refused
    // the same way: the minting path names rows canonically (the W0
    // D1 decision's recorded scope) while the refresh's resolver
    // honors the declared mapping, and the two agreeing on anything
    // but the canonical spelling is unwitnessed — a foreign
    // `Name='CustomName'` would mint `_VisDM_<col>` at link time
    // and then read and write `CustomName` at refresh time
    // (CodeRabbit round 3 on the W2.7 PR).
    let mut seen: Vec<&str> = Vec::new();
    for column in &columns.columns {
        if let Some(name) = column.name.as_deref() {
            if name != format!("_VisDM_{}", column.column_name_id) {
                bail!(
                    "recordset {recordset_id}'s column {:?} maps its values to \
                     row name {name:?} — only the witnessed \
                     `_VisDM_<ColumnNameID>` mapping is supported; the linking \
                     and refresh paths cannot disagree on where a column lives",
                    column.column_name_id
                );
            }
        }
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

/// One cached recordset read back out as pre-rendered cells — the
/// EXPORT direction's read (#605 W4.4): the same recordset → columns
/// → cache resolution the linking paths share ([`snapshot`]), with
/// every cell the text the ADO cache carries (`None` = the null, an
/// absent attribute). No `PrimaryKey` is required — a keyless
/// recordset still exports (it only cannot link).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// The recordset's `Name` (the source stem at import time), when
    /// it carries one.
    pub name: Option<String>,
    /// The columns in `DataColumns` order, with the numeric flag a
    /// typed export writer wants (`DataType="2"`, the witnessed
    /// spelling the grid and the writer both read).
    pub columns: Vec<SnapshotColumn>,
    /// The cached rows, each aligned with `columns` by index.
    pub rows: Vec<Vec<Option<String>>>,
}

/// One column of a [`Snapshot`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SnapshotColumn {
    /// The column's `ColumnNameID` — the source field name.
    pub name: String,
    /// `DataType="2"` — the column cached its values as numbers.
    pub numeric: bool,
}

/// Read one recordset's cached snapshot back out (#605 W4.4) — the
/// export direction's resolution. The refusals are the linking
/// paths' own (no data parts, unknown recordset, no `DataColumns`,
/// unresolved cache part, duplicate column names); a recordset
/// without a `PrimaryKey` exports fine, it only cannot link. The
/// cache is the snapshot the document actually carries — the export
/// never re-reads the source (that is refresh's act, and its writes
/// are what the export then sees).
pub fn snapshot(doc: &Document, recordset_id: i64) -> Result<Snapshot> {
    let data = doc.data_parts.as_ref().ok_or_else(|| {
        anyhow::anyhow!("the document carries no data-linking parts — import a recordset first")
    })?;
    let rs = data
        .recordsets
        .iter()
        .find(|r| r.id == recordset_id)
        .ok_or_else(|| anyhow::anyhow!("no data recordset with ID {recordset_id}"))?;
    let declared = rs
        .columns
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("recordset {recordset_id} carries no DataColumns"))?;
    let cache_part = rs.cache_part.as_deref().ok_or_else(|| {
        anyhow::anyhow!("recordset {recordset_id}'s snapshot cache did not resolve")
    })?;
    let cache = data
        .caches
        .iter()
        .find(|c| c.part == cache_part)
        .ok_or_else(|| anyhow::anyhow!("the snapshot cache {cache_part} is not modeled"))?;
    let mut columns: Vec<SnapshotColumn> = Vec::with_capacity(declared.columns.len());
    for column in &declared.columns {
        if columns
            .iter()
            .any(|c| c.name == column.column_name_id.as_str())
        {
            bail!(
                "the recordset carries duplicate column name {:?} — \
                 columns must be distinct to export",
                column.column_name_id
            );
        }
        columns.push(SnapshotColumn {
            name: column.column_name_id.clone(),
            numeric: column.data_type.as_deref() == Some("2"),
        });
    }
    // Each cached row read by column NAME — the same lookup the grid
    // and the refresh's resolver do; an attribute the row does not
    // carry is the ADO null.
    let rows = cache
        .rows
        .iter()
        .map(|row| {
            columns
                .iter()
                .map(|c| attr_of(&row.attrs, &c.name).map(str::to_string))
                .collect()
        })
        .collect();
    Ok(Snapshot {
        name: rs.name.clone(),
        columns,
        rows,
    })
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

/// The fresh source for one refresh (#32 W2.6), pre-rendered: column
/// names and each row's cell texts aligned with them by index
/// (`None` = the ADO null, an absent cache attribute). dc-data's
/// `Recordset` renders into this at the CLI driver; keeping dc-data
/// out of dc-core's type surface keeps the wasm graph
/// (dc-web → dc-ui → dc-core) building — dc-data's SQLite reader has
/// no wasm32 build.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FreshSource {
    /// The source's column names. Their SET must equal the
    /// recordset's `DataColumns` names — refresh diffs values, not
    /// schemas (order may differ; membership may not).
    pub columns: Vec<String>,
    /// The rows, each aligned with `columns` by index.
    pub rows: Vec<Vec<Option<String>>>,
}

/// One changed column of a refreshed row — the report's unit.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshChange {
    /// The column's `ColumnNameID`.
    pub column: String,
    /// The cached value before the refresh (`None` = the ADO null).
    pub from: Option<String>,
    /// The fresh value (`None` = the fresh cell is the ADO null).
    pub to: Option<String>,
}

/// One row the refresh updated: both halves — the cache rewrite and
/// the value writes every bound shape took.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshUpdated {
    pub row_id: i64,
    /// The row's primary-key value (how the diff found it).
    pub key: String,
    /// The changed columns, in `DataColumns` order.
    pub changes: Vec<RefreshChange>,
    /// How many shapes carry this row's binding (and so its new
    /// values).
    pub shapes: usize,
}

/// One row the fresh source added: appended to the cache with a
/// fresh RowID, PLACED ON NOTHING — the witness's placed-rows
/// asymmetry (binding records list linked rows only; linking is
/// W2.4/W2.5's act, never the refresh's).
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshAdded {
    pub row_id: i64,
    pub key: String,
}

/// One row the fresh source no longer carries: dropped from the
/// cache. Its binding records SURVIVE — the keyed diff's stability
/// contract (`RowMap`/`RowKeyValue` are the linking paths' records,
/// and "added/removed rows keep existing shapes' bindings stable" is
/// the wave's acceptance); the shape keeps the last-written values.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshRemoved {
    pub row_id: i64,
    pub key: String,
}

/// The refresh's conflict mode (#32 W2.7), read from the
/// recordset's stored `RefreshOverwriteAll` attribute unless the
/// caller overrides it (and persists the override — see
/// [`refresh`]).
///
/// - **Reconcile** (`RefreshOverwriteAll` absent, `0`, or any
///   spelling but an explicit overwrite): a changed value whose
///   bound shape was locally edited since the last sync is NOT
///   written — the binding keeps its local values and is flagged
///   with a [`RefreshConflict`] record. Absent reads reconcile
///   because a boolean that was never set is false, and because the
///   misread is the safe one: a spelling this reader does not know
///   can only ever refuse to clobber, never clobber.
/// - **OverwriteAll** (`RefreshOverwriteAll` `1` or `true`): local
///   edits on changed cells are replaced — the refresh's write is
///   the author's explicit instruction.
///
/// Either way the SNAPSHOT takes the fresh values (the cache mirrors
/// the source as of `TimeRefreshed` — the mode governs the shapes,
/// never the cache) and the [`RefreshConflict`] list is recomputed
/// as the post-refresh divergence report: a binding is flagged
/// exactly while its shape's linked value reads something the
/// refreshed cache does not carry (see [`refresh`] for the recompute).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshMode {
    /// Flag locally-edited bindings; never clobber them.
    Reconcile,
    /// Replace local edits on changed cells.
    OverwriteAll,
}

/// The recordset's stored mode — `RefreshOverwriteAll` `1`/`true`
/// spells overwrite-all, everything else (including absence)
/// reconcile. See [`RefreshMode`] for why the tolerant read is the
/// safe direction.
fn stored_refresh_mode(rs: &vsdx::model::DataRecordSet) -> RefreshMode {
    match attr_of(&rs.attrs, "RefreshOverwriteAll") {
        Some("1" | "true") => RefreshMode::OverwriteAll,
        _ => RefreshMode::Reconcile,
    }
}

/// One diverging column of a flagged binding — the report's unit
/// (#32 W2.7): what the shape locally carries against what the
/// source now says.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshConflictColumn {
    /// The column's `ColumnNameID`.
    pub column: String,
    /// The shape's locally-edited value (`None` = the ADO null).
    pub local: Option<String>,
    /// The fresh source value (`None` = the ADO null).
    pub source: Option<String>,
}

/// One binding the refresh flagged (#32 W2.7): the row, the shape,
/// and the changed columns whose local values the reconcile mode
/// kept. The record the package carries names the binding only
/// (the schema has no column on `RefreshConflict`); this entry is
/// the report's richer twin.
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshConflictEntry {
    pub row_id: i64,
    /// The row's primary-key value.
    pub key: String,
    pub page: i64,
    pub shape: i64,
    /// The conflicting changed columns, in `DataColumns` order.
    pub columns: Vec<RefreshConflictColumn>,
}

/// What [`refresh`] planned: the one batch to apply and the diff
/// report the driver prints (#32 W2.6).
pub struct Refresh {
    /// ONE undoable batch — the snapshot rewrite plus every bound
    /// shape's value writes. Visio's refresh is one operation, so one
    /// undo reverts the whole diff.
    pub cmd: Macro,
    /// The `PrimaryKey` column the diff ran by.
    pub key_column: String,
    /// Rows whose values changed, in cache order.
    pub updated: Vec<RefreshUpdated>,
    /// Rows the fresh source added, in source order.
    pub added: Vec<RefreshAdded>,
    /// Rows the fresh source dropped, in cache order.
    pub removed: Vec<RefreshRemoved>,
    /// Keyed cache rows the diff left untouched.
    pub unchanged: usize,
    /// Cached rows carrying no key (the ADO null or empty) — outside
    /// the diff, riding through verbatim.
    pub unkeyed_cache: usize,
    /// Fresh rows carrying no key — outside the diff, applied
    /// nowhere, REPORTED (the anti-silent-failure stance).
    pub unkeyed_fresh: usize,
    /// The mode the refresh ran by (#32 W2.7).
    pub mode: RefreshMode,
    /// Bindings the refresh flagged (#32 W2.7) — the ones whose
    /// `RefreshConflict` records the batch writes. In reconcile mode
    /// these are the bindings whose writes were SKIPPED (the kept
    /// local edits); in overwrite-all mode the writes replaced every
    /// changed-cell edit, so an entry here can only be a divergence
    /// on a column the source did not change.
    pub conflicts: Vec<RefreshConflictEntry>,
}

/// The keyed-diff refresh (#32 W2.6): source → diagram only. The
/// fresh source is diffed against the cached snapshot by the
/// recordset's `PrimaryKey` — text equality, the same keying every
/// other linking path resolves by — and the batch carries:
///
/// - **changed** rows: the cache row rewritten (surgically — each
///   cell's attribute updated in place, an ADO-null-to-value cell
///   appended, a value-to-null cell removed, foreign attributes kept)
///   and the new values written through to EVERY shape the row's
///   `RowMap` binds, one [`SetRowCell`] per changed column per shape
///   (the same write that minted the row — the anatomy stays stable:
///   strings `U='STR'`, the declared `DataType` governs the unit);
/// - **added** rows: appended to the cache with fresh RowIDs
///   (`NextRowID` bumped past every cached RowID), placed on nothing;
/// - **removed** rows: dropped from the cache, their binding records
///   untouched (see [`RefreshRemoved`]);
/// - the `TimeRefreshed` stamp — the snapshot's "when", on every
///   refresh, changed or not.
///
/// `time_refreshed` lands in `DataRecordSet@TimeRefreshed` (the
/// driver passes the wall clock; tests pin a fixed value). Authored
/// calls where the witness could not discriminate: the binding tables
/// are never the refresh's business (stability contract above); the
/// minted cell's unit follows the RECORDSET's declared `DataType`,
/// not the fresh read's inference (a value that stops parsing as a
/// number still writes bare into a numeric-declared column — the
/// shape's row anatomy is the document's schema, not one read's
/// guess); a string column's cache `dt:maxLength` widens past 255
/// when a fresh value runs beyond it, keeping the author's
/// schema-never-promises-less rule true through refreshes. And the
/// keying is RENDERED TEXT, like every linking path's: a fresh source
/// whose key renders differently than the cached one (`"001"` from a
/// JSON string against `1` from a CSV field) is a different row — a
/// removal and an addition, reported as such, never a numeric
/// key coercion.
///
/// **Conflict modes (#32 W2.7).** `mode` selects this refresh's
/// [`RefreshMode`]; `None` reads the recordset's stored
/// `RefreshOverwriteAll` (absent = reconcile), and `Some(m)` runs in
/// `m` AND persists it — the stamp rides the same undoable batch, so
/// one undo reverts the mode with the refresh (the mode is the
/// recordset's property, the Visio shape: set at refresh time, not a
/// per-call switch the document forgets). In reconcile mode a
/// changed column whose bound shape reads a locally-edited value —
/// neither the cached text it was last synced with nor the fresh
/// text — makes the whole BINDING conflict (the `RefreshConflict`
/// schema names a row↔shape pair, not a column, and a half-written
/// row — some columns local, some fresh — is exactly the mangled
/// middle state the flag exists to prevent): the row's writes to
/// that shape are skipped, keeping every local value, and the
/// binding is flagged. A local edit that already equals the fresh
/// value conflicts with nothing — the write is idempotent for it,
/// and a flag naming no divergence would be noise. A changed column
/// whose linked row resolves to NOTHING on the shape (never minted
/// by a foreign binding) conflicts with nothing either: a missing
/// row is not a local value, and the refresh writes it
/// (materializing the row) exactly as W2.6 did, instead of starving
/// the binding. A TOMBSTONED row is the other thing entirely
/// (the hosted W2.7 review): deleting the linked row is a local
/// edit, and it conflicts the binding in reconcile AND takes no
/// write in either mode — the origin walk behind the write skips
/// deleted rows, so writing under the name would land on whatever
/// row carries it next (a legacy `Prop` twin the tombstone hides
/// from every reader), silently un-deleting the author's deletion
/// by another spelling. The standing flag is the tombstone's
/// report: the shape reads absence against the fresh value.
///
/// The [`RefreshConflict`] list itself is RECOMPUTED on every
/// refresh as the post-refresh divergence report: a binding is
/// flagged exactly while its shape's linked value reads something
/// the refreshed cache does not carry on some column whose linked
/// row resolves LIVE or TOMBSTONED (the rules above; a missing row
/// never diverges — it mints) — so a local edit on a column the
/// source never changed is flagged in BOTH
/// modes (nothing clobbered it; it still diverges), a reverted edit
/// or a source that comes back to the local value drops its flag,
/// and a removed row's binding carries none (its `RowID` names no
/// cached row anymore — the stability contract already governs it).
/// The recompute is a pure function of the post-refresh state, so
/// consecutive no-change refreshes keep the flags they find and
/// nothing accumulates. Authored decisions, all unwitnessed (the W0
/// note): the skip is binding-granular as above; the cache takes the
/// fresh values even for conflicted bindings (the snapshot mirrors
/// the source — the SHAPE keeps the local value, and the standing
/// flag is the difference); and a foreign recordset's own
/// `RefreshConflict` records are replaced wholesale by the recompute
/// (kept only while still true, foreign attribute spellings and
/// all — a stale flag a later refresh re-derives identically loses
/// nothing but its old spelling).
pub fn refresh(
    doc: &Document,
    recordset_id: i64,
    source: &FreshSource,
    time_refreshed: &str,
    mode: Option<RefreshMode>,
) -> Result<Refresh> {
    let (rs, columns, key_col, cache) = recordset_link_inputs(doc, recordset_id)?;
    let mode_override = mode;
    let mode = mode_override.unwrap_or_else(|| stored_refresh_mode(rs));
    // The apply-gate baselines (the hosted W2.7 review): the STORED
    // mode — not the effective one, so an explicit override passes —
    // and the column set with its `DataType`s, both re-read and
    // compared before any mutation lands.
    let mode_at_planning = stored_refresh_mode(rs);
    let columns_at_planning: Vec<(String, Option<String>)> = columns
        .columns
        .iter()
        .map(|c| (c.column_name_id.clone(), c.data_type.clone()))
        .collect();
    // The schema contract: same column SET, any order. A source that
    // dropped or gained a column is a schema change — silently
    // keeping stale values (dropped) or never-linked rows (gained)
    // lies about what the diagram shows; Visio's own behavior is
    // unwitnessed, and the refusal names both sides.
    let missing: Vec<&str> = columns
        .columns
        .iter()
        .map(|c| c.column_name_id.as_str())
        .filter(|n| !source.columns.iter().any(|s| s == n))
        .collect();
    let extra: Vec<&str> = source
        .columns
        .iter()
        .map(String::as_str)
        .filter(|n| !columns.columns.iter().any(|c| c.column_name_id == *n))
        .collect();
    if !missing.is_empty() || !extra.is_empty() {
        bail!(
            "the fresh source's columns do not match recordset {recordset_id} — \
             missing: [{}], extra: [{}] (refresh diffs values, not schemas)",
            missing.join(", "),
            extra.join(", ")
        );
    }
    // A duplicated fresh column name would pass the SET check and
    // silently fold two cells onto one recordset column (the index
    // below takes the first spelling) — dc-data's builder rejects
    // duplicates, but `FreshSource` is public and hand-buildable.
    {
        let mut seen: std::collections::HashSet<&str> =
            std::collections::HashSet::with_capacity(source.columns.len());
        for name in &source.columns {
            if !seen.insert(name.as_str()) {
                bail!(
                    "the fresh source carries the column {name:?} twice — \
                     columns must be distinct to refresh"
                );
            }
        }
    }
    // Ragged rows would index-panic below — a driver bug, but the
    // refusal is cheaper than the panic.
    if let Some((row, width)) = source
        .rows
        .iter()
        .enumerate()
        .find(|(_, r)| r.len() != source.columns.len())
        .map(|(i, r)| (i, r.len()))
    {
        bail!(
            "the fresh source's row {row} carries {width} cells for {} \
             columns — rows must align with the columns",
            source.columns.len()
        );
    }
    // A fresh value rides the cache part's XML verbatim — a
    // character XML 1.0 refuses in any position would corrupt the
    // saved package. The import authoring path refuses the same
    // text at `dc data import` time; a refresh source is the same
    // data by another door (a JSON reader happily decodes
    // `"a\u{1}b"`), so the boundary checks it here too (CodeRabbit
    // round 5 on the W2.6 PR). Tab, newline and carriage return are
    // legal — the writer escapes them.
    for (i, row) in source.rows.iter().enumerate() {
        for (c, value) in row.iter().enumerate() {
            if let Some(bad) = value
                .as_deref()
                .into_iter()
                .flat_map(str::chars)
                .find(|ch| xml_illegal_text(*ch))
            {
                bail!(
                    "the fresh source's row {i} column {:?} carries a value \
                     with the character U+{:04X} — XML 1.0 cannot carry it \
                     in any position (import authoring refuses the same text)",
                    source.columns[c],
                    bad as u32
                );
            }
        }
    }
    // Each recordset column's index into the fresh source (set
    // equality checked above makes these total).
    let source_ix: Vec<usize> = columns
        .columns
        .iter()
        .map(|c| {
            source
                .columns
                .iter()
                .position(|s| s == &c.column_name_id)
                .expect("the schema contract check passed")
        })
        .collect();
    // The fresh key map: key text → row index. Built in row order so
    // the duplicate refusal names the FIRST duplicated value
    // deterministically — the same stance and error shape as
    // [`auto_link`]: the PrimaryKey is the recordset's identity, and
    // an ambiguous one is broken for every consumer. Rows whose key
    // cell is the ADO null or empty do not participate — an empty
    // value is not a key.
    let key_ix = source_ix[columns
        .columns
        .iter()
        .position(|c| c.column_name_id == key_col)
        .expect("recordset_link_inputs checked the key among the columns")];
    let mut fresh_keys: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::with_capacity(source.rows.len());
    let mut unkeyed_fresh = 0usize;
    for (i, row) in source.rows.iter().enumerate() {
        let Some(key) = row[key_ix].as_deref().filter(|k| !k.is_empty()) else {
            unkeyed_fresh += 1;
            continue;
        };
        if fresh_keys.insert(key, i).is_some() {
            bail!(
                "the fresh source keys {key_col}={key:?} twice — \
                 the PrimaryKey column is not unique"
            );
        }
    }
    // The cache key map, same keying and same duplicate refusal — the
    // diff must be a function on both sides.
    let mut cache_keys: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::with_capacity(cache.rows.len());
    let mut unkeyed_cache = 0usize;
    for (i, row) in cache.rows.iter().enumerate() {
        let Some(key) = attr_of(&row.attrs, key_col).filter(|k| !k.is_empty()) else {
            unkeyed_cache += 1;
            continue;
        };
        if cache_keys.insert(key, i).is_some() {
            bail!(
                "recordset {recordset_id}'s cache keys {key_col}={key:?} twice — \
                 the PrimaryKey column is not unique"
            );
        }
    }
    // What each bound row's writes target, by RowID (document order).
    let mut bound_shapes: std::collections::HashMap<i64, Vec<(i64, i64)>> =
        std::collections::HashMap::new();
    for map in &rs.row_maps {
        bound_shapes
            .entry(map.row_id)
            .or_default()
            .push((map.page_id, map.shape_id));
    }
    // The diff, over the cache in row order. Every plan entry
    // records the RowID it was planned against — the apply-time
    // staleness check replays it (a plan held across another
    // mutation of the cache must refuse, not land its recorded
    // attributes on whatever row now sits at the index).
    let mut rewritten: Vec<RowRewrite> = Vec::new();
    let mut removed_rows: Vec<RemovedRow> = Vec::new();
    let mut updated = Vec::new();
    let mut removed = Vec::new();
    let mut unchanged = 0usize;
    // Every SURVIVING row's post-refresh attribute list, by RowID —
    // keyed rows as the diff leaves them (rewritten or original),
    // unkeyed rows as they ride through — the W2.7 divergence
    // recompute's cache side. Removed rows are absent on purpose.
    let mut survivors: std::collections::HashMap<i64, SurvivingAttrs> =
        std::collections::HashMap::with_capacity(cache.rows.len());
    for (i, row) in cache.rows.iter().enumerate() {
        let Some(key) = attr_of(&row.attrs, key_col).filter(|k| !k.is_empty()) else {
            // Unkeyed — outside the diff, riding through verbatim.
            // A binding cannot resolve to it by key, but its RowID
            // may still be referenced (the stability contract keeps
            // records for removed rows; a foreign one may predate),
            // so the recompute needs its carried values too.
            if let Some(row_id) = parse_row_id(row) {
                survivors.insert(row_id, SurvivingAttrs::Original(i));
            }
            continue;
        };
        let row_id: i64 = attr_of(&row.attrs, ROWID_ATTR)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "a cached row keying {key_col}={key:?} carries no readable \
                     RowID attribute ({ROWID_ATTR})"
                )
            })?;
        let Some(&fresh_i) = fresh_keys.get(key) else {
            removed_rows.push(RemovedRow { index: i });
            removed.push(RefreshRemoved {
                row_id,
                key: key.to_string(),
            });
            continue;
        };
        let fresh_cells = &source.rows[fresh_i];
        let mut changes = Vec::new();
        for (ci, column) in columns.columns.iter().enumerate() {
            let name = column.column_name_id.as_str();
            let old = attr_of(&row.attrs, name).map(str::to_string);
            let new = fresh_cells[source_ix[ci]].clone();
            if old != new {
                changes.push(RefreshChange {
                    column: name.to_string(),
                    from: old,
                    to: new,
                });
            }
        }
        if changes.is_empty() {
            unchanged += 1;
            survivors.insert(row_id, SurvivingAttrs::Original(i));
            continue;
        }
        updated.push(RefreshUpdated {
            row_id,
            key: key.to_string(),
            shapes: bound_shapes.get(&row_id).map(Vec::len).unwrap_or(0),
            changes: changes.clone(),
        });
        rewritten.push(RowRewrite {
            index: i,
            attrs: refreshed_attrs(&row.attrs, &source_ix, columns, fresh_cells),
        });
        survivors.insert(row_id, SurvivingAttrs::Rewritten(rewritten.len() - 1));
    }
    // The appended rows: fresh keys the cache does not carry, in
    // source order, with RowIDs past every cached one — see
    // [`first_free_row_id`] for how "past every" is computed (the
    // binding tables' surviving references included) and why a stale
    // stored marker is never lowered.
    let first_free = first_free_row_id(rs, cache);
    let mut next_row_id = first_free;
    let mut appended: Vec<Attrs> = Vec::new();
    let mut added = Vec::new();
    for cells in &source.rows {
        let Some(key) = cells[key_ix].as_deref().filter(|k| !k.is_empty()) else {
            continue;
        };
        if cache_keys.contains_key(key) {
            continue;
        }
        appended.push(appended_attrs(next_row_id, &source_ix, columns, cells));
        added.push(RefreshAdded {
            row_id: next_row_id,
            key: key.to_string(),
        });
        // Checked, not saturating: an id clamped to i64::MAX would be
        // issued twice (two appended rows sharing one RowID) and
        // would leave no representable marker past it — refuse the
        // plan instead.
        next_row_id = next_row_id.checked_add(1).ok_or_else(|| {
            anyhow::anyhow!("the recordset's RowIDs are exhausted — no id left to append under")
        })?;
    }
    let next_stamp = if appended.is_empty() {
        first_free
    } else {
        next_row_id
    };
    // The schema bound: a string column's dt:maxLength must not
    // promise less than the refreshed rows store (the author's rule,
    // kept true through refreshes).
    let widened = widened_datatypes(cache, columns, &rewritten, &removed_rows, &appended);
    // The binding read pass (#32 W2.7): ONE walk over every deduped
    // surviving binding, resolving and reading each column's linked
    // cell — the single set of observations the conflict decisions,
    // the write targets, and the divergence recompute all turn on,
    // and the apply-time gate replays in full. Bindings of removed
    // rows (the stability contract governs them) carry nothing; a
    // binding whose shape does not resolve is OBSERVED as absent
    // (its appearance before the apply refuses the plan — the
    // records and report were decided against a document where
    // nothing could diverge on it); a foreign duplicate RowMap reads
    // once.
    let mut binding_reads: std::collections::HashMap<(i64, i64, i64), BindingReads> =
        std::collections::HashMap::new();
    let mut value_reads: Vec<ValueRead> = Vec::new();
    let mut absent_shapes: Vec<(i64, i64)> = Vec::new();
    {
        let mut seen: std::collections::HashSet<(i64, i64, i64)> = std::collections::HashSet::new();
        for map in &rs.row_maps {
            if !seen.insert((map.row_id, map.page_id, map.shape_id)) {
                continue;
            }
            if !survivors.contains_key(&map.row_id) {
                continue; // the row is gone — the stability contract governs
            }
            let Some(shape_ref) = doc
                .pages
                .iter()
                .find(|p| p.id == map.page_id)
                .and_then(|p| crate::scope::find_shape(&p.shapes, map.shape_id))
            else {
                absent_shapes.push((map.page_id, map.shape_id));
                continue;
            };
            let mut reads = Vec::with_capacity(columns.columns.len());
            for column in &columns.columns {
                let (row_name, row) = resolve_linked_row(doc, map.page_id, shape_ref, column);
                let read = match row {
                    LinkedRow::Live(row) => {
                        CellRead::Value(canonical(row.cell("Value").and_then(|c| c.v.as_deref())))
                    }
                    LinkedRow::Dead => CellRead::Dead,
                    LinkedRow::Missing => CellRead::Missing,
                };
                value_reads.push(ValueRead {
                    page: map.page_id,
                    shape: map.shape_id,
                    column: column.column_name_id.clone(),
                    row_name: row_name.clone(),
                    read: read.clone(),
                });
                reads.push((column.column_name_id.clone(), row_name, read));
            }
            binding_reads.insert((map.row_id, map.page_id, map.shape_id), reads);
        }
    }
    // The conflict decisions (#32 W2.7), reconcile mode only, off
    // the read pass: a LIVE row whose value is neither the cached
    // text it was last synced with nor the fresh one is a local
    // edit; any local edit among the row's changed columns conflicts
    // the whole BINDING (see [`refresh`]'s doc for the granularity
    // call), and the row's writes to that shape are skipped. A
    // column whose row resolves to NOTHING does not conflict:
    // "locally edited" needs a local value, and a missing row is
    // unknowable — never minted by a foreign binding, or deleted by
    // hand — so the refresh keeps W2.6's contract and writes
    // (materializing the row) instead of starving the binding.
    // Overwrite-all decides nothing: it writes through regardless.
    let mut skipped: std::collections::HashSet<(i64, i64, i64)> = std::collections::HashSet::new();
    // The cells a skipped binding keeps its local values on, by
    // (page, shape, row name): EVERY live value of the binding, not
    // only the column that conflicted — the whole-binding
    // preservation contract says the shape keeps its local values,
    // and another binding's write to the same shared cell must not
    // change any of them (CodeRabbit rounds 1 and 2 on the W2.7 PR:
    // a local edit on an unchanged column is clobberable through a
    // sibling binding just as surely as the conflicting one).
    let mut protected: std::collections::HashMap<(i64, i64, String), Option<String>> =
        std::collections::HashMap::new();
    if matches!(mode, RefreshMode::Reconcile) {
        for up in &updated {
            for &(page, shape) in bound_shapes.get(&up.row_id).into_iter().flatten() {
                let Some(reads) = binding_reads.get(&(up.row_id, page, shape)) else {
                    continue;
                };
                let mut conflicted = false;
                for change in &up.changes {
                    let Some((_, _, read)) = reads.iter().find(|(c, _, _)| *c == change.column)
                    else {
                        continue;
                    };
                    match read {
                        // A tombstone IS the local edit — deleting the
                        // linked row is the author's answer to the
                        // column, and the whole-binding rule protects
                        // the row's other kept values with it (the
                        // hosted W2.7 review: the write would otherwise
                        // land on whatever row the origin walk finds
                        // NEXT — one the reader never shows).
                        CellRead::Dead => conflicted = true,
                        // No live row — the write mints, nothing
                        // conflicts (the missing-row rule).
                        CellRead::Missing => {}
                        CellRead::Value(current) => {
                            if *current != canonical(change.from.as_deref())
                                && *current != canonical(change.to.as_deref())
                            {
                                conflicted = true;
                            }
                        }
                    }
                }
                if conflicted {
                    skipped.insert((up.row_id, page, shape));
                    for (_, row_name, read) in reads {
                        if let CellRead::Value(value) = read {
                            protected
                                .entry((page, shape, row_name.clone()))
                                .or_insert_with(|| value.clone());
                        }
                    }
                }
            }
        }
    }
    // Tombstone skips, BOTH modes (the hosted W2.7 review): a
    // binding whose EVERY changed column reads Dead writes nothing
    // — the count must not claim it delivered. Reconcile already
    // skipped these (a tombstone conflicts the binding); this is
    // the overwrite-all arm, where no conflict decision ran.
    let mut tombstoned: std::collections::HashSet<(i64, i64, i64)> =
        std::collections::HashSet::new();
    for up in &updated {
        for &(page, shape) in bound_shapes.get(&up.row_id).into_iter().flatten() {
            let Some(reads) = binding_reads.get(&(up.row_id, page, shape)) else {
                continue;
            };
            if up.changes.iter().all(|ch| {
                reads
                    .iter()
                    .any(|(c, _, r)| *c == ch.column && matches!(r, CellRead::Dead))
            }) {
                tombstoned.insert((up.row_id, page, shape));
            }
        }
    }
    // The skip is per binding OCCURRENCE — a foreign recordset
    // can carry duplicate RowMaps, and every duplicate's write
    // iteration is skipped, so the count subtracts occurrences,
    // not unique bindings (CodeRabbit round 1 on the W2.7 PR).
    for up in &mut updated {
        let Some(targets) = bound_shapes.get(&up.row_id) else {
            continue;
        };
        let skipped_of_row = targets
            .iter()
            .filter(|(p, s)| {
                let key = (up.row_id, *p, *s);
                skipped.contains(&key) || tombstoned.contains(&key)
            })
            .count();
        up.shapes = targets.len() - skipped_of_row;
    }
    // The value writes, conflict-checked: a foreign recordset can
    // bind two rows to one shape (the parser keeps both), and two
    // changed rows writing DIFFERENT values to the same shape's same
    // cell would race — last write silently winning while the report
    // counted both as delivered. Refuse the pair instead; equal
    // values are idempotent and ride. Reconcile's skipped bindings
    // take none of their row's writes — the kept local edits — and a
    // write that would CHANGE a protected cell refuses the plan too.
    let mut delivered: std::collections::HashMap<(i64, i64, String), Cell> =
        std::collections::HashMap::new();
    let mut write_cmds: Vec<Box<dyn crate::Command>> = Vec::new();
    // Every planned write's physical target — the apply gate's
    // re-derivation baseline (see [`PlannedWrite`]).
    let mut write_targets: Vec<PlannedWrite> = Vec::new();
    for up in &updated {
        let Some(targets) = bound_shapes.get(&up.row_id) else {
            continue;
        };
        for &(page, shape) in targets {
            if skipped.contains(&(up.row_id, page, shape)) {
                continue;
            }
            // The read pass's resolution — the write targets the row
            // the gate replays. A binding the pass did not read (a
            // gone shape) falls back to the declared name, where the
            // SetRowCell refuses with the scope.
            let reads = binding_reads.get(&(up.row_id, page, shape));
            for change in &up.changes {
                let column = columns
                    .columns
                    .iter()
                    .find(|c| c.column_name_id == change.column)
                    .expect("the change came from a column");
                let numeric = column.data_type.as_deref() == Some("2");
                let new = change.to.clone().unwrap_or_default();
                let read = reads.and_then(|rs| rs.iter().find(|(c, _, _)| *c == change.column));
                let row_name = match read {
                    Some((_, name, _)) => name.clone(),
                    None => column
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("_VisDM_{}", column.column_name_id)),
                };
                // A TOMBSTONED row keeps its claim in both modes: the
                // origin walk behind the write target skips deleted
                // rows, so writing under this name would land on
                // whatever row carries it NEXT — the legacy row the
                // reader never shows. Skip the write; the standing
                // divergence flag (the recompute reads a tombstone as
                // the shape's absence) is the tombstone's report (the
                // hosted W2.7 review).
                if matches!(read, Some((_, _, CellRead::Dead))) {
                    continue;
                }
                let cell = Cell {
                    v: Some(new),
                    u: if numeric {
                        None
                    } else {
                        Some("STR".to_string())
                    },
                    ..Cell::default()
                };
                let key = (page, shape, row_name.clone());
                // A skipped binding keeps a local value on this cell
                // — a write that would change it clobbers what the
                // skip protected; writing the SAME value changes
                // nothing and rides.
                if let Some(kept) = protected.get(&key) {
                    if &canonical(cell.v.as_deref()) != kept {
                        bail!(
                            "a skipped conflicting binding keeps a local value on \
                             page:{page}/shape:{shape}'s {row_name} that this write \
                             would replace — a shape multi-bound by a foreign \
                             recordset cannot both keep a local edit and take \
                             another row's value"
                        );
                    }
                }
                if let Some(seen) = delivered.get(&key) {
                    if seen != &cell {
                        bail!(
                            "rows {row_id} and another updated row both bind \
                             page:{page}/shape:{shape} and disagree on {row_name}'s \
                             new value — a shape multi-bound by a foreign recordset \
                             cannot take two different values",
                            row_id = up.row_id,
                        );
                    }
                    continue; // the same value from two rows: one write
                }
                delivered.insert(key, cell.clone());
                let (section, section_ix) = value_write_target(doc, page, shape, &row_name);
                // The materialization-shadow guard (the hosted W2.7
                // review): a write whose (section, IX) the instance
                // sheet does not carry MATERIALIZES it (SetRowCell's
                // seeding), and the shape-data claim order sorts
                // sections — canonical spelling first, then IX — so a
                // materialized section sorting AHEAD of one the sheet
                // already carries shadows that section's rows with
                // the seed's copies: a skipped binding's protected
                // local value, or the recompute's own planning read,
                // both turn on those rows and the write silently
                // breaks them. Same-IX cross-spelling is SetRowCell's
                // own sibling-preservation case and rides; refuse the
                // rest — the layout is the document's to fix, and the
                // plan will not promise a protection its writes
                // break.
                if let Some(sh) = doc
                    .pages
                    .iter()
                    .find(|p| p.id == page)
                    .and_then(|p| crate::scope::find_shape(&p.shapes, shape))
                {
                    if sh.sheet.section(&section, section_ix).is_none() {
                        // Claim-order rank: every `Property` section
                        // precedes every `Prop` one; within a
                        // spelling, lower IX first.
                        let rank = |name: &str| u8::from(name != "Property");
                        let shadowed_ix = sh.sheet.shape_data_sections().iter().find_map(|other| {
                            (other.ix != section_ix
                                && (rank(other.name.as_str()) > rank(section.as_str())
                                    || (other.name == section && other.ix > section_ix)))
                                .then_some(other.ix)
                        });
                        if let Some(sibling_ix) = shadowed_ix {
                            bail!(
                                "page:{page}/shape:{shape}'s {row_name} write would \
                                 materialize a {section} section at IX {section_ix} \
                                 beside the sheet's IX {sibling_ix} one — the seeded \
                                 rows claim ahead of the shape's own and shadow them; \
                                 fix the document's shape-data layout before refreshing"
                            );
                        }
                    }
                }
                write_targets.push(PlannedWrite {
                    page,
                    shape,
                    row_name: row_name.clone(),
                    section: section.clone(),
                    section_ix,
                });
                write_cmds.push(Box::new(SetRowCell::new(
                    Scope::Shape { page, shape },
                    section,
                    section_ix,
                    RowSel::Named(row_name),
                    "Value",
                    cell,
                )));
            }
        }
    }
    // The post-refresh divergence recompute (#32 W2.7): one
    // `RefreshConflict` per binding whose shape still reads a value
    // the REFRESHED cache does not carry. A delivered write set the
    // cell to the value SOME binding proposed — compared against
    // THIS row's fresh value, not assumed equal (two rows can share
    // one cell and only one change; the other then diverges, and
    // the disagreement refusal is what stops three futures).
    // Undelivered columns carry the planning read; a missing row
    // never diverges (the conflict rule's own call). Bindings of
    // removed rows and unresolvable shapes carry none; the report's
    // entries are built on the same walk the records are.
    let mut flagged: Vec<RefreshConflict> = Vec::new();
    let mut conflicts: Vec<RefreshConflictEntry> = Vec::new();
    {
        let mut seen: std::collections::HashSet<(i64, i64, i64)> = std::collections::HashSet::new();
        for map in &rs.row_maps {
            if !seen.insert((map.row_id, map.page_id, map.shape_id)) {
                continue;
            }
            let Some(attrs) = survivors.get(&map.row_id) else {
                continue; // the row is gone — the stability contract governs
            };
            let attrs: &Attrs = match attrs {
                SurvivingAttrs::Original(i) => &cache.rows[*i].attrs,
                SurvivingAttrs::Rewritten(k) => &rewritten[*k].attrs,
            };
            let Some(reads) = binding_reads.get(&(map.row_id, map.page_id, map.shape_id)) else {
                continue; // gone shape — nothing to diverge
            };
            let mut diverging = Vec::new();
            for (column_name, row_name, read) in reads {
                let fresh = canonical(attr_of(attrs, column_name));
                let post = match delivered.get(&(map.page_id, map.shape_id, row_name.clone())) {
                    Some(cell) => canonical(cell.v.as_deref()),
                    None => match read {
                        CellRead::Missing => continue,
                        // A tombstone reads as nothing — the divergence
                        // is the fresh value against the shape's
                        // absence, not a mint (the binding exists; the
                        // author deleted its row).
                        CellRead::Dead => None,
                        CellRead::Value(v) => v.clone(),
                    },
                };
                if post != fresh {
                    diverging.push(RefreshConflictColumn {
                        column: column_name.clone(),
                        local: post,
                        source: fresh,
                    });
                }
            }
            if !diverging.is_empty() {
                flagged.push(RefreshConflict {
                    row_id: map.row_id,
                    page_id: map.page_id,
                    shape_id: map.shape_id,
                    attrs: Vec::new(),
                });
                conflicts.push(RefreshConflictEntry {
                    row_id: map.row_id,
                    key: attr_of(attrs, key_col).unwrap_or_default().to_string(),
                    page: map.page_id,
                    shape: map.shape_id,
                    columns: diverging,
                });
            }
        }
    }
    // The batch: the snapshot rewrite first, then every bound shape's
    // value writes (disjoint state — undo order is free). The
    // snapshot command carries the planning baselines it validates at
    // apply: every KEYED row's (index, RowID, attribute fingerprint)
    // — unchanged rows included, so a plan held across another
    // mutation of the cache refuses however the mutation landed — the
    // first-free RowID (re-derived and compared, so two append-only
    // plans against one cache cannot both issue the same id), the
    // shape-value reads the conflict decisions turned on (re-read
    // and compared, so a plan held across a local edit refuses
    // instead of clobbering what it decided to protect), the binding
    // table (always captured), the STORED refresh mode and the
    // column set (the hosted W2.7 review: a plan decided as
    // reconcile must not land as overwrite-all, and a column the
    // plan never saw changes nothing it may silently ignore), and
    // every planned write's physical (section, IX) target — a row
    // that MOVED between planning and apply refuses instead of
    // writing wherever the name now lives.
    let baselines = row_baselines(cache);
    let mut cmds: Vec<Box<dyn crate::Command>> = vec![Box::new(RefreshSnapshot {
        recordset_id,
        cache_part: cache.part.clone(),
        rewritten,
        removed: removed_rows,
        appended,
        time_refreshed: time_refreshed.to_string(),
        next_row_id: next_stamp,
        first_free,
        widened,
        baselines,
        // The binding table is ALWAYS captured: the plan's writes,
        // its conflict records, and the very emptiness of its
        // no-change report were all decided against this table, so
        // any RowMap added or removed between planning and apply
        // must refuse the plan (W2.6's unbound-update case, the W2.7
        // record-only case, and the empty-table case alike —
        // CodeRabbit rounds 2 and 3 on the W2.7 PR).
        bindings_at_planning: rs.row_maps.clone(),
        absent_shapes,
        conflicts: flagged,
        mode_stamp: mode_override.map(|m| matches!(m, RefreshMode::OverwriteAll)),
        value_reads,
        mode_at_planning,
        columns_at_planning,
        write_targets,
        undo: None,
    })];
    cmds.append(&mut write_cmds);
    Ok(Refresh {
        cmd: Macro::new(
            format!(
                "refresh recordset {recordset_id} ({} updated, {} added, {} removed{})",
                updated.len(),
                added.len(),
                removed.len(),
                if conflicts.is_empty() {
                    String::new()
                } else {
                    format!(", {} conflict(s)", conflicts.len())
                }
            ),
            cmds,
        ),
        key_column: key_col.to_string(),
        updated,
        added,
        removed,
        unchanged,
        unkeyed_cache,
        unkeyed_fresh,
        mode,
        conflicts,
    })
}

/// A kept row's refreshed attribute list — SURGICAL: each recordset
/// column's entry is updated in place, an ADO-null-to-value cell
/// appends its attribute, a value-to-null cell removes it, and
/// everything else the row carries (the `c0` RowID, foreign
/// attributes) keeps its position verbatim. A whole-list rebuild
/// from the columns alone would drop foreign attributes a foreign
/// cache legitimately carries.
fn refreshed_attrs(
    original: &[(String, String)],
    source_ix: &[usize],
    columns: &vsdx::model::DataColumns,
    fresh_cells: &[Option<String>],
) -> Attrs {
    let mut attrs = original.to_vec();
    for (ci, column) in columns.columns.iter().enumerate() {
        let name = column.column_name_id.as_str();
        let pos = attrs.iter().position(|(k, _)| k == name);
        match (pos, &fresh_cells[source_ix[ci]]) {
            (Some(i), Some(v)) => attrs[i].1 = v.clone(),
            (Some(i), None) => {
                attrs.remove(i);
            }
            (None, Some(v)) => attrs.push((name.to_string(), v.clone())),
            (None, None) => {}
        }
    }
    attrs
}

/// An appended row's attribute list, in the author's shape: the
/// synthetic RowID first, then every column in `DataColumns` order,
/// the ADO null omitted.
fn appended_attrs(
    row_id: i64,
    source_ix: &[usize],
    columns: &vsdx::model::DataColumns,
    cells: &[Option<String>],
) -> Attrs {
    let mut attrs = Vec::with_capacity(columns.columns.len() + 1);
    attrs.push((ROWID_ATTR.to_string(), row_id.to_string()));
    for (ci, column) in columns.columns.iter().enumerate() {
        if let Some(v) = &cells[source_ix[ci]] {
            attrs.push((column.column_name_id.clone(), v.clone()));
        }
    }
    attrs
}

/// A cached row's RowID, when its `c0` reads as one.
fn parse_row_id(row: &CacheRow) -> Option<i64> {
    attr_of(&row.attrs, ROWID_ATTR).and_then(|v| v.parse().ok())
}

/// The FIRST FREE RowID for an append — the first id a refresh may
/// issue: the stored `NextRowID` (authored one-past-the-highest, so
/// it is the next id to issue), max cached RowID + 1, or the highest
/// RowID the BINDING TABLES still reference + 1, whichever is later.
/// The binding clause matters exactly because a refresh can REMOVE a
/// row whose `RowMap` survives (the stability contract): reissuing
/// its id to an appended row would aim a later refresh's value
/// writes at the dead row's shape. A stale stored marker above all of
/// those marks ids history removed — not ours to reissue. Shared by
/// the planning pass and [`RefreshSnapshot`]'s apply-time staleness
/// gate, which re-derives it and refuses a plan whose allocation the
/// document has since moved (two append-only plans against one cache
/// must not both issue the same id).
fn first_free_row_id(rs: &vsdx::model::DataRecordSet, cache: &AdoCache) -> i64 {
    let max_row_id = cache
        .rows
        .iter()
        .filter_map(parse_row_id)
        .max()
        .unwrap_or(0);
    let max_referenced = rs
        .row_maps
        .iter()
        .map(|m| m.row_id)
        .chain(
            rs.primary_key
                .as_ref()
                .into_iter()
                .flat_map(|key| key.row_values.iter().map(|v| v.row_id)),
        )
        .max()
        .unwrap_or(0);
    rs.next_row_id
        .unwrap_or(0)
        .max(max_row_id.saturating_add(1))
        .max(max_referenced.saturating_add(1))
}

/// A character a fresh value cannot carry into the cache part's
/// XML: the C0 controls other than tab/newline/carriage-return
/// (those three stay — the writer escapes them, as import authoring
/// keeps them) and the two noncharacters U+FFFE/U+FFFF. The same
/// rule dc-data's authoring enforces (`dc-data/src/author.rs`),
/// restated here because dc-core's [`FreshSource`] is public and
/// hand-buildable — no import path has vetted its values — and
/// dc-data itself stays out of dc-core's dependency graph (the
/// wasm build).
pub(crate) fn xml_illegal_text(c: char) -> bool {
    let u = c as u32;
    (u < 0x20 && !matches!(u, 0x9 | 0xA | 0xD)) || matches!(u, 0xFFFE | 0xFFFF)
}

/// Every cached row's planning baseline: its index, its RowID when
/// readable, and a fingerprint of its attribute list — what an
/// apply-time staleness gate replays to prove each row is exactly
/// the row the plan diffed. UNKEYED rows are baselined too: a row
/// outside the keyed diff still feeds the widening computation, and
/// one that ACQUIRES a key after planning would collide with a
/// planned append — the fingerprint catches either drift (a RowID
/// alone misses in-place rewrites; a keyed-only list misses the
/// unkeyed row's changes).
fn row_baselines(cache: &AdoCache) -> Vec<(usize, Option<i64>, u64)> {
    cache
        .rows
        .iter()
        .enumerate()
        .map(|(i, row)| (i, parse_row_id(row), attrs_fingerprint(&row.attrs)))
        .collect()
}

/// An attribute list's order-sensitive fingerprint.
fn attrs_fingerprint(attrs: &[(String, String)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (k, v) in attrs {
        k.hash(&mut hasher);
        v.hash(&mut hasher);
    }
    hasher.finish()
}

/// The (section, IX) a minted-row value write targets on one shape —
/// the Shape Data dialog's rule (#433): the section the named row
/// actually LIVES in (canonical `Property` before legacy `Prop`, the
/// instance before its master's roots), else the sheet's existing
/// shape-data spelling, else canonical at IX 0 (the write
/// materializes there). Hardcoding `Property` would seed-shadow a
/// live legacy row instead of updating it in place (CodeRabbit
/// round 2 on the W2.6 PR). An unresolvable shape falls through to
/// the canonical default — the `SetRowCell` then errors with the
/// scope, which is the honest refusal.
fn value_write_target(doc: &Document, page: i64, shape: i64, row_name: &str) -> (String, i64) {
    let sh = doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .and_then(|p| crate::scope::find_shape(&p.shapes, shape));
    let Some(sh) = sh else {
        return ("Property".to_string(), 0);
    };
    if let Some((name, ix)) = sh.sheet.shape_data_row_origin(row_name) {
        return (name, ix);
    }
    if let Some(mid) = sh.master {
        if let Some(master) = doc.master(mid) {
            for root in &master.shapes {
                if let Some((name, ix)) = root.sheet.shape_data_row_origin(row_name) {
                    return (name, ix);
                }
            }
        }
    }
    (sh.sheet.shape_data_section_for_write().to_string(), 0)
}

/// The `s:datatype` re-writes a refresh needs: for every column the
/// cache schema declares `dt:type="string"` with a `dt:maxLength`,
/// the bound the RESULTING rows (rewritten in place, untouched,
/// appended; removed rows no longer store anything) would break —
/// nothing when every value fits. Length is counted in UTF-16 code
/// units, the unit the author's `maxLength` uses.
/// One planned cache-row rewrite: the row's original index and its
/// new attribute list (the apply-time staleness check runs off the
/// baselines, which carry the RowIDs).
struct RowRewrite {
    index: usize,
    attrs: Attrs,
}

/// One planned cache-row removal: the original index (the baselines
/// carry the staleness check).
struct RemovedRow {
    index: usize,
}

/// A surviving cached row's POST-refresh attribute list, by position:
/// the original row's (a keyed row the diff left unchanged, or an
/// unkeyed row riding through) or the planned rewrite's — the W2.7
/// divergence recompute reads the cache side from these.
enum SurvivingAttrs {
    /// `cache.rows[i]`, untouched by the plan.
    Original(usize),
    /// `rewritten[k]`, the planned attribute list.
    Rewritten(usize),
}

/// One linked value in the canonical form every refresh comparison
/// runs on (#32 W2.7): rendered TEXT, with the empty renderings (no
/// cell, `V=''`) and the ADO null (no cache attribute) all ONE value
/// — the mint machinery writes `V=''` for a null cell, so an
/// untouched null-linked cell must not read as locally edited.
fn canonical(text: Option<&str>) -> Option<String> {
    let text = text.unwrap_or("");
    (!text.is_empty()).then(|| text.to_string())
}

/// What one bound shape's linked cell read at planning (#32 W2.7):
/// no live row resolved (`Missing` — a write mints; an appearance
/// since planning refuses), the declared row TOMBSTONED (`Dead` —
/// deleting the linked row is a local edit; no write may adopt the
/// row another spelling carries under the name, either mode), or
/// the row's canonical value (its own `None` spelling the ADO null).
#[derive(Debug, Clone, PartialEq, Eq)]
enum CellRead {
    Missing,
    Dead,
    Value(Option<String>),
}

/// The read pass's per-binding observations: (column
/// `ColumnNameID`, resolved row name, cell read) — what the conflict
/// decisions, the write targets, and the divergence recompute share.
type BindingReads = Vec<(String, String, CellRead)>;

/// One planning-time observation of a bound shape's linked cell
/// (#32 W2.7) — the apply-time staleness gate's unit. The gate
/// re-RESOLVES the column (not just the row name): a row that
/// appeared, vanished, was re-targeted because a declared row showed
/// up beside a bare-name reuse, or had its value edited since
/// planning refuses the plan.
struct ValueRead {
    page: i64,
    shape: i64,
    /// The recordset column's `ColumnNameID`.
    column: String,
    /// The row the resolver chose at planning.
    row_name: String,
    /// What that row read.
    read: CellRead,
}

/// One planned value write's PHYSICAL target (the hosted W2.7
/// review): the binding's shape, the resolved row name, and the
/// (section, IX) `value_write_target` derived at planning. The
/// apply gate re-derives the target and compares — a row that
/// MOVED between planning and apply (deleted from its section and
/// the name re-minted elsewhere, a master re-rooted) refuses the
/// plan instead of writing wherever the name now lives.
struct PlannedWrite {
    page: i64,
    shape: i64,
    row_name: String,
    section: String,
    section_ix: i64,
}

/// The resolution one linked column's row landed on (see
/// [`resolve_linked_row`]): live, tombstoned, or absent. The
/// tombstone is its own state — the write path skips it (the
/// origin walk skips deleted rows, so a write under the declared
/// name would land on a row the READER never shows — a legacy
/// `Prop` row beside the dead canonical one), while a plain
/// absence mints.
enum LinkedRow<'a> {
    Live(&'a vsdx::model::Row),
    Dead,
    Missing,
}

/// The row one recordset column's link resolves to on one shape
/// (#32 W2.6/W2.7): the DECLARED mapping first — `DataColumn@Name`,
/// which dc authoring and the corpus witness both spell
/// `_VisDM_<ColumnNameID>` — and, when the shape carries no row of
/// that name at all, the BARE `ColumnNameID` row marked
/// `DataLinked='1'`: the witness's same-name reuse (W0 recorded
/// Visio matching a pre-existing Property row by name before
/// minting, witnessed-but-ambiguous). The reading of it the refresh
/// needs: the row the document actually linked is the row the
/// refresh reads and writes, so a changed value updates the reused
/// row in place instead of minting a second row beside it — without
/// the DataLinked mark the bare row is the author's own same-named
/// row, not a link, and the declared name stands (a read finds
/// nothing, a write mints, the D1 shape). A TOMBSTONE of the
/// declared name claims it dead with no fallback — deleting the
/// linked row is a local edit, not a reason to adopt another row.
///
/// Returns the row NAME a write targets (always a real name — the
/// declared one when nothing carried the column, where the write
/// mints) and the row's resolution: live, tombstoned, or absent.
fn resolve_linked_row<'a>(
    doc: &'a Document,
    page: i64,
    shape: &'a vsdx::model::Shape,
    column: &vsdx::model::DataColumn,
) -> (String, LinkedRow<'a>) {
    let declared = column
        .name
        .clone()
        .unwrap_or_else(|| format!("_VisDM_{}", column.column_name_id));
    match claimed_row_full(doc, page, shape, &declared) {
        SheetClaim::Live(row) => return (declared, LinkedRow::Live(row)),
        // The tombstone claims the name — the fallback does not run.
        SheetClaim::Dead => return (declared, LinkedRow::Dead),
        SheetClaim::Missing => {}
    }
    let bare = column.column_name_id.as_str();
    if bare != declared {
        if let SheetClaim::Live(row) = claimed_row_full(doc, page, shape, bare) {
            let linked = row
                .cell("DataLinked")
                .and_then(|cell| cell.v.as_deref())
                .is_some_and(|v| v == "1");
            if linked {
                return (bare.to_string(), LinkedRow::Live(row));
            }
        }
    }
    (declared, LinkedRow::Missing)
}

/// The `s:datatype` re-writes a refresh needs: for every column the
/// cache schema declares `dt:type="string"` with a `dt:maxLength`,
/// the bound the RESULTING rows (rewritten in place, untouched,
/// appended; removed rows no longer store anything) would break —
/// nothing when every value fits. Length is counted in UTF-16 code
/// units, the unit the author's `maxLength` uses. The change lists
/// are indexed ONCE up front — a refresh rewriting most of a large
/// cache must not rescan them per column per row.
fn widened_datatypes(
    cache: &AdoCache,
    columns: &vsdx::model::DataColumns,
    rewritten: &[RowRewrite],
    removed: &[RemovedRow],
    appended: &[Attrs],
) -> Vec<(String, Attrs)> {
    // The resulting attribute list per original row index, in one
    // pass: removed → gone, rewritten → the planned list, else the
    // row as it stands.
    let removed_set: std::collections::HashSet<usize> = removed.iter().map(|r| r.index).collect();
    let rewrites: std::collections::HashMap<usize, &Attrs> =
        rewritten.iter().map(|r| (r.index, &r.attrs)).collect();
    let resulting: Vec<Option<&Attrs>> = (0..cache.rows.len())
        .map(|i| {
            if removed_set.contains(&i) {
                None
            } else {
                Some(rewrites.get(&i).copied().unwrap_or(&cache.rows[i].attrs))
            }
        })
        .collect();
    let mut out = Vec::new();
    for column in &columns.columns {
        let Some(at) = cache
            .attribute_types
            .iter()
            .find(|at| attr_of(&at.attrs, "name") == Some(column.column_name_id.as_str()))
        else {
            continue;
        };
        let Some(datatype) = &at.datatype else {
            continue;
        };
        if attr_of(datatype, "dt:type") != Some("string") {
            continue;
        }
        let Some(declared) =
            attr_of(datatype, "dt:maxLength").and_then(|v| v.parse::<usize>().ok())
        else {
            continue; // no bound promised — nothing to keep true
        };
        let mut longest = 0usize;
        for attrs in resulting.iter().flatten() {
            if let Some(v) = attr_of(attrs, &column.column_name_id) {
                longest = longest.max(v.encode_utf16().count());
            }
        }
        for attrs in appended {
            if let Some(v) = attr_of(attrs, &column.column_name_id) {
                longest = longest.max(v.encode_utf16().count());
            }
        }
        if longest > declared {
            let mut widened = datatype.clone();
            let entry = widened
                .iter_mut()
                .find(|(k, _)| k == "dt:maxLength")
                .expect("the declared length parsed from this entry");
            entry.1 = longest.to_string();
            out.push((column.column_name_id.clone(), widened));
        }
    }
    out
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

/// The container-side half of one refresh (#32 W2.6): rewrite the
/// ADO snapshot cache to the fresh source's rows and stamp
/// `TimeRefreshed` / `NextRowID`. The BINDING tables
/// (`RowMap`/`RowKeyValue`) are never touched — the keyed diff's
/// stability contract (see [`RefreshRemoved`]) — but the
/// `RefreshConflict` records ARE (#32 W2.7): every refresh installs
/// the recomputed divergence report in their place.
///
/// Apply validates its WHOLE baseline before mutating anything — the
/// planned indices still in bounds with the RowIDs they were planned
/// against still on them (a plan held across another mutation of the
/// cache refuses as stale instead of landing its recorded attributes
/// on whatever row now sits at the index), the cache present, every
/// widened schema entry resolvable — so a refusal leaves the
/// document exactly as it was. Like [`LinkRowRecords`]'s, the undo
/// is a DELTA captured at first apply (the original attribute lists
/// of rewritten rows, the removed rows themselves, the appended
/// count, the recordset's original attribute list — a handful of
/// entries, not row-scaled — and the widened datatypes), and undo
/// resolves its targets BEFORE taking the delta, so a failed undo
/// can be retried. A re-apply after an undo re-captures; a bare
/// second apply is a no-op (the state is already the applied one —
/// `History` reaches it only through `undo`, which resets the
/// delta).
struct RefreshSnapshot {
    recordset_id: i64,
    /// The cache part the rewrite targets (resolved at planning).
    cache_part: String,
    /// Rewritten rows (ascending — the diff walks the cache in
    /// order), each with the RowID it was planned against.
    rewritten: Vec<RowRewrite>,
    /// Removed rows (ascending), each with the RowID it was planned
    /// against.
    removed: Vec<RemovedRow>,
    /// Appended rows' attribute lists, in source order.
    appended: Vec<Attrs>,
    /// The `TimeRefreshed` stamp.
    time_refreshed: String,
    /// The post-refresh `NextRowID` (one past the highest RowID the
    /// resulting cache carries).
    next_row_id: i64,
    /// The first free RowID the plan allocated from — re-derived and
    /// compared at apply so two append-only plans against one cache
    /// cannot both issue the same id.
    first_free: i64,
    /// Schema-bound widenings: AttributeType name → new `s:datatype`
    /// attribute list.
    widened: Vec<(String, Attrs)>,
    /// Every row's planning baseline (index, RowID when readable,
    /// attribute fingerprint) — unchanged and unkeyed rows included.
    baselines: Vec<(usize, Option<i64>, u64)>,
    /// The binding table as it stood at planning — ALWAYS captured
    /// (the plan's writes, records, and no-change report were all
    /// decided against it). A relink between planning and apply
    /// refuses the plan: its writes name shapes by the bindings it
    /// diffed against, and its records were recomputed over the
    /// bindings it read.
    bindings_at_planning: Vec<RowMap>,
    /// The recomputed `RefreshConflict` list (#32 W2.7) — the
    /// recordset's FULL post-refresh divergence report, replacing
    /// whatever it carries (see [`refresh`]'s doc).
    conflicts: Vec<RefreshConflict>,
    /// The mode to persist on the recordset (`RefreshOverwriteAll`
    /// `1`/`0`); `None` keeps the stored spelling.
    mode_stamp: Option<bool>,
    /// The binding read pass's observations — EVERY cell the
    /// conflict decisions, the write targets, and the divergence
    /// recompute turned on, both modes (the records are a report of
    /// the post-refresh state; a held plan whose reads went stale
    /// must refuse rather than install a stale one). Re-RESOLVED by
    /// column at apply: a row that appeared, vanished, was
    /// re-targeted, or had its value edited since planning refuses
    /// the plan as stale.
    value_reads: Vec<ValueRead>,
    /// Bindings whose shape did not resolve at planning: one
    /// appearing before the apply refuses the plan (its divergence
    /// report was decided against a document where nothing could
    /// diverge on it).
    absent_shapes: Vec<(i64, i64)>,
    /// The recordset's STORED mode at planning (the hosted W2.7
    /// review): apply re-reads it and refuses on drift — a plan
    /// decided as reconcile must not land as overwrite-all because
    /// another refresh stamped the attribute in between. The STORED
    /// value, not the effective one: an explicit override changes
    /// nothing it decided on and passes.
    mode_at_planning: RefreshMode,
    /// The column set the plan diffed against — (ColumnNameID,
    /// DataType) pairs (the hosted W2.7 review): a column added,
    /// dropped, or retyped between planning and apply refuses the
    /// plan; the per-read "lost column" refusal only fires when a
    /// read names the lost column.
    columns_at_planning: Vec<(String, Option<String>)>,
    /// Every planned write's physical target, re-derived and
    /// compared at apply (the hosted W2.7 review) — see
    /// [`PlannedWrite`].
    write_targets: Vec<PlannedWrite>,
    undo: Option<RefreshUndo>,
}

/// The undo half of [`RefreshSnapshot`].
struct RefreshUndo {
    /// The rewritten rows' original attribute lists (same indices).
    originals: Vec<(usize, Attrs)>,
    /// The removed rows themselves, at their original indices
    /// (ascending).
    removed: Vec<(usize, CacheRow)>,
    /// How many rows this apply appended.
    appended: usize,
    /// The recordset's whole original attribute list (attribute
    /// count-sized, not row-scaled) and its typed stamp fields.
    rs_attrs: Attrs,
    time_before: Option<String>,
    next_before: Option<i64>,
    /// The widened entries' original `s:datatype` lists.
    widened: Vec<(String, Option<Attrs>)>,
    /// The recordset's whole original `RefreshConflict` list — the
    /// recompute replaces it wholesale, so undo restores it whole.
    conflicts_before: Vec<RefreshConflict>,
}

/// Set (or insert) one attribute of a parsed element's stored list —
/// the list a save replays verbatim, so the stamp must edit THE LIST,
/// not just the typed field (kept in sync for model readers). An
/// attribute a foreign recordset lacked lands appended: attribute
/// order carries no schema meaning, and the authored shape (leading
/// position) is the one dc's own authoring writes.
fn set_stored_attr(attrs: &mut Attrs, name: &str, value: &str) {
    match attrs.iter_mut().find(|(k, _)| k == name) {
        Some(entry) => entry.1 = value.to_string(),
        None => attrs.push((name.to_string(), value.to_string())),
    }
}

impl crate::Command for RefreshSnapshot {
    fn label(&self) -> String {
        format!(
            "refresh recordset {} snapshot ({} rewritten, {} removed, {} appended)",
            self.recordset_id,
            self.rewritten.len(),
            self.removed.len(),
            self.appended.len()
        )
    }

    /// The snapshot records change no ink — the value writes (the
    /// batch's other half) are what the canvas sees.
    fn touched(&self, _doc: &Document) -> crate::TouchList {
        crate::TouchList::none()
    }

    fn apply(&mut self, doc: &mut Document) -> Result<()> {
        if self.undo.is_some() {
            return Ok(()); // already applied — redo goes through undo
        }
        // The shape-value gate (#32 W2.7) runs BEFORE the parts
        // borrow: every cell the read pass observed must re-resolve
        // to the same row and read the same state, or the plan is
        // stale — its skips protect edits that may since have
        // changed, its writes name rows that may since have moved.
        // A binding whose shape was ABSENT at planning stays absent:
        // one that appeared since carries values the report never
        // saw. Like every gate here, a refusal leaves the document
        // exactly as it was.
        for (page, shape) in &self.absent_shapes {
            if doc
                .pages
                .iter()
                .find(|p| p.id == *page)
                .and_then(|p| crate::scope::find_shape(&p.shapes, *shape))
                .is_some()
            {
                bail!(
                    "stale refresh plan: page:{page}/shape:{shape} was absent at \
                     planning and exists now — its linked values were never read; \
                     re-plan against the current document"
                );
            }
        }
        for read in &self.value_reads {
            let column = doc
                .data_parts
                .as_ref()
                .and_then(|data| data.recordsets.iter().find(|r| r.id == self.recordset_id))
                .and_then(|rs| rs.columns.as_ref())
                .and_then(|cols| {
                    cols.columns
                        .iter()
                        .find(|c| c.column_name_id == read.column)
                })
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "stale refresh plan: the recordset lost the column {:?} \
                         since planning — re-plan against the current document",
                        read.column
                    )
                })?;
            let shape = doc
                .pages
                .iter()
                .find(|p| p.id == read.page)
                .and_then(|p| crate::scope::find_shape(&p.shapes, read.shape))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "stale refresh plan: page:{}/shape:{} is gone — its linked \
                         value cannot be conflict-checked; re-plan against the \
                         current document",
                        read.page,
                        read.shape
                    )
                })?;
            let (name, row) = resolve_linked_row(doc, read.page, shape, column);
            if name != read.row_name {
                bail!(
                    "stale refresh plan: page:{}/shape:{}'s {} now links through \
                     {name:?} (the plan read {:?}) — the document's row mapping \
                     moved; re-plan against the current document",
                    read.page,
                    read.shape,
                    read.column,
                    read.row_name
                );
            }
            let now = match row {
                LinkedRow::Live(row) => {
                    CellRead::Value(canonical(row.cell("Value").and_then(|c| c.v.as_deref())))
                }
                LinkedRow::Dead => CellRead::Dead,
                LinkedRow::Missing => CellRead::Missing,
            };
            if now != read.read {
                bail!(
                    "stale refresh plan: page:{}/shape:{}'s {} (row {name}) reads \
                     {now:?} against the plan's {:?} — the linked cell changed \
                     since planning; re-plan against the current document",
                    read.page,
                    read.shape,
                    read.column,
                    read.read
                );
            }
        }
        // The write-target gate (the hosted W2.7 review): every
        // planned write's (section, IX) re-derives to the same
        // target, or the row MOVED since planning and the write
        // would land wherever the name now lives — a different
        // cell than the one the conflict decisions and the
        // recompute read. A shape gone since planning already
        // refused through the value reads above; a target the read
        // pass never observed rides its SetRowCell's own scope
        // refusal.
        for target in &self.write_targets {
            let gone = doc
                .pages
                .iter()
                .find(|p| p.id == target.page)
                .and_then(|p| crate::scope::find_shape(&p.shapes, target.shape))
                .is_none();
            if gone {
                continue;
            }
            let (section, ix) =
                value_write_target(doc, target.page, target.shape, &target.row_name);
            if section != target.section || ix != target.section_ix {
                bail!(
                    "stale refresh plan: page:{}/shape:{}'s {} write now targets \
                     {section} IX {ix} (the plan targeted {} IX {}) — the row \
                     moved; re-plan against the current document",
                    target.page,
                    target.shape,
                    target.row_name,
                    target.section,
                    target.section_ix
                );
            }
        }
        let data = doc
            .data_parts
            .as_mut()
            .context("the document carries no data-linking parts")?;
        // The staleness gate: EVERY row must still be exactly the row
        // the plan diffed (index, RowID, and attribute fingerprint —
        // unchanged and unkeyed rows included, so an in-place value
        // rewrite, a key acquired by a retained row, or a widened
        // bound's input growing all refuse), the row COUNT must
        // still match (per-row checks cannot see a row appended
        // since planning), the append allocation
        // must still be the first free
        // id (two append-only plans cannot both issue it), the
        // binding table a value-writing plan targeted must be
        // unchanged, the cache present, and every widened schema
        // entry resolvable — all BEFORE any mutation, so a refusal
        // (a stale plan, a diverged document) leaves the document
        // exactly as it was.
        {
            let cache = data
                .caches
                .iter()
                .find(|c| c.part == self.cache_part)
                .ok_or_else(|| {
                    anyhow::anyhow!("the snapshot cache {} is not modeled", self.cache_part)
                })?;
            // The count FIRST: per-row checks below only reach rows
            // that existed at planning, so a row APPENDED through the
            // public model in between slips past them whenever a high
            // stored NextRowID keeps the re-derived first free id
            // unchanged — and an appended row keying a value the plan
            // also appends would duplicate the key in the cache
            // (CodeRabbit round 5 on the W2.6 PR).
            if cache.rows.len() != self.baselines.len() {
                bail!(
                    "stale refresh plan: the cache carries {} rows against \
                     the plan's {} — rows were added or removed since \
                     planning; re-plan against the current document",
                    cache.rows.len(),
                    self.baselines.len()
                );
            }
            for (index, row_id, fingerprint) in &self.baselines {
                let row = cache.rows.get(*index).with_context(|| {
                    format!(
                        "stale refresh plan: cache row {index} is gone — \
                         re-plan against the current document"
                    )
                })?;
                let found = parse_row_id(row);
                if found.as_ref() != row_id.as_ref() {
                    bail!(
                        "stale refresh plan: cache row {index} is not row \
                         {row_id:?} anymore (it holds {found:?}) — re-plan \
                         against the current document"
                    );
                }
                if attrs_fingerprint(&row.attrs) != *fingerprint {
                    bail!(
                        "stale refresh plan: cache row {index} (row {row_id:?}) \
                         changed since planning — re-plan against the current document"
                    );
                }
            }
            for (name, _) in &self.widened {
                if !cache
                    .attribute_types
                    .iter()
                    .any(|at| attr_of(&at.attrs, "name") == Some(name.as_str()))
                {
                    bail!("the cache schema lost the {name:?} column");
                }
            }
        }
        // The recordset-side checks need the recordset borrow: the
        // append allocation re-derived, and the binding baseline a
        // value-writing plan targeted. Read-only, like the gate
        // above.
        {
            let rs = data
                .recordsets
                .iter()
                .find(|r| r.id == self.recordset_id)
                .ok_or_else(|| {
                    anyhow::anyhow!("no data recordset with ID {}", self.recordset_id)
                })?;
            let cache = data
                .caches
                .iter()
                .find(|c| c.part == self.cache_part)
                .ok_or_else(|| {
                    anyhow::anyhow!("the snapshot cache {} is not modeled", self.cache_part)
                })?;
            let current = first_free_row_id(rs, cache);
            if current != self.first_free {
                bail!(
                    "stale refresh plan: the first free RowID moved from {} to \
                     {current} — re-plan against the current document",
                    self.first_free
                );
            }
            if rs.row_maps != self.bindings_at_planning {
                bail!(
                    "stale refresh plan: the binding table changed since \
                     planning — re-plan against the current document"
                );
            }
            // The STORED mode baseline (the hosted W2.7 review): a
            // plan decided as reconcile must not land as
            // overwrite-all because another refresh stamped the
            // attribute in between — the skip decisions and the
            // records were made under the planning-time mode.
            if stored_refresh_mode(rs) != self.mode_at_planning {
                bail!(
                    "stale refresh plan: the recordset's stored refresh mode \
                     changed since planning — re-plan against the current \
                     document"
                );
            }
            // The column baseline (the hosted W2.7 review): the plan's
            // reads, writes, and diff all walked THIS column set with
            // THESE DataTypes — a column added, dropped, or retyped
            // in between refuses (the per-read "lost column" refusal
            // only fires when a read names the lost column).
            let columns_now: Vec<(String, Option<String>)> = rs
                .columns
                .as_ref()
                .map(|cols| {
                    cols.columns
                        .iter()
                        .map(|c| (c.column_name_id.clone(), c.data_type.clone()))
                        .collect()
                })
                .unwrap_or_default();
            if columns_now != self.columns_at_planning {
                bail!(
                    "stale refresh plan: the recordset's columns changed since \
                     planning — re-plan against the current document"
                );
            }
        }
        // The stamps — stored attribute list (what a save replays)
        // and typed fields in sync. The mode stamp (#32 W2.7) rides
        // the same list, so one undo reverts it with the refresh.
        let rs = Self::recordset(data, self.recordset_id)?;
        let rs_attrs = rs.attrs.clone();
        let time_before = rs.time_refreshed.clone();
        let next_before = rs.next_row_id;
        set_stored_attr(&mut rs.attrs, "TimeRefreshed", &self.time_refreshed);
        set_stored_attr(&mut rs.attrs, "NextRowID", &self.next_row_id.to_string());
        if let Some(overwrite_all) = self.mode_stamp {
            set_stored_attr(
                &mut rs.attrs,
                "RefreshOverwriteAll",
                if overwrite_all { "1" } else { "0" },
            );
        }
        rs.time_refreshed = Some(self.time_refreshed.clone());
        rs.next_row_id = Some(self.next_row_id);
        // The recompute's records replace the list wholesale (#32
        // W2.7) — the plan's list IS the post-refresh divergence
        // report, computed against the state this batch builds.
        let conflicts_before = std::mem::replace(&mut rs.refresh_conflicts, self.conflicts.clone());
        let cache = data
            .caches
            .iter_mut()
            .find(|c| c.part == self.cache_part)
            .ok_or_else(|| {
                anyhow::anyhow!("the snapshot cache {} is not modeled", self.cache_part)
            })?;
        // ONE pass over the drained rows: removals capture their row,
        // rewrites install the planned list (capturing the original)
        // through an ADVANCING cursor — both change lists are
        // ascending, so no per-row rescan — and everything else
        // rides through. No index shifting.
        let removed: std::collections::HashSet<usize> =
            self.removed.iter().map(|r| r.index).collect();
        let mut rewrites = self.rewritten.iter();
        let mut next_rewrite = rewrites.next();
        let mut originals = Vec::with_capacity(self.rewritten.len());
        let mut removed_rows = Vec::with_capacity(self.removed.len());
        let mut rows =
            Vec::with_capacity(cache.rows.len() - self.removed.len() + self.appended.len());
        for (i, mut row) in cache.rows.drain(..).enumerate() {
            if removed.contains(&i) {
                removed_rows.push((i, row));
                continue;
            }
            if next_rewrite.is_some_and(|plan| plan.index == i) {
                let plan = next_rewrite.expect("peeked");
                next_rewrite = rewrites.next();
                originals.push((i, std::mem::replace(&mut row.attrs, plan.attrs.clone())));
            }
            rows.push(row);
        }
        for attrs in &self.appended {
            rows.push(CacheRow {
                attrs: attrs.clone(),
            });
        }
        cache.rows = rows;
        let widened = self
            .widened
            .iter()
            .map(|(name, new)| {
                let at = cache
                    .attribute_types
                    .iter_mut()
                    .find(|at| attr_of(&at.attrs, "name") == Some(name.as_str()))
                    .with_context(|| format!("the cache schema lost the {name:?} column"))?;
                Ok((name.clone(), at.datatype.replace(new.clone())))
            })
            .collect::<Result<Vec<_>>>()?;
        self.undo = Some(RefreshUndo {
            originals,
            removed: removed_rows,
            appended: self.appended.len(),
            rs_attrs,
            time_before,
            next_before,
            widened,
            conflicts_before,
        });
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        // Resolve the targets BEFORE taking the delta: a failed
        // resolution (no recordset, no cache) must leave the delta in
        // place so the undo can be retried, not strand an applied
        // command that can never revert.
        {
            let data = doc
                .data_parts
                .as_ref()
                .context("the document carries no data-linking parts")?;
            Self::recordset_ref(data, self.recordset_id)?;
            if !data.caches.iter().any(|c| c.part == self.cache_part) {
                bail!("the snapshot cache {} is not modeled", self.cache_part);
            }
        }
        let Some(delta) = self.undo.take() else {
            return Ok(());
        };
        let data = doc
            .data_parts
            .as_mut()
            .context("the document carries no data-linking parts")?;
        let rs = Self::recordset(data, self.recordset_id)?;
        rs.attrs = delta.rs_attrs;
        rs.time_refreshed = delta.time_before;
        rs.next_row_id = delta.next_before;
        rs.refresh_conflicts = delta.conflicts_before;
        let cache = data
            .caches
            .iter_mut()
            .find(|c| c.part == self.cache_part)
            .ok_or_else(|| {
                anyhow::anyhow!("the snapshot cache {} is not modeled", self.cache_part)
            })?;
        // Reverse of the apply pass, in the order that keeps every
        // recorded index original: drop the appended tail, then
        // rebuild in ONE merge pass — survivors and saved removals
        // interleave by original index (both lists hold original
        // order), instead of shifting the survivors once per
        // reinsertion — then restore the rewritten rows' original
        // lists by the now-original indices, then the widened schema
        // bounds.
        let keep = cache.rows.len().saturating_sub(delta.appended);
        cache.rows.truncate(keep);
        let total = cache.rows.len() + delta.removed.len();
        let mut removals = delta.removed.into_iter().peekable();
        let mut survivors = std::mem::take(&mut cache.rows).into_iter();
        let mut restored = Vec::with_capacity(total);
        for i in 0..total {
            if removals.peek().is_some_and(|(ri, _)| *ri == i) {
                restored.push(removals.next().expect("peeked").1);
            } else if let Some(row) = survivors.next() {
                restored.push(row);
            }
        }
        cache.rows = restored;
        for (i, attrs) in delta.originals {
            if let Some(row) = cache.rows.get_mut(i) {
                row.attrs = attrs;
            }
        }
        for (name, original) in delta.widened {
            if let Some(at) = cache
                .attribute_types
                .iter_mut()
                .find(|at| attr_of(&at.attrs, "name") == Some(name.as_str()))
            {
                at.datatype = original;
            }
        }
        Ok(())
    }
}

impl RefreshSnapshot {
    /// The recordset the command writes, with a shared error shape.
    fn recordset(data: &mut DataParts, id: i64) -> Result<&mut vsdx::model::DataRecordSet> {
        data.recordsets
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("no data recordset with ID {id}"))
    }

    /// [`Self::recordset`]'s immutable twin — the undo's
    /// resolve-before-take probe.
    fn recordset_ref(data: &DataParts, id: i64) -> Result<()> {
        data.recordsets
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| anyhow::anyhow!("no data recordset with ID {id}"))
            .map(|_| ())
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

    /// A fresh source for the two-column fixture: (Step_ID, Name)
    /// pairs, `None` cells spelled per row.
    fn fresh(rows: &[(&str, Option<&str>)]) -> FreshSource {
        FreshSource {
            columns: vec!["Step_ID".into(), "Name".into()],
            rows: rows
                .iter()
                .map(|(k, n)| vec![Some(k.to_string()), n.map(str::to_string)])
                .collect(),
        }
    }

    /// [`fresh`] with the three-column fixture the W2.7 protection
    /// tests extend: (Step_ID, Name, Owner) triples.
    fn fresh3(rows: &[(&str, Option<&str>, Option<&str>)]) -> FreshSource {
        FreshSource {
            columns: vec!["Step_ID".into(), "Name".into(), "Owner".into()],
            rows: rows
                .iter()
                .map(|(k, n, o)| {
                    vec![
                        Some(k.to_string()),
                        n.map(str::to_string),
                        o.map(str::to_string),
                    ]
                })
                .collect(),
        }
    }

    /// The W2.6 diff, end to end on the code-built fixture (no
    /// bindings — the write-through half has its own test): changed
    /// rows rewrite surgically, added rows append past every RowID,
    /// removed rows drop, unkeyed rows ride through on both sides,
    /// the stamp lands in the stored attribute list AND the typed
    /// field, and one undo restores the cache exactly.
    #[test]
    fn refresh_diffs_by_key_and_undo_restores_the_cache() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // An unkeyed cached row (no Step_ID attr) and a stale stored
        // NextRowID above the ids on the ground.
        let data = ed.doc.data_parts.as_mut().unwrap();
        data.caches[0].rows.push(CacheRow {
            attrs: vec![("c0".into(), "9".into()), ("Foreign".into(), "kept".into())],
        });
        data.recordsets[0].next_row_id = Some(11);
        let data = ed.doc.data_parts.as_ref().unwrap();
        let before: Vec<Vec<(String, String)>> = data.caches[0]
            .rows
            .iter()
            .map(|r| r.attrs.clone())
            .collect();
        let attrs_before = data.recordsets[0].attrs.clone();

        // 100 removed, 200's Name minted (was the ADO null), 300
        // added, one fresh row keyless.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[
                ("200", Some("Reviewed")),
                ("300", Some("Added")),
                ("", Some("no key")),
            ]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert_eq!(plan.key_column, "Step_ID");
        assert!(plan.removed.iter().any(|r| r.row_id == 1 && r.key == "100"));
        assert_eq!(plan.updated.len(), 1);
        assert_eq!(plan.updated[0].row_id, 2);
        assert_eq!(plan.updated[0].key, "200");
        assert_eq!(plan.updated[0].shapes, 0, "no bindings in this fixture");
        assert_eq!(plan.updated[0].changes.len(), 1);
        assert_eq!(plan.updated[0].changes[0].column, "Name");
        assert_eq!(plan.updated[0].changes[0].from, None);
        assert_eq!(plan.updated[0].changes[0].to.as_deref(), Some("Reviewed"));
        assert_eq!(plan.added.len(), 1);
        assert_eq!(plan.added[0].key, "300");
        assert_eq!(
            plan.added[0].row_id, 11,
            "the stored NextRowID=11 marks the first free id — past the unkeyed row's c0=9"
        );
        assert_eq!(plan.unchanged, 0);
        assert_eq!(plan.unkeyed_cache, 1);
        assert_eq!(plan.unkeyed_fresh, 1);
        let (label, _) = ed.apply(plan.cmd).unwrap();
        assert!(label.contains("refresh recordset 1"), "{label}");
        {
            let data = ed.doc.data_parts.as_ref().unwrap();
            let rs = &data.recordsets[0];
            // The stamp: stored attribute list (what a save replays)
            // and typed field in sync; NextRowID one past the last
            // appended id, never below the stale stored 11.
            assert_eq!(rs.time_refreshed.as_deref(), Some("2026-12-20T00:00:00"));
            assert_eq!(rs.next_row_id, Some(12));
            assert!(rs
                .attrs
                .contains(&("TimeRefreshed".into(), "2026-12-20T00:00:00".into())));
            assert!(rs.attrs.contains(&("NextRowID".into(), "12".into())));
            // The cache: kept row rewritten in place (c0 and the
            // foreign attr untouched, the Name attr APPENDED — the
            // ADO-null-to-value transition), removed row gone,
            // appended row last, unkeyed row verbatim.
            let rows = &data.caches[0].rows;
            assert_eq!(rows.len(), 3);
            assert_eq!(
                rows[0].attrs,
                vec![
                    ("c0".into(), "2".into()),
                    ("Step_ID".into(), "200".into()),
                    ("Name".into(), "Reviewed".into()),
                ]
            );
            assert_eq!(
                rows[1].attrs,
                vec![("c0".into(), "9".into()), ("Foreign".into(), "kept".into()),],
                "the unkeyed row rides through verbatim"
            );
            assert_eq!(
                rows[2].attrs,
                vec![
                    ("c0".into(), "11".into()),
                    ("Step_ID".into(), "300".into()),
                    ("Name".into(), "Added".into()),
                ],
                "the appended row takes the author's shape"
            );
        }
        // ONE undo restores the cache and the stamp exactly.
        let undone = ed.undo().unwrap().map(|(l, _)| l).unwrap();
        assert!(undone.contains("refresh recordset 1"), "{undone}");
        assert!(!ed.history.can_undo());
        let data = ed.doc.data_parts.as_ref().unwrap();
        let after: Vec<Vec<(String, String)>> = data.caches[0]
            .rows
            .iter()
            .map(|r| r.attrs.clone())
            .collect();
        assert_eq!(before, after, "the cache restored member-for-member");
        assert_eq!(data.recordsets[0].attrs, attrs_before);
        assert_eq!(data.recordsets[0].time_refreshed, None);
        assert_eq!(data.recordsets[0].next_row_id, Some(11));
    }

    /// The write-through half: a changed row's new values reach every
    /// shape its `RowMap` binds — the same `SetRowCell` write that
    /// minted the row, unit per the DECLARED type — and the binding
    /// records are the same records after the refresh (the stability
    /// contract; the refresh never touches them).
    #[test]
    fn refresh_writes_changed_values_through_to_bound_shapes() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        let scope = Scope::Shape { page: 0, shape: 5 };
        ed.apply(link_data_row(&ed.doc, 1, "200", scope.clone()).unwrap())
            .unwrap();
        let bindings_before = {
            let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
            (
                rs.row_maps.clone(),
                rs.primary_key.as_ref().unwrap().row_values.clone(),
            )
        };
        // Row 2's Name mints; its Step_ID (the key) cannot change.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert_eq!(plan.updated[0].shapes, 1);
        ed.apply(plan.cmd).unwrap();
        {
            let shape = &ed.doc.pages[0].shapes[0];
            let sec = shape.sheet.section("Property", 0).unwrap();
            let name = sec
                .rows
                .iter()
                .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
                .unwrap();
            assert_eq!(name.cell("Value").unwrap().v.as_deref(), Some("Reviewed"));
            assert_eq!(name.cell("Value").unwrap().u.as_deref(), Some("STR"));
            let id = sec
                .rows
                .iter()
                .find(|r| r.n.as_deref() == Some("_VisDM_Step_ID"))
                .unwrap();
            assert_eq!(id.cell("Value").unwrap().v.as_deref(), Some("200"));
        }
        // The refresh left the binding records alone.
        let rs = &ed.doc.data_parts.as_ref().unwrap().recordsets[0];
        assert_eq!(rs.row_maps, bindings_before.0);
        assert_eq!(
            rs.primary_key.as_ref().unwrap().row_values,
            bindings_before.1
        );
        // Undo reverts the value write AND the cache rewrite; the
        // binding records were never the refresh's to touch.
        ed.undo().unwrap();
        let shape = &ed.doc.pages[0].shapes[0];
        let sec = shape.sheet.section("Property", 0).unwrap();
        let name = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
            .unwrap();
        assert_eq!(name.cell("Value").unwrap().v.as_deref(), Some(""));
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(cache.rows.len(), 2);
        assert_eq!(attr_of(&cache.rows[1].attrs, "Name"), None);
    }

    /// The refresh refusals: schema drift names both sides, duplicate
    /// keys refuse on either side, ragged rows refuse, and the
    /// keyless-recordset / no-parts refusals ride
    /// `recordset_link_inputs` unchanged.
    #[test]
    fn refresh_refusals_name_the_miss() {
        let doc = doc_with_parts();
        // Schema drift: a missing and an extra column.
        let drifted = FreshSource {
            columns: vec!["Step_ID".into(), "Owner".into()],
            rows: vec![vec![Some("100".into()), Some("x".into())]],
        };
        let err = refresh(&doc, 1, &drifted, "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("missing: [Name]"), "{err}");
        assert!(err.contains("extra: [Owner]"), "{err}");
        // Ragged rows.
        let ragged = FreshSource {
            columns: vec!["Step_ID".into(), "Name".into()],
            rows: vec![vec![Some("100".into())]],
        };
        let err = refresh(&doc, 1, &ragged, "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("row 0 carries 1 cells"), "{err}");
        // A duplicated fresh column name — the SET check alone would
        // fold two cells onto one recordset column (CodeRabbit round
        // on the W2.6 PR).
        let dup_column = FreshSource {
            columns: vec!["Step_ID".into(), "Name".into(), "Name".into()],
            rows: vec![vec![
                Some("100".into()),
                Some("Draft".into()),
                Some("shadowed".into()),
            ]],
        };
        let err = refresh(&doc, 1, &dup_column, "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("column \"Name\" twice"), "{err}");
        // A value XML 1.0 cannot carry in any position — it would
        // ride the cache part verbatim and corrupt the saved
        // package; import authoring refuses the same text
        // (CodeRabbit round 5 on the W2.6 PR). Legal whitespace
        // (tab/newline/CR — the writer escapes those) still rides.
        let illegal = FreshSource {
            columns: vec!["Step_ID".into(), "Name".into()],
            rows: vec![vec![Some("100".into()), Some("a\u{1}b".into())]],
        };
        let err = refresh(&doc, 1, &illegal, "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("U+0001"), "{err}");
        assert!(err.contains("column \"Name\""), "{err}");
        let mut nonchar = fresh(&[("100", Some("x"))]);
        nonchar.rows[0][1] = Some("end\u{FFFF}".into());
        let err = refresh(&doc, 1, &nonchar, "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("U+FFFF"), "{err}");
        let whitespace = fresh(&[("100", Some("a\tb\nc\r\n"))]);
        assert!(refresh(&doc, 1, &whitespace, "t", None).is_ok());
        // Duplicate fresh keys.
        let dup_fresh = fresh(&[("100", Some("a")), ("100", Some("b"))]);
        let err = refresh(&doc, 1, &dup_fresh, "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(
            err.contains("fresh source keys Step_ID=\"100\" twice"),
            "{err}"
        );
        // Duplicate cache keys.
        let mut dup_cache = doc_with_parts();
        dup_cache.data_parts.as_mut().unwrap().caches[0]
            .rows
            .push(CacheRow {
                attrs: vec![("c0".into(), "3".into()), ("Step_ID".into(), "100".into())],
            });
        let err = refresh(&dup_cache, 1, &fresh(&[("100", Some("a"))]), "t", None)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("cache keys Step_ID=\"100\" twice"), "{err}");
        assert!(err.contains("not unique"), "{err}");
        // The shared refusals.
        assert!(refresh(&Document::default(), 1, &fresh(&[]), "t", None).is_err());
        let mut no_key = doc_with_parts();
        no_key.data_parts.as_mut().unwrap().recordsets[0].primary_key = None;
        assert!(refresh(&no_key, 1, &fresh(&[]), "t", None).is_err());
    }

    /// A refresh whose source matches the cache changes nothing but
    /// the stamp — and a SECOND refresh of the already-refreshed
    /// document diffs to zero (the idempotence the CLI's relink-style
    /// flows rely on).
    #[test]
    fn refresh_of_an_unchanged_source_diffs_to_zero() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // The fixture's own rows, Name spelled as cached (row 2's is
        // the ADO null).
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None)]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert!(plan.updated.is_empty());
        assert!(plan.added.is_empty());
        assert!(plan.removed.is_empty());
        assert_eq!(plan.unchanged, 2);
        ed.apply(plan.cmd).unwrap();
        let again = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None)]),
            "2026-12-21T00:00:00",
            None,
        )
        .unwrap();
        assert!(again.updated.is_empty());
        assert!(again.added.is_empty());
        assert!(again.removed.is_empty());
        // The second stamp still lands (it IS the refresh time).
        ed.apply(again.cmd).unwrap();
        assert_eq!(
            ed.doc.data_parts.as_ref().unwrap().recordsets[0]
                .time_refreshed
                .as_deref(),
            Some("2026-12-21T00:00:00")
        );
    }

    /// A refresh whose value writes cannot land (a `RowMap` targeting
    /// a shape the page does not carry — a foreign dangling binding)
    /// refuses WHOLE: the Macro rolls its children back, so the
    /// cache, the stamps, and any earlier shape's write all return to
    /// their pre-refresh state, and the failed step never enters the
    /// history (CodeRabbit round on the W2.6 PR — pinned here so the
    /// rollback contract stays evidenced).
    #[test]
    fn a_failed_refresh_leaves_no_state_and_no_history_entry() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        // Row 2 bound TWICE: to live shape 5 and to missing shape 99
        // (a foreign dangling record the linker would never write).
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 99,
                attrs: Vec::new(),
            },
        ];
        let snapshot_before = format!(
            "{:?}",
            (
                ed.doc.data_parts.as_ref().unwrap().caches[0].rows.clone(),
                ed.doc.data_parts.as_ref().unwrap().recordsets[0]
                    .attrs
                    .clone(),
                ed.doc.data_parts.as_ref().unwrap().recordsets[0]
                    .time_refreshed
                    .clone(),
            )
        );
        let result = ed.apply(
            refresh(
                &ed.doc,
                1,
                &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
                "2026-12-20T00:00:00",
                None,
            )
            .unwrap()
            .cmd,
        );
        let err = result
            .expect_err("the dangling target must fail the batch")
            .to_string();
        assert!(err.contains("shape 99 not found on page 0"), "{err}");
        assert!(
            !ed.history.can_undo(),
            "the failed step never entered the history"
        );
        let snapshot_after = format!(
            "{:?}",
            (
                ed.doc.data_parts.as_ref().unwrap().caches[0].rows.clone(),
                ed.doc.data_parts.as_ref().unwrap().recordsets[0]
                    .attrs
                    .clone(),
                ed.doc.data_parts.as_ref().unwrap().recordsets[0]
                    .time_refreshed
                    .clone(),
            )
        );
        assert_eq!(
            snapshot_before, snapshot_after,
            "the rollback restored the cache and the stamps exactly"
        );
        // And the LIVE target of the same row was rolled back too —
        // shape 5 carries no minted rows at all.
        let shape = &ed.doc.pages[0].shapes[0];
        assert!(shape.sheet.section("Property", 0).is_none());
    }

    /// A plan held across another mutation of the cache refuses as
    /// STALE instead of landing its recorded attributes on whatever
    /// row now sits at the planned index — the apply-time RowID
    /// check (CodeRabbit round on the W2.6 PR).
    #[test]
    fn a_stale_refresh_plan_refuses_instead_of_crosswriting() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // Plan A: rewrite row index 1 (row 2, key 200).
        let plan_a = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        // Mutation B between planning and apply: row 1 leaves, so the
        // cache shrinks and index 1 now holds a different row — here,
        // nothing (a one-row cache).
        let plan_b = refresh(
            &ed.doc,
            1,
            &fresh(&[("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        ed.apply(plan_b.cmd).unwrap();
        let err = ed
            .apply(plan_a.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        // The row-count check fires first (the cache shrank to one
        // row); the per-row baseline behind it is pinned by its own
        // tests below.
        assert!(err.contains("carries 1 rows against the plan's 2"), "{err}");
        // The cache is exactly plan B's result — A wrote nothing.
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(cache.rows.len(), 1);
        assert_eq!(attr_of(&cache.rows[0].attrs, "Name"), Some("Reviewed"));
    }

    /// Appended RowIDs skip past the ids the BINDING TABLES still
    /// reference, not just the cache's own: a refresh may remove a
    /// row whose `RowMap` survives (the stability contract), and
    /// reissuing its id to an appended row would aim a later
    /// refresh's value writes at the dead row's shape (CodeRabbit
    /// round on the W2.6 PR).
    #[test]
    fn appended_rowids_reserve_what_bindings_still_reference() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // A foreign shape: the cache lost row 2 (only row 1 remains),
        // NextRowID is absent, but row 2's binding survives.
        let data = ed.doc.data_parts.as_mut().unwrap();
        data.caches[0].rows.truncate(1);
        data.recordsets[0].next_row_id = None;
        data.recordsets[0].row_maps = vec![RowMap {
            row_id: 2,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("300", Some("Added"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert_eq!(plan.added.len(), 1);
        assert_eq!(
            plan.added[0].row_id, 3,
            "row 2 stays reserved for the surviving binding"
        );
        ed.apply(plan.cmd).unwrap();
        assert_eq!(
            ed.doc.data_parts.as_ref().unwrap().recordsets[0].next_row_id,
            Some(4)
        );
    }

    /// A value write targets the section the named row LIVES in —
    /// the Shape Data dialog's #433 rule, not a hardcoded canonical
    /// spelling: a foreign shape whose live `_VisDM_Name` row sits in
    /// a legacy `Prop` section is updated IN PLACE, and no canonical
    /// `Property` section is materialized to shadow it (CodeRabbit
    /// round 2 on the W2.6 PR).
    #[test]
    fn value_writes_update_a_legacy_prop_row_in_place() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // The bound shape's linked row lives under the legacy
        // spelling only, with sibling cells a seed would lose.
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[(
                    "Prop",
                    vec![
                        prop_row("_VisDM_Name", "", false),
                        prop_row("Foreign", "sibling", false),
                    ],
                )],
            )],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 2,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        ed.apply(plan.cmd).unwrap();
        let shape = &ed.doc.pages[0].shapes[0];
        // No canonical section appeared; the legacy row updated in
        // place with its sibling intact.
        assert!(
            shape.sheet.section("Property", 0).is_none(),
            "no canonical section materialized to shadow the legacy row"
        );
        let sec = shape.sheet.section("Prop", 0).unwrap();
        let name = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
            .unwrap();
        assert_eq!(name.cell("Value").unwrap().v.as_deref(), Some("Reviewed"));
        assert!(sec.rows.iter().any(|r| r.n.as_deref() == Some("Foreign")));
    }

    /// A foreign recordset multi-binding one shape to two rows whose
    /// changed values DISAGREE refuses the refresh — a silent
    /// last-write-wins would report both as delivered (CodeRabbit
    /// round 2 on the W2.6 PR). The same value from both rows rides
    /// (idempotent).
    #[test]
    fn disagreeing_multi_bound_writes_are_refused() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        // Both rows change Name, differently.
        let err = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Left")), ("200", Some("Right"))]),
            "t",
            None,
        )
        .err()
        .unwrap()
        .to_string();
        assert!(err.contains("disagree on _VisDM_Name"), "{err}");
        assert!(err.contains("page:0/shape:5"), "{err}");
        // The same value from both rows rides as ONE write.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Same")), ("200", Some("Same"))]),
            "t",
            None,
        )
        .unwrap();
        let (label, _) = ed.apply(plan.cmd).unwrap();
        assert!(label.contains("2 updated"), "{label}");
        let shape = &ed.doc.pages[0].shapes[0];
        let sec = shape.sheet.section("Property", 0).unwrap();
        let name = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
            .unwrap();
        assert_eq!(name.cell("Value").unwrap().v.as_deref(), Some("Same"));
    }

    /// The fingerprint baseline catches drift on a row the plan
    /// classified UNCHANGED — the case the RowID-only gate misses
    /// (CodeRabbit round 2 on the W2.6 PR): plan A sees row 2 with
    /// no Name (nothing to do), plan B mints one, and A applied after
    /// B must refuse instead of stamping over the drift.
    #[test]
    fn a_plan_refuses_when_an_unchanged_row_drifted() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // A: nothing to do for row 2 (its source also has no Name).
        let plan_a = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None)]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert!(plan_a.updated.is_empty());
        // B mints row 2's Name in place — same index, same RowID.
        let plan_b = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        ed.apply(plan_b.cmd).unwrap();
        let err = ed
            .apply(plan_a.cmd)
            .expect_err("the drifted plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("changed since planning"), "{err}");
        // B's result stands untouched.
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(attr_of(&cache.rows[1].attrs, "Name"), Some("Reviewed"));
    }

    /// Two append-only plans against one cache: the second refuses —
    /// the first-free gate re-derives the allocation and finds it
    /// moved (CodeRabbit round 2 on the W2.6 PR; no index checks
    /// exist for appends, so the allocation IS the check).
    #[test]
    fn a_second_append_only_plan_refuses() {
        let mut ed = crate::Editor::new(doc_with_parts());
        let plan_a = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None), ("300", Some("A"))]),
            "t",
            None,
        )
        .unwrap();
        let plan_b = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None), ("400", Some("B"))]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(plan_a.added[0].row_id, 3);
        assert_eq!(
            plan_b.added[0].row_id, 3,
            "both planned against the same cache"
        );
        ed.apply(plan_a.cmd).unwrap();
        let err = ed
            .apply(plan_b.cmd)
            .expect_err("the second append plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        // The row-count check fires first (A's append grew the
        // cache); the first-free re-derivation behind it is pinned
        // by the grew-after-planning and unkeyed-drift tests.
        assert!(err.contains("carries 3 rows against the plan's 2"), "{err}");
        // A's row 3 stands; B's key never landed.
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert!(cache
            .rows
            .iter()
            .any(|r| attr_of(&r.attrs, "Step_ID") == Some("300")));
        assert!(!cache
            .rows
            .iter()
            .any(|r| attr_of(&r.attrs, "Step_ID") == Some("400")));
    }

    /// A cache that GREW after planning refuses the apply even when
    /// a high stored NextRowID keeps the re-derived first free id
    /// unchanged — the per-row baselines only reach rows that
    /// existed at planning, so a hand-appended row keying the value
    /// the plan also appends would duplicate the key in the cache
    /// (CodeRabbit round 5 on the W2.6 PR).
    #[test]
    fn a_cache_that_grew_after_planning_refuses() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // The stored marker sits high: the append below is planned
        // to issue RowID 11, and a row appended with RowID 9
        // afterwards does not move the first free id.
        ed.doc.data_parts.as_mut().unwrap().recordsets[0].next_row_id = Some(11);
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[
                ("100", Some("Draft")),
                ("200", None),
                ("300", Some("Added")),
            ]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(plan.added[0].row_id, 11);
        // A row keying 300 joins the cache through the public model
        // after planning — under the plan's issued id, so the first
        // free id the gate re-derives is still 11.
        ed.doc.data_parts.as_mut().unwrap().caches[0]
            .rows
            .push(CacheRow {
                attrs: vec![
                    ("c0".into(), "9".into()),
                    ("Step_ID".into(), "300".into()),
                    ("Name".into(), "Added".into()),
                ],
            });
        let err = ed
            .apply(plan.cmd)
            .expect_err("the grown cache must refuse the plan")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("carries 3 rows against the plan's 2"), "{err}");
        // Exactly one row keys 300 — the hand-appended one; the
        // plan's duplicate never landed.
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(
            cache
                .rows
                .iter()
                .filter(|r| attr_of(&r.attrs, "Step_ID") == Some("300"))
                .count(),
            1
        );
    }

    /// A value-writing plan refuses when the BINDING TABLE moved —
    /// a relink between planning and apply would otherwise write row
    /// 2's values to a shape no longer bound to it (CodeRabbit round
    /// 2 on the W2.6 PR).
    #[test]
    fn a_plan_refuses_when_the_binding_table_changed() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[]), shape_with(6, None, &[])],
            ..Default::default()
        });
        let scope5 = Scope::Shape { page: 0, shape: 5 };
        ed.apply(link_data_row(&ed.doc, 1, "200", scope5).unwrap())
            .unwrap();
        // The plan writes row 2's new Name to shape 5...
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        // ...then a relink moves the binding to shape 6 first.
        let scope6 = Scope::Shape { page: 0, shape: 6 };
        ed.apply(link_data_row(&ed.doc, 1, "200", scope6).unwrap())
            .unwrap();
        let err = ed
            .apply(plan.cmd)
            .expect_err("the plan with moved bindings must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("binding table changed"), "{err}");
        // Shape 6's minted value is the LINK's, not the refused
        // refresh's.
        let shape6 = &ed.doc.pages[0].shapes[1];
        let sec6 = shape6.sheet.section("Property", 0).unwrap();
        assert_eq!(
            sec6.rows
                .iter()
                .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
                .unwrap()
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some("")
        );
    }

    /// A failed UNDO keeps its command for a retry: the History puts
    /// the command back when its undo errors, so a transient failure
    /// (here: the cache part model temporarily gone) does not strand
    /// an applied refresh that can never revert (CodeRabbit round 2
    /// on the W2.6 PR).
    #[test]
    fn a_failed_undo_is_retryable() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        let scope = Scope::Shape { page: 0, shape: 5 };
        ed.apply(link_data_row(&ed.doc, 1, "200", scope).unwrap())
            .unwrap();
        ed.apply(
            refresh(
                &ed.doc,
                1,
                &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
                "2026-12-20T00:00:00",
                None,
            )
            .unwrap()
            .cmd,
        )
        .unwrap();
        // The transient failure: the cache model disappears.
        let saved = ed.doc.data_parts.as_ref().unwrap().caches.clone();
        ed.doc.data_parts.as_mut().unwrap().caches.clear();
        assert!(ed.undo().is_err(), "the missing cache fails the undo");
        // The command survived on the undo stack — not dropped.
        assert!(ed.history.can_undo());
        // Restore, retry: the whole refresh reverts.
        ed.doc.data_parts.as_mut().unwrap().caches = saved;
        let undone = ed.undo().unwrap().map(|(l, _)| l).unwrap();
        assert!(undone.contains("refresh recordset 1"), "{undone}");
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(attr_of(&cache.rows[1].attrs, "Name"), None);
        let shape = &ed.doc.pages[0].shapes[0];
        let sec = shape.sheet.section("Property", 0).unwrap();
        assert_eq!(
            sec.rows
                .iter()
                .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
                .unwrap()
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some(""),
            "the shape write reverted with the retried undo"
        );
        // The link step below it survives — the history is whole.
        assert!(ed.history.can_undo());
    }

    /// A retained UNKEYED row that changes after planning refuses
    /// the apply — both halves of the round-3 concern in one: a row
    /// that ACQUIRES the key a plan appends would collide (two
    /// cached rows keying one value), and a value that grows feeds
    /// the widening computation the plan already made (CodeRabbit
    /// round 3 on the W2.6 PR). Unkeyed rows are baselined like
    /// keyed ones.
    #[test]
    fn a_retained_unkeyed_row_that_changed_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // An unkeyed cached row rides through every plan.
        ed.doc.data_parts.as_mut().unwrap().caches[0]
            .rows
            .push(CacheRow {
                attrs: vec![("c0".into(), "9".into())],
            });
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[
                ("100", Some("Draft")),
                ("200", None),
                ("300", Some("Added")),
            ]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert_eq!(plan.unkeyed_cache, 1);
        assert_eq!(plan.added[0].key, "300");
        // The retained row acquires key 300 before the apply — the
        // collision the gate must catch.
        let cache = &mut ed.doc.data_parts.as_mut().unwrap().caches[0];
        cache.rows[2].attrs.push(("Step_ID".into(), "300".into()));
        let err = ed
            .apply(plan.cmd)
            .expect_err("the drifted unkeyed row must refuse the plan")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("changed since planning"), "{err}");
        // And the 300 append never landed beside the acquired key.
        let rows = &ed.doc.data_parts.as_ref().unwrap().caches[0].rows;
        assert_eq!(
            rows.iter()
                .filter(|r| attr_of(&r.attrs, "Step_ID") == Some("300"))
                .count(),
            1
        );
    }

    /// A plan that updates an UNBOUND row captures the binding table
    /// too: a link between planning and apply must refuse the apply —
    /// the plan decided its writes against the binding table it saw,
    /// and applying after a fresh link would update the cache but
    /// leave the newly bound shape stale (CodeRabbit round 3 on the
    /// W2.6 PR).
    #[test]
    fn a_link_after_planning_an_unbound_update_refuses() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        // Row 2 is unbound; the plan changes its Name.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        assert_eq!(plan.updated[0].shapes, 0);
        // A link binds row 2 to shape 5 before the apply.
        let scope = Scope::Shape { page: 0, shape: 5 };
        ed.apply(link_data_row(&ed.doc, 1, "200", scope).unwrap())
            .unwrap();
        let err = ed
            .apply(plan.cmd)
            .expect_err("the plan with a fresh binding must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("binding table changed"), "{err}");
        // The cache still holds the LINK's snapshot; shape 5 carries
        // the link's minted value.
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(attr_of(&cache.rows[1].attrs, "Name"), None);
    }

    /// A value write onto a shape whose `_VisDM_Name` row is
    /// INHERITED (a grouped child carrying only `MasterShape`, the
    /// row living on the master's root under legacy `Prop`)
    /// materializes locally SEEDED with the inherited cells — the
    /// #196/#433 machinery every shape-data write rides — so the
    /// refresh's write preserves Label, Type, DataLinked, and the
    /// sibling rows instead of shadowing them with a Value-only row
    /// (CodeRabbit round 3's question, pinned as evidence).
    #[test]
    fn inherited_master_rows_seed_the_refresh_write() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // Master 7's root carries the linked row under legacy Prop,
        // with the full minted anatomy.
        let mut inherited = prop_row("_VisDM_Name", "", false);
        inherited.cells.push((
            "DataLinked".into(),
            Cell {
                v: Some("1".into()),
                ..Cell::default()
            },
        ));
        let master_root = shape_with(0, None, &[("Prop", vec![inherited])]);
        ed.doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![master_root],
            ..Default::default()
        });
        // The page: a group instantiating master 7, its child
        // carrying only MasterShape=0 — the inheritance form the
        // matcher reads through `instance_source`.
        let mut child = shape_with(2, None, &[]);
        child.master_shape = Some(0);
        let mut group = shape_with(1, Some(7), &[]);
        group.sub_shapes.push(child);
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![group],
            ..Default::default()
        });
        // The child is bound to row 2 (a foreign binding naming it).
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 2,
            page_id: 0,
            shape_id: 2,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
            "2026-12-20T00:00:00",
            None,
        )
        .unwrap();
        ed.apply(plan.cmd).unwrap();
        let child = &ed.doc.pages[0].shapes[0].sub_shapes[0];
        let sec = child
            .sheet
            .section("Property", 0)
            .expect("the write materialized the canonical section on the instance");
        let name = sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
            .unwrap();
        assert_eq!(name.cell("Value").unwrap().v.as_deref(), Some("Reviewed"));
        assert_eq!(
            name.cell("DataLinked").unwrap().v.as_deref(),
            Some("1"),
            "the seed carried the inherited cells, not a Value-only shadow"
        );
        // The master root's inherited row is untouched — the edit
        // materialized on the instance, Visio's first-edit rule.
        let master_root = &ed.doc.masters[0].shapes[0];
        let master_sec = master_root.sheet.section("Prop", 0).unwrap();
        assert_eq!(
            master_sec
                .rows
                .iter()
                .find(|r| r.n.as_deref() == Some("_VisDM_Name"))
                .unwrap()
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some("")
        );
    }

    /// A refresh undo that failed part-way RESUMES at the failed
    /// child on retry: the value writes' `SetRowCell` children
    /// already undid (one of them removing a section it
    /// MATERIALIZED — an undo not safe to repeat, the rerun finds
    /// the section gone and errors), so the retried undo must skip
    /// them and still reach the snapshot's restore (CodeRabbit
    /// round 5 on the W2.6 PR). The earlier retry test's link step
    /// pre-created the local section, which is why it could not
    /// catch this.
    #[test]
    fn a_failed_undo_resumes_at_the_failed_child() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // The inherited-write setup: master 7's root carries the
        // linked row, the bound child carries only MasterShape=0.
        let mut inherited = prop_row("_VisDM_Name", "", false);
        inherited.cells.push((
            "DataLinked".into(),
            Cell {
                v: Some("1".into()),
                ..Cell::default()
            },
        ));
        let master_root = shape_with(0, None, &[("Prop", vec![inherited])]);
        ed.doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![master_root],
            ..Default::default()
        });
        let mut child = shape_with(2, None, &[]);
        child.master_shape = Some(0);
        let mut group = shape_with(1, Some(7), &[]);
        group.sub_shapes.push(child);
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![group],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 2,
            page_id: 0,
            shape_id: 2,
            attrs: Vec::new(),
        }];
        // No link step — the refresh's own write materializes the
        // local section on the instance.
        ed.apply(
            refresh(
                &ed.doc,
                1,
                &fresh(&[("100", Some("Draft")), ("200", Some("Reviewed"))]),
                "t",
                None,
            )
            .unwrap()
            .cmd,
        )
        .unwrap();
        let child = &ed.doc.pages[0].shapes[0].sub_shapes[0];
        assert!(
            child.sheet.section("Property", 0).is_some(),
            "the refresh materialized the local section"
        );
        // The transient failure: the cache model disappears. The
        // snapshot's undo (LAST in the undo pass) errors after the
        // value write's undo already removed its section.
        let saved = ed.doc.data_parts.as_ref().unwrap().caches.clone();
        ed.doc.data_parts.as_mut().unwrap().caches.clear();
        assert!(ed.undo().is_err(), "the missing cache fails the undo");
        assert!(ed.history.can_undo(), "the command is retained for retry");
        // Restore, retry: the undo resumes — it must not rerun the
        // value write's undo (the section it created is already
        // gone) and must still complete the snapshot's restore.
        ed.doc.data_parts.as_mut().unwrap().caches = saved;
        let undone = ed.undo().unwrap().map(|(l, _)| l).unwrap();
        assert!(undone.contains("refresh recordset 1"), "{undone}");
        assert!(
            ed.history.can_redo(),
            "the undo completed — the command moved to the redo stack"
        );
        let child = &ed.doc.pages[0].shapes[0].sub_shapes[0];
        assert!(
            child.sheet.section("Property", 0).is_none(),
            "the materialized section is gone (removed by the first \
             attempt; the retry did not rerun it)"
        );
        let cache = &ed.doc.data_parts.as_ref().unwrap().caches[0];
        assert_eq!(
            attr_of(&cache.rows[1].attrs, "Name"),
            None,
            "the snapshot restore completed on the resumed undo"
        );
    }
    /// A delivered write to a SHARED cell is compared against every
    /// binding's own fresh value, not assumed equal to it: two rows
    /// bind one shape, only the first changes Name, its write lands
    /// the new value on the cell both bindings read — and the
    /// second binding's own fresh value (the ADO null) no longer
    /// matches what the shape shows, so IT is flagged (CodeRabbit
    /// round 1 on the W2.7 PR).
    #[test]
    fn a_shared_cells_delivered_value_is_compared_per_binding() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Draft", false)])],
            )],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        // Row 1's Name changes; row 2's stays the ADO null.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(plan.updated.len(), 1);
        assert_eq!(plan.updated[0].shapes, 1);
        // The unchanged-row binding diverges through the shared
        // cell: the shape now shows row 1's value against row 2's
        // null.
        assert_eq!(plan.conflicts.len(), 1);
        assert_eq!(plan.conflicts[0].row_id, 2);
        assert_eq!(plan.conflicts[0].columns.len(), 1);
        assert_eq!(plan.conflicts[0].columns[0].column, "Name");
        assert_eq!(
            plan.conflicts[0].columns[0].local.as_deref(),
            Some("Draft2")
        );
        assert_eq!(plan.conflicts[0].columns[0].source, None);
        ed.apply(plan.cmd).unwrap();
        let rs = ed.doc.data_parts.as_ref().unwrap();
        assert_eq!(rs.recordsets[0].refresh_conflicts.len(), 1);
        assert_eq!(rs.recordsets[0].refresh_conflicts[0].row_id, 2);
    }

    /// A linked row that APPEARS between planning and apply refuses
    /// the plan: the conflict pass saw nothing to protect (the
    /// missing-row rule — the write mints), and the row that showed
    /// up carries a value that write would silently clobber
    /// (CodeRabbit round 1 on the W2.7 PR).
    #[test]
    fn a_row_appearing_after_planning_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        assert!(plan.conflicts.is_empty(), "nothing conflicts yet");
        // The row appears with a local value before the apply.
        ed.doc.pages[0].shapes[0]
            .sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "Property".into(),
                rows: vec![prop_row("_VisDM_Name", "Late Edit", false)],
                ..Default::default()
            }));
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("linked cell changed"), "{err}");
        // The refusal left the late edit exactly as it was.
        let sheet_rows = &ed.doc.pages[0].shapes[0].sheet.children;
        assert!(sheet_rows
            .iter()
            .any(|c| matches!(c, vsdx::model::SheetChild::Section(s)
                if s.rows.iter().any(|r| r.n.as_deref() == Some("_VisDM_Name")))));
    }

    /// A skipped binding's kept local value is PROTECTED from another
    /// binding's write to the same cell: two rows bind one shape, the
    /// first conflicts (skipped, its Name kept), the second would
    /// write a different Name onto the same cell — the plan refuses
    /// instead of clobbering what the skip protected (CodeRabbit
    /// round 1 on the W2.7 PR).
    #[test]
    fn a_skipped_bindings_kept_value_blocks_the_shared_cells_write() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Local", false)])],
            )],
            ..Default::default()
        });
        // Row 2's cached Name equals the shape's local value (its
        // binding stays clean); row 1's does not.
        ed.doc.data_parts.as_mut().unwrap().caches[0].rows[1]
            .attrs
            .push(("Name".into(), "Local".into()));
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        let err = match refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("B")), ("200", Some("C"))]),
            "t",
            None,
        ) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("the clobbering plan must refuse"),
        };
        assert!(err.contains("cannot both keep a local edit"), "{err}");
        assert!(err.contains("_VisDM_Name"), "{err}");
    }

    /// The gate re-RESOLVES the column, not just the row name it
    /// planned against: a plan that read a bare reuse row refuses
    /// when the declared row appears beside it — the document's own
    /// mapping moved (CodeRabbit round 1 on the W2.7 PR).
    #[test]
    fn a_moved_row_mapping_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // The bare `Name` row, linked — the witness's same-name reuse.
        let mut bare = prop_row("Name", "Draft", false);
        bare.cells.push((
            "DataLinked".into(),
            Cell {
                v: Some("1".into()),
                ..Cell::default()
            },
        ));
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[("Property", vec![bare])])],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        // The declared row appears before the apply — the resolver
        // would now pick it over the bare reuse.
        if let Some(vsdx::model::SheetChild::Section(section)) = ed.doc.pages[0].shapes[0]
            .sheet
            .children
            .iter_mut()
            .find(|c| matches!(c, vsdx::model::SheetChild::Section(s) if s.name == "Property"))
        {
            section
                .rows
                .push(prop_row("_VisDM_Name", "Declared", false));
        }
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("now links through"), "{err}");
    }

    /// A foreign recordset's DUPLICATE RowMaps count every skipped
    /// occurrence: the row's report says how many of its (repeated)
    /// bindings the values reached — zero here, not one
    /// (CodeRabbit round 1 on the W2.7 PR).
    #[test]
    fn duplicate_row_maps_count_every_skipped_occurrence() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Edited", false)])],
            )],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(plan.updated.len(), 1);
        assert_eq!(
            plan.updated[0].shapes, 0,
            "both duplicate bindings' writes were skipped"
        );
    }
    /// A skipped binding's kept values are protected on EVERY column
    /// it carries, not only the one that conflicted: the other
    /// binding's write to a shared UNCHANGED column — a local edit
    /// the source never touched — refuses instead of clobbering it
    /// (CodeRabbit round 2 on the W2.7 PR).
    #[test]
    fn a_skipped_bindings_unchanged_local_value_blocks_the_shared_write() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // A third column, locally edited on the shape while row 1's
        // cache holds nothing for it.
        ed.doc.data_parts.as_mut().unwrap().recordsets[0]
            .columns
            .as_mut()
            .unwrap()
            .columns
            .push(DataColumn {
                column_name_id: "Owner".into(),
                ..Default::default()
            });
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[
                    ("Property", vec![prop_row("_VisDM_Name", "Local", false)]),
                    ("Property", vec![prop_row("_VisDM_Owner", "Edited", false)]),
                ],
            )],
            ..Default::default()
        });
        // Row 2's cached Owner equals the shape's local edit (its
        // binding stays clean on the column the source changes).
        ed.doc.data_parts.as_mut().unwrap().caches[0].rows[1]
            .attrs
            .push(("Owner".into(), "Edited".into()));
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        // Row 1's Name conflicts (skipped); row 2's Owner changes to
        // a value that would clobber row 1's kept local edit.
        let err = match refresh(
            &ed.doc,
            1,
            &fresh3(&[("100", Some("B"), None), ("200", None, Some("C"))]),
            "t",
            None,
        ) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("the clobbering plan must refuse"),
        };
        assert!(err.contains("cannot both keep a local edit"), "{err}");
        assert!(err.contains("_VisDM_Owner"), "{err}");
    }

    /// A binding whose shape was ABSENT at planning refuses the plan
    /// when the shape appears before the apply — its linked values
    /// were never read, so neither the writes nor the divergence
    /// report can speak for it (CodeRabbit round 2 on the W2.7 PR).
    #[test]
    fn a_shape_appearing_after_planning_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        // One real shape (0's page needs to exist) and a binding to
        // a shape that does not.
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 9, // absent
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        // The shape appears before the apply.
        ed.doc.pages[0].shapes.push(shape_with(
            9,
            None,
            &[("Property", vec![prop_row("_VisDM_Name", "New", false)])],
        ));
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("was absent at planning"), "{err}");
    }

    /// A RowMap REMOVED between planning and apply refuses a plan
    /// whose only binding-side effect is the conflict report — the
    /// records were decided against the binding table the read pass
    /// walked, zero updates included (CodeRabbit round 2 on the
    /// W2.7 PR).
    #[test]
    fn a_rowmap_removed_after_a_recordonly_plan_refuses() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Edited", false)])],
            )],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        // No source change at all — the plan's only binding-side
        // effect is the standing-divergence record.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(plan.updated.len(), 0);
        assert_eq!(plan.conflicts.len(), 1);
        // The binding goes away before the apply.
        ed.doc.data_parts.as_mut().unwrap().recordsets[0]
            .row_maps
            .clear();
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("binding table changed"), "{err}");
    }
    /// A foreign `DataColumn@Name` other than the canonical
    /// `_VisDM_<ColumnNameID>` spelling refuses at the shared inputs
    /// gate: the minting path names rows canonically (the W0 D1
    /// decision's recorded scope) while the refresh's resolver honors
    /// the declared mapping — the two paths must never disagree on
    /// where a column lives (CodeRabbit round 3 on the W2.7 PR).
    #[test]
    fn a_foreign_row_name_mapping_is_refused() {
        let mut doc = doc_with_parts();
        doc.data_parts.as_mut().unwrap().recordsets[0]
            .columns
            .as_mut()
            .unwrap()
            .columns[1]
            .name = Some("CustomName".into());
        let err = resolve_row(&doc, 1, "100").err().unwrap().to_string();
        assert!(err.contains("maps its values to row name"), "{err}");
        assert!(err.contains("CustomName"), "{err}");
        // The refresh's inputs gate shares the refusal.
        let err = match refresh(
            &doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None)]),
            "t",
            None,
        ) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("the foreign mapping must refuse"),
        };
        assert!(err.contains("CustomName"), "{err}");
    }

    /// The binding table is captured even for a no-change,
    /// no-binding plan: a link landing before the apply refuses
    /// instead of installing the empty conflict report over a
    /// binding the read pass never saw (CodeRabbit round 3 on the
    /// W2.7 PR).
    #[test]
    fn a_link_after_a_bindingless_nochange_plan_refuses() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Draft", false)])],
            )],
            ..Default::default()
        });
        // No bindings at planning; the source matches the cache.
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(plan.updated.len(), 0);
        assert!(plan.conflicts.is_empty());
        // A link lands before the apply.
        ed.apply(
            link_data_row(&ed.doc, 1, "100", Scope::parse("page:0/shape:5").unwrap()).unwrap(),
        )
        .unwrap();
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("binding table changed"), "{err}");
    }

    /// A plan whose STORED mode drifted between planning and apply
    /// refuses: the conflict decisions and the records were made
    /// under the planning-time mode, and landing them under another
    /// one breaks both (the hosted W2.7 review). An explicit
    /// override passes its own gate — it changed nothing it decided
    /// on.
    #[test]
    fn a_drifted_stored_mode_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Draft", false)])],
            )],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        // Another refresh stamps overwrite-all in between.
        ed.doc.data_parts.as_mut().unwrap().recordsets[0]
            .attrs
            .push(("RefreshOverwriteAll".into(), "1".into()));
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("stored refresh mode"), "{err}");
        // The override plan passes its own gate and stamps the mode.
        let mut ed2 = crate::Editor::new(doc_with_parts());
        ed2.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Draft", false)])],
            )],
            ..Default::default()
        });
        let rs = ed2.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed2.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            Some(RefreshMode::OverwriteAll),
        )
        .unwrap();
        ed2.apply(plan.cmd).unwrap();
        assert!(ed2.doc.data_parts.as_ref().unwrap().recordsets[0]
            .attrs
            .contains(&("RefreshOverwriteAll".into(), "1".into())));
    }

    /// A column added (or retyped) between planning and apply
    /// refuses the plan: the diff, the reads, and the writes all
    /// walked the planning-time column set (the hosted W2.7 review —
    /// the per-read "lost column" refusal only fires when a read
    /// names the lost column, so an ADDED column slipped past).
    #[test]
    fn a_drifted_column_set_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(5, None, &[])],
            ..Default::default()
        });
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        // A foreign hand adds a column before the apply.
        ed.doc.data_parts.as_mut().unwrap().recordsets[0]
            .columns
            .as_mut()
            .unwrap()
            .columns
            .push(DataColumn {
                column_name_id: "Owner".into(),
                ..Default::default()
            });
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("columns changed"), "{err}");
        // A RETYPE refuses the same way.
        let mut ed2 = crate::Editor::new(doc_with_parts());
        let plan = refresh(
            &ed2.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        ed2.doc.data_parts.as_mut().unwrap().recordsets[0]
            .columns
            .as_mut()
            .unwrap()
            .columns[1]
            .data_type = Some("0".into());
        let err = ed2
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("columns changed"), "{err}");
    }

    /// A write whose target section the instance does not carry
    /// would MATERIALIZE it beside a higher-IX section of the same
    /// spelling — and the claim order sorts sections by IX, so the
    /// seed's copied rows claim ahead of the shape's own and shadow
    /// them: a skipped binding's protected local value, silently
    /// replaced by the master's copy (the hosted W2.7 review). The
    /// plan refuses at PLANNING time.
    #[test]
    fn a_mint_beside_a_higher_ix_section_refuses_to_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.data_parts.as_mut().unwrap().recordsets[0]
            .columns
            .as_mut()
            .unwrap()
            .columns
            .push(DataColumn {
                column_name_id: "Owner".into(),
                ..Default::default()
            });
        // Master 7's root carries Property@0 — the seed source whose
        // copied `_VisDM_Name` row is the shadow.
        let master_root = shape_with(
            0,
            None,
            &[("Property", vec![prop_row("_VisDM_Name", "Master", false)])],
        );
        ed.doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![master_root],
            ..Default::default()
        });
        // The bound shape carries Property@2 ONLY, holding the
        // locally-edited Name the skip would protect.
        let mut sheet = vsdx::model::Sheet::default();
        sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "Property".into(),
                ix: 2,
                rows: vec![prop_row("_VisDM_Name", "Local", false)],
                ..Default::default()
            }));
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![vsdx::model::Shape {
                id: 5,
                master: Some(7),
                sheet,
                ..Default::default()
            }],
            ..Default::default()
        });
        // Row 1's Name conflicts (the shape reads "Local" against
        // null→"B"); row 2's Owner mints — the write that would
        // materialize Property@0 beside the shape's Property@2.
        ed.doc.data_parts.as_mut().unwrap().recordsets[0].row_maps = vec![
            RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
            RowMap {
                row_id: 2,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            },
        ];
        let err = match refresh(
            &ed.doc,
            1,
            &fresh3(&[("100", Some("B"), None), ("200", None, Some("New"))]),
            "t",
            None,
        ) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("the shadowing plan must refuse"),
        };
        assert!(err.contains("would materialize"), "{err}");
        assert!(err.contains("IX 2"), "{err}");
    }

    /// A TOMBSTONED declared row keeps its claim in both modes: the
    /// write would otherwise land on the legacy row the origin walk
    /// finds next — one the READER never shows (the canonical
    /// tombstone hides it) — silently un-deleting the author's
    /// deletion by a different spelling. The binding keeps its
    /// tombstone, the legacy row stays untouched, and the standing
    /// divergence flag reports the shape's absence against the
    /// fresh value (the hosted W2.7 review).
    #[test]
    fn a_tombstoned_row_never_takes_the_refresh_write() {
        let build = || {
            let mut ed = crate::Editor::new(doc_with_parts());
            ed.doc.pages.push(vsdx::model::Page {
                id: 0,
                shapes: vec![shape_with(
                    5,
                    None,
                    &[
                        ("Property", vec![prop_row("_VisDM_Name", "dead", true)]),
                        ("Prop", vec![prop_row("_VisDM_Name", "Legacy", false)]),
                    ],
                )],
                ..Default::default()
            });
            ed.doc.data_parts.as_mut().unwrap().recordsets[0].row_maps = vec![RowMap {
                row_id: 1,
                page_id: 0,
                shape_id: 5,
                attrs: Vec::new(),
            }];
            ed
        };
        // Reconcile: the tombstone conflicts the binding.
        let mut ed = build();
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        assert_eq!(
            plan.updated[0].shapes, 0,
            "the tombstoned binding wrote nothing"
        );
        assert_eq!(plan.conflicts.len(), 1);
        assert_eq!(plan.conflicts[0].columns.len(), 1);
        assert_eq!(plan.conflicts[0].columns[0].column, "Name");
        assert_eq!(plan.conflicts[0].columns[0].local, None);
        assert_eq!(
            plan.conflicts[0].columns[0].source.as_deref(),
            Some("Draft2")
        );
        ed.apply(plan.cmd).unwrap();
        let shape = &ed.doc.pages[0].shapes[0];
        assert!(
            shape.sheet.section("Property", 0).unwrap().rows[0].is_deleted(),
            "the tombstone stayed deleted"
        );
        assert_eq!(
            shape.sheet.section("Prop", 0).unwrap().rows[0]
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some("Legacy"),
            "the legacy row the reader never shows stayed untouched"
        );
        assert_eq!(
            ed.doc.data_parts.as_ref().unwrap().recordsets[0]
                .refresh_conflicts
                .len(),
            1
        );
        // Overwrite-all: the tombstone keeps its claim all the same.
        let mut ed = build();
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            Some(RefreshMode::OverwriteAll),
        )
        .unwrap();
        assert_eq!(
            plan.updated[0].shapes, 0,
            "no mode writes through a tombstone"
        );
        assert_eq!(
            plan.conflicts.len(),
            1,
            "the flag is the tombstone's report"
        );
        ed.apply(plan.cmd).unwrap();
        let shape = &ed.doc.pages[0].shapes[0];
        assert!(
            shape.sheet.section("Property", 0).unwrap().rows[0].is_deleted(),
            "overwrite-all did not un-delete the row either"
        );
        assert_eq!(
            shape.sheet.section("Prop", 0).unwrap().rows[0]
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some("Legacy")
        );
    }

    /// A row that MOVED between planning and apply — same name, same
    /// value, a different section — refuses the plan: the value
    /// reads replay clean (the claim walk still finds a live row of
    /// the name reading the same value), but the write's physical
    /// target re-derives to the row's new home and would write a
    /// cell the plan never read (the hosted W2.7 review).
    #[test]
    fn a_row_moving_sections_after_planning_refuses_the_plan() {
        let mut ed = crate::Editor::new(doc_with_parts());
        ed.doc.pages.push(vsdx::model::Page {
            id: 0,
            shapes: vec![shape_with(
                5,
                None,
                &[("Property", vec![prop_row("_VisDM_Name", "Draft", false)])],
            )],
            ..Default::default()
        });
        let rs = ed.doc.data_parts.as_mut().unwrap();
        rs.recordsets[0].row_maps = vec![RowMap {
            row_id: 1,
            page_id: 0,
            shape_id: 5,
            attrs: Vec::new(),
        }];
        let plan = refresh(
            &ed.doc,
            1,
            &fresh(&[("100", Some("Draft2")), ("200", None)]),
            "t",
            None,
        )
        .unwrap();
        // The row moves to the legacy spelling between planning and
        // apply — same name, same value.
        let sheet = &mut ed.doc.pages[0].shapes[0].sheet;
        if let Some(vsdx::model::SheetChild::Section(section)) = sheet
            .children
            .iter_mut()
            .find(|c| matches!(c, vsdx::model::SheetChild::Section(s) if s.name == "Property"))
        {
            section.rows.clear();
        }
        sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "Prop".into(),
                rows: vec![prop_row("_VisDM_Name", "Draft", false)],
                ..Default::default()
            }));
        let err = ed
            .apply(plan.cmd)
            .expect_err("the stale plan must refuse")
            .to_string();
        assert!(err.contains("stale refresh plan"), "{err}");
        assert!(err.contains("the row moved"), "{err}");
        // The refusal left the moved row exactly as it was.
        let shape = &ed.doc.pages[0].shapes[0];
        assert_eq!(
            shape.sheet.section("Prop", 0).unwrap().rows[0]
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some("Draft")
        );
    }
    /// The export direction's read (#605 W4.4): the snapshot carries
    /// the columns with their numeric flags and every cached row by
    /// NAME — an attribute a row does not carry reads as the ADO null
    /// (`None`), exactly the cell the writer renders as an empty
    /// field. A recordset without a PrimaryKey still exports; a
    /// duplicate column name refuses.
    #[test]
    fn snapshot_reads_columns_and_cells_by_name() {
        let mut doc = doc_with_parts();
        // A keyless recordset exports fine (it only cannot link).
        let rs = doc
            .data_parts
            .as_mut()
            .unwrap()
            .recordsets
            .get_mut(0)
            .unwrap();
        rs.primary_key = None;
        let snap = snapshot(&doc, 1).unwrap();
        assert_eq!(snap.name, None);
        assert_eq!(
            snap.columns,
            vec![
                SnapshotColumn {
                    name: "Step_ID".into(),
                    numeric: true
                },
                SnapshotColumn {
                    name: "Name".into(),
                    numeric: false
                },
            ]
        );
        assert_eq!(
            snap.rows,
            vec![
                vec![Some("100".into()), Some("Draft".into())],
                vec![Some("200".into()), None],
            ]
        );

        // An unknown recordset and a duplicate column name refuse.
        assert!(snapshot(&doc, 9).is_err());
        let doc = {
            let mut doc = doc_with_parts();
            let rs = doc
                .data_parts
                .as_mut()
                .unwrap()
                .recordsets
                .get_mut(0)
                .unwrap();
            let cols = rs.columns.as_mut().unwrap();
            cols.columns.push(DataColumn {
                column_name_id: "Name".into(),
                ..Default::default()
            });
            doc
        };
        assert!(snapshot(&doc, 1).is_err());
    }
}
