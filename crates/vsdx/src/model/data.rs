//! The data-linking parts (#32 W2.3): the
//! `visio/data/recordsets.xml` container and the ADO snapshot caches
//! its own rels part wires (`visio/data/recordsetN.xml`). The schema
//! is the one W0 pinned from the corpus fixture
//! (`Analysis/data-linking-parts.md`, outer repo); `connections.xml`
//! is NOT modeled — its source definitions are W3.3's work, so that
//! part rides the package verbatim.
//!
//! [MS-VSDX] makes every container here a strict sequence — a known
//! child's place among its siblings follows from its type — so each
//! is kept by type, exactly like [`super::validation`]: every element
//! keeps its opening-tag attributes in [`Attrs`], and an element the
//! model does not interpret is kept verbatim ([`RawEl`]) with the
//! count of known children that preceded it, so the writer replays it
//! where it was read.
//!
//! The typed fields exist for the linking work that follows (W2.4
//! mints `RowKeyValue`/`RowMap` records, W2.6 refresh rewrites rows);
//! a save writes the stored attribute lists, as everywhere in this
//! crate — the typed fields drive serialization only for an element
//! built in code, whose list is empty.

use super::raw::{Attrs, RawEl};

/// The data-linking parts a package carries (#32 W2.3): the
/// `DataRecordSets` container plus the ADO snapshot caches its rels
/// wire, one model per part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataParts {
    /// Container part name the model was parsed from (usually
    /// `visio/data/recordsets.xml`); "" for one built in code.
    pub part: String,
    /// Opening-tag attributes of `<DataRecordSets>` (NextID,
    /// ActiveRecordsetID, DataWindowOrder, namespaces, `xml:space`),
    /// in order.
    pub attrs: Attrs,
    /// The recordsets, in document order.
    pub recordsets: Vec<DataRecordSet>,
    /// Unknown children of the root, verbatim, each with the number
    /// of known children (the recordsets) that preceded it.
    pub raw: Vec<(usize, RawEl)>,
    /// The ADO snapshot caches ([`AdoCache`]), in discovery order —
    /// one per distinct cache part the recordsets' `Rel` entries
    /// resolve to through the container's own rels part.
    pub caches: Vec<AdoCache>,
}

/// `<Rel>` — the pointer a recordset's container rels resolve to its
/// snapshot-cache part. The attribute list is kept whole: `r:id` is
/// the witnessed spelling, but a valid source may bind another
/// prefix, declare namespaces on the element itself, or carry extra
/// attributes — all of which a save must write back exactly (a
/// synthesized `r:id` alone would strand the prefix).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecordsetRel {
    /// The relationship id (`r:id`, or another `*:id` spelling), when
    /// the element carries a readable one.
    pub r_id: Option<String>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// One `<DataRecordSet>`: a snapshot recordset's columns, its
/// author-chosen key, and the row bindings placed on pages.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataRecordSet {
    /// `ID`.
    pub id: i64,
    /// `ConnectionID` — the `DataConnection` @ID in connections.xml,
    /// exactly as stored (authored imports carry none until W3.3).
    pub connection_id: Option<i64>,
    /// `TimeRefreshed`, exactly as stored.
    pub time_refreshed: Option<String>,
    /// `Name` (the source stem).
    pub name: Option<String>,
    /// `NextRowID` — one past the highest cached RowID.
    pub next_row_id: Option<i64>,
    /// `Checksum`, exactly as stored (the algorithm is unknown; dc
    /// authors none — the W2.2 decision).
    pub checksum: Option<String>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// `<Rel>` — the pointer the container's rels resolve to this
    /// recordset's snapshot-cache part ([`RecordsetRel`]); `None`
    /// when the element is absent or carries nothing readable (an
    /// id-less `Rel` stays a verbatim unknown child instead).
    pub rel: Option<RecordsetRel>,
    /// The cache part `rel` resolved to at parse time (the STORED
    /// spelling), when it resolved and the part parsed — model
    /// metadata the container XML does not carry; not serialized.
    pub cache_part: Option<String>,
    /// `<DataColumns>` and its columns, when present.
    pub columns: Option<DataColumns>,
    /// `<PrimaryKey>` with its `RowKeyValue` rows (placed rows only,
    /// the witness's asymmetry), when present.
    pub primary_key: Option<PrimaryKey>,
    /// `<RowMap>` records in document order — one per placed row.
    pub row_maps: Vec<RowMap>,
    /// `<RefreshConflict>` records in document order — one per
    /// flagged binding (#32 W2.7): a placed row whose linked shape
    /// carries a local value the refreshed snapshot does not. Every
    /// refresh of the recordset recomputes the list.
    pub refresh_conflicts: Vec<RefreshConflict>,
    /// Unknown children, verbatim, each with the number of known
    /// children that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

/// `<DataColumns>`: the source fields as the document knows them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataColumns {
    /// `SortColumn`, exactly as stored.
    pub sort_column: Option<String>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// The columns, in document order.
    pub columns: Vec<DataColumn>,
    /// Unknown children, verbatim, with preceding-known counts.
    pub raw: Vec<(usize, RawEl)>,
}

