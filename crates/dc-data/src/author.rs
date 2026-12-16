//! The package-authoring half of the crate (#32 W2.2): turn a
//! snapshot [`Recordset`] into the payloads of Visio's two data
//! parts — the `visio/data/recordsets.xml` container and the ADO
//! snapshot cache `recordsetN.xml` — in the schema W0 pinned from
//! the corpus fixture (`Analysis/data-linking-parts.md`, outer
//! repo). The package side (part names, content types, the
//! two-level rel wiring) belongs to the vsdx crate's write path;
//! this module authors the part TEXTS, complete and ready to store.
//!
//! W2.2 authors the import state only: `DataRecordSet` carries the
//! columns and the author-chosen `PrimaryKey` with NO `RowKeyValue`
//! children and no `RowMap` records — the witness lists both for
//! PLACED rows alone, and nothing is placed until W2.4's bindings.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::DataError;
use crate::model::{ColumnType, Recordset, MAX_SOURCE_BYTES};

/// The Visio 2012 main namespace and the officeDocument relationships
/// prefix the container part declares (witnessed in the corpus).
const NS_MAIN: &str = "http://schemas.microsoft.com/office/visio/2012/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The ADO XML-Data Reduced family the snapshot cache declares
/// (witnessed; the classic persisted-recordset namespaces).
const NS_ADO_SCHEMA: &str = "uuid:BDC6E3F0-6DA3-11d1-A2A3-00AA00C14882";
const NS_ADO_DATATYPES: &str = "uuid:C2F41010-65B3-11d1-A29F-00AA00C14882";
const NS_ADO_ROWSET: &str = "urn:schemas-microsoft-com:rowset";
const NS_ADO_ROWSET_DATA: &str = "#RowsetSchema";

/// The synthetic RowID attribute the cache schema leads with —
/// `_Visio_RowID_` under the internal name `c0` (witnessed). A source
/// column spelled the same would collide with it in the schema block.
const ROWID_ATTR: &str = "c0";

/// The one part payload set authoring produces. `recordsets_xml` is
/// the container part (declaration included, as the writer's own
/// parts carry one); `cache_xml` is the ADO snapshot cache (the
/// witnessed cache carries NO declaration — root `<xml>` first).
#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredRecordset {
    /// The `visio/data/recordsets.xml` payload.
    pub recordsets_xml: String,
    /// The `visio/data/recordsetN.xml` payload (N assigned by the
    /// embedding package, 1 for the single recordset W2.2 authors).
    pub cache_xml: String,
}

/// Author the part payloads for one recordset import.
///
/// `key` names the author-chosen primary-key column; `None` takes the
/// [`Recordset::detect_key`] suggestion (the import dialog's
/// preselect), and a recordset where neither resolves is authored
/// WITHOUT a `PrimaryKey` — linking (W2.4) requires one and errors
/// then, importing does not. `time_refreshed` lands verbatim in
/// `DataRecordSet@TimeRefreshed`; pass [`timestamp_now`] for wall
/// clock imports and a fixed value under test.
///
/// Authored decisions on fields the corpus could not discriminate
/// (recorded in the evidence note alongside this code):
/// - **no `Checksum`** — the algorithm is unknown, and a wrong value
///   is worse than none; tolerance of its absence stays an oracle
///   round's question.
/// - **no `ConnectionID`** — `connections.xml` waits for W3.3's
///   source definitions.
/// - `LangID` `en-US`, `Currency` `13`, `DisplayWidth` `75` — the
///   witnessed attribute set with the crate's fixed values (the
///   witness's own values were author-locale state).
/// - `SortColumn` names the key column, the stable pre-linking
///   default for what the witness recorded as the author's last
///   External Data window sort.
pub fn author(
    recordset: &Recordset,
    key: Option<&str>,
    time_refreshed: &str,
) -> Result<AuthoredRecordset, DataError> {
    let key = match key {
        Some(name) => Some(
            recordset
                .column_index(name)
                .ok_or_else(|| DataError::UnknownKeyColumn(name.to_string()))?,
        ),
        None => recordset.detect_key(),
    };
    // Column names become XML attribute NAMES in the ADO schema (the
    // witness names each AttributeType by its `ColumnNameID`), so a
    // header a valid XML name cannot carry — a space, a colon, a
    // leading digit — cannot be cached. Refused, not mangled: a
    // renamed attribute would break the name↔column correspondence
    // the cache is built on. Two spellings that ARE valid names still
    // cannot serve: `c0` collides with the synthetic RowID attribute,
    // and `xmlns` on a `z:row` is a namespace declaration, not a data
    // attribute.
    for column in &recordset.columns {
        if !is_xml_name(&column.name) {
            return Err(DataError::ColumnNameNotXmlName(column.name.clone()));
        }
        if column.name == ROWID_ATTR || column.name == "xmlns" {
            return Err(DataError::ReservedColumnName(column.name.clone()));
        }
    }
    Ok(AuthoredRecordset {
        recordsets_xml: container_xml(recordset, key, time_refreshed)?,
        cache_xml: cache_xml(recordset)?,
    })
}

