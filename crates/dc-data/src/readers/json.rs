//! JSON source reader — the deepseek tier-1 shape: a top-level
//! array of row objects; one array, one recordset.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::Deserializer as _;
use serde_json::value::RawValue;

use crate::error::DataError;
use crate::model::{self, Recordset, Row, Value};
use crate::readers::{read_source, strip_bom};

/// Import a JSON file as one snapshot recordset.
///
/// The document must be `[`row-object, …`]` and nothing else —
/// trailing content after the array is a parse error, never a
/// silently skipped tail. Columns are the union
/// of the row objects' keys **in first-appearance order** — the
/// order the CSV path gives for free. The top-level array is read
/// through a BOUNDED sequence visitor that stops one row past the
/// row cap (never materializing a multi-million-element array to
/// then refuse it), and each row is kept as raw JSON text
/// (`raw_value`) re-parsed through a streaming map visitor, which
/// walks the object in document order; collecting into serde_json's
/// own `Map` would sort the keys and lose that. A row missing a
/// column's key reads [`Value::Empty`] at that position. Per-key
/// values map: number tokens classify through the shared
/// [`Value::from_raw_field`] gate (so integers beyond the integer
/// ranges keep their exact decimal text instead of collapsing
/// through serde_json's f64 fallback), JSON strings to text, `null`
/// to empty, and booleans/nested objects/arrays to their compact
/// JSON text (a presentation string, never a linkable number). The
/// recordset name is the file stem. The import caps
/// ([`crate::MAX_SOURCE_BYTES`] bounding the read itself, the row
/// cap inside the sequence visitor, the column cap during key
/// discovery, the cell cap before the grid is allocated) treat a
/// crafted file as a refusal, not an allocation bomb.
pub fn from_json(path: &Path) -> Result<Recordset, DataError> {
    let bytes = read_source(path)?;
    // A structurally wrong top level (an object, a scalar) is a
    // SHAPE failure, not a syntax one — callers match on JsonShape
    // to say "not a recordset export"; only real syntax damage
    // stays a Json error.
    let collector = RowCollector::default();
    let mut deserializer = serde_json::Deserializer::from_slice(strip_bom(&bytes));
    let rows_raw = deserializer
        .deserialize_seq(&collector)
        .map_err(classify_json_error)?;
    if collector.overflowed.get() {
        return Err(DataError::TooManyRows {
            count: model::MAX_ROWS + 1,
            limit: model::MAX_ROWS,
        });
    }
    // Nothing may follow the array — `[{"a":1}] garbage` or a second
    // array must not import with the tail silently skipped.
    // (serde_json::from_slice did this internally; the bounded
    // visitor needed the bare Deserializer, which dropped it.)
    deserializer.end().map_err(classify_json_error)?;

    // (key, raw value) pairs per row, in document order; a non-object
    // element fails the map deserialization and becomes JsonShape.
    let mut rows_pairs = Vec::with_capacity(rows_raw.len());
    for raw in &rows_raw {
        rows_pairs.push(row_pairs(raw)?);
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
        for (key, raw_value) in pairs {
            let i = index
                .get(&key)
                .copied()
                .expect("registered in the discovery pass");
            row[i] = cell_from_raw(&raw_value)?;
        }
        rows.push(row);
    }

    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Recordset::build(name, names, rows)
}

/// The bounded top-level array: rows in document order, collection
/// STOPPED one row past the cap with the overflow flagged (the
/// truncated vector is never used — the caller errors on the flag).
#[derive(Default)]
struct RowCollector {
    overflowed: Cell<bool>,
}

/// A structurally wrong value (Category::Data) is a SHAPE failure;
/// syntax damage stays a Json error.
fn classify_json_error(e: serde_json::Error) -> DataError {
    if e.classify() == serde_json::error::Category::Data {
        DataError::JsonShape
    } else {
        DataError::Json(e)
    }
}

impl<'de> Visitor<'de> for &RowCollector {
    type Value = Vec<Box<RawValue>>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array of row objects")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut rows = Vec::new();
        while let Some(row) = seq.next_element::<Box<RawValue>>()? {
            rows.push(row);
            if rows.len() > model::MAX_ROWS {
                self.overflowed.set(true);
                return Ok(rows);
            }
        }
        Ok(rows)
    }
}

/// One row object's (key, raw value) pairs, in document order.
fn row_pairs(raw: &RawValue) -> Result<Vec<(String, Box<RawValue>)>, DataError> {
    struct RowVisitor;
    impl<'de> Visitor<'de> for RowVisitor {
        type Value = Vec<(String, Box<RawValue>)>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a row object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut pairs = Vec::with_capacity(map.size_hint().unwrap_or(0));
            while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
                pairs.push((key, value));
            }
            Ok(pairs)
        }
    }
    serde_json::Deserializer::from_str(raw.get())
        .deserialize_map(RowVisitor)
        .map_err(|_| DataError::JsonShape)
}

/// One raw field to one cell. A token that BEGINS like a number
/// (minus sign or digit — in valid JSON, exactly the number tokens)
/// classifies through the shared text gate, so an integer beyond the
/// integer ranges keeps its exact decimal text; serde_json's own
/// number parsing falls back to f64 there and would collapse
/// distinct IDs onto shared floats. Everything else parses as a
/// [`serde_json::Value`] and maps through [`json_value`].
fn cell_from_raw(raw: &RawValue) -> Result<Value, DataError> {
    let text = raw.get();
    match text.as_bytes().first() {
        Some(b'-') | Some(b'0'..=b'9') => Ok(Value::from_raw_field(text)),
        _ => Ok(json_value(serde_json::from_str(text)?)),
    }
}

/// One JSON value to one cell. Number tokens never reach this (they
/// divert through [`Value::from_raw_field`] in [`cell_from_raw`]);
/// the Number arm is the safety net if that ever changes.
fn json_value(value: serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Empty,
        serde_json::Value::Number(n) => match n.as_f64() {
            Some(f) if f.is_finite() => Value::Number(f),
            _ => Value::String(n.to_string()),
        },
        serde_json::Value::String(s) => Value::String(s),
        // Booleans, objects, arrays: their compact JSON text.
        other => Value::String(other.to_string()),
    }
}
