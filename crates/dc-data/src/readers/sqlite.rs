//! SQLite source reader — a table read once, read-only, into the
//! same snapshot model the file readers produce.

use std::path::Path;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::check_source_size;

/// Import one table of a SQLite database file as a snapshot
/// recordset: `SELECT * FROM <table>`, read to exhaustion, then the
/// connection is dropped — snapshot semantics, no handle kept.
///
/// The recordset name is the table name (a database's counterpart of
/// the file stem Visio writes as `DataRecordSet@Name`). Values map
/// per dynamic type: INTEGER to [`Value::Number`] when `f64` holds
/// it exactly and to its decimal text otherwise (an INTEGER ID above
/// 2^53 must not round through `f64` — distinct IDs would merge),
/// REAL to [`Value::Number`], TEXT to [`Value::String`], NULL to
/// [`Value::Empty`]. A non-finite REAL — SQLite stores `1e999` as
/// infinity (NaN it maps to NULL) — reads as its text form (`"inf"`,
/// `"-inf"`), exactly like an `inf` field in a CSV:
/// [`Value::Number`] carries finite numbers only, and the column
/// then degrades to text through [`Recordset::build`]. A BLOB
/// anywhere in the table is an error — there is no linkable
/// representation — and so is TEXT that is not valid UTF-8: SQLite
/// imposes no encoding check on stored text, and a lossy rewrite
/// would break the snapshot contract (distinct bad bytes would
/// collapse into the same replacement characters). The import caps
/// ([`crate::MAX_SOURCE_BYTES`] before the open, the row cap during
/// the read) treat a crafted database as a refusal, not a hang.
pub fn from_sqlite(path: &Path, table: &str) -> Result<Recordset, DataError> {
    check_source_size(path)?;
    // The identifier is interpolated, never a bind parameter — keep
    // it quotable: no embedded quote, no NUL.
    if table.contains('"') || table.contains('\0') || table.is_empty() {
        return Err(DataError::BadTable(table.to_string()));
    }
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = connection.prepare(&format!("SELECT * FROM \"{table}\""))?;

    let names: Vec<String> = statement.column_names().map(str::to_string).collect();

    let mut rows: Vec<Row> = Vec::new();
    let mut cursor = statement.query([])?;
    while let Some(row) = cursor.next()? {
        let mut cells = Vec::with_capacity(names.len());
        for (i, name) in names.iter().enumerate() {
            cells.push(match row.get_ref(i)? {
                ValueRef::Null => Value::Empty,
                ValueRef::Integer(n) => Value::from_i64_exact(n),
                // A non-finite REAL is text to the model, like an
                // `inf` CSV field — the finite-number contract is
                // Value::Number's, and the shared column inference
                // then degrades the whole column.
                ValueRef::Real(f) if f.is_finite() => Value::Number(f),
                ValueRef::Real(f) => Value::String(format!("{f}")),
                ValueRef::Text(t) => match std::str::from_utf8(t) {
                    Ok(text) => Value::String(text.to_string()),
                    Err(e) => {
                        return Err(DataError::InvalidText {
                            column: name.clone(),
                            offset: e.valid_up_to(),
                        })
                    }
                },
                ValueRef::Blob(_) => {
                    return Err(DataError::Blob {
                        column: name.clone(),
                    })
                }
            });
        }
        rows.push(cells);
        if rows.len() > model::MAX_ROWS {
            return Err(DataError::TooManyRows {
                count: rows.len(),
                limit: model::MAX_ROWS,
            });
        }
    }

    Recordset::build(table.to_string(), names, rows)
}
