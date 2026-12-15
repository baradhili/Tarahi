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
/// walks the object in document order AND registers its keys into
/// the shared column set as they are encountered — discovery rides
/// the same traversal, so the column cap fires at the first key
/// past the limit and the rest of the oversized row (and any row
/// after it) is never collected. Collecting into serde_json's own
/// `Map` would sort the keys and lose the appearance order. A row
/// missing a column's key reads [`Value::Empty`] at that position.
/// Per-key values map: number tokens classify through the shared
/// [`Value::from_raw_field`] gate (so integers beyond the integer
/// ranges keep their exact decimal text instead of collapsing
/// through serde_json's f64 fallback), JSON strings to text, `null`
/// to empty, and booleans/nested objects/arrays to their compact
/// JSON text (a presentation string, never a linkable number). The
/// recordset name is the file stem. The import caps
/// ([`crate::MAX_SOURCE_BYTES`] bounding the read itself, the row
/// cap inside the sequence visitor, the column cap inside the row
/// traversal, the cell cap before the grid is allocated) treat a
/// crafted file as a refusal, not an allocation bomb.
pub fn from_json(path: &Path) -> Result<Recordset, DataError> {
    let bytes = read_source(path)?;
    // A structurally wrong top level (an object, a scalar) is a
    // SHAPE failure, not a syntax one — callers match on JsonShape
    // to say "not a recordset export"; only real syntax damage
    // stays a Json error.
    let collector = RowCollector::default();
    let mut deserializer = serde_json::Deserializer::from_slice(strip_bom(&bytes));
    // The overflow flag outranks the parse result: stopping one row
    // past the cap leaves the array unclosed, so for anything
    // longer than cap+1 elements serde_json's end-of-sequence check
    // reports TrailingCharacters — a syntax-classified error that
    // would otherwise mask the row-cap refusal. (The exactly cap+1
    // case alone happens to close its bracket and return Ok.)
    let result = deserializer.deserialize_seq(&collector);
    if collector.overflowed.get() {
        return Err(DataError::TooManyRows {
            count: model::MAX_ROWS + 1,
            limit: model::MAX_ROWS,
        });
    }
    let rows_raw = result.map_err(classify_json_error)?;
    // Nothing may follow the array — `[{"a":1}] garbage` or a second
    // array must not import with the tail silently skipped.
    // (serde_json::from_slice did this internally; the bounded
    // visitor needed the bare Deserializer, which dropped it.)
    deserializer.end().map_err(classify_json_error)?;

    // (key, raw value) pairs per row, in document order; a non-object
    // element fails the map deserialization and becomes JsonShape.
    // The traversal also registers columns (first-appearance order,
    // with a name→index map so discovery and placement stay O(1) per
    // field) and stops at the first column past the cap — a crafted
    // row of fresh keys would otherwise be collected whole, and a
    // crafted file of such rows materialize a rows ×
    // total-distinct-keys dense grid (quadratic in file size),
    // before any later check could run.
    let mut columns = Columns::default();
    let mut rows_pairs = Vec::with_capacity(rows_raw.len());
    for raw in &rows_raw {
        rows_pairs.push(row_pairs(raw, &mut columns)?);
    }

    let width = columns.names.len();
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
            let i = columns
                .index
                .get(&key)
                .copied()
                .expect("registered in the row traversal");
            row[i] = cell_from_raw(&raw_value)?;
        }
        rows.push(row);
    }

    let name = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Recordset::build(name, columns.names, rows)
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

/// The discovered column set: names in first-appearance order with
/// a name→index map, plus the overflow flag set when a fresh key
/// pushes the count past the cap. The flag — not a visitor error —
/// carries the refusal out of the traversal: an error raised
/// through serde would classify as Data and surface as JsonShape.
#[derive(Default)]
struct Columns {
    names: Vec<String>,
    index: HashMap<String, usize>,
    overflowed: bool,
}

impl Columns {
    /// Register one row key: a first appearance extends the column
    /// list; the first column past the cap flags overflow (the
    /// traversal stops there instead of collecting the rest of the
    /// row, and the caller refuses on the typed error).
    fn register(&mut self, key: &str) {
        if self.index.contains_key(key) {
            return;
        }
        let i = self.names.len();
        self.index.insert(key.to_string(), i);
        self.names.push(key.to_string());
        if self.names.len() > model::MAX_COLUMNS {
            self.overflowed = true;
        }
    }
}

/// One row object's (key, raw value) pairs, in document order,
/// registering keys into `columns` as they are encountered.
fn row_pairs(
    raw: &RawValue,
    columns: &mut Columns,
) -> Result<Vec<(String, Box<RawValue>)>, DataError> {
    struct RowVisitor<'a> {
        columns: &'a mut Columns,
    }
    impl<'de> Visitor<'de> for RowVisitor<'_> {
        type Value = Vec<(String, Box<RawValue>)>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a row object")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut pairs = Vec::with_capacity(map.size_hint().unwrap_or(0));
            while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
                self.columns.register(&key);
                if self.columns.overflowed {
                    return Ok(pairs);
                }
                pairs.push((key, value));
            }
            Ok(pairs)
        }
    }
    let result =
        serde_json::Deserializer::from_str(raw.get()).deserialize_map(RowVisitor { columns });
    // The overflow flag outranks the parse result, same rule as the
    // sequence reader: stopping mid-object leaves it unclosed, so
    // serde_json reports TrailingCharacters and the classification
    // below would otherwise swallow the column-cap refusal into
    // JsonShape.
    if columns.overflowed {
        return Err(DataError::TooManyColumns {
            count: columns.names.len(),
            limit: model::MAX_COLUMNS,
        });
    }
    result.map_err(|_| DataError::JsonShape)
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
