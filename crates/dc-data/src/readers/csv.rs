//! CSV source reader — header + records, RFC 4180 quoting through
//! the `csv` crate (embedded commas, quotes, newlines and CRLF are
//! its job, not ours).

use std::fs;
use std::path::Path;

use crate::error::DataError;
use crate::model::{Recordset, Row, Value};
use crate::readers::strip_bom;

/// Import a CSV file as one snapshot recordset: the first record is
/// the header (column names), every following record a row. The
/// recordset name is the file stem.
///
/// Empty fields are [`Value::Empty`]; field typing is the shared
/// [`Value::from_raw_field`] classification, unified per column by
/// [`Recordset::build`]. Ragged rows and duplicate or empty header
/// names are errors — a keyable recordset cannot rest on either.
pub fn from_csv(path: &Path) -> Result<Recordset, DataError> {
    let bytes = fs::read(path)?;
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(false)
        .from_reader(strip_bom(&bytes));

    let names: Vec<String> = reader.headers()?.iter().map(str::to_string).collect();
    let mut rows: Vec<Row> = Vec::new();
    for record in reader.records() {
        let record = record?;
        rows.push(record.iter().map(Value::from_raw_field).collect());
    }

    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Recordset::build(name, names, rows)
}
