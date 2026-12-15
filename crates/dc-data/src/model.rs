//! The recordset model: columns with inferred types, positional
//! rows, and the author-facing key suggestion.

use std::collections::HashSet;

use crate::error::DataError;

/// Import caps: a source beyond any real tabular dataset is treated
/// as hostile rather than imported (the same trust boundary as
/// opening a `.vsdx`). Excel's grid bounds are the ceiling — no
/// linkable recordset is wider than its 16,384 columns or taller
/// than its 1,048,576 rows, or larger than 2^23 cells (8,388,608 —
/// 16 columns at the full row cap, 512 at the full column cap; the
/// decoded grid stays in the low hundreds of MB), and a snapshot
/// source larger than 256 MiB is not a linking source. Caps error,
/// never truncate: a silently shortened snapshot would be worse
/// than a refused one.
pub const MAX_COLUMNS: usize = 16_384;
pub const MAX_ROWS: usize = 1_048_576;
pub const MAX_CELLS: usize = 8_388_608;
pub const MAX_SOURCE_BYTES: u64 = 256 * 1024 * 1024;

/// One materialized value larger than 64 MiB is refused — a SQLite
/// guard specifically: `SELECT *` evaluates `GENERATED ALWAYS AS`
/// expressions at read time, so a ~2 KB file can ask for a computed
/// ~800 MB TEXT no file-size or count cap can see. The file readers
/// need no such cap: their values are substrings of the already
/// bounded 256 MiB read.
pub const MAX_VALUE_BYTES: usize = 64 * 1024 * 1024;

/// One imported recordset — the snapshot a source read produced.
///
/// A pure in-memory value: nothing here re-reads or re-queries the
/// source. That is the snapshot contract the W0 note witnessed
/// (`ADOData` caches the full recordset in the document; refresh is
/// a later, explicit keyed diff through the command layer — W2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recordset {
    /// The recordset name: the source stem for file sources, the
    /// table name for SQLite. Visio persists it as
    /// `DataRecordSet@Name` (witnessed: the workbook stem).
    pub name: String,
    /// Columns in source order, one per source field.
    pub columns: Vec<Column>,
    /// Positional rows, each aligned with `columns` by index.
    pub rows: Vec<Row>,
}

/// One positional row of a [`Recordset`].
pub type Row = Vec<Value>;

/// A source field with its inferred type.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// The source field name — `DataColumn@ColumnNameID` in Visio's
    /// parts, never the `_VisDM_` name W2's link path mints.
    pub name: String,
    /// The inferred type over the column's non-empty values.
    pub ty: ColumnType,
}

/// The two kinds the W0 corpus file witnessed Visio distinguishing:
/// numeric columns carried `DataColumn@DataType="2"` and Property-row
/// `Type='2'`; string columns carried no `DataType` and `Type='0'`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnType {
    /// Text — the degrade target for mixed columns.
    String,
    /// A finite number (`f64`).
    Number,
}

impl ColumnType {
    /// The `DataColumn@DataType` attribute Visio writes for the type
    /// — `2` numeric, absent for string (corpus-witnessed; W2's part
    /// authoring consumes this).
    pub fn data_column_attr(self) -> Option<&'static str> {
        match self {
            Self::Number => Some("2"),
            Self::String => None,
        }
    }

    /// The Property-row `Type` cell value for the type — `2` numeric,
    /// `0` string (corpus-witnessed).
    pub fn property_row_type(self) -> &'static str {
        match self {
            Self::Number => "2",
            Self::String => "0",
        }
    }
}

/// One cell of a row. Sources only ever yield these three shapes;
/// anything richer (a JSON object, a SQL BLOB) is rejected at the
/// reader or carried as its compact text.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Absent: an empty CSV field, a JSON null or a key a row object
    /// did not carry, a SQL NULL.
    Empty,
    /// A finite number.
    Number(f64),
    /// Text.
    String(String),
}

