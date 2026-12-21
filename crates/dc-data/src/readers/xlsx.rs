//! Excel workbook source reader (#605 W3.1) — one worksheet as one
//! snapshot recordset through `calamine` (pure Rust; no system
//! library, the same CI-legs rule as rusqlite's `bundled`).
//!
//! A workbook is multi-recordset the way a SQLite database is: the
//! author names the worksheet, or a single-worksheet workbook is its
//! own answer. Unlike SQLite's always-required `--table`, the
//! one-visible-workbook-sheet case is common enough that the reader
//! takes it — Quick Import's page is a single question, and a
//! workbook carrying exactly one visible worksheet answers it.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::check_source_size;
use calamine::{Data, Reader, SheetType, SheetVisible, Xlsx};

/// Import one worksheet of an `.xlsx` workbook as one snapshot
/// recordset: the sheet's first row is the header (column names),
/// every following row a row, the recordset's name the FILE stem (the
/// W0 witness: Visio names `DataRecordSet@Name` after the workbook
/// stem, not the sheet).
///
/// `sheet` names the worksheet to read; `None` takes the workbook's
/// only VISIBLE worksheet and refuses a multi-sheet workbook naming
/// its worksheets (an anti-silent-pick stance — the author chooses,
/// as Visio's Data Selector does). An explicitly named sheet may be
/// hidden (the author's choice outranks the tab bar); chartsheets and
/// VBA modules are never worksheets and never listed.
///
/// Cell typing follows what the workbook itself carries, not text
/// re-classification: a number cell is a number, and a TEXT cell
/// stays text even when it looks numeric — Excel keeps `"00123"` as
/// typed text and so does the snapshot (the one deliberate divergence
/// from [`Value::from_raw_field`], which the text-ish readers share).
/// A date-typed cell imports as its Excel serial number, the value
/// the file itself stores; rendering dates as text is the exchange
/// layer's coercion boundary (#605 W3.4b), not the reader's guess.
/// Booleans and formula errors import as their display text.
///
/// The import caps treat a crafted workbook as a refusal like every
/// other source: the byte cap from metadata before the file opens
/// (calamine reads the zip itself, so this is the bounded door), the
/// column cap before the header is collected, the row and cell caps
/// during collection. A row carrying a value under no header cell is
/// an error, not a silent column drop — the header names every
/// column a keyable recordset relies on.
pub fn from_xlsx(path: &Path, sheet: Option<&str>) -> Result<Recordset, DataError> {
    check_source_size(path)?;
    let mut book: Xlsx<BufReader<File>> = Xlsx::new(BufReader::new(File::open(path)?))?;

    // The worksheets (never chartsheets or VBA modules), in workbook
    // order — both the named pick's lookup and the refusal's listing.
    let worksheets: Vec<String> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet)
        .map(|s| s.name.clone())
        .collect();
    let sheet = match sheet {
        Some(named) => worksheets
            .iter()
            .find(|s| s.as_str() == named)
            .cloned()
            .ok_or_else(|| DataError::SheetNotFound {
                name: named.to_string(),
                sheets: worksheets.clone(),
            })?,
        None => {
            let visible: Vec<String> = book
                .sheets_metadata()
                .iter()
                .filter(|s| s.typ == SheetType::WorkSheet && s.visible == SheetVisible::Visible)
                .map(|s| s.name.clone())
                .collect();
            match visible.as_slice() {
                [one] => one.clone(),
                [] => return Err(DataError::NoWorksheets),
                many => {
                    return Err(DataError::PickWorksheet {
                        sheets: many.to_vec(),
                    })
                }
            }
        }
    };
    let range = book.worksheet_range(&sheet)?;
    drop(book);

    let grid: Vec<&[Data]> = range.rows().collect();
    // Trailing fully-empty rows are not data: a styled blank row is a
    // stored cell (a `<c>` with a style and no value) and arrives as
    // a row of `Data::Empty` — the sheet's own padding, not a row of
    // empty values. Interior all-empty rows ARE rows of empty cells.
    let last_data = grid
        .iter()
        .rposition(|row| row.iter().any(|c| !matches!(c, Data::Empty)));
    let grid: Vec<&[Data]> = match last_data {
        Some(at) => grid.into_iter().take(at + 1).collect(),
        None => Vec::new(),
    };

    // The header: the first row's non-empty rendered cells, trailing
    // empties trimmed (the dimension's padding again). An interior
    // empty header cell stays and is refused by the builder, exactly
    // as a CSV source's empty header name is.
    let mut names: Vec<String> = match grid.first() {
        Some(header) => header.iter().map(header_name).collect(),
        None => Vec::new(),
    };
    while names.last().is_some_and(String::is_empty) {
        names.pop();
    }
    if names.len() > model::MAX_COLUMNS {
        return Err(DataError::TooManyColumns {
            count: names.len(),
            limit: model::MAX_COLUMNS,
        });
    }
    let width = names.len();

    let mut rows: Vec<Row> = Vec::new();
    let mut cells_seen = 0usize;
    for (r, row) in grid.iter().enumerate().skip(1) {
        // A value under no header cell is data the model would have to
        // drop to import — refuse it instead (`got` is the row's width
        // through its last non-empty cell, so trailing empties in a
        // stored row are not "fields").
        let got = row
            .iter()
            .rposition(|c| !matches!(c, Data::Empty))
            .map_or(0, |at| at + 1);
        if got > width {
            return Err(DataError::RowWidth {
                row: r,
                got,
                want: width,
            });
        }
        rows.push(row[..width].iter().map(cell_value).collect());
        cells_seen += width;
        if rows.len() > model::MAX_ROWS {
            return Err(DataError::TooManyRows {
                count: rows.len(),
                limit: model::MAX_ROWS,
            });
        }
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

/// One header cell as its column name: the cell's rendered text — a
/// number-typed header names its column by its rendered number, the
/// way a CSV header field carries whatever text it carries. An empty
/// cell names nothing (`""`, refused by the builder unless trailing).
fn header_name(cell: &Data) -> String {
    match cell_value(cell) {
        Value::Empty => String::new(),
        v => v.render(),
    }
}

/// One worksheet cell as a [`Value`] — the typing the workbook itself
/// carries (see [`from_xlsx`] for the text-stays-text and date
/// decisions).
fn cell_value(cell: &Data) -> Value {
    match cell {
        Data::Empty => Value::Empty,
        Data::Int(i) => Value::from_i64_exact(*i),
        // The storage cannot spell NaN or infinity; should one arrive
        // anyway the text mapping is the SQLite reader's rule —
        // non-finite numbers degrade to their text, never a poisoned
        // f64.
        Data::Float(f) if f.is_finite() => Value::Number(*f),
        Data::Float(f) => Value::String(format!("{f}")),
        Data::String(s) => Value::String(s.clone()),
        Data::Bool(b) => Value::String(if *b { "TRUE" } else { "FALSE" }.into()),
        // The serial number is the value the file stores; typed date
        // text is #605 W3.4b's coercion boundary.
        Data::DateTime(dt) => Value::Number(dt.as_f64()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => Value::String(s.clone()),
        Data::Error(e) => Value::String(e.to_string()),
    }
}
