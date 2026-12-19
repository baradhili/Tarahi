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
use vsdx::model::{CacheRow, Cell, DataParts, Document, RowKeyValue, RowMap};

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

/// Resolve `key_value` against recordset `recordset_id`'s
/// `PrimaryKey` column and read the matched cache row — the row's
/// RowID plus the minted-row cells per column.
fn resolve_row(
    doc: &Document,
    recordset_id: i64,
    key_value: &str,
) -> Result<(i64, Vec<MintedRow>)> {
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
    let key_col = rs
        .primary_key
        .as_ref()
        .and_then(|k| k.column_name_id.clone())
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
    // The keyed lookup: rows whose key-column attribute is exactly
    // the asked value. Zero is a miss, two-plus a broken key.
    let matches: Vec<&CacheRow> = cache
        .rows
        .iter()
        .filter(|row| attr_of(&row.attrs, &key_col) == Some(key_value))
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
    /// The prior `RowMap` list and the prior `RowKeyValue` list,
    /// captured at first apply for exact restore.
    undo: Option<(Vec<RowMap>, Vec<RowKeyValue>)>,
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
        self.undo
            .get_or_insert_with(|| (rs.row_maps.clone(), key.row_values.clone()));
        // The cardinality rule's other half: many rows ↛ one shape.
        // A link of a DIFFERENT row onto this shape REPLACES the
        // shape's existing binding (CodeRabbit round 1) — the minted
        // Property rows this batch writes already carry the new
        // row's values, so keeping the old RowMap would claim a
        // binding the shape no longer shows and a later refresh
        // (W2.6) would fight over the same rows.
        let replaced: Vec<i64> = rs
            .row_maps
            .iter()
            .filter(|m| {
                m.page_id == self.page_id && m.shape_id == self.shape_id && m.row_id != self.row_id
            })
            .map(|m| m.row_id)
            .collect();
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
            for old in replaced {
                if !rs.row_maps.iter().any(|m| m.row_id == old) {
                    key.row_values.retain(|v| v.row_id != old);
                }
            }
        }
        if !rs.row_maps.iter().any(|m| {
            m.row_id == self.row_id && m.page_id == self.page_id && m.shape_id == self.shape_id
        }) {
            rs.row_maps.push(RowMap {
                row_id: self.row_id,
                page_id: self.page_id,
                shape_id: self.shape_id,
                attrs: Vec::new(),
            });
        }
        if !key.row_values.iter().any(|v| v.row_id == self.row_id) {
            key.row_values.push(RowKeyValue {
                row_id: self.row_id,
                value: self.key_value.clone(),
                attrs: Vec::new(),
            });
        }
        Ok(())
    }

    fn undo(&mut self, doc: &mut Document) -> Result<()> {
        let Some((maps, values)) = self.undo.take() else {
            return Ok(());
        };
        let data = doc
            .data_parts
            .as_mut()
            .context("the document carries no data-linking parts")?;
        let rs = Self::recordset(data, self.recordset_id)?;
        rs.row_maps = maps;
        if let Some(key) = rs.primary_key.as_mut() {
            key.row_values = values;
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
}