impl Value {
    /// The cell as display text: empty for [`Value::Empty`], the
    /// number in shortest round-trip form (integral values without a
    /// trailing `.0` — Visio wrote `V='100'`, not `V='100.0'`), the
    /// string as-is.
    pub fn render(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Number(n) => format!("{n}"),
            Self::String(s) => s.clone(),
        }
    }

    /// The number, if this cell is one.
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// The text, if this cell is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    /// Whether the cell is [`Value::Empty`].
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Classify one raw source field: empty stays empty, an integer
    /// or a strict finite `f64` parse becomes a number — unless the
    /// integer is beyond what `f64` holds exactly — and anything
    /// else text. Shared by every text-ish reader so CSV and JSON
    /// infer alike.
    pub(crate) fn from_raw_field(field: &str) -> Self {
        if field.is_empty() {
            return Self::Empty;
        }
        // Integers classify first, through the exactness gate: an
        // f64 parse of "9007199254740993" would silently round to
        // its 2^53 neighbor and merge two distinct IDs.
        if let Ok(n) = field.parse::<i64>() {
            return Self::from_i64_exact(n);
        }
        // Past i64 range but still a pure integer: beyond exact f64
        // range by construction — keep the source text.
        if field.parse::<u64>().is_ok() {
            return Self::String(field.to_string());
        }
        // Integer syntax beyond BOTH integer ranges (2^64 and up,
        // negatives below i64::MIN): the f64 fallback would round
        // these onto shared neighbors — distinct IDs would merge —
        // so they keep their text too.
        if is_integer_syntax(field) {
            return Self::String(field.to_string());
        }
        match field.parse::<f64>() {
            // `inf`/`NaN` parse as floats but are text to Visio's
            // inference and ours; so is anything with padding.
            Ok(n) if n.is_finite() => Self::Number(n),
            _ => Self::String(field.to_string()),
        }
    }

    /// An integer as a cell: [`Value::Number`] when `f64` holds it
    /// exactly (|n| ≤ 2^53), its exact decimal text otherwise.
    ///
    /// The boundary is real for linking: snowflake-scale IDs live
    /// above 2^53, a rounded `f64` would change the value the
    /// snapshot records, and two distinct integers rounding to the
    /// same float would collapse into one render string and kill an
    /// otherwise-unique key column.
    pub(crate) fn from_i64_exact(n: i64) -> Self {
        if n.unsigned_abs() <= EXACT_I64_LIMIT {
            Self::Number(n as f64)
        } else {
            Self::String(n.to_string())
        }
    }
}

/// The last integer magnitude `f64` represents exactly (2^53);
/// larger integers keep their exact value as text.
pub(crate) const EXACT_I64_LIMIT: u64 = 9_007_199_254_740_992;

