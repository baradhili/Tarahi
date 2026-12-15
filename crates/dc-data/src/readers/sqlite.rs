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
/// ([`crate::MAX_SOURCE_BYTES`] before the open, the column cap
/// before the first row, the row/cell caps and the materialized-byte
/// budget during the read, the engine-side and reader-side value
/// limits) and the tables-only rule treat a crafted database as a
/// refusal, not a hang — including a computed one, since `SELECT *`
/// evaluates generated columns at read time. The whole read — kind
/// lookup, compile, scan — runs inside ONE deferred transaction, so
/// the object checked is the object scanned: the first read pins
/// the schema (a shared lock in rollback-journal mode, a snapshot
/// in WAL) and holds it through the scan.
pub fn from_sqlite(path: &Path, table: &str) -> Result<Recordset, DataError> {
    check_source_size(path)?;
    // The identifier is interpolated, never a bind parameter — keep
    // it quotable: no embedded quote, no NUL.
    if table.contains('"') || table.contains('\0') || table.is_empty() {
        return Err(DataError::BadTable(table.to_string()));
    }
    let mut connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // The engine-side value-length limit: `SELECT *` evaluates
    // GENERATED ALWAYS AS expressions at read time, so a ~2 KB file
    // can ask for a computed ~800 MB TEXT that no file-size or count
    // cap ever sees. With the limit set, SQLite refuses to compute
    // the oversized value at all (SQLITE_TOOBIG); the reader-side
    // per-value check below is the second layer.
    // Returns the previous limit; this connection is dropped after
    // the one read, so there is nothing to restore.
    let _ = connection.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        model::MAX_VALUE_BYTES as i32,
    );

    // One read transaction around the kind lookup, the compile, and
    // the scan. DEFERRED: no lock until the first read, which is the
    // sqlite_master lookup below — from there the schema cannot
    // change under the read (a concurrent writer would need the
    // exclusive lock / a newer WAL snapshot), so the object whose
    // kind was checked is the object the prepared statement scans.
    // The transaction is read-only; dropping it rolls back, which
    // only releases the lock.
    let tx = connection.transaction()?;

    // Tables only — this is the anti-hang guard as much as a
    // contract: a VIEW can wrap an unbounded recursive CTE whose
    // aggregate never yields a row, so no row/column/cell cap would
    // ever fire. sqlite_master's `type` column (consumed
    // semantically by the schema parser — forging it either changes
    // what the object is or breaks the schema load) settles views
    // case-insensitively, as SQLite itself resolves names; an absent
    // name falls through to prepare's own no-such-table error.
    use rusqlite::OptionalExtension;
    let kind: Option<String> = tx
        .query_row(
            "SELECT type FROM sqlite_master WHERE lower(name) = lower(?1)",
            [table],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(other) = kind.filter(|k| k != "table") {
        return Err(DataError::NotATable {
            name: table.to_string(),
            kind: other,
        });
    }

    // The VIRTUAL-table guard is the compile itself: prepared with
    // SQLITE_PREPARE_NO_VTAB, SQLite's own compiler refuses the
    // statement if its plan touches a virtual table — a structural
    // probe that cannot be text-bypassed (sqlite_master.sql is
    // attacker-writable; a comment prefix or doubled spacing hides a
    // vtab from any prefix match while SQLite still registers it,
    // and `SELECT *` then runs module code over attacker-crafted
    // shadow data). A failure that a plain prepare shares is a
    // genuine SQLite error, surfaced as itself — only a compile the
    // plain form accepts is a vtab refusal.
    let sql = format!("SELECT * FROM \"{table}\"");
    let mut statement =
        match tx.prepare_with_flags(&sql, rusqlite::PrepFlags::SQLITE_PREPARE_NO_VTAB) {
            Ok(statement) => statement,
            Err(flagged) => match tx.prepare(&sql) {
                Err(plain) => {
                    let _ = flagged;
                    return Err(plain.into());
                }
                Ok(_) => {
                    return Err(DataError::NotATable {
                        name: table.to_string(),
                        kind: "virtual table".to_string(),
                    })
                }
            },
        };

    let names: Vec<String> = statement.column_names().map(str::to_string).collect();
    // The column cap before any row is read — a wide table's row
    // count is discovered only by reading, but its width is known
    // here.
    if names.len() > model::MAX_COLUMNS {
        return Err(DataError::TooManyColumns {
            count: names.len(),
            limit: model::MAX_COLUMNS,
        });
    }

    // The per-row share of the byte budget, now that the width is
    // known: one row may not materialize more text than the WHOLE
    // import budget allows. The single-value cap above still admits
    // a wide row of near-cap values (computed or stored) that would
    // be materialized in full before the post-row check below could
    // see it — so the engine-side length limit tightens to
    // budget / column count (stored values are already file-bounded
    // by the byte cap; the engine limit is what refuses the computed
    // ones at evaluation, before they exist). Floor division keeps
    // the arithmetic: column count × share ≤ budget.
    let per_value_share =
        (model::MAX_SOURCE_BYTES as usize / names.len().max(1)).min(model::MAX_VALUE_BYTES);
    let _ = tx.set_limit(
        rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
        per_value_share as i32,
    );

    let mut rows: Vec<Row> = Vec::new();
    let mut cells_seen = 0usize;
    let mut bytes_seen = 0usize;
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
                ValueRef::Text(t) => {
                    // Second layer under the engine-side length
                    // limit: check the slice length BEFORE the copy.
                    if t.len() > model::MAX_VALUE_BYTES {
                        return Err(DataError::ValueTooLarge {
                            bytes: t.len(),
                            limit: model::MAX_VALUE_BYTES,
                        });
                    }
                    match std::str::from_utf8(t) {
                        Ok(text) => Value::String(text.to_string()),
                        Err(e) => {
                            return Err(DataError::InvalidText {
                                column: name.clone(),
                                offset: e.valid_up_to(),
                            })
                        }
                    }
                }
                ValueRef::Blob(_) => {
                    return Err(DataError::Blob {
                        column: name.clone(),
                    })
                }
            });
        }
        // And the materialized bytes — computed values can dwarf
        // the file they came from, so the total carries the same
        // budget a file source could ever pay.
        bytes_seen += cells
            .iter()
            .map(|c| match c {
                Value::String(s) => s.len(),
                _ => 0,
            })
            .sum::<usize>();
        if bytes_seen > model::MAX_SOURCE_BYTES as usize {
            return Err(DataError::ValuesTooLarge {
                bytes: bytes_seen,
                limit: model::MAX_SOURCE_BYTES as usize,
            });
        }
        rows.push(cells);
        if rows.len() > model::MAX_ROWS {
            return Err(DataError::TooManyRows {
                count: rows.len(),
                limit: model::MAX_ROWS,
            });
        }
        // Rows × width is the decoded grid — SQLite rows can be tiny
        // on disk (columns added by ALTER TABLE store nothing in old
        // rows), so the byte cap alone does not bound it.
        cells_seen += names.len();
        if cells_seen > model::MAX_CELLS {
            return Err(DataError::TooManyCells {
                count: cells_seen,
                limit: model::MAX_CELLS,
            });
        }
    }

    Recordset::build(table.to_string(), names, rows)
}