/// The UTC wall clock as `TimeRefreshed` text — ISO 8601, seconds
/// precision, no timezone suffix, the shape the witness carried
/// (`2026-12-05T11:39:43`). Authoring itself takes the timestamp as
/// a parameter so tests pin it; this is the one clock edge.
pub fn timestamp_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (date, time) = split_utc(secs);
    format!("{date}T{time}")
}

/// Epoch seconds as `(YYYY-MM-DD, HH:MM:SS)`.
fn split_utc(secs: i64) -> (String, String) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    (
        format!("{y:04}-{m:02}-{d:02}"),
        format!("{:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60),
    )
}

/// Days since the Unix epoch as a civil (year, month, day) date —
/// Howard Hinnant's `civil_from_days`, the standard days→date
/// identity (proleptic Gregorian; the era arithmetic keeps every
/// step in range for any realistic timestamp).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The container part — `DataRecordSets` with one `DataRecordSet`
/// (ID 1 of the single-recordset set W2.2 authors), attribute order
/// and child order as witnessed: `Rel`, `DataColumns`,
/// `PrimaryKey`.
fn container_xml(
    recordset: &Recordset,
    key: Option<usize>,
    time_refreshed: &str,
) -> Result<String, DataError> {
    container_xml_capped(recordset, key, time_refreshed, MAX_SOURCE_BYTES as usize)
}

/// [`container_xml`] with an explicit cap — the unit tests cross a
/// tiny one instead of materializing 256 MiB.
fn container_xml_capped(
    recordset: &Recordset,
    key: Option<usize>,
    time_refreshed: &str,
    cap: usize,
) -> Result<String, DataError> {
    let where_of = |what: &str| format!("{what} of the recordset {0:?}", recordset.name);
    let mut out = String::new();
    // The recordset name and timestamp are escaped against the cap
    // from a zero base — the leading literals are bounded markup.
    let name = esc_attr_capped(&recordset.name, &where_of("Name"), out.len(), cap)?;
    let time = esc_attr_capped(time_refreshed, &where_of("TimeRefreshed"), out.len(), cap)?;
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n");
    out.push_str("<DataRecordSets NextID=\"2\" ActiveRecordsetID=\"1\" DataWindowOrder=\"1;\" ");
    out.push_str(&format!(
        "xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\" xml:space=\"preserve\">"
    ));
    // No ConnectionID (W3.3 authors connections.xml), no Checksum
    // (algorithm unknown — see `author`).
    out.push_str(&format!(
        "<DataRecordSet ID=\"1\" TimeRefreshed=\"{time}\" Name=\"{name}\" NextRowID=\"{}\">",
        recordset.rows.len() + 1
    ));
    out.push_str("<Rel r:id=\"rId1\"/>");
    // SortColumn rides the key when one resolved; the witness always
    // carried one (the author's last window sort).
    match key {
        Some(i) => out.push_str(&format!(
            "<DataColumns SortColumn=\"{}\">",
            esc_attr_capped(
                &recordset.columns[i].name,
                &where_of("SortColumn"),
                out.len(),
                cap,
            )?
        )),
        None => out.push_str("<DataColumns>"),
    }
    for (i, column) in recordset.columns.iter().enumerate() {
        // Same budget as the cache: the container spells every
        // column name three times (ColumnNameID, Name, Label) — the
        // per-column loop is the container's amplification point.
        check_payload_budget(out.len(), cap)?;
        // Attribute order as witnessed: ColumnNameID, Name, Label,
        // LangID, DataType (numeric only), Currency, DisplayWidth,
        // DisplayOrder.
        let id = esc_attr_capped(&column.name, &where_of("a ColumnNameID"), out.len(), cap)?;
        out.push_str(&format!(
            "<DataColumn ColumnNameID=\"{id}\" Name=\"_VisDM_{id}\" Label=\"{id}\" LangID=\"en-US\""
        ));
        if let Some(ty) = column.ty.data_column_attr() {
            out.push_str(&format!(" DataType=\"{ty}\""));
        }
        out.push_str(&format!(
            " Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"{i}\"/>"
        ));
    }
    out.push_str("</DataColumns>");
    if let Some(i) = key {
        // No RowKeyValue children yet: the witness lists them for
        // PLACED rows only, and W2.4's link command mints them.
        out.push_str(&format!(
            "<PrimaryKey ColumnNameID=\"{}\"/>",
            esc_attr_capped(
                &recordset.columns[i].name,
                &where_of("a PrimaryKey"),
                out.len(),
                cap,
            )?
        ));
    }
    out.push_str("</DataRecordSet></DataRecordSets>");
    // The closing tags ride past the last loop check — one final
    // budget gate so nothing lands unmeasured (the cache path's own
    // closing gate is this one's twin).
    check_payload_budget(out.len(), cap)?;
    Ok(out)
}