/// The shape of an integer literal — optional sign, then ASCII
/// digits — whatever the magnitude. Values matching this but past
/// both integer ranges still classify as integers (text), never as
/// a rounded float.
fn is_integer_syntax(field: &str) -> bool {
    let digits = field.strip_prefix(['+', '-']).unwrap_or(field);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

impl Recordset {
    /// Build a recordset from column names and materialized values:
    /// validate the header, infer each column's type over its
    /// non-empty values, budget the bytes the coercion itself will
    /// render, then coerce the rows to the inferred types (numbers
    /// in a String column render through [`Value::render`], so a
    /// mixed column degrades to text exactly once, everywhere — the
    /// ADO schema declares one type per column, witnessed).
    pub fn build(
        name: String,
        column_names: Vec<String>,
        rows: Vec<Row>,
    ) -> Result<Self, DataError> {
        // The caps first — cheap, and every reader funnels through
        // here, so a programmatic builder hits them too.
        if column_names.len() > MAX_COLUMNS {
            return Err(DataError::TooManyColumns {
                count: column_names.len(),
                limit: MAX_COLUMNS,
            });
        }
        if rows.len() > MAX_ROWS {
            return Err(DataError::TooManyRows {
                count: rows.len(),
                limit: MAX_ROWS,
            });
        }
        // The row and column caps bound each axis alone; the decoded
        // grid is their product, and THAT is what allocates. A
        // checked multiply: on 32-bit targets the product of the two
        // caps itself overflows, which is over the cap by
        // definition.
        match column_names.len().checked_mul(rows.len()) {
            Some(cells) if cells <= MAX_CELLS => {}
            over => {
                return Err(DataError::TooManyCells {
                    count: over.unwrap_or(usize::MAX),
                    limit: MAX_CELLS,
                })
            }
        }
        let mut seen = HashSet::new();
        for (i, n) in column_names.iter().enumerate() {
            if n.is_empty() {
                return Err(DataError::EmptyColumn(i));
            }
            if !seen.insert(n.as_str()) {
                return Err(DataError::DuplicateColumn(n.clone()));
            }
        }
        for (r, row) in rows.iter().enumerate() {
            if row.len() != column_names.len() {
                return Err(DataError::RowWidth {
                    row: r,
                    got: row.len(),
                    want: column_names.len(),
                });
            }
        }

        let columns: Vec<Column> = (0..column_names.len())
            .map(|i| Column {
                name: column_names[i].clone(),
                ty: Self::infer_column(&rows, i),
            })
            .collect();

        // The materialized-byte budget, build-side: coercing a
        // Number in a String column renders FRESH text no reader
        // counted — their budgets see only the values the source
        // itself carried. Dormant under today's caps (the cell cap
        // bounds the renders to MAX_CELLS × the ~24-byte worst f64
        // render, under the byte budget), so this guards a future
        // cap raise, not a live vector; the check rides the shared
        // path so SQLite, CSV, and JSON are covered alike.
        let mut rendered_bytes = 0usize;
        for (i, column) in columns.iter().enumerate() {
            if column.ty != ColumnType::String {
                continue;
            }
            for row in &rows {
                if let Value::Number(_) = &row[i] {
                    rendered_bytes += row[i].render().len();
                    if rendered_bytes > MAX_SOURCE_BYTES as usize {
                        return Err(DataError::ValuesTooLarge {
                            bytes: rendered_bytes,
                            limit: MAX_SOURCE_BYTES as usize,
                        });
                    }
                }
            }
        }

        // Coerce numbers sitting in String columns to their text —
        // rows stay consistent with the declared column types.
        let mut rows = rows;
        for row in &mut rows {
            for (i, cell) in row.iter_mut().enumerate() {
                if columns[i].ty == ColumnType::String {
                    if let Value::Number(_) = cell {
                        *cell = Value::String(cell.render());
                    }
                }
            }
        }

        Ok(Self {
            name,
            columns,
            rows,
        })
    }

    /// A column is [`ColumnType::Number`] when it has at least one
    /// non-empty value and every non-empty value is a number;
    /// otherwise [`ColumnType::String`] (all-empty included).
    fn infer_column(rows: &[Row], i: usize) -> ColumnType {
        let mut any = false;
        for row in rows {
            match &row[i] {
                Value::Empty => {}
                Value::Number(_) => any = true,
                Value::String(_) => return ColumnType::String,
            }
        }
        if any {
            ColumnType::Number
        } else {
            ColumnType::String
        }
    }

    /// Suggest a primary-key column: the FIRST column, in source
    /// order, whose values are all non-empty and pairwise unique,
    /// over at least one row. "Non-empty" here is the key-suggestion
    /// predicate, broader than [`Value::is_empty`]: a zero-length
    /// string (a JSON `""`, a SQLite `TEXT ''`) cannot key a row
    /// either, so a column carrying one is skipped and the search
    /// continues.
    ///
    /// Visio makes the author choose — the corpus `PrimaryKey
    /// ColumnNameID` is the author-picked `Step_ID`, first column
    /// and unique. This is the suggestion an import dialog
    /// preselects (W2), not a binding decision; `None` means no
    /// column qualifies and the author must pick or forgo the key.
    pub fn detect_key(&self) -> Option<usize> {
        if self.rows.is_empty() {
            return None;
        }
        let keyable = |cell: &Value| match cell {
            Value::Empty => false,
            Value::String(s) => !s.is_empty(),
            Value::Number(_) => true,
        };
        (0..self.columns.len()).find(|&i| {
            let mut seen = HashSet::new();
            self.rows
                .iter()
                .all(|row| keyable(&row[i]) && seen.insert(row[i].render()))
        })
    }

    /// The 0-based index of the column named `name`, if present.
    pub fn column_index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(s: &str) -> Value {
        Value::from_raw_field(s)
    }

    fn row(cells: &[&str]) -> Row {
        cells.iter().map(|c| cell(c)).collect()
    }

    #[test]
    fn numeric_inference_needs_every_non_empty_value_numeric() {
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into(), "b".into(), "c".into()],
            vec![row(&["100", "x", ""]), row(&["2.5", "y", ""])],
        )
        .unwrap();
        assert_eq!(rs.columns[0].ty, ColumnType::Number);
        assert_eq!(rs.columns[1].ty, ColumnType::String);
        // All-empty degrades to string.
        assert_eq!(rs.columns[2].ty, ColumnType::String);
    }

    #[test]
    fn mixed_column_degrades_once_to_text() {
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into()],
            vec![row(&["abc"]), row(&["100"])],
        )
        .unwrap();
        assert_eq!(rs.columns[0].ty, ColumnType::String);
        // The numeric field coerced to its rendered text.
        assert_eq!(rs.rows[1][0], Value::String("100".into()));
    }

    #[test]
    fn non_finite_parses_are_text() {
        assert_eq!(cell("inf"), Value::String("inf".into()));
        assert_eq!(cell("NaN"), Value::String("NaN".into()));
        assert_eq!(cell(" 42"), Value::String(" 42".into()));
        assert_eq!(cell("42"), Value::Number(42.0));
    }

    #[test]
    fn integers_beyond_exact_f64_range_keep_their_text() {
        // 2^53 is the last exactly representable integer.
        assert_eq!(cell("9007199254740992"), Value::Number(9007199254740992.0));
        assert_eq!(
            cell("-9007199254740992"),
            Value::Number(-9007199254740992.0)
        );
        // 2^53+1 would round onto its neighbor — exact text instead.
        assert_eq!(
            cell("9007199254740993"),
            Value::String("9007199254740993".into())
        );
        assert_eq!(
            cell("-9007199254740993"),
            Value::String("-9007199254740993".into())
        );
        // Past i64 range, same rule.
        assert_eq!(
            cell("9223372036854775808"),
            Value::String("9223372036854775808".into())
        );
        // Past BOTH integer ranges: the f64 fallback would round
        // 2^64 and 2^64+1 onto the same float — distinct text.
        assert_eq!(
            cell("18446744073709551616"),
            Value::String("18446744073709551616".into())
        );
        assert_eq!(
            cell("18446744073709551617"),
            Value::String("18446744073709551617".into())
        );
        assert_ne!(cell("18446744073709551616"), cell("18446744073709551617"));
        // Below i64::MIN, same rule.
        assert_eq!(
            cell("-9223372036854775809"),
            Value::String("-9223372036854775809".into())
        );
    }

    #[test]
    fn giant_integer_ids_stay_distinct_and_keyable() {
        let rs = Recordset::build(
            "t".into(),
            vec!["id".into(), "v".into()],
            vec![
                row(&["9007199254740992", "a"]),
                row(&["9007199254740993", "a"]),
                row(&["9007199254740994", "a"]),
            ],
        )
        .unwrap();
        // Distinct strings, not three renderings of two floats.
        assert_eq!(rs.detect_key(), Some(0));
        assert_eq!(rs.columns[0].ty, ColumnType::String);
    }

    #[test]
    fn integral_numbers_render_without_trailing_zero() {
        assert_eq!(Value::Number(100.0).render(), "100");
        assert_eq!(Value::Number(0.5).render(), "0.5");
        assert_eq!(Value::Empty.render(), "");
    }

    #[test]
    fn key_detection_picks_first_unique_non_empty_column() {
        let rs = Recordset::build(
            "t".into(),
            vec!["dup".into(), "key".into(), "gap".into()],
            vec![
                row(&["a", "1", ""]),
                row(&["a", "2", "x"]),
                row(&["b", "3", "x"]),
            ],
        )
        .unwrap();
        // `dup` repeats, `key` is unique and full, `gap` has an empty.
        assert_eq!(rs.detect_key(), Some(1));
    }

    #[test]
    fn key_detection_skips_zero_length_strings() {
        // A zero-length string (JSON `""`, SQLite TEXT '') cannot
        // key a row either — the search continues past it. Built
        // directly: the text readers classify empty CSV fields as
        // Empty, but the string form reaches the model from JSON
        // and SQLite.
        let rs = Recordset {
            name: "t".into(),
            columns: vec![
                Column {
                    name: "blank".into(),
                    ty: ColumnType::String,
                },
                Column {
                    name: "key".into(),
                    ty: ColumnType::String,
                },
            ],
            rows: vec![
                vec![Value::String(String::new()), Value::String("a".into())],
                vec![Value::String("x".into()), Value::String("b".into())],
            ],
        };
        assert_eq!(rs.detect_key(), Some(1));
    }

    #[test]
    fn key_detection_requires_rows_and_uniqueness() {
        let empty = Recordset::build("t".into(), vec!["a".into()], vec![]).unwrap();
        assert_eq!(empty.detect_key(), None);
        let no_unique = Recordset::build(
            "t".into(),
            vec!["a".into(), "b".into()],
            vec![row(&["1", "1"]), row(&["1", "1"])],
        )
        .unwrap();
        assert_eq!(no_unique.detect_key(), None);
    }

    #[test]
    fn number_and_its_text_collide_for_key_uniqueness() {
        // 100 and "100" render alike; a key must not claim both.
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into()],
            vec![row(&["100"]), row(&["100.0"])],
        )
        .unwrap();
        assert_eq!(rs.detect_key(), None);
    }

    #[test]
    fn build_rejects_bad_headers_and_ragged_rows() {
        assert!(matches!(
            Recordset::build("t".into(), vec!["a".into(), "a".into()], vec![]),
            Err(DataError::DuplicateColumn(_))
        ));
        assert!(matches!(
            Recordset::build("t".into(), vec!["a".into(), String::new()], vec![]),
            Err(DataError::EmptyColumn(1))
        ));
        assert!(matches!(
            Recordset::build("t".into(), vec!["a".into(), "b".into()], vec![row(&["1"])]),
            Err(DataError::RowWidth {
                row: 0,
                got: 1,
                want: 2
            })
        ));
    }

    #[test]
    fn visio_type_mappings_are_the_witnessed_ones() {
        assert_eq!(ColumnType::Number.data_column_attr(), Some("2"));
        assert_eq!(ColumnType::String.data_column_attr(), None);
        assert_eq!(ColumnType::Number.property_row_type(), "2");
        assert_eq!(ColumnType::String.property_row_type(), "0");
    }

    #[test]
    fn column_lookup_by_source_name() {
        let rs = Recordset::build(
            "t".into(),
            vec!["Step_ID".into(), "Owner".into()],
            vec![row(&["100", "Alex"])],
        )
        .unwrap();
        assert_eq!(rs.column_index("Owner"), Some(1));
        assert_eq!(rs.column_index("owner"), None);
    }
}
