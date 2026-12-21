//! Reader and model errors — one enum for the whole import surface.

/// Everything a tier-1 source import can fail with.
#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("source read failed: {0}")]
    Io(#[from] std::io::Error),

    #[error("CSV parse failed: {0}")]
    Csv(#[from] csv::Error),

    #[error("JSON parse failed: {0}")]
    Json(#[from] serde_json::Error),

    #[error("SQLite read failed: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("Excel workbook read failed: {0}")]
    Xlsx(#[from] calamine::XlsxError),

    #[error("Excel workbook write failed: {0}")]
    XlsxWrite(#[from] rust_xlsxwriter::XlsxError),

    #[error(
        "the numeric column {column:?} carries the value {value:?} at row \
         {row} (0-based), which is not a number — a typed export cannot \
         write it without changing it (the coercion boundary is W3.4b's, \
         not the writer's guess)"
    )]
    NumericColumnText {
        /// The numeric column's name.
        column: String,
        /// The non-numeric cached text.
        value: String,
        /// The 0-based row the text sits on.
        row: usize,
    },

    #[error("the workbook's container could not be read: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error(
        "the workbook's parts expand to {bytes} bytes, over the \
         {limit}-byte import cap — a compressed source is bounded by \
         what it decodes to, not what it compresses to"
    )]
    WorkbookExpandsTooLarge {
        /// The aggregate expanded bytes when the budget tripped.
        bytes: u64,
        /// The cap ([`crate::MAX_SOURCE_BYTES`]).
        limit: u64,
    },

    #[error(
        "the workbook's styles multiply their fonts into {bytes} bytes \
         of retained copies, over the {limit}-byte import cap — one \
         font clone is kept per cell format, so a styles part that \
         decodes small can amplify huge"
    )]
    StylesAmplifyTooLarge {
        /// The retained font-copy bytes the audit charged.
        bytes: u64,
        /// The cap ([`crate::MAX_SOURCE_BYTES`]).
        limit: u64,
    },

    #[error("the JSON source must be an array of row objects")]
    JsonShape,

    #[error(
        "worksheet {name:?} is not among the workbook's worksheets \
         (available: {})",
        sheets.join(", ")
    )]
    SheetNotFound {
        /// The requested worksheet name.
        name: String,
        /// The workbook's worksheets, in workbook order.
        sheets: Vec<String>,
    },

    #[error(
        "the workbook carries several worksheets — name one to import \
         (available: {})",
        sheets.join(", ")
    )]
    PickWorksheet {
        /// The workbook's visible worksheets, in workbook order.
        sheets: Vec<String>,
    },

    #[error("the workbook carries no worksheets to import")]
    NoWorksheets,

    #[error(
        "the worksheet's cells step backwards at row {row} column {col} \
         (0-based) — a workbook this reader cannot stream (Excel writes \
         cells in row order)"
    )]
    CellsOutOfOrder {
        /// The 0-based row of the backwards step.
        row: u32,
        /// The 0-based column of the backwards step.
        col: u32,
    },

    #[error("table name {0:?} is not a quotable identifier")]
    BadTable(String),

    #[error("column {0:?} appears more than once in the source")]
    DuplicateColumn(String),

    #[error("column {0} (0-based) has an empty name")]
    EmptyColumn(usize),

    #[error("row {row} (0-based) has {got} fields, expected {want}")]
    RowWidth {
        /// 0-based row index.
        row: usize,
        got: usize,
        want: usize,
    },

    #[error(
        "row {row} (0-based) is entirely the null — a trailing empty \
         row cannot survive the Excel round-trip (the reader trims \
         the sheet's own trailing padding), so the export refuses \
         rather than silently drop the record"
    )]
    TrailingEmptyRow {
        /// 0-based row index of the first all-null trailing row.
        row: usize,
    },

    #[error("column {column:?} carries a BLOB value, which linking does not support")]
    Blob {
        /// The column the BLOB was read from.
        column: String,
    },

    #[error(
        "column {column:?} carries text that is not valid UTF-8 \
         (first bad byte at offset {offset}), which linking does not support"
    )]
    InvalidText {
        /// The column the bad text was read from.
        column: String,
        /// Byte offset of the first invalid sequence.
        offset: usize,
    },

    #[error("source is {bytes} bytes, over the {limit}-byte import cap")]
    SourceTooLarge {
        /// The source's size in bytes.
        bytes: u64,
        /// The cap ([`crate::MAX_SOURCE_BYTES`]).
        limit: u64,
    },

    #[error("source has {count} columns, over the {limit}-column import cap")]
    TooManyColumns {
        /// The column count seen.
        count: usize,
        /// The cap ([`crate::MAX_COLUMNS`]).
        limit: usize,
    },

    #[error("source has {count} rows, over the {limit}-row import cap")]
    TooManyRows {
        /// The row count seen.
        count: usize,
        /// The cap ([`crate::MAX_ROWS`]).
        limit: usize,
    },

    #[error(
        "source decodes to {count} cells (rows × columns), \
         over the {limit}-cell import cap"
    )]
    TooManyCells {
        /// The decoded cell count (saturating).
        count: usize,
        /// The cap ([`crate::MAX_CELLS`]).
        limit: usize,
    },

    #[error("{name:?} is a {kind}, not a table; the SQLite reader imports tables only")]
    NotATable {
        /// The requested identifier.
        name: String,
        /// What sqlite_master says it is ("view", "virtual table", …).
        kind: String,
    },

    #[error("a computed value of {bytes} bytes is over the {limit}-byte single-value cap")]
    ValueTooLarge {
        /// The value's size in bytes.
        bytes: usize,
        /// The cap ([`crate::MAX_VALUE_BYTES`]).
        limit: usize,
    },

    #[error(
        "materialized values total {bytes} bytes, over the {limit}-byte \
         budget (a computed table can dwarf its file)"
    )]
    ValuesTooLarge {
        /// The running total of materialized value bytes.
        bytes: usize,
        /// The budget ([`crate::MAX_SOURCE_BYTES`]).
        limit: usize,
    },

    #[error("the key column {0:?} is not a column of the recordset")]
    UnknownKeyColumn(String),

    #[error(
        "column {0:?} cannot be cached: the ADO snapshot names each \
         column as an XML attribute, and this name is not a valid XML \
         name — rename the column in the source"
    )]
    ColumnNameNotXmlName(String),

    #[error(
        "column {0:?} collides with the ADO snapshot's synthetic RowID \
         attribute — rename the column in the source"
    )]
    ReservedColumnName(String),

    #[error(
        "{where_} carries U+{byte:04X}, a control character XML 1.0 \
         cannot represent"
    )]
    XmlIllegalChar {
        /// What was being authored when the character was met.
        where_: String,
        /// The offending character's code point.
        byte: u32,
    },

    #[error(
        "authoring the data parts would generate {bytes} bytes, over the \
         {limit}-byte payload cap (the cache repeats every column name per \
         row — a source with very wide headers amplifies)"
    )]
    AuthoredTooLarge {
        /// The generated payload size when the budget tripped.
        bytes: usize,
        /// The cap ([`crate::MAX_SOURCE_BYTES`]).
        limit: usize,
    },
}