/// The ADO snapshot cache — `<xml>` root (no declaration, as
/// witnessed), the `s:Schema` block naming each column by its source
/// name with the synthetic `c0` RowID leading, then `rs:data` with
/// EVERY row cached (placed or not — the snapshot contract).
fn cache_xml(recordset: &Recordset) -> Result<String, DataError> {
    cache_xml_capped(recordset, MAX_SOURCE_BYTES as usize)
}

/// The generated-payload budget: one authored part may not exceed
/// the byte cap ([`MAX_SOURCE_BYTES`] from the callers). The cache
/// REPEATS every column name once per non-empty row — a small
/// source with wide headers amplifies (`name=` × rows), and the
/// refusal lands at the budget, not in an allocation the machine
/// cannot serve.
fn check_payload_budget(len: usize, cap: usize) -> Result<(), DataError> {
    if len > cap {
        return Err(DataError::AuthoredTooLarge {
            bytes: len,
            limit: cap,
        });
    }
    Ok(())
}

/// [`cache_xml`] with an explicit cap — the unit tests cross a tiny
/// one instead of materializing 256 MiB.
fn cache_xml_capped(recordset: &Recordset, cap: usize) -> Result<String, DataError> {
    let where_of = |what: &str| format!("{what} of the recordset {0:?}", recordset.name);
    let mut out = String::new();
    out.push_str("<xml ");
    out.push_str(&format!("xmlns:s=\"{NS_ADO_SCHEMA}\" "));
    out.push_str(&format!("xmlns:dt=\"{NS_ADO_DATATYPES}\" "));
    out.push_str(&format!("xmlns:rs=\"{NS_ADO_ROWSET}\" "));
    out.push_str(&format!("xmlns:z=\"{NS_ADO_ROWSET_DATA}\">\n"));
    out.push_str("\t<s:Schema id=\"RowsetSchema\">\n");
    out.push_str("\t\t<s:ElementType name=\"row\" content=\"eltOnly\" rs:updatable=\"true\">\n");
    // The RowID attribute, exactly as witnessed.
    out.push_str("\t\t\t<s:AttributeType name=\"c0\" rs:name=\"_Visio_RowID_\" ");
    out.push_str("rs:number=\"1\" rs:nullable=\"true\" rs:maydefer=\"true\" rs:write=\"true\">\n");
    out.push_str("\t\t\t\t<s:datatype dt:type=\"int\" dt:maxLength=\"4\" ");
    out.push_str("rs:precision=\"0\" rs:fixedlength=\"true\"/>\n");
    out.push_str("\t\t\t</s:AttributeType>\n");
    for (i, column) in recordset.columns.iter().enumerate() {
        check_payload_budget(out.len(), cap)?;
        let name = esc_attr_capped(
            &column.name,
            &where_of("an ADO AttributeType name"),
            out.len(),
            cap,
        )?;
        out.push_str(&format!(
            "\t\t\t<s:AttributeType name=\"{name}\" rs:number=\"{}\" ",
            i + 2
        ));
        out.push_str("rs:nullable=\"true\" rs:maydefer=\"true\" rs:write=\"true\">\n");
        // Numeric columns cache as `float` (fixed length 8); string
        // columns as `string` with the witnessed `maxLength="255"` —
        // widened to the column's longest cached value when it runs
        // past it, so the schema block never declares a bound the
        // rows below it break (values past 255 are legal at the caps;
        // the bound is ours to keep true, not the witness's to break
        // on).
        let datatype = match column.ty {
            ColumnType::Number => {
                "dt:type=\"float\" dt:maxLength=\"8\" rs:precision=\"0\" rs:fixedlength=\"true\""
                    .to_string()
            }
            ColumnType::String => format!(
                "dt:type=\"string\" dt:maxLength=\"{}\" rs:precision=\"0\"",
                string_max_length(recordset, i)
            ),
        };
        out.push_str(&format!("\t\t\t\t<s:datatype {datatype}/>\n"));
        out.push_str("\t\t\t</s:AttributeType>\n");
    }
    out.push_str("\t\t\t<s:extends type=\"rs:rowbase\"/>\n");
    out.push_str("\t\t</s:ElementType>\n");
    out.push_str("\t</s:Schema>\n");
    out.push_str("\t<rs:data>\n");
    for (r, row) in recordset.rows.iter().enumerate() {
        // The per-row budget check: the loop is where a wide header
        // amplifies — once per non-empty row.
        check_payload_budget(out.len(), cap)?;
        out.push_str(&format!("\t\t<z:row {ROWID_ATTR}=\"{}\"", r + 1));
        for (i, cell) in row.iter().enumerate() {
            // An absent cell omits its attribute — the ADO null. The
            // rendered value is the snapshot text (`100`, not
            // `100.0` — the witnessed integral render).
            if cell.is_empty() {
                continue;
            }
            let raw = cell.render();
            let value = esc_attr_capped(&raw, &where_of("a cached value"), out.len(), cap)?;
            let name = esc_attr_capped(
                &recordset.columns[i].name,
                &where_of("a column name"),
                out.len(),
                cap,
            )?;
            out.push_str(&format!(" {name}=\"{value}\""));
        }
        out.push_str("/>\n");
    }
    out.push_str("\t</rs:data>\n");
    out.push_str("</xml>\n");
    // The closing tags ride past the last loop check — one final
    // budget gate so nothing lands unmeasured.
    check_payload_budget(out.len(), cap)?;
    Ok(out)
}

