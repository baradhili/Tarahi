//! # dc-data — Tarahi data linking, tier-1 recordset core (#32)
//!
//! The recordset half of Visio's data linking, reimplemented from the
//! cleanroom evidence recorded in `Analysis/data-linking-parts.md`
//! (outer repo): a source definition imports as a **snapshot
//! recordset** — columns with inferred types, positional rows, and a
//! primary-key suggestion — never a live connection in the document.
//! Refresh, bindings, and package authoring are W2; this crate is
//! the substrate they ride.
//!
//! Three tier-1 source readers ([`from_csv`], [`from_json`],
//! [`from_sqlite`]) materialize one [`Recordset`] each, plus the
//! Excel workbook reader the exchange layer adds ([`from_xlsx`],
//! #605 W3.1 — one worksheet as the recordset). The JSON
//! shape is the deepseek tier-1 form: a top-level array of row
//! objects, keys taken as columns in first-appearance order. All
//! readers are one-shot: read once into memory, close the source —
//! the snapshot semantics Visio's `ADOData` cache implements.
//!
//! The [`author`] module (W2.2) is the write half: a recordset plus
//! the author's key choice become the two Visio data parts' XML, in
//! the schema the W0 evidence note pinned from the corpus fixture.

pub mod author;
pub mod error;
pub mod export;
pub mod model;
pub mod readers;

pub use author::{author, timestamp_now, AuthoredRecordset};
pub use error::DataError;
pub use export::{to_csv, to_xlsx};
pub use model::{
    Column, ColumnType, Recordset, Row, Value, MAX_CELLS, MAX_COLUMNS, MAX_ROWS, MAX_SOURCE_BYTES,
    MAX_VALUE_BYTES,
};
pub use readers::csv::from_csv;
pub use readers::json::from_json;
pub use readers::sqlite::from_sqlite;
pub use readers::xlsx::from_xlsx;
