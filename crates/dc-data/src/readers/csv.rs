//! CSV source reader — header + records, RFC 4180 quoting through
//! the `csv` crate (embedded commas, quotes, newlines and CRLF are
//! its job, not ours).

use std::path::Path;

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::{read_source, strip_bom};

/// Import a CSV file as one snapshot recordset: the first record is
/// the header (column names), every following record a row. The
/// recordset name is the file stem.
///
/// Empty fields are [`Value::Empty`]; field typing is the shared
/// [`Value::from_raw_field`] classification, unified per column by
/// [`Recordset::build`]. Ragged rows and duplicate or empty header
/// names are errors — a keyable recordset cannot rest on either —
/// and the import caps ([`crate::MAX_SOURCE_BYTES`] bounding the
/// read itself, the column cap before the header is collected, the
/// row and cell caps during it) treat a crafted file as a refusal,
/// not a hang.
pub fn from_csv(path: &Path) -> Result<Recordset, DataError> {
    let bytes = read_source(path)?;
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(false)
        .from_reader(strip_bom(&bytes));

    // The column cap before the names are collected — the header
    // record is already materialized by the csv crate, and a second
    // full-width allocation is exactly what the cap exists to refuse.
    let header = reader.headers()?;
    if header.len() > model::MAX_COLUMNS {
        return Err(DataError::TooManyColumns {
            count: header.len(),
            limit: model::MAX_COLUMNS,
        });
    }
    let names: Vec<String> = header.iter().map(str::to_string).collect();
    let mut rows: Vec<Row> = Vec::new();
    let mut cells_seen = 0usize;
    for record in reader.records() {
        let record = record?;
        rows.push(record.iter().map(Value::from_raw_field).collect());
        cells_seen += names.len();
        if rows.len() > model::MAX_ROWS {
            return Err(DataError::TooManyRows {
                count: rows.len(),
                limit: model::MAX_ROWS,
            });
        }
        // The decoded grid again: every field costs a byte of file,
        // but the byte cap alone still admits hundreds of millions
        // of cells of bare separators.
        if cells_seen > model::MAX_CELLS {
            return Err(DataError::TooManyCells {
                count: cells_seen,
                limit: model::MAX_CELLS,
            });
        }
    }

    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Recordset::build(name, names, rows)
}