/// The escape one character takes in an attribute VALUE — the one
/// table the measure ([`fits_escaped`]) and the writer
/// ([`esc_attr`]) both walk; the two drifting apart would be a
/// correctness bug (the measure admits what the writer must fit).
fn attr_escape(c: char) -> Option<&'static str> {
    Some(match c {
        '&' => "&amp;",
        '<' => "&lt;",
        '>' => "&gt;",
        '"' => "&quot;",
        '\t' => "&#9;",
        '\n' => "&#10;",
        '\r' => "&#13;",
        _ => return None,
    })
}

/// A character XML 1.0 refuses in any position: the C0 controls
/// (save tab/CR/LF, which escape instead) and the two noncharacters
/// FFFE/FFFF — both ordinary Rust string contents.
fn xml_illegal(c: char) -> bool {
    (c as u32) < 0x20 || matches!(c as u32, 0xFFFE | 0xFFFF)
}

/// The bytes `esc_attr` will produce for `s` starting from `base`,
/// counted WITHOUT building them, gated against `cap` as it counts:
/// the expansion of one huge value is refused before it is
/// allocated (a source-legal 60 MiB field of `&` escapes to five
/// times itself — no loop boundary sees that until the memory is
/// gone).
fn fits_escaped(s: &str, base: usize, cap: usize, where_: &str) -> Result<usize, DataError> {
    let mut len = base;
    for c in s.chars() {
        match attr_escape(c) {
            Some(e) => len += e.len(),
            None if xml_illegal(c) => {
                return Err(DataError::XmlIllegalChar {
                    where_: where_.to_string(),
                    byte: c as u32,
                })
            }
            None => len += c.len_utf8(),
        }
        check_payload_budget(len, cap)?;
    }
    Ok(len)
}

