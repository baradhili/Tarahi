//! JSON source reader — the deepseek tier-1 shape: a top-level
//! array of row objects; one array, one recordset.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;

use serde::de::{MapAccess, Visitor};
use serde::Deserializer as _;
use serde_json::value::RawValue;

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::{check_source_size, strip_bom};

/// Import a JSON file as one snapshot recordset.
///
/// The document must be `[`row-object, …`]`. Columns are the union
/// of the row objects' keys **in first-appearance order** — the
/// order the CSV path gives for free. Each row is kept as raw JSON
/// text (`raw_value`) and re-parsed through a streaming map visitor,
/// which walks the object in document order; collecting into
/// serde_json's own `Map` would sort the keys and lose that. A row
/// missing a column's key reads [`Value::Empty`] at that position.
/// Per-key values map: JSON strings to text, numbers to
/// [`Value::Number`], `null` to empty, and booleans/nested
/// objects/arrays to their compact JSON text (a presentation string,
/// never a linkable number). The recordset name is the file stem.
/// The import caps ([`crate::MAX_SOURCE_BYTES`] before the read, the
/// row cap while collecting, the column cap during key discovery,
/// the cell cap before the grid is allocated) treat a crafted file
/// as a refusal, not an allocation bomb.
pub fn from_json(path: &Path) -> Result<Recordset, DataError> {
    check_source_size(path)?;
    let bytes = fs::read(path)?;
    // A structurally wrong top level (an object, a scalar) is a
    // SHAPE failure, not a syntax one — callers match on JsonShape
    // to say "not a recordset export"; only real syntax damage
    // stays a Json error.
    let rows_raw: Vec<Box<RawValue>> = serde_json::from_slice(strip_bom(&bytes)).map_err(|e| {
        if e.classify() == serde_json::error::Category::Data {
            DataError::JsonShape
        } else {
            DataError::Json(e)
        }
    })?;

    // (key, value) pairs per row, in document order; a non-object
    // element fails the map deserialization and becomes JsonShape.
    let mut rows_pairs = Vec::with_capacity(rows_raw.len());
    for raw in &rows_raw {
        rows_pairs.push(row_pairs(raw)?);
        if rows_pairs.len() > model::MAX_ROWS {
            return Err(DataError::TooManyRows {
                count: rows_pairs.len(),
                limit: model::MAX_ROWS,
            });
        }
    }

    // The column set, first-appearance order, with a name→index map
    // so discovery and placement stay O(1) per field. The column cap
    // fires HERE, during discovery — a crafted file of rows with
    // fresh keys each would otherwise materialize a rows ×
    // total-distinct-keys dense grid (quadratic in file size) before
    // any later check could run.
    let mut names: Vec<String> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for pairs in &rows_pairs {
        for (key, _) in pairs {
            if !index.contains_key(key) {
                index.insert(key.clone(), names.len());
                names.push(key.clone());
                if names.len() > model::MAX_COLUMNS {
                    return Err(DataError::TooManyColumns {
                        count: names.len(),
                        limit: model::MAX_COLUMNS,
                    });
                }
            }
        }
    }

    let width = names.len();
    // The cell cap BEFORE the grid: the row and column caps bound
    // each axis alone, but one wide row plus a million tiny ones is
    // a few MB of file that would decode to billions of cells.
    match rows_pairs.len().checked_mul(width) {
        Some(cells) if cells <= model::MAX_CELLS => {}
        over => {
            return Err(DataError::TooManyCells {
                count: over.unwrap_or(usize::MAX),
                limit: model::MAX_CELLS,
            })
        }
    }
    let mut rows: Vec<Row> = Vec::with_capacity(rows_pairs.len());
    for pairs in rows_pairs {
        let mut row = vec![Value::Empty; width];
        for (key, value) in pairs {
            let i = index
                .get(&key)
                .copied()
                .expect("registered in the discovery pass");
            row[i] = json_value(value);
        }
        rows.push(row);
    }

    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Recordset::build(name, names, rows)
}

/// One row object's (key, value) pairs, in document order.
fn row_pairs(raw: &RawValue) -> Result<Vec<(String, serde_json::Value)>, DataError> {
    struct RowVisitor;
    impl<'de> Visitor<'de> for RowVisitor {
        type Value = Vec<(String, serde_json::Value)>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a row object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut pairs = Vec::with_capacity(map.size_hint().unwrap_or(0));
            while let Some((key, value)) = map.next_entry::<String, serde_json::Value>()? {
                pairs.push((key, value));
            }
            Ok(pairs)
        }
    }
    serde_json::Deserializer::from_str(raw.get())
        .deserialize_map(RowVisitor)
        .map_err(|_| DataError::JsonShape)
}

/// One JSON value to one cell.
fn json_value(value: serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Empty,
        serde_json::Value::Number(n) => {
            // Integer-backed numbers (the ID case) classify through
            // the exactness gate: beyond 2^53 the exact decimal text
            // survives instead of an f64 rounding that would merge
            // distinct IDs. serde_json keeps i64/u64 exactly; only
            // float-backed numbers route through as_f64.
            if let Some(i) = n.as_i64() {
                Value::from_i64_exact(i)
            } else if let Some(u) = n.as_u64() {
                // Past i64 range — and past exact f64 range.
                Value::String(u.to_string())
            } else {
                match n.as_f64() {
                    Some(f) if f.is_finite() => Value::Number(f),
                    _ => Value::String(n.to_string()),
                }
            }
        }
        serde_json::Value::String(s) => Value::String(s),
        // Booleans, objects, arrays: their compact JSON text.
        other => Value::String(other.to_string()),
    }
}
