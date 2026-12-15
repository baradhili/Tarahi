//! CSV source reader — header + records, RFC 4180 quoting through
//! the `csv` crate (embedded commas, quotes, newlines and CRLF are
//! its job, not ours).

use std::fs;
use std::path::Path;

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::{check_source_size, strip_bom};

/// Import a CSV file as one snapshot recordset: the first record is
/// the header (column names), every following record a row. The
/// recordset name is the file stem.
///
/// Empty fields are [`Value::Empty`]; field typing is the shared
/// [`Value::from_raw_field`] classification, unified per column by
/// [`Recordset::build`]. Ragged rows and duplicate or empty header
/// names are errors — a keyable recordset cannot rest on either —
/// and the import caps ([`crate::MAX_SOURCE_BYTES`] checked before
/// the read, the row cap during it) treat a crafted file as a
/// refusal, not a hang.
pub fn from_csv(path: &Path) -> Result<Recordset, DataError> {
    check_source_size(path)?;
    let bytes = fs::read(path)?;
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(false)
        .from_reader(strip_bom(&bytes));

    let names: Vec<String> = reader.headers()?.iter().map(str::to_string).collect();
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