/// One attribute VALUE as XML: the five entity escapes plus numeric
/// character references for tab/newline/carriage-return — literal
/// whitespace would be normalized to spaces by any conformant
/// reader of the attribute, losing the cell's exact text. A
/// character XML 1.0 cannot carry at all is refused. The caller
/// measures first ([`fits_escaped`]) when the value rides a budget.
fn esc_attr(s: &str, where_: &str) -> Result<String, DataError> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match attr_escape(c) {
            Some(e) => out.push_str(e),
            None if xml_illegal(c) => {
                return Err(DataError::XmlIllegalChar {
                    where_: where_.to_string(),
                    byte: c as u32,
                })
            }
            None => out.push(c),
        }
    }
    Ok(out)
}

/// Measure, then escape: the budget runs on the PROSPECTIVE length
/// so the expanded text is never allocated past the cap.
fn esc_attr_capped(s: &str, where_: &str, base: usize, cap: usize) -> Result<String, DataError> {
    fits_escaped(s, base, cap, where_)?;
    esc_attr(s, where_)
}

/// The `dt:maxLength` a string column's cache declares: the witnessed
/// 255, or the column's longest cached value when longer — the
/// schema block must not promise less than the rows store.
fn string_max_length(recordset: &Recordset, i: usize) -> usize {
    recordset
        .rows
        .iter()
        .map(|row| row[i].render().encode_utf16().count())
        .max()
        .unwrap_or(0)
        .max(255)
}

/// Whether a source column name can serve as an XML attribute NAME
/// (an unprefixed one — an NCName), by the XML 1.0 character
/// PRODUCTION: the first character from `NameStartChar` (minus `:`,
/// which a prefix carries), every later one from `NameChar`. The
/// exact ranges matter — `char::is_alphabetic` admits characters
/// XML excludes (U+00B5 MICRO SIGN names nothing), and a `z:row`
/// attribute must be a name the ADO reader can parse.
fn is_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if is_name_start_char(c)) && chars.all(is_name_char)
}

/// XML 1.0 `NameStartChar` without the `:` alternative (NCName).
fn is_name_start_char(c: char) -> bool {
    matches!(c as u32,
        0x41..=0x5A       // A-Z
        | 0x5F            // _
        | 0x61..=0x7A     // a-z
        | 0xC0..=0xD6
        | 0xD8..=0xF6
        | 0xF8..=0x2FF
        | 0x370..=0x37D
        | 0x37F..=0x1FFF
        | 0x200C..=0x200D
        | 0x2070..=0x218F
        | 0x2C00..=0x2FEF
        | 0x3001..=0xD7FF
        | 0xF900..=0xFDCF
        | 0xFDF0..=0xFFFD
        | 0x10000..=0xEFFFF)
}