/// One `<DataColumn>`: a source field. `ColumnNameID` is the raw
/// source name; `Name` is the minted `_VisDM_<ColumnNameID>` (the W0
/// D1 decision) and `Label` keeps the human-readable name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DataColumn {
    /// `ColumnNameID` — the raw source column name.
    pub column_name_id: String,
    /// `Name` — `_VisDM_<ColumnNameID>` on linked columns.
    pub name: Option<String>,
    /// `Label` — the human-readable name the dialogs show.
    pub label: Option<String>,
    /// `DataType` (`"2"` numeric; absent on strings), exactly as
    /// stored.
    pub data_type: Option<String>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// `<PrimaryKey>`: the author-chosen key column with the row→value
/// list the refresh diff resolves against (`RowKeyValue` children —
/// placed rows only, per the witness).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PrimaryKey {
    /// `ColumnNameID` — the key column.
    pub column_name_id: Option<String>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// The `RowKeyValue` rows, in document order.
    pub row_values: Vec<RowKeyValue>,
    /// Unknown children, verbatim, with preceding-known counts.
    pub raw: Vec<(usize, RawEl)>,
}

/// One `<RowKeyValue>`: a placed row's key value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowKeyValue {
    /// `RowID`.
    pub row_id: i64,
    /// `Value`, exactly as stored.
    pub value: String,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// One `<RowMap>`: the binding record — one placed row on one shape
/// (`RowID`, `PageID`, `ShapeID`), the record the spec chain
/// describes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowMap {
    /// `RowID`.
    pub row_id: i64,
    /// `PageID`.
    pub page_id: i64,
    /// `ShapeID`.
    pub shape_id: i64,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// One `<RefreshConflict>`: a flagged binding — the placed row
/// (`RowID`) whose linked shape (`PageID`, `ShapeID`) carries a
/// locally-edited value diverging from the recordset's refreshed
/// snapshot. The schema names the binding only (no column), so the
/// flag speaks in rows; which columns diverged is the refresh
/// report's story, not the record's.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RefreshConflict {
    /// `RowID` — the flagged cached row.
    pub row_id: i64,
    /// `PageID` — the bound shape's page.
    pub page_id: i64,
    /// `ShapeID` — the bound shape.
    pub shape_id: i64,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// One ADO snapshot cache part (`visio/data/recordset1.xml`): the
/// classic XML-Data Reduced persisted recordset — the `s:Schema`
/// block naming every column (the synthetic `c0` RowID first), then
/// `rs:data` with EVERY row cached, placed or not (the snapshot
/// contract: the document never re-queries the source). Element and
/// attribute names are kept lexically, prefixes included — the
/// namespaces are the container's business, declared on the `<xml>`
/// root attributes this model keeps verbatim.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AdoCache {
    /// Cache part name (usually `visio/data/recordset1.xml`); "" for
    /// one built in code.
    pub part: String,
    /// `<xml>` root attributes — the four witnessed namespace
    /// declarations and anything else, in order.
    pub attrs: Attrs,
    /// `<s:Schema>` attributes (`id="RowsetSchema"`), in order.
    pub schema_attrs: Attrs,
    /// Unknown children of `s:Schema`, verbatim, with the number of
    /// known children (0 = `s:ElementType`, counted once) that
    /// preceded each — 0 before the element type, 1 after it.
    pub schema_raw: Vec<(usize, RawEl)>,
    /// `<s:ElementType>` attributes (`name="row"`, …), in order.
    pub element_type_attrs: Attrs,
    /// The `s:AttributeType` entries, in document order (the `c0`
    /// RowID first, as witnessed).
    pub attribute_types: Vec<CacheAttributeType>,
    /// `<s:extends>` attributes, when the element is present.
    pub extends: Option<Attrs>,
    /// Unknown children of `s:ElementType`, verbatim, with
    /// preceding-known counts (the attribute types).
    pub element_type_raw: Vec<(usize, RawEl)>,
    /// `<rs:data>` attributes, in order.
    pub data_attrs: Attrs,
    /// The `z:row` entries, in cache order.
    pub rows: Vec<CacheRow>,
    /// Unknown children of `rs:data`, verbatim, with preceding-known
    /// counts (the rows).
    pub data_raw: Vec<(usize, RawEl)>,
    /// Unknown children of the `<xml>` root, verbatim, with the
    /// number of known root children (0 = `s:Schema`, 1 = `rs:data`)
    /// that preceded each.
    pub raw: Vec<(usize, RawEl)>,
}

/// One `<s:AttributeType>` of the cache schema block.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CacheAttributeType {
    /// Full original attribute list (`name`, `rs:name`, `rs:number`,
    /// …), in order.
    pub attrs: Attrs,
    /// `<s:datatype>` attributes (`dt:type`, `dt:maxLength`, …),
    /// when present.
    pub datatype: Option<Attrs>,
    /// Unknown children, verbatim, each with the number of known
    /// children (0 = `s:datatype`) that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

/// One `<z:row>` of the cache data block: every attribute (the
/// synthetic `c0` RowID first, then the source values in DataColumns
/// order — absent cells omit their attribute, the ADO null). Kept as
/// the raw ordered list; interpretation is the linking layer's job.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CacheRow {
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}