/// XML 1.0 `NameChar` beyond `NameStartChar`.
fn is_name_char(c: char) -> bool {
    is_name_start_char(c)
        || matches!(c as u32,
            0x2D            // -
            | 0x2E          // .
            | 0x30..=0x39   // 0-9
            | 0xB7
            | 0x300..=0x36F
            | 0x203F..=0x2040)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Recordset, Value};

    fn row(cells: &[&str]) -> crate::model::Row {
        cells.iter().map(|c| Value::from_raw_field(c)).collect()
    }

    const TIME: &str = "2026-12-05T11:39:43";

    #[test]
    fn author_writes_the_pinned_container_schema() {
        let rs = Recordset::build(
            "t".into(),
            vec!["Step_ID".into(), "Name".into()],
            vec![row(&["100", "a"]), row(&["200", "b"])],
        )
        .unwrap();
        let authored = author(&rs, Some("Step_ID"), TIME).unwrap();
        assert_eq!(
            authored.recordsets_xml,
            "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n\
             <DataRecordSets NextID=\"2\" ActiveRecordsetID=\"1\" DataWindowOrder=\"1;\" \
             xmlns=\"http://schemas.microsoft.com/office/visio/2012/main\" \
             xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
             xml:space=\"preserve\">\
             <DataRecordSet ID=\"1\" TimeRefreshed=\"2026-12-05T11:39:43\" Name=\"t\" NextRowID=\"3\">\
             <Rel r:id=\"rId1\"/>\
             <DataColumns SortColumn=\"Step_ID\">\
             <DataColumn ColumnNameID=\"Step_ID\" Name=\"_VisDM_Step_ID\" Label=\"Step_ID\" \
             LangID=\"en-US\" DataType=\"2\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"0\"/>\
             <DataColumn ColumnNameID=\"Name\" Name=\"_VisDM_Name\" Label=\"Name\" \
             LangID=\"en-US\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"1\"/>\
             </DataColumns>\
             <PrimaryKey ColumnNameID=\"Step_ID\"/>\
             </DataRecordSet></DataRecordSets>"
        );
    }

    #[test]
    fn author_writes_the_pinned_cache_schema() {
        let rs = Recordset::build(
            "t".into(),
            vec!["Step_ID".into(), "Name".into()],
            vec![row(&["100", "a"]), row(&["2.5", "b"])],
        )
        .unwrap();
        let authored = author(&rs, None, TIME).unwrap();
        assert_eq!(
            authored.cache_xml,
            "<xml xmlns:s=\"uuid:BDC6E3F0-6DA3-11d1-A2A3-00AA00C14882\" \
             xmlns:dt=\"uuid:C2F41010-65B3-11d1-A29F-00AA00C14882\" \
             xmlns:rs=\"urn:schemas-microsoft-com:rowset\" xmlns:z=\"#RowsetSchema\">\n\
             \t<s:Schema id=\"RowsetSchema\">\n\
             \t\t<s:ElementType name=\"row\" content=\"eltOnly\" rs:updatable=\"true\">\n\
             \t\t\t<s:AttributeType name=\"c0\" rs:name=\"_Visio_RowID_\" rs:number=\"1\" \
             rs:nullable=\"true\" rs:maydefer=\"true\" rs:write=\"true\">\n\
             \t\t\t\t<s:datatype dt:type=\"int\" dt:maxLength=\"4\" rs:precision=\"0\" \
             rs:fixedlength=\"true\"/>\n\
             \t\t\t</s:AttributeType>\n\
             \t\t\t<s:AttributeType name=\"Step_ID\" rs:number=\"2\" rs:nullable=\"true\" \
             rs:maydefer=\"true\" rs:write=\"true\">\n\
             \t\t\t\t<s:datatype dt:type=\"float\" dt:maxLength=\"8\" rs:precision=\"0\" \
             rs:fixedlength=\"true\"/>\n\
             \t\t\t</s:AttributeType>\n\
             \t\t\t<s:AttributeType name=\"Name\" rs:number=\"3\" rs:nullable=\"true\" \
             rs:maydefer=\"true\" rs:write=\"true\">\n\
             \t\t\t\t<s:datatype dt:type=\"string\" dt:maxLength=\"255\" rs:precision=\"0\"/>\n\
             \t\t\t</s:AttributeType>\n\
             \t\t\t<s:extends type=\"rs:rowbase\"/>\n\
             \t\t</s:ElementType>\n\
             \t</s:Schema>\n\
             \t<rs:data>\n\
             \t\t<z:row c0=\"1\" Step_ID=\"100\" Name=\"a\"/>\n\
             \t\t<z:row c0=\"2\" Step_ID=\"2.5\" Name=\"b\"/>\n\
             \t</rs:data>\n\
             </xml>\n"
        );
    }

    #[test]
    fn explicit_key_overrides_the_suggestion_and_unknown_keys_error() {
        let rs = Recordset::build(
            "t".into(),
            vec!["id".into(), "v".into()],
            vec![row(&["1", "a"]), row(&["2", "b"])],
        )
        .unwrap();
        // detect_key would pick `id`; the author chose `v`.
        assert!(author(&rs, Some("v"), TIME)
            .unwrap()
            .recordsets_xml
            .contains("<PrimaryKey ColumnNameID=\"v\"/>"));
        assert!(author(&rs, Some("nope"), TIME).is_err());
    }

    #[test]
    fn no_keyable_column_omits_primary_key_and_sort_column() {
        let rs = Recordset::build(
            "t".into(),
            vec!["dup".into()],
            vec![row(&["a"]), row(&["a"])],
        )
        .unwrap();
        let xml = author(&rs, None, TIME).unwrap().recordsets_xml;
        assert!(!xml.contains("PrimaryKey"));
        assert!(xml.contains("<DataColumns>"));
    }

    #[test]
    fn empty_cells_omit_their_cache_attribute() {
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into(), "b".into()],
            vec![row(&["x", ""]), row(&["", "y"])],
        )
        .unwrap();
        let cache = author(&rs, None, TIME).unwrap().cache_xml;
        assert!(cache.contains("<z:row c0=\"1\" a=\"x\"/>\n"));
        assert!(cache.contains("<z:row c0=\"2\" b=\"y\"/>\n"));
    }

    #[test]
    fn values_escape_entities_and_whitespace_survives_normalization() {
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into()],
            vec![vec![Value::String("a<b>&\"c\"\td".into())]],
        )
        .unwrap();
        let cache = author(&rs, None, TIME).unwrap().cache_xml;
        // Tab as a numeric reference: a literal one would be
        // normalized to a space by the reader.
        assert!(cache.contains(" a=\"a&lt;b&gt;&amp;&quot;c&quot;&#9;d\""));
    }

    #[test]
    fn illegal_control_characters_are_refused() {
        // C0 controls and the two noncharacters XML 1.0 forbids —
        // both are ordinary Rust string contents.
        for bad in ["x\u{1}y", "a\u{FFFE}b", "a\u{FFFF}b"] {
            let rs = Recordset {
                name: "t".into(),
                columns: vec![crate::model::Column {
                    name: "a".into(),
                    ty: ColumnType::String,
                }],
                rows: vec![vec![Value::String(bad.into())]],
            };
            assert!(
                matches!(
                    author(&rs, None, TIME),
                    Err(DataError::XmlIllegalChar { .. })
                ),
                "{bad:?} must be refused"
            );
        }
    }

    #[test]
    fn column_names_an_xml_name_cannot_spell_are_refused() {
        // "µg" matters specifically: U+00B5 is `is_alphabetic` to
        // Rust and NOT an XML NameStartChar — the production's
        // ranges, not Rust's classification, decide.
        for bad in ["Step ID", "1st", "a:b", "-x", "µg"] {
            let names = vec![bad.to_string(), "ok".into()];
            let rs = Recordset::build("t".into(), names, vec![]).unwrap();
            assert!(
                matches!(
                    author(&rs, None, TIME),
                    Err(DataError::ColumnNameNotXmlName(_))
                ),
                "{bad:?} must be refused"
            );
        }
        // An empty name is refused one layer earlier, by the model.
        assert!(matches!(
            Recordset::build("t".into(), vec![String::new()], vec![]),
            Err(DataError::EmptyColumn(0))
        ));
        // The RowID synth name collides in the ADO schema block, and
        // `xmlns` on a z:row is a namespace declaration, not a data
        // attribute.
        for reserved in ["c0", "xmlns"] {
            let rs = Recordset::build("t".into(), vec![reserved.to_string()], vec![]).unwrap();
            assert!(
                matches!(
                    author(&rs, None, TIME),
                    Err(DataError::ReservedColumnName(_))
                ),
                "{reserved:?} must be refused"
            );
        }
        // Dots, dashes, underscores, digits past the first, and
        // non-ASCII NameStartChars are fine.
        let rs = Recordset::build("t".into(), vec!["a.b-c_d".into(), "é".into()], vec![]).unwrap();
        assert!(author(&rs, None, TIME).is_ok());
    }

    #[test]
    fn payload_amplification_trips_the_budget() {
        // A wide header repeated per row: a ~1 KiB source is on its
        // way to a multi-KiB cache under a cap of 1 KiB — the
        // refusal lands at the budget, not in a giant allocation.
        // Built directly (not through a reader): the point is the
        // GENERATED size, which no source-byte budget sees.
        let wide = "k".repeat(400);
        let rs = Recordset::build(
            "t".into(),
            vec![wide.clone()],
            vec![
                vec![Value::String("v".into())],
                vec![Value::String("v".into())],
                vec![Value::String("v".into())],
            ],
        )
        .unwrap();
        assert!(matches!(
            cache_xml_capped(&rs, 1024),
            Err(DataError::AuthoredTooLarge { .. })
        ));
        // The real cap leaves ordinary recordsets alone (the corpus
        // gate authors it whole).
        assert!(cache_xml(&rs).is_ok());
    }

    #[test]
    fn measure_and_writer_walk_one_table() {
        // The counting measure and the escaping writer must agree
        // exactly — drift would admit payloads the writer cannot
        // fit under the cap.
        let adversarial = "a<b>&'\"c\u{9}\u{a}\u{d}\u{2603}g\u{7f}";
        assert_eq!(
            fits_escaped(adversarial, 0, usize::MAX, "t").unwrap(),
            esc_attr(adversarial, "t").unwrap().len()
        );
    }

    #[test]
    fn expansion_trips_the_budget_before_the_allocation() {
        // A field of ampersands quintuples when escaped — the
        // measure refuses it under a cap the RAW source fits
        // through easily.
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into()],
            vec![vec![Value::String("&".repeat(400))]],
        )
        .unwrap();
        assert!(matches!(
            cache_xml_capped(&rs, 1024),
            Err(DataError::AuthoredTooLarge { .. })
        ));
        // The container's column-name path measures the same way.
        let rs = Recordset {
            name: "t".into(),
            columns: vec![crate::model::Column {
                name: "&".repeat(400),
                ty: ColumnType::String,
            }],
            rows: vec![],
        };
        assert!(matches!(
            container_xml_capped(&rs, None, TIME, 1024),
            Err(DataError::AuthoredTooLarge { .. })
        ));
    }

    #[test]
    fn container_final_append_is_budget_checked() {
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into(), "b".into()],
            vec![row(&["1", "x"])],
        )
        .unwrap();
        // The full container authors cleanly; its exact length lets a
        // cap one byte SHORT trip ONLY the final gate — every loop
        // check ran at a length at least the last DataColumn entry
        // plus the closing tags below the total.
        let full = container_xml(&rs, rs.detect_key(), TIME).unwrap().len();
        assert!(matches!(
            container_xml_capped(&rs, rs.detect_key(), TIME, full - 1),
            Err(DataError::AuthoredTooLarge { .. })
        ));
        // And one byte ABOVE the total still authors.
        assert!(container_xml_capped(&rs, rs.detect_key(), TIME, full).is_ok());
    }

    #[test]
    fn string_max_length_never_understates_the_cached_values() {
        // A 300-character value: the schema block must widen past
        // the witnessed 255 or it would promise less than the rows
        // store. Length in UTF-16 code units — the ADO-era unit.
        let long = "x".repeat(300);
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into()],
            vec![vec![Value::String(long)]],
        )
        .unwrap();
        let cache = author(&rs, None, TIME).unwrap().cache_xml;
        assert!(cache.contains("dt:type=\"string\" dt:maxLength=\"300\""));
        // Short columns keep the witnessed 255 (the corpus gate
        // asserts it byte-exactly elsewhere).
        let rs = Recordset::build(
            "t".into(),
            vec!["a".into()],
            vec![vec![Value::String("short".into())]],
        )
        .unwrap();
        let cache = author(&rs, None, TIME).unwrap().cache_xml;
        assert!(cache.contains("dt:type=\"string\" dt:maxLength=\"255\""));
    }

    #[test]
    fn utc_timestamps_carry_the_witnessed_shape() {
        // 2026-12-05 is epoch day 20792 (56 years + 14 leap days to
        // 2026-01-01 = day 20454, plus 334 days of Jan–Nov); the
        // civil identities below pin the era arithmetic so this
        // fixture date cannot silently drift.
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_454), (2026, 1, 1));
        assert_eq!(civil_from_days(20_574), (2026, 5, 1));
        assert_eq!(civil_from_days(20_614), (2026, 6, 10));
        // Leap years: 2024-02-29 and the day after.
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(19_783), (2024, 3, 1));
        // The witnessed timestamp shape: the corpus's own
        // TimeRefreshed value, recovered from its epoch seconds.
        let (date, time) = split_utc(20_792 * 86_400 + 11 * 3600 + 39 * 60 + 43);
        assert_eq!(date, "2026-12-05");
        assert_eq!(time, "11:39:43");
        // The public edge prints the same shape.
        let now = timestamp_now();
        assert_eq!(now.len(), 19, "YYYY-MM-DDTHH:MM:SS");
        assert_eq!(&now[10..11], "T");
        assert!(now.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_digit()
                || (i == 10 && b == b'T')
                || ((i == 4 || i == 7) && b == b'-')
                || ((i == 13 || i == 16) && b == b':')
        }));
    }
}
