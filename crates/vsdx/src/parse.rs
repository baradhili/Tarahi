//! XML part parsing into the model.
//!
//! Uses an owned-event dispatcher: each `read_event_into` result is converted
//! to owned data immediately so sub-parsers can share the `Reader` without
//! fighting the event's buffer borrow.
//!
//! v0.2: parsing is lossless by construction — element order, every
//! attribute list, raw `<Text>`/`<Icon>` markup, and unknown document-level
//! elements are retained so the document can be written back unchanged.

use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::model::{
    AdoCache, Attrs, CacheAttributeType, CacheRow, Cell, DataColumn, DataColumns, DataParts,
    DataRecordSet, DocItem, Document, IndexChild, Issue, IssueTarget, Issues, Master, Page,
    PrimaryKey, RawEl, RecordsetRel, RefreshConflict, Row, RowKeyValue, RowMap, Rule, RuleInfo,
    RuleSet, RuleSetFlags, RuleSets, Section, Shape, ShapeFlow, Sheet, SheetChild, StyleSheet,
    Validation, ValidationProperties,
};
use crate::opc::{unescape, Package};

/// Parse a VSDX-family package into a [`Document`].
///
/// The source [`Package`] is retained on the document so the write path can
/// re-emit unmodeled parts byte-for-byte.
pub fn parse(path: &Path) -> Result<Document> {
    // #279: Visio itself creates ZERO-LENGTH stencil placeholders — My
    // Shapes' `Favorites.vssx` ships 0 bytes until the user favorites
    // a master (two independent witnesses in the sample tree, one
    // dated to the 2016 install) — and opens them as EMPTY stencils.
    // An empty file on disk is treated as CREATING A NEW DOCUMENT
    // (owner ruling): the placeholder parses as the canonical minimal
    // document — [`Document::default()` serialized through the
    // fresh-write path and parsed back — so every downstream surface
    // (round-trip verify, model equality, later saves) sees exactly
    // what a brand-new document looks like, and the zip EOCD error it
    // used to raise (which read like archive damage) is gone.
    if std::fs::metadata(path).is_ok_and(|m| m.len() == 0) {
        return parse_bytes(&fresh_empty_package()?);
    }
    let pkg = Package::open(path).context("opening OPC package")?;
    parse_package(pkg)
}

/// Parse a package held in memory (embedded templates).
pub fn parse_bytes(bytes: &[u8]) -> Result<Document> {
    // #279 (see [`parse`]): a 0-length buffer is the empty
    // placeholder too. Callers that must NOT accept it (the built-in
    // extraction's self-heal falls back to embedded bytes for partial
    // files) check the length before calling.
    if bytes.is_empty() {
        return parse_bytes(&fresh_empty_package()?);
    }
    let pkg = Package::from_reader(std::io::Cursor::new(bytes)).context("opening OPC package")?;
    parse_package(pkg)
}

/// The canonical empty document's package (#279): exactly what the
/// writer produces for `Document::default()` — deterministic (fixed
/// zip timestamps), so a 0-byte placeholder re-parses to a model that
/// equals its own round-trip.
fn fresh_empty_package() -> Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    crate::write::save_with(&Document::default(), &mut buf)
        .context("serializing the canonical empty document")?;
    Ok(buf.into_inner())
}

fn parse_package(pkg: Package) -> Result<Document> {
    let mut doc = Document::default();

    // Part names recorded for the writer resolve to the archive's
    // STORED spelling (round 7 on #361): a rel targeting `PAGE1.xml`
    // opens the stored `page1.xml`, and a later save replaces that
    // entry instead of adding a case-variant twin the package's own
    // validator would flag.
    let doc_part = find_main_part(&pkg).context("locating main document part")?;
    let doc_part = pkg
        .resolve_part(&doc_part)
        .map(str::to_owned)
        .unwrap_or(doc_part);
    let doc_xml = pkg
        .part(&doc_part)
        .with_context(|| format!("reading {doc_part}"))?
        .to_vec();
    parse_document_xml(&String::from_utf8_lossy(&doc_xml), &mut doc)?;
    doc.doc_part = doc_part.clone();
    // The package kind rides the model (#111 review): the main part's
    // content type decides template vs drawing vs stencil, and a save
    // must write the same type back.
    doc.main_content_type = pkg.content_type_of(&doc_part);

    // Masters index → master parts (optional; a drawing may have none).
    if let Some(mp) = pkg.rel_target(&doc_part, "masters") {
        let mp = pkg.resolve_part(&mp).map(str::to_owned).unwrap_or(mp);
        if let Some(raw) = pkg.part(&mp) {
            let xml = String::from_utf8_lossy(raw).into_owned();
            // INTERNAL relationships only resolve parts (round 9):
            // an external entry's target is a URL, not a part name.
            let rels: Vec<_> = pkg
                .relationships(&mp)
                .into_iter()
                .filter(|(_, _, _, external)| !external)
                .collect();
            let (root_attrs, entries) = parse_index_entries(&xml, "Master")?;
            doc.masters_attrs = root_attrs;
            doc.masters_part = Some(mp.clone());
            for entry in entries {
                let part_name = index_rid(&entry.attrs, &entry.children)
                    .and_then(|rid| {
                        rels.iter()
                            .find(|(r, _, _, _)| *r == rid)
                            .map(|(_, _, t, _)| t.clone())
                    })
                    // The recorded name is the STORED spelling; a
                    // target whose PART is missing keeps the rel's
                    // own path (round 8) — the writer's
                    // reconciliation recovers the page there, and an
                    // empty name used to lose it.
                    .map(|t| pkg.resolve_part(&t).map(str::to_owned).unwrap_or(t))
                    .unwrap_or_default();
                let (contents_attrs, contents_sheet, shapes, contents_raw) =
                    match pkg.part(&part_name) {
                        Some(raw) => {
                            let mxml = String::from_utf8_lossy(raw).into_owned();
                            parse_contents(&mxml)?
                        }
                        None => Default::default(),
                    };
                doc.masters.push(Master {
                    id: attr_i64(&entry.attrs, "ID").unwrap_or(0),
                    name_u: attr(&entry.attrs, "NameU").map(str::to_owned),
                    attrs: entry.attrs,
                    children: entry.children,
                    shapes,
                    contents_sheet,
                    contents_attrs,
                    contents_raw,
                    part: part_name,
                });
            }
        }
    }

    // Pages index → page parts. The page sheet lives inline in the index;
    // the page part carries the shape tree.
    let pages_part = pkg
        .rel_target(&doc_part, "pages")
        .context("package has no pages relationship")?;
    let pages_part = pkg
        .resolve_part(&pages_part)
        .map(str::to_owned)
        .unwrap_or(pages_part);
    let xml = pkg
        .part(&pages_part)
        .context("reading pages index")?
        .to_vec();
    let xml = String::from_utf8_lossy(&xml).into_owned();
    // INTERNAL relationships only resolve contents (round 10): an
    // external rel whose target text happens to name an archive part
    // must not load that part as the page's contents.
    let rels: Vec<_> = pkg
        .relationships(&pages_part)
        .into_iter()
        .filter(|(_, _, _, external)| !external)
        .collect();
    let (root_attrs, entries) = parse_index_entries(&xml, "Page")?;
    doc.pages_attrs = root_attrs;
    doc.pages_part = pages_part.clone();
    for entry in entries {
        // Stencil pages have no page part at all (empty `<Page>` with an
        // inline sheet); keep them with an empty shape tree. A page
        // whose rId names no relationship (#434) is a broken index —
        // say so instead of silently opening an empty page.
        let part_name = match index_rid(&entry.attrs, &entry.children) {
            None => String::new(),
            Some(rid) => match rels.iter().find(|(r, _, _, _)| *r == rid) {
                Some((_, _, t, _)) => t.clone(),
                None => {
                    let name = attr(&entry.attrs, "NameU")
                        .or_else(|| attr(&entry.attrs, "Name"))
                        .unwrap_or("Page");
                    let rels_part = match pages_part.rsplit_once('/') {
                        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
                        None => format!("_rels/{pages_part}.rels"),
                    };
                    eprintln!(
                        "vsdx::parse: page {name:?} references relationship {rid:?}, which {rels_part} does not define — the page opens empty"
                    );
                    String::new()
                }
            },
        };
        // The recorded name is the STORED spelling; a target
        // whose PART is missing keeps the rel's own path (round
        // 8) — the writer's reconciliation recovers the page
        // there, and an empty name used to lose it.
        let part_name = pkg
            .resolve_part(&part_name)
            .map(str::to_owned)
            .unwrap_or(part_name);
        let (contents_attrs, _part_sheet, shapes, contents_raw) = match pkg.part(&part_name) {
            Some(raw) => {
                let pxml = String::from_utf8_lossy(raw).into_owned();
                parse_contents(&pxml)?
            }
            None => Default::default(),
        };
        doc.pages.push(Page {
            id: attr_i64(&entry.attrs, "ID").unwrap_or(0),
            name: attr(&entry.attrs, "NameU")
                .or_else(|| attr(&entry.attrs, "Name"))
                .unwrap_or("Page")
                .to_owned(),
            attrs: entry.attrs,
            children: entry.children,
            shapes,
            contents_attrs,
            contents_raw,
            part: part_name,
        });
    }

    // Validation part (optional; #470): the rule sets, their rules, and
    // the issues persisted from the last validation. The document part's
    // `validation` relationship names it, as the masters relationship
    // names the masters index.
    if let Some(vp) = pkg.rel_target(&doc_part, "validation") {
        let vp = pkg.resolve_part(&vp).map(str::to_owned).unwrap_or(vp);
        if let Some(raw) = pkg.part(&vp) {
            // A part this reader cannot make sense of stays what it was
            // before the model gained validation — an unmodeled part,
            // copied verbatim on write — rather than refusing a document
            // that used to open. That includes one that is not UTF-8: it
            // is not decoded lossily, which would model replacement
            // characters and write them back in place of the source bytes.
            let parsed = std::str::from_utf8(raw)
                .map_err(anyhow::Error::from)
                .and_then(parse_validation_xml);
            match parsed {
                Ok(validation) => {
                    doc.validation = Some(Validation {
                        part: vp.clone(),
                        ..validation
                    });
                }
                Err(e) => eprintln!(
                    "vsdx::parse: validation part {vp} does not parse ({e:#}) — it opens unmodeled"
                ),
            }
        }
    }

    // Data-linking parts (optional; #32 W2.3): the document part's
    // `recordsets` relationship names the container, as the validation
    // relationship names the validation part; the container's OWN rels
    // part wires each recordset's `Rel` to its ADO snapshot cache. A
    // part this reader cannot make sense of stays what it was before
    // the model gained data linking — an unmodeled part, copied
    // verbatim on write. `connections.xml` is never modeled here: its
    // source definitions are W3.3's work.
    if let Some(dp) = pkg.rel_target(&doc_part, "recordsets") {
        let dp = pkg.resolve_part(&dp).map(str::to_owned).unwrap_or(dp);
        if let Some(raw) = pkg.part(&dp) {
            let parsed = std::str::from_utf8(raw)
                .map_err(anyhow::Error::from)
                .and_then(parse_data_recordsets_xml);
            match parsed {
                Ok(mut data) => {
                    data.part = dp.clone();
                    resolve_data_caches(&pkg, &dp, &mut data);
                    doc.data_parts = Some(data);
                }
                Err(e) => eprintln!(
                    "vsdx::parse: data recordsets part {dp} does not parse ({e:#}) — it opens unmodeled"
                ),
            }
        }
    }

    doc.package = Some(pkg);
    Ok(doc)
}

fn find_main_part(pkg: &Package) -> Option<String> {
    for (_, ty, target, external) in pkg.relationships("") {
        if external {
            continue; // an external target is not a package part (round 9)
        }
        if ty.ends_with("/document") || ty.ends_with("/officeDocument") {
            return Some(target);
        }
    }
    if pkg.part("visio/document.xml").is_some() {
        return Some("visio/document.xml".into());
    }
    pkg.main_part_by_content_type()
}

// ---------------------------------------------------------------------------
// Owned-event machinery
// ---------------------------------------------------------------------------

enum Ev {
    /// Start tag with name + attributes.
    Start(String, Attrs),
    /// Self-closing tag with name + attributes.
    Empty(String, Attrs),
    /// Character data (ignored by the structural parsers; raw text is
    /// captured by `read_raw_inner` instead).
    Text,
    /// End tag.
    End(String),
    Eof,
}

fn next(r: &mut quick_xml::Reader<&[u8]>) -> Result<Ev> {
    loop {
        let mut buf = Vec::new();
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => {
                return Ok(Ev::Start(e.name().as_ref().to_string(), attrs_of(&e)))
            }
            Ok(quick_xml::events::Event::Empty(e)) => {
                return Ok(Ev::Empty(e.name().as_ref().to_string(), attrs_of(&e)))
            }
            Ok(quick_xml::events::Event::Text(_))
            | Ok(quick_xml::events::Event::CData(_))
            | Ok(quick_xml::events::Event::GeneralRef(_)) => return Ok(Ev::Text),
            Ok(quick_xml::events::Event::End(e)) => {
                return Ok(Ev::End(e.name().as_ref().to_string()))
            }
            Ok(quick_xml::events::Event::Eof) => return Ok(Ev::Eof),
            // Text/CData (handled by raw capture), Decl, comments, PIs,
            // doctypes: transparent.
            Ok(_) => continue,
            Err(e) => bail!("XML error: {}", xml_err_text(&e)),
        }
    }
}

/// quick-xml 0.43 collapsed `Error`'s `Display` to bare category
/// strings — `IllFormed` prints "ill-formed XML" and never says WHICH
/// element broke (0.42 printed the inner
/// `IllFormedError::MissingEndTag`/`MismatchedEndTag` detail). The
/// repair diagnostics and the tests pinning them need the element
/// name: format the payloads the way 0.42's `Display` did (#629).
fn xml_err_text(e: &quick_xml::Error) -> String {
    match e {
        quick_xml::Error::Io(e) => format!("I/O error: {e}"),
        quick_xml::Error::Syntax(e) => format!("syntax error: {e}"),
        quick_xml::Error::IllFormed(e) => format!("ill-formed document: {e}"),
        quick_xml::Error::InvalidAttr(e) => format!("error while parsing attribute: {e}"),
        // Encoding/Escape/Namespace keep their own detail in 0.43.
        other => other.to_string(),
    }
}

fn attrs_of(e: &quick_xml::events::BytesStart<'_>) -> Attrs {
    e.attributes()
        .flatten()
        .map(|a| {
            (
                a.key.as_ref().to_string(),
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .unwrap_or_default()
                    .into_owned(),
            )
        })
        .collect()
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn attr_i64(attrs: &[(String, String)], key: &str) -> Option<i64> {
    attr(attrs, key).and_then(|v| v.parse().ok())
}

/// An `xsd:boolean` attribute in both spellings the schema accepts
/// (`1`/`0`, `true`/`false`), as [`Row::is_deleted`] reads `Del`.
/// `None` when absent or spelled some other way — the verbatim
/// attribute list still carries it.
fn attr_bool(attrs: &[(String, String)], key: &str) -> Option<bool> {
    match attr(attrs, key)?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

/// The relationship id from a `<Rel r:id='…'/>` index child.
fn rid_of(attrs: &Attrs) -> Option<String> {
    attrs
        .iter()
        .find(|(k, _)| k.len() > 2 && k.ends_with(":id"))
        .map(|(_, v)| v.clone())
}

fn entry_rid(children: &[IndexChild]) -> Option<String> {
    children.iter().find_map(|c| match c {
        IndexChild::Rel(a) => rid_of(a),
        _ => None,
    })
}

/// The relationship id of an index entry: the `r:id` attribute on the entry
/// itself, or its `<Rel>` child (real packages use both forms).
pub(crate) fn index_rid(attrs: &Attrs, children: &[IndexChild]) -> Option<String> {
    rid_of(attrs).or_else(|| entry_rid(children))
}

/// Read the inner XML of the element whose start tag was just consumed,
/// up to (but not including) its matching end tag, reconstructed from the
/// event stream. Text and attribute values keep their original escaped
/// bytes, so the result is canonically identical to the source (quoting and
/// attribute spacing are normalized by [`crate::write::canonical_form`]).
/// `buffer_position()` arithmetic is deliberately avoided: quick-xml's
/// reported offsets drift around indented markup.
fn read_raw_inner(r: &mut quick_xml::Reader<&[u8]>) -> Result<String> {
    use quick_xml::events::Event;
    let mut out = String::new();
    let mut depth = 0usize;
    loop {
        let mut buf = Vec::new();
        let ev = r
            .read_event_into(&mut buf)
            .map_err(|e| anyhow::anyhow!("XML error in raw element: {}", xml_err_text(&e)))?;
        match ev {
            Event::Start(e) => {
                push_reconstructed_open(&mut out, &e, false);
                depth += 1;
            }
            Event::End(e) => {
                if depth == 0 {
                    return Ok(out);
                }
                depth -= 1;
                out.push_str("</");
                out.push_str(e.name().as_ref());
                out.push('>');
            }
            Event::Empty(e) => push_reconstructed_open(&mut out, &e, true),
            Event::Text(t) => out.push_str(t.as_ref()),
            Event::GeneralRef(r) => {
                // Entity reference (`&lt;`, `&#65;`, …): re-emit verbatim.
                out.push('&');
                out.push_str(r.as_ref());
                out.push(';');
            }
            Event::CData(t) => {
                out.push_str("<![CDATA[");
                out.push_str(t.as_ref());
                out.push_str("]]>");
            }
            // Comments/PIs/decls are canonical no-ops; drop them.
            Event::Eof => bail!("EOF inside raw element"),
            _ => {}
        }
    }
}

/// `<name k="v" …>` (or self-closing) with raw escaped attribute values,
/// re-quoted with double quotes (safe: raw `"` bytes are escaped).
fn push_reconstructed_open(out: &mut String, e: &quick_xml::events::BytesStart<'_>, empty: bool) {
    out.push('<');
    out.push_str(e.name().as_ref());
    for a in e.attributes().flatten() {
        out.push(' ');
        out.push_str(a.key.as_ref());
        out.push_str("=\"");
        let v = a.value.to_string();
        out.push_str(&v.replace('"', "&quot;"));
        out.push('"');
    }
    out.push_str(if empty { "/>" } else { ">" });
}

/// Plain text of a raw XML fragment (markup stripped, entities resolved).
pub(crate) fn plain_text_of(raw: &str) -> String {
    let mut r = quick_xml::Reader::from_str(raw);
    let mut out = String::new();
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Text(t)) => out.push_str(t.as_ref()),
            Ok(quick_xml::events::Event::GeneralRef(r)) => {
                let mut ent = String::from("&");
                ent.push_str(r.as_ref());
                ent.push(';');
                out.push_str(&unescape(ent.as_bytes()));
            }
            Ok(quick_xml::events::Event::CData(t)) => out.push_str(t.as_ref()),
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

// ---------------------------------------------------------------------------
// Part parsers
// ---------------------------------------------------------------------------

/// Generic `<…Contents>` body: (root attrs, sheet, shapes) for page and
/// master parts. The sheet is the part's own `<PageSheet>`/`<MasterSheet>`
/// when present (real packages keep it in the index instead).
fn parse_contents(xml: &str) -> Result<(Attrs, Sheet, Vec<Shape>, Vec<RawEl>)> {
    let mut r = quick_xml::Reader::from_str(xml);
    let mut sheet = Sheet::default();
    let mut shapes = Vec::new();
    let mut raw = Vec::new();
    // Locate the root element.
    let (root_attrs, root_name): (Attrs, String) = loop {
        match next(&mut r)? {
            Ev::Start(name, attrs) => break (attrs, name),
            Ev::Empty(_, attrs) => return Ok((attrs, Sheet::default(), Vec::new(), Vec::new())),
            Ev::Eof => return Ok(Default::default()),
            _ => {}
        }
    };
    loop {
        match next(&mut r)? {
            Ev::Start(name, a) => match name.as_str() {
                "Shapes" => shapes = parse_shapes(&mut r)?,
                "PageSheet" | "MasterSheet" => sheet = parse_sheet_body(&mut r, a)?,
                _ => {
                    // Unknown contents child (`<Connects>`, …): verbatim.
                    raw.push(RawEl {
                        name: name.clone(),
                        attrs: a,
                        inner: read_raw_inner(&mut r)?,
                    });
                }
            },
            Ev::Empty(name, a) => {
                let name_str = String::from_utf8_lossy(name.as_ref()).into_owned();
                if name_str != "Shapes" && name_str != "PageSheet" && name_str != "MasterSheet" {
                    raw.push(RawEl {
                        name: name_str,
                        attrs: a,
                        inner: String::new(),
                    });
                }
            }
            Ev::End(n) if n == root_name => break,
            Ev::Text => {}
            Ev::End(_) | Ev::Eof => break,
        }
    }
    Ok((root_attrs, sheet, shapes, raw))
}

fn parse_document_xml(xml: &str, doc: &mut Document) -> Result<()> {
    let mut r = quick_xml::Reader::from_str(xml);
    // Locate the `<VisioDocument>` root.
    let root_attrs;
    loop {
        match next(&mut r)? {
            Ev::Start(name, attrs) => {
                root_attrs = attrs;
                if name != "VisioDocument" {
                    bail!("unexpected document root: {}", name.clone());
                }
                break;
            }
            Ev::Eof => bail!("no VisioDocument root"),
            _ => {}
        }
    }
    doc.root_attrs = root_attrs;
    loop {
        match next(&mut r)? {
            Ev::Start(name, a) => match name.as_str() {
                "StyleSheets" => {
                    doc.items.push(DocItem::StyleSheets);
                    loop {
                        match next(&mut r)? {
                            Ev::Start(n2, a2) if n2 == "StyleSheet" => {
                                let id = attr_i64(&a2, "ID").unwrap_or(0);
                                let sheet = parse_sheet_body(&mut r, a2.clone())?;
                                doc.stylesheets.push(StyleSheet {
                                    id,
                                    name_u: attr(&a2, "NameU").map(str::to_owned),
                                    attrs: a2,
                                    sheet,
                                });
                            }
                            Ev::Empty(n2, a2) if n2 == "StyleSheet" => {
                                let id = attr_i64(&a2, "ID").unwrap_or(0);
                                doc.stylesheets.push(StyleSheet {
                                    id,
                                    name_u: attr(&a2, "NameU").map(str::to_owned),
                                    attrs: a2,
                                    sheet: Sheet::default(),
                                });
                            }
                            Ev::Start(..) => skip_element(&mut r)?,
                            Ev::End(n2) if n2 == "StyleSheets" => break,
                            Ev::Eof => bail!("EOF inside StyleSheets"),
                            _ => {}
                        }
                    }
                }
                "Colors" => {
                    doc.items.push(DocItem::Colors);
                    loop {
                        match next(&mut r)? {
                            Ev::Start(n2, a2) if n2 == "ColorEntry" => {
                                if let (Some(ix), Some(rgb)) =
                                    (attr_i64(&a2, "IX"), attr(&a2, "RGB").map(str::to_owned))
                                {
                                    doc.colors.push((ix, rgb));
                                }
                                skip_element(&mut r)?;
                            }
                            Ev::Empty(n2, a2) if n2 == "ColorEntry" => {
                                if let (Some(ix), Some(rgb)) =
                                    (attr_i64(&a2, "IX"), attr(&a2, "RGB").map(str::to_owned))
                                {
                                    doc.colors.push((ix, rgb));
                                }
                            }
                            Ev::End(n2) if n2 == "Colors" => break,
                            Ev::Eof => bail!("EOF inside Colors"),
                            _ => {}
                        }
                    }
                }
                "DocumentSheet" => {
                    doc.items.push(DocItem::DocumentSheet);
                    doc.sheet = parse_sheet_body(&mut r, a)?;
                }
                _ => {
                    // Unknown document child (`FaceNames`, `DocumentSettings`,
                    // …): keep verbatim, in place.
                    let raw = RawEl {
                        name: name.clone(),
                        attrs: a,
                        inner: read_raw_inner(&mut r)?,
                    };
                    doc.items.push(DocItem::Raw(raw));
                }
            },
            Ev::Empty(name, a) => {
                doc.items.push(DocItem::Raw(RawEl {
                    name: name.clone(),
                    attrs: a,
                    inner: String::new(),
                }));
            }
            Ev::End(n) if n == "VisioDocument" => break,
            Ev::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

/// Shared with the validator (round 8 on #361): the index-entry
/// parse it lints is the SAME parse the opener performs, so the
/// `opc-index-rel-unresolved` warning names the id the opener
/// actually selects.
#[derive(Debug, Default)]
pub(crate) struct IndexEntry {
    pub(crate) attrs: Attrs,
    pub(crate) children: Vec<IndexChild>,
}

/// Parse a `<Pages>`/`<Masters>` index part: (root attrs, entries in
/// document order). Entry children are kept in order: the inline
/// `PageSheet`/`MasterSheet`, the `<Rel>` carrying the part relationship,
/// and anything else (notably `<Icon>`) verbatim.
pub(crate) fn parse_index_entries(xml: &str, entry: &str) -> Result<(Attrs, Vec<IndexEntry>)> {
    let mut out = Vec::new();
    let mut r = quick_xml::Reader::from_str(xml);
    // Locate the root.
    let (root_attrs, root_name): (Attrs, String) = loop {
        match next(&mut r)? {
            Ev::Start(name, attrs) => break (attrs, name),
            Ev::Empty(_, attrs) => return Ok((attrs, Vec::new())),
            Ev::Eof => return Ok(Default::default()),
            _ => {}
        }
    };
    loop {
        match next(&mut r)? {
            Ev::Start(name, a) if name == entry => {
                let mut e = IndexEntry {
                    attrs: a,
                    children: Vec::new(),
                };
                loop {
                    match next(&mut r)? {
                        Ev::Start(n2, a2) if n2 == "PageSheet" || n2 == "MasterSheet" => {
                            let tag = n2.clone();
                            let sheet = parse_sheet_body(&mut r, a2)?;
                            e.children.push(IndexChild::Sheet { tag, sheet });
                        }
                        Ev::Start(n2, a2) if n2 == "Rel" => {
                            e.children.push(IndexChild::Rel(a2));
                            skip_element(&mut r)?;
                        }
                        Ev::Start(n2, a2) => {
                            // <Icon> base64 stencil art and anything else:
                            // keep verbatim.
                            let raw = RawEl {
                                name: n2.clone(),
                                attrs: a2,
                                inner: read_raw_inner(&mut r)?,
                            };
                            e.children.push(IndexChild::Raw(raw));
                        }
                        Ev::Empty(n2, a2) if n2 == "Rel" => {
                            e.children.push(IndexChild::Rel(a2));
                        }
                        Ev::Empty(n2, a2) => {
                            e.children.push(IndexChild::Raw(RawEl {
                                name: n2.clone(),
                                attrs: a2,
                                inner: String::new(),
                            }));
                        }
                        Ev::End(n2) if n2 == entry => break,
                        Ev::Eof => bail!("EOF inside index entry"),
                        _ => {}
                    }
                }
                out.push(e);
            }
            Ev::Empty(name, a) if name == entry => {
                out.push(IndexEntry {
                    attrs: a,
                    children: Vec::new(),
                });
            }
            Ev::End(n) if n == root_name => break,
            Ev::Eof => break,
            _ => {}
        }
    }
    Ok((root_attrs, out))
}

/// Parse a `<Shapes>` block (opening tag consumed).
fn parse_shapes(r: &mut quick_xml::Reader<&[u8]>) -> Result<Vec<Shape>> {
    let mut shapes = Vec::new();
    loop {
        match next(r)? {
            Ev::Start(name, attrs) => {
                if name == "Shape" {
                    shapes.push(parse_shape(r, attrs)?);
                } else {
                    skip_element(r)?;
                }
            }
            Ev::Empty(name, attrs) => {
                // Deleted/childless shapes: `<Shape Del='1' …/>`.
                if name == "Shape" {
                    shapes.push(shape_from_attrs(attrs));
                }
            }
            Ev::End(name) if name == "Shapes" => break,
            Ev::Eof => break,
            _ => {}
        }
    }
    Ok(shapes)
}

/// A `<Shape …/>` with no children.
fn shape_from_attrs(attrs: Attrs) -> Shape {
    Shape {
        id: attr_i64(&attrs, "ID").unwrap_or(0),
        name_u: attr(&attrs, "NameU").map(str::to_owned),
        type_: attr(&attrs, "Type").map(str::to_owned),
        master: attr_i64(&attrs, "Master"),
        master_shape: attr_i64(&attrs, "MasterShape"),
        line_style: attr_i64(&attrs, "LineStyle"),
        fill_style: attr_i64(&attrs, "FillStyle"),
        text_style: attr_i64(&attrs, "TextStyle"),
        attrs,
        ..Default::default()
    }
}

fn parse_shape(r: &mut quick_xml::Reader<&[u8]>, attrs: Attrs) -> Result<Shape> {
    let mut s = Shape {
        id: attr_i64(&attrs, "ID").unwrap_or(0),
        name_u: attr(&attrs, "NameU").map(str::to_owned),
        type_: attr(&attrs, "Type").map(str::to_owned),
        master: attr_i64(&attrs, "Master"),
        master_shape: attr_i64(&attrs, "MasterShape"),
        line_style: attr_i64(&attrs, "LineStyle"),
        fill_style: attr_i64(&attrs, "FillStyle"),
        text_style: attr_i64(&attrs, "TextStyle"),
        attrs,
        ..Default::default()
    };
    loop {
        match next(r)? {
            Ev::Start(name, a) => match name.as_str() {
                "Cell" => {
                    if let Some((n, cell)) = parse_cell(&a) {
                        let cell = with_raw_inner(cell, r)?;
                        upsert_cell(&mut s.sheet.children, n, cell);
                    }
                }
                "Section" => {
                    let sec = parse_section(r, a)?;
                    upsert_section(&mut s.sheet.children, sec);
                }
                "Shapes" => {
                    s.sub_shapes = parse_shapes(r)?;
                    s.flow.push(ShapeFlow::Shapes);
                }
                "Text" => {
                    let raw = read_raw_inner(r)?;
                    let plain = plain_text_of(&raw);
                    s.sheet.text_raw = Some(raw);
                    if !plain.trim().is_empty() {
                        s.sheet.text = Some(plain);
                    }
                    s.flow.push(ShapeFlow::Text);
                }
                _ => {
                    // Unknown shape child (`ForeignData`, …): verbatim.
                    let raw = RawEl {
                        name: name.clone(),
                        attrs: a,
                        inner: read_raw_inner(r)?,
                    };
                    s.raw_children.push(raw);
                    s.flow.push(ShapeFlow::Raw(s.raw_children.len() - 1));
                }
            },
            Ev::Empty(name, a) => match name.as_str() {
                "Cell" => {
                    if let Some((n, cell)) = parse_cell(&a) {
                        upsert_cell(&mut s.sheet.children, n, cell);
                    }
                }
                "Section" => upsert_section(&mut s.sheet.children, empty_section(a)),
                "Text" => {
                    s.sheet.text_raw = Some(String::new());
                    s.flow.push(ShapeFlow::Text);
                }
                _ => {
                    let name_str = String::from_utf8_lossy(name.as_ref()).into_owned();
                    if name_str != "Cell" {
                        s.raw_children.push(RawEl {
                            name: name_str,
                            attrs: a,
                            inner: String::new(),
                        });
                        s.flow.push(ShapeFlow::Raw(s.raw_children.len() - 1));
                    }
                }
            },
            Ev::End(name) if name == "Shape" => break,
            Ev::Text => {}
            Ev::End(_) | Ev::Eof => break,
        }
    }
    Ok(s)
}

fn parse_cell(attrs: &Attrs) -> Option<(String, Cell)> {
    let n = attr(attrs, "N")?.to_owned();
    Some((
        n,
        Cell {
            v: attr(attrs, "V").map(str::to_owned),
            u: attr(attrs, "U").map(str::to_owned),
            f: attr(attrs, "F").map(str::to_owned),
            attrs: attrs.clone(),
            raw_inner: None,
        },
    ))
}

/// Attach the raw inner XML of a `<Cell …>` whose start tag was just read
/// (consumes through its end tag; `<RefBy/>` children survive verbatim).
fn with_raw_inner(cell: Cell, r: &mut quick_xml::Reader<&[u8]>) -> Result<Cell> {
    let raw = read_raw_inner(r)?;
    let mut cell = cell;
    if !raw.is_empty() {
        cell.raw_inner = Some(raw);
    }
    Ok(cell)
}

/// Insert or replace a `(name, cell)` pair, preserving position on replace.
fn upsert_pair(cells: &mut Vec<(String, Cell)>, n: String, cell: Cell) {
    if let Some(slot) = cells.iter_mut().find(|(en, _)| *en == n) {
        slot.1 = cell;
    } else {
        cells.push((n, cell));
    }
}

/// Append or replace a cell child in a sheet (replace keeps position).
fn upsert_cell(children: &mut Vec<SheetChild>, n: String, cell: Cell) {
    for child in children.iter_mut() {
        if let SheetChild::Cell(en, slot) = child {
            if *en == n {
                *slot = cell;
                return;
            }
        }
    }
    children.push(SheetChild::Cell(n, cell));
}

/// Append or replace a section child by (name, ix) (replace keeps position).
fn upsert_section(children: &mut Vec<SheetChild>, sec: Section) {
    for child in children.iter_mut() {
        if let SheetChild::Section(slot) = child {
            if slot.name == sec.name && slot.ix == sec.ix {
                *slot = sec;
                return;
            }
        }
    }
    children.push(SheetChild::Section(sec));
}

/// A `<Section …/>` with neither cells nor rows.
fn empty_section(attrs: Attrs) -> Section {
    Section {
        name: attr(&attrs, "N").unwrap_or_default().to_owned(),
        ix: attr_i64(&attrs, "IX").unwrap_or(0),
        attrs,
        cells: Vec::new(),
        rows: Vec::new(),
    }
}

/// A `<Row …/>` with no cells.
fn empty_row(attrs: Attrs) -> Row {
    Row {
        t: attr(&attrs, "T").map(str::to_owned),
        ix: attr_i64(&attrs, "IX").unwrap_or(0),
        n: attr(&attrs, "N").map(str::to_owned),
        attrs,
        cells: Vec::new(),
    }
}

fn parse_section(r: &mut quick_xml::Reader<&[u8]>, attrs: Attrs) -> Result<Section> {
    let name = attr(&attrs, "N").unwrap_or_default().to_owned();
    let ix = attr_i64(&attrs, "IX").unwrap_or(0);
    let mut cells = Vec::new();
    let mut rows = Vec::new();
    loop {
        match next(r)? {
            Ev::Start(name, a) => match name.as_str() {
                "Row" => rows.push(parse_row(r, a)?),
                "Cell" => {
                    if let Some((n, cell)) = parse_cell(&a) {
                        let cell = with_raw_inner(cell, r)?;
                        upsert_pair(&mut cells, n, cell);
                    }
                }
                _ => skip_element(r)?,
            },
            Ev::Empty(name, a) => match name.as_str() {
                "Row" => rows.push(empty_row(a)),
                "Cell" => {
                    if let Some((n, cell)) = parse_cell(&a) {
                        upsert_pair(&mut cells, n, cell);
                    }
                }
                _ => {}
            },
            Ev::End(name) if name == "Section" => break,
            Ev::Text => {}
            Ev::End(_) | Ev::Eof => break,
        }
    }
    Ok(Section {
        name,
        ix,
        attrs,
        cells,
        rows,
    })
}

fn parse_row(r: &mut quick_xml::Reader<&[u8]>, attrs: Attrs) -> Result<Row> {
    let mut row = Row {
        t: attr(&attrs, "T").map(str::to_owned),
        ix: attr_i64(&attrs, "IX").unwrap_or(0),
        n: attr(&attrs, "N").map(str::to_owned),
        attrs,
        cells: Vec::new(),
    };
    loop {
        match next(r)? {
            Ev::Start(name, a) => {
                if name == "Cell" {
                    if let Some((n, cell)) = parse_cell(&a) {
                        let cell = with_raw_inner(cell, r)?;
                        upsert_pair(&mut row.cells, n, cell);
                    }
                } else {
                    skip_element(r)?;
                }
            }
            Ev::Empty(name, a) => {
                if name == "Cell" {
                    if let Some((n, cell)) = parse_cell(&a) {
                        upsert_pair(&mut row.cells, n, cell);
                    }
                }
            }
            Ev::End(name) if name == "Row" => break,
            Ev::Text => {}
            Ev::End(_) | Ev::Eof => break,
        }
    }
    Ok(row)
}

/// Parse a sheet body (cells + sections) until the sheet's closing tag.
/// `attrs` are the opening-tag attributes (`PageSheet LineStyle='0' …`).
/// Parse a sheet body (cells/sections/raw children in document order) until
/// the sheet's closing tag. `attrs` are the opening-tag attributes
/// (`PageSheet LineStyle='0' …`).
fn parse_sheet_body(r: &mut quick_xml::Reader<&[u8]>, attrs: Attrs) -> Result<Sheet> {
    let mut sheet = Sheet {
        attrs,
        ..Default::default()
    };
    loop {
        match next(r)? {
            Ev::Start(name, a) => match name.as_str() {
                "Cell" => {
                    if let Some((n, cell)) = parse_cell(&a) {
                        let cell = with_raw_inner(cell, r)?;
                        upsert_cell(&mut sheet.children, n, cell);
                    }
                }
                "Section" => {
                    let sec = parse_section(r, a)?;
                    upsert_section(&mut sheet.children, sec);
                }
                _ => {
                    // Unknown sheet child (`<Trigger>`, …): verbatim.
                    sheet.children.push(SheetChild::Raw(RawEl {
                        name: name.clone(),
                        attrs: a,
                        inner: read_raw_inner(r)?,
                    }));
                }
            },
            Ev::Empty(name, a) => match name.as_str() {
                "Cell" => {
                    if let Some((n, cell)) = parse_cell(&a) {
                        upsert_cell(&mut sheet.children, n, cell);
                    }
                }
                "Section" => upsert_section(&mut sheet.children, empty_section(a)),
                _ => {
                    let name_str = String::from_utf8_lossy(name.as_ref()).into_owned();
                    if name_str != "Cell" {
                        sheet.children.push(SheetChild::Raw(RawEl {
                            name: name_str,
                            attrs: a,
                            inner: String::new(),
                        }));
                    }
                }
            },
            Ev::Text => {}
            Ev::End(_) | Ev::Eof => break,
        }
    }
    Ok(sheet)
}

/// Skip through the end tag of the element just opened.
fn skip_element(r: &mut quick_xml::Reader<&[u8]>) -> Result<()> {
    let mut depth = 0usize;
    loop {
        match next(r)? {
            Ev::Start(..) => depth += 1,
            Ev::End(_) => {
                if depth == 0 {
                    return Ok(());
                }
                depth -= 1;
            }
            Ev::Eof => return Ok(()),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Validation part (#470)
// ---------------------------------------------------------------------------

/// One child element of a validation container as the container loops
/// read them: the tag name, the opening-tag attributes, and — for a
/// paired tag — the inner XML, already read through the end tag. Every
/// container below then parses its own children from that string.
struct ValChild {
    name: String,
    attrs: Attrs,
    /// `None` for a self-closing tag.
    inner: Option<String>,
}

impl ValChild {
    /// Whether the element's content is empty or XML-whitespace-only —
    /// all that an element the schema declares childless may carry and
    /// still be modeled by type (anything else stays verbatim).
    /// Whitespace is XML 1.0's four characters, NOT Rust's `trim`:
    /// U+00A0 and the other Unicode whitespace are character data the
    /// model has no place for, so an element carrying them stays
    /// verbatim rather than being modeled minus its text.
    fn is_blank(&self) -> bool {
        self.inner
            .as_deref()
            .is_none_or(|inner| is_xml_whitespace(inner.as_bytes()))
    }

    /// Whether the element carries anything but character data — child
    /// elements, or content the reader cannot read. A string-content
    /// element (`RuleFilter`, `RuleTest`) is modeled by type only when
    /// this is false: text, entity references, and CDATA sections all
    /// decode to the one string the typed form holds, while anything
    /// else would be lost. A CDATA section's `<![CDATA[` is not child
    /// markup, so it is read as events, not searched for `<`.
    fn has_markup(&self) -> bool {
        use quick_xml::events::Event;
        let Some(inner) = self.inner.as_deref() else {
            return false;
        };
        let mut r = quick_xml::Reader::from_str(inner);
        loop {
            let mut buf = Vec::new();
            match r.read_event_into(&mut buf) {
                Ok(Event::Eof) => return false,
                Ok(Event::Text(_) | Event::GeneralRef(_) | Event::CData(_)) => {}
                Ok(_) | Err(_) => return true,
            }
        }
    }

    /// The element as an unknown child, verbatim.
    fn to_raw(&self) -> RawEl {
        RawEl {
            name: self.name.clone(),
            attrs: self.attrs.clone(),
            inner: self.inner.clone().unwrap_or_default(),
        }
    }
}

/// Whether an event that is neither a tag nor the end of input is
/// formatting a model of elements may ignore: XML-whitespace-only
/// text, a comment, or a processing instruction. Any other character
/// data between elements is content the model has no place for.
fn is_ignorable(ev: &quick_xml::events::Event<'_>) -> bool {
    use quick_xml::events::Event;
    matches!(ev, Event::Comment(_) | Event::PI(_))
        || matches!(ev, Event::Text(t) if is_xml_whitespace(t.as_ref().as_bytes()))
}

/// Whether text is XML 1.0 whitespace — space, tab, CR, LF — the only
/// character data the containers' formatting rule discards. Deliberately
/// NOT Rust's `trim` (U+00A0 and the other Unicode whitespace are
/// character data to XML, and discarding them would drop them from a
/// modeled save). The canonical form's indentation predicate is the
/// same one (#522): whitespace-only means XML whitespace-only.
pub(crate) fn is_xml_whitespace(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
}

/// The next child element of the container whose opening tag was just
/// consumed, or `None` at its end tag — or at the end of its inner XML
/// (`eof_is_end`), which is how the containers below read a string whose
/// end tag was consumed with it. The root of the part passes `false`: a
/// document that ends before the root closes is refused — so it stays an
/// unmodeled part — rather than read short. Between children only
/// formatting may appear ([`is_ignorable`]): the schema makes every
/// container a sequence of elements, so anything else is refused the
/// same way rather than dropped from the model. An unknown child keeps
/// its place through the count of known children that preceded it —
/// each caller records that count when it stores one.
fn next_val_child(r: &mut quick_xml::Reader<&[u8]>, eof_is_end: bool) -> Result<Option<ValChild>> {
    use quick_xml::events::Event;
    loop {
        let mut buf = Vec::new();
        let ev = r
            .read_event_into(&mut buf)
            .map_err(|e| anyhow::anyhow!("XML error: {}", xml_err_text(&e)))?;
        match ev {
            Event::Start(e) => {
                let (name, attrs) = (e.name().as_ref().to_string(), attrs_of(&e));
                let inner = read_raw_inner(r)?;
                return Ok(Some(ValChild {
                    name,
                    attrs,
                    inner: Some(inner),
                }));
            }
            Event::Empty(e) => {
                return Ok(Some(ValChild {
                    name: e.name().as_ref().to_string(),
                    attrs: attrs_of(&e),
                    inner: None,
                }));
            }
            Event::End(_) => return Ok(None),
            Event::Eof if eof_is_end => return Ok(None),
            Event::Eof => bail!("validation part ends before its root closes"),
            e if is_ignorable(&e) => {}
            e => bail!("validation container carries more than elements: {e:?}"),
        }
    }
}

/// Read every child element of a validation container's inner XML, in
/// document order.
fn val_children(inner: &str, mut each: impl FnMut(ValChild) -> Result<()>) -> Result<()> {
    let mut r = quick_xml::Reader::from_str(inner);
    while let Some(child) = next_val_child(&mut r, true)? {
        each(child)?;
    }
    Ok(())
}

/// What may follow the root's end tag: whitespace, comments, and
/// processing instructions — nothing else. Content after the root is
/// neither modeled nor written, and a malformed tail is not even caught
/// by the round-trip verifier ([`crate::write::canonical_form`] stops at
/// the first XML error), so a save would drop it silently. A part with a
/// tail refuses to parse instead, and stays an unmodeled byte-identical
/// copy.
fn expect_bare_tail(r: &mut quick_xml::Reader<&[u8]>) -> Result<()> {
    use quick_xml::events::Event;
    loop {
        let mut buf = Vec::new();
        match r.read_event_into(&mut buf) {
            Ok(Event::Eof) => return Ok(()),
            Ok(e) if is_ignorable(&e) => {}
            Ok(_) => bail!("validation part carries content after its root"),
            Err(e) => bail!("XML error after the validation root: {}", xml_err_text(&e)),
        }
    }
}

/// Every attribute of every tag in the part must read. The attribute
/// lists are built with `flatten()`, which drops an attribute the parser
/// reports in error — a duplicate, a bare one — and so does
/// [`crate::write::canonical_form`]: a part carrying one would parse,
/// lose the attribute on save, and still verify as equal. One pass over
/// the raw XML sees every tag, the nested ones a verbatim child's inner
/// XML is reconstructed from included. Malformed XML itself is left to
/// the parse proper, which reports it in its own words.
fn check_attributes(xml: &str) -> Result<()> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    loop {
        let mut buf = Vec::new();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let tag = e.name().as_ref().to_string();
                for attribute in e.attributes() {
                    attribute
                        .map_err(|e| anyhow::anyhow!("malformed attribute in <{tag}>: {e}"))?;
                }
            }
            Ok(Event::Eof) | Err(_) => return Ok(()),
            Ok(_) => {}
        }
    }
}

/// [`check_attributes`] plus decode validation, for the data parts
/// (#32 W2.3): every attribute VALUE must also decode under the same
/// reader [`attrs_of`] stores it with. `attrs_of` replaces a value
/// that does not — an invalid character reference (`&#xZZ;`), an
/// entity XML does not define — with `""`, so a modeled save would
/// silently write the empty value in place of the source bytes; a
/// part that fails this check stays unmodeled instead. Valid
/// references (`&#9;`, `&amp;`, …) decode and pass.
fn check_data_attributes(xml: &str) -> Result<()> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    loop {
        let mut buf = Vec::new();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let tag = e.name().as_ref().to_string();
                for attribute in e.attributes() {
                    let attribute = attribute
                        .map_err(|e| anyhow::anyhow!("malformed attribute in <{tag}>: {e}"))?;
                    attribute
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| {
                            anyhow::anyhow!("an attribute value of <{tag}> does not decode: {e}")
                        })?;
                }
            }
            Ok(Event::Eof) | Err(_) => return Ok(()),
            Ok(_) => {}
        }
    }
}

/// Parse the validation part (`visio/validation.xml`): its
/// `<Validation>` root and everything under it. The part name is the
/// caller's to record. A part that is not whole — no root, another
/// root, one cut off before it closes, content after it, character data
/// among its elements, or an attribute the parser cannot read — is an
/// error, which leaves the opener its unmodeled fallback.
pub(crate) fn parse_validation_xml(xml: &str) -> Result<Validation> {
    check_attributes(xml)?;
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = Validation::default();
    // Locate the `<Validation>` root. What may precede it is what
    // [`expect_bare_tail`] allows after it, plus the declaration.
    let mut take_root = |e: &quick_xml::events::BytesStart<'_>| -> Result<()> {
        let name = e.name().as_ref().to_string();
        if name != "Validation" {
            bail!("unexpected validation root: {name}");
        }
        out.attrs = attrs_of(e);
        Ok(())
    };
    let paired = loop {
        let mut buf = Vec::new();
        let ev = r
            .read_event_into(&mut buf)
            .map_err(|e| anyhow::anyhow!("XML error: {}", xml_err_text(&e)))?;
        match ev {
            Event::Start(e) => {
                take_root(&e)?;
                break true;
            }
            Event::Empty(e) => {
                take_root(&e)?;
                break false;
            }
            Event::Eof => bail!("no Validation root"),
            Event::Decl(_) => {}
            e if is_ignorable(&e) => {}
            e => bail!("validation part carries content before its root: {e:?}"),
        }
    };
    if !paired {
        expect_bare_tail(&mut r)?;
        return Ok(out);
    }
    let mut known = 0usize;
    while let Some(child) = next_val_child(&mut r, false)? {
        match child.name.as_str() {
            // The schema allows each container once: a second one is an
            // unknown child, kept verbatim where it was read.
            "ValidationProperties" if child.is_blank() && out.properties.is_none() => {
                out.properties = Some(ValidationProperties {
                    show_ignored: attr_bool(&child.attrs, "ShowIgnored"),
                    last_validated: attr(&child.attrs, "LastValidated").map(str::to_owned),
                    attrs: child.attrs,
                });
                known += 1;
            }
            "RuleSets" if out.rule_sets.is_none() => {
                out.rule_sets = Some(parse_rule_sets(child.attrs, child.inner)?);
                known += 1;
            }
            "Issues" if out.issues.is_none() => {
                out.issues = Some(parse_issues(child.attrs, child.inner)?);
                known += 1;
            }
            _ => out.raw.push((known, child.to_raw())),
        }
    }
    expect_bare_tail(&mut r)?;
    Ok(out)
}

/// `<RuleSets>`: its rule sets, in document order.
fn parse_rule_sets(attrs: Attrs, inner: Option<String>) -> Result<RuleSets> {
    let mut out = RuleSets {
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        if c.name == "RuleSet" {
            out.rule_sets.push(parse_rule_set(c.attrs, c.inner)?);
        } else {
            out.raw.push((out.rule_sets.len(), c.to_raw()));
        }
        Ok(())
    })?;
    Ok(out)
}

/// `<RuleSet>`: its attributes, its flags element, and its rules.
fn parse_rule_set(attrs: Attrs, inner: Option<String>) -> Result<RuleSet> {
    let mut out = RuleSet {
        id: attr_i64(&attrs, "ID").unwrap_or(0),
        name_u: attr(&attrs, "NameU").map(str::to_owned),
        name: attr(&attrs, "Name").map(str::to_owned),
        description: attr(&attrs, "Description").map(str::to_owned),
        enabled: attr_bool(&attrs, "Enabled"),
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            "RuleSetFlags" if c.is_blank() && out.flags.is_none() => {
                out.flags = Some(RuleSetFlags {
                    hidden: attr_bool(&c.attrs, "Hidden"),
                    attrs: c.attrs,
                });
            }
            "Rule" => out.rules.push(parse_rule(c.attrs, c.inner)?),
            _ => out
                .raw
                .push((out.flags.is_some() as usize + out.rules.len(), c.to_raw())),
        }
        Ok(())
    })?;
    Ok(out)
}

/// The text of a formula element — `RuleFilter`, `RuleTest` — as the
/// model holds it: character data with every reference decoded, or an
/// error. The crate-wide [`plain_text_of`] cannot serve here. Its
/// `unescape` stops collecting a reference after eleven bytes, so a
/// valid `&#0000000000065;` came out as a NUL and a literal `065;` —
/// which the writer then emitted, though XML allows no NUL. It also
/// reconstructs what it cannot decode and never fails. This part has an
/// unmodeled fallback, so it decodes completely or refuses. Comments and
/// processing instructions are dropped, as they are crate-wide.
fn formula_text(raw: &str) -> Result<String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(raw);
    let mut out = String::new();
    loop {
        let mut buf = Vec::new();
        match r.read_event_into(&mut buf) {
            Ok(Event::Text(t)) => {
                // A `&` that did not tokenize as a reference is not one.
                if t.as_ref().contains('&') {
                    bail!("formula text carries a bare &: {:?}", t.as_ref());
                }
                out.push_str(t.as_ref());
            }
            Ok(Event::CData(t)) => out.push_str(t.as_ref()),
            Ok(Event::GeneralRef(reference)) => {
                out.push(decode_reference(reference.as_ref())?);
            }
            Ok(Event::Eof) => return Ok(out),
            Ok(_) => {}
            Err(e) => {
                return Err(anyhow::anyhow!(
                    "XML error in a formula: {}",
                    xml_err_text(&e)
                ))
            }
        }
    }
}

/// One reference — what stands between `&` and `;` — decoded as XML
/// defines it: a predefined entity, or a character reference, decimal or
/// hexadecimal, of any length. Anything else is an error: an undefined
/// name, a malformed number, or a code that is not a character XML
/// allows.
pub(crate) fn decode_reference(name: &str) -> Result<char> {
    match name {
        "amp" => return Ok('&'),
        "lt" => return Ok('<'),
        "gt" => return Ok('>'),
        "apos" => return Ok('\''),
        "quot" => return Ok('"'),
        _ => {}
    }
    let invalid = || anyhow::anyhow!("not an XML reference: &{name};");
    let (digits, hexadecimal) = match name.as_bytes() {
        [b'#', b'x', digits @ ..] => (digits, true),
        [b'#', digits @ ..] => (digits, false),
        _ => return Err(invalid()),
    };
    let digits = std::str::from_utf8(digits).expect("a slice of a str");
    let plain_digits = digits.bytes().all(|b| {
        if hexadecimal {
            b.is_ascii_hexdigit()
        } else {
            b.is_ascii_digit()
        }
    });
    let code = u32::from_str_radix(digits, if hexadecimal { 16 } else { 10 }).ok();
    match code.filter(|_| plain_digits).and_then(char::from_u32) {
        Some(c) if is_xml_char(c) => Ok(c),
        _ => Err(invalid()),
    }
}

/// Whether a character is in XML 1.0's `Char` production: no control
/// characters but tab, line feed, and carriage return; no surrogates.
/// The validator's raw-character scan (#617) judges text and
/// attribute values against this same word the entity decoder uses.
pub(crate) fn is_xml_char(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\r'
            | '\u{20}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..
    )
}

/// `<Rule>`: its attributes and its two string-content children.
fn parse_rule(attrs: Attrs, inner: Option<String>) -> Result<Rule> {
    let mut out = Rule {
        id: attr_i64(&attrs, "ID").unwrap_or(0),
        name_u: attr(&attrs, "NameU").map(str::to_owned),
        category: attr(&attrs, "Category").map(str::to_owned),
        description: attr(&attrs, "Description").map(str::to_owned),
        rule_target: attr_i64(&attrs, "RuleTarget"),
        ignored: attr_bool(&attrs, "Ignored"),
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        let known = out.rule_filter.is_some() as usize + out.rule_test.is_some() as usize;
        // A RuleFilter/RuleTest with nothing but character data — text,
        // entity references, a CDATA section — models by type; one with
        // attributes or anything else inside, or a second of either,
        // where the schema allows one, is an unknown child.
        let plain = c.attrs.is_empty() && !c.has_markup();
        match c.name.as_str() {
            "RuleFilter" if plain && out.rule_filter.is_none() => {
                out.rule_filter = Some(formula_text(c.inner.as_deref().unwrap_or(""))?);
            }
            "RuleTest" if plain && out.rule_test.is_none() => {
                out.rule_test = Some(formula_text(c.inner.as_deref().unwrap_or(""))?);
            }
            _ => out.raw.push((known, c.to_raw())),
        }
        Ok(())
    })?;
    Ok(out)
}

/// `<Issues>`: the issues persisted from the last validation, in
/// document order.
fn parse_issues(attrs: Attrs, inner: Option<String>) -> Result<Issues> {
    let mut out = Issues {
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        if c.name == "Issue" {
            out.issues.push(parse_issue(c.attrs, c.inner)?);
        } else {
            out.raw.push((out.issues.len(), c.to_raw()));
        }
        Ok(())
    })?;
    Ok(out)
}

/// `<Issue>`: its attributes, its target, and the rule it came from.
fn parse_issue(attrs: Attrs, inner: Option<String>) -> Result<Issue> {
    let mut out = Issue {
        id: attr_i64(&attrs, "ID").unwrap_or(0),
        ignored: attr_bool(&attrs, "Ignored"),
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            "IssueTarget" if c.is_blank() && out.target.is_none() => {
                out.target = Some(IssueTarget {
                    page_id: attr_i64(&c.attrs, "PageID").unwrap_or(0),
                    shape_id: attr_i64(&c.attrs, "ShapeID").unwrap_or(0),
                    attrs: c.attrs,
                });
            }
            "RuleInfo" if c.is_blank() && out.rule_info.is_none() => {
                out.rule_info = Some(RuleInfo {
                    rule_set_id: attr_i64(&c.attrs, "RuleSetID").unwrap_or(0),
                    rule_id: attr_i64(&c.attrs, "RuleID").unwrap_or(0),
                    attrs: c.attrs,
                });
            }
            _ => out.raw.push((
                out.target.is_some() as usize + out.rule_info.is_some() as usize,
                c.to_raw(),
            )),
        }
        Ok(())
    })?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// Data-linking parts (#32 W2.3)
// ---------------------------------------------------------------------------

/// Parse the data recordsets container (`visio/data/recordsets.xml`):
/// its `<DataRecordSets>` root and everything under it. The part name
/// and the ADO caches are the caller's to record (they live in the
/// package wiring, not this part). A part that is not whole — no
/// root, another root, one cut off before it closes, content after
/// it, character data among its elements, an attribute the parser
/// cannot read, or an attribute VALUE that does not decode
/// ([`check_data_attributes`]) — is an error, which leaves the opener
/// its unmodeled fallback ([`parse`]'s discovery block).
pub(crate) fn parse_data_recordsets_xml(xml: &str) -> Result<DataParts> {
    check_data_attributes(xml)?;
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = DataParts::default();
    let mut take_root = |e: &quick_xml::events::BytesStart<'_>| -> Result<()> {
        let name = e.name().as_ref().to_string();
        if name != "DataRecordSets" {
            bail!("unexpected data recordsets root: {name}");
        }
        out.attrs = attrs_of(e);
        Ok(())
    };
    let paired = loop {
        let mut buf = Vec::new();
        let ev = r
            .read_event_into(&mut buf)
            .map_err(|e| anyhow::anyhow!("XML error: {}", xml_err_text(&e)))?;
        match ev {
            Event::Start(e) => {
                take_root(&e)?;
                break true;
            }
            Event::Empty(e) => {
                take_root(&e)?;
                break false;
            }
            Event::Eof => bail!("no DataRecordSets root"),
            Event::Decl(_) => {}
            e if is_ignorable(&e) => {}
            e => bail!("data recordsets part carries content before its root: {e:?}"),
        }
    };
    if !paired {
        expect_bare_tail(&mut r)?;
        return Ok(out);
    }
    let mut known = 0usize;
    while let Some(child) = next_val_child(&mut r, false)? {
        match child.name.as_str() {
            // An element with NO attributes cannot model by type: the
            // serializer's synth-from-typed path exists for elements
            // BUILT IN CODE and would fabricate `ID="0"` the source
            // never carried. It stays a verbatim unknown child.
            "DataRecordSet" if !child.attrs.is_empty() => {
                out.recordsets
                    .push(parse_data_record_set(child.attrs, child.inner)?);
                known += 1;
            }
            _ => out.raw.push((known, child.to_raw())),
        }
    }
    expect_bare_tail(&mut r)?;
    Ok(out)
}

/// One `<DataRecordSet>`: its attributes, its `Rel`, columns, key,
/// and row maps. Known children replay in schema order (Rel,
/// DataColumns, PrimaryKey, the RowMaps) — the sequence [MS-VSDX]
/// defines and both witnesses carry; a part that orders them
/// differently still parses, and the round-trip verifier flags the
/// reordering.
fn parse_data_record_set(attrs: Attrs, inner: Option<String>) -> Result<DataRecordSet> {
    let mut out = DataRecordSet {
        id: attr_i64(&attrs, "ID").unwrap_or(0),
        connection_id: attr_i64(&attrs, "ConnectionID"),
        time_refreshed: attr(&attrs, "TimeRefreshed").map(str::to_owned),
        name: attr(&attrs, "Name").map(str::to_owned),
        next_row_id: attr_i64(&attrs, "NextRowID"),
        checksum: attr(&attrs, "Checksum").map(str::to_owned),
        attrs,
        ..Default::default()
    };
    let mut known = 0usize;
    val_children(inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            // The Rel is modeled ONLY with a readable id AND its whole
            // attribute list: the writer replays the list verbatim, so
            // a source that binds `xmlns:r` on the element itself, or
            // spells the id with another prefix, keeps its spelling.
            // A Rel with nothing readable stays a verbatim unknown
            // child — consuming it would drop it from the save.
            "Rel" if c.is_blank() && out.rel.is_none() && rid_of(&c.attrs).is_some() => {
                out.rel = Some(RecordsetRel {
                    r_id: rid_of(&c.attrs),
                    attrs: c.attrs,
                });
                known += 1;
            }
            "DataColumns" if out.columns.is_none() => {
                out.columns = Some(parse_data_columns(c.attrs, c.inner)?);
                known += 1;
            }
            "PrimaryKey" if out.primary_key.is_none() => {
                out.primary_key = Some(parse_primary_key(c.attrs, c.inner)?);
                known += 1;
            }
            // Same empty-attrs rule as the recordset (the synth
            // would fabricate RowID/PageID/ShapeID="0").
            "RowMap" if c.is_blank() && !c.attrs.is_empty() => {
                out.row_maps.push(RowMap {
                    row_id: attr_i64(&c.attrs, "RowID").unwrap_or(0),
                    page_id: attr_i64(&c.attrs, "PageID").unwrap_or(0),
                    shape_id: attr_i64(&c.attrs, "ShapeID").unwrap_or(0),
                    attrs: c.attrs,
                });
                known += 1;
            }
            // Same rule again (the synth would fabricate zeros): one
            // flagged binding, the W2.7 record.
            "RefreshConflict" if c.is_blank() && !c.attrs.is_empty() => {
                out.refresh_conflicts.push(RefreshConflict {
                    row_id: attr_i64(&c.attrs, "RowID").unwrap_or(0),
                    page_id: attr_i64(&c.attrs, "PageID").unwrap_or(0),
                    shape_id: attr_i64(&c.attrs, "ShapeID").unwrap_or(0),
                    attrs: c.attrs,
                });
                known += 1;
            }
            _ => out.raw.push((known, c.to_raw())),
        }
        Ok(())
    })?;
    Ok(out)
}

/// `<DataColumns>`: the `SortColumn` attribute and the columns.
fn parse_data_columns(attrs: Attrs, inner: Option<String>) -> Result<DataColumns> {
    let mut out = DataColumns {
        sort_column: attr(&attrs, "SortColumn").map(str::to_owned),
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            // Same empty-attrs rule as the recordset: no attributes,
            // no typed modeling (the synth would fabricate
            // ColumnNameID="").
            "DataColumn" if c.is_blank() && !c.attrs.is_empty() => {
                out.columns.push(DataColumn {
                    column_name_id: attr(&c.attrs, "ColumnNameID")
                        .unwrap_or_default()
                        .to_owned(),
                    name: attr(&c.attrs, "Name").map(str::to_owned),
                    label: attr(&c.attrs, "Label").map(str::to_owned),
                    data_type: attr(&c.attrs, "DataType").map(str::to_owned),
                    attrs: c.attrs,
                });
            }
            _ => out.raw.push((out.columns.len(), c.to_raw())),
        }
        Ok(())
    })?;
    Ok(out)
}

/// `<PrimaryKey>`: the key column and its placed rows' key values.
fn parse_primary_key(attrs: Attrs, inner: Option<String>) -> Result<PrimaryKey> {
    let mut out = PrimaryKey {
        column_name_id: attr(&attrs, "ColumnNameID").map(str::to_owned),
        attrs,
        ..Default::default()
    };
    val_children(inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            // Same empty-attrs rule as the recordset (the synth would
            // fabricate RowID="0" Value="").
            "RowKeyValue" if c.is_blank() && !c.attrs.is_empty() => {
                out.row_values.push(RowKeyValue {
                    row_id: attr_i64(&c.attrs, "RowID").unwrap_or(0),
                    value: attr(&c.attrs, "Value").unwrap_or_default().to_owned(),
                    attrs: c.attrs,
                });
            }
            _ => out.raw.push((out.row_values.len(), c.to_raw())),
        }
        Ok(())
    })?;
    Ok(out)
}

/// Resolve every recordset's `Rel` through the container's own rels
/// part to its ADO snapshot cache, parsing each distinct cache part
/// AT MOST ONCE — successes and failures both: several recordsets
/// pointing at one unparseable cache must not re-scan it per
/// reference (the memo is the fix for exactly that). A `Rel` that
/// names no relationship, or a cache part that is missing or does
/// not parse, leaves THAT cache unmodeled — it rides the package
/// verbatim — without giving up the container.
pub(crate) fn resolve_data_caches(pkg: &Package, container: &str, data: &mut DataParts) {
    let rels: Vec<(String, String)> = pkg
        .relationships(container)
        .into_iter()
        .filter(|(_, _, _, external)| !external)
        .map(|(id, _, target, _)| (id, target))
        .collect();
    // Every cache part already attempted, parsed or not — a repeat
    // reference just re-points at the outcome.
    let mut attempted: Vec<String> = Vec::new();
    for recordset in &mut data.recordsets {
        let Some(rid) = recordset.rel.as_ref().and_then(|rel| rel.r_id.as_deref()) else {
            continue;
        };
        let Some((_, target)) = rels.iter().find(|(id, _)| id == rid) else {
            continue;
        };
        let resolved = pkg
            .resolve_part(target)
            .map(str::to_owned)
            .unwrap_or_else(|| target.clone());
        if data.caches.iter().any(|c| c.part == resolved) {
            recordset.cache_part = Some(resolved);
            continue;
        }
        if attempted.contains(&resolved) {
            continue;
        }
        if let Some(raw) = pkg.part(&resolved) {
            match std::str::from_utf8(raw)
                .map_err(anyhow::Error::from)
                .and_then(parse_ado_cache_xml)
            {
                Ok(mut cache) => {
                    cache.part = resolved.clone();
                    recordset.cache_part = Some(resolved);
                    data.caches.push(cache);
                }
                Err(e) => {
                    eprintln!(
                        "vsdx::parse: data cache part {resolved} does not parse ({e:#}) — it opens unmodeled"
                    );
                    attempted.push(resolved);
                }
            }
        } else {
            eprintln!(
                "vsdx::parse: the recordsets rels point {rid:?} at {resolved}, which the package does not carry — it stays unmodeled"
            );
            attempted.push(resolved);
        }
    }
}

/// Parse one ADO snapshot cache part (`visio/data/recordset1.xml`):
/// the `<xml>` root, its `s:Schema` block, and its `rs:data` rows.
/// Same not-whole refusal contract as the container, plus a shape
/// gate: the writer re-serializes THE witnessed blocks — an
/// `s:Schema` with its `s:ElementType`, and an `rs:data` — so a
/// cache that does not carry exactly that shape (other namespace
/// prefixes, a missing block) does not parse and stays an unmodeled
/// byte-identical copy rather than gaining containers it never had.
/// Unknown children INSIDE the witnessed blocks are fine; they ride
/// verbatim.
pub(crate) fn parse_ado_cache_xml(xml: &str) -> Result<AdoCache> {
    check_data_attributes(xml)?;
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut out = AdoCache::default();
    let mut take_root = |e: &quick_xml::events::BytesStart<'_>| -> Result<()> {
        let name = e.name().as_ref().to_string();
        if name != "xml" {
            bail!("unexpected ADO cache root: {name}");
        }
        out.attrs = attrs_of(e);
        Ok(())
    };
    let paired = loop {
        let mut buf = Vec::new();
        let ev = r
            .read_event_into(&mut buf)
            .map_err(|e| anyhow::anyhow!("XML error: {}", xml_err_text(&e)))?;
        match ev {
            Event::Start(e) => {
                take_root(&e)?;
                break true;
            }
            Event::Empty(e) => {
                take_root(&e)?;
                break false;
            }
            Event::Eof => bail!("no xml root"),
            Event::Decl(_) => {}
            e if is_ignorable(&e) => {}
            e => bail!("ADO cache part carries content before its root: {e:?}"),
        }
    };
    if !paired {
        expect_bare_tail(&mut r)?;
        bail!("an empty <xml> root carries no witnessed blocks");
    }
    let mut known = 0usize;
    // The schema allows each container once: a second one is an
    // unknown child, kept verbatim where it was read. Presence is
    // tracked by flag, not inferred from the parsed fields — a
    // `<s:Schema>` or `<rs:data>` that carries no attributes of its
    // own parses to empty lists and must not admit a twin.
    let (mut seen_schema, mut seen_data) = (false, false);
    while let Some(child) = next_val_child(&mut r, false)? {
        match child.name.as_str() {
            "s:Schema" if !seen_schema => {
                parse_cache_schema(&child, &mut out)?;
                seen_schema = true;
                known += 1;
            }
            "rs:data" if !seen_data => {
                parse_cache_data(&child, &mut out)?;
                seen_data = true;
                known += 1;
            }
            _ => out.raw.push((known, child.to_raw())),
        }
    }
    expect_bare_tail(&mut r)?;
    // The shape gate (see the doc comment): the writer always
    // re-serializes the witnessed block pair, so a cache without
    // both must not model.
    if !seen_schema || !seen_data {
        bail!(
            "the ADO cache does not carry the witnessed s:Schema/rs:data \
             blocks (other prefixes or absent blocks stay unmodeled)"
        );
    }
    Ok(out)
}

/// The `<s:Schema>` block: its `s:ElementType` and, through that, the
/// attribute types and the `s:extends` entry. A schema without its
/// element type is a shape the writer would fabricate — refused.
fn parse_cache_schema(child: &ValChild, out: &mut AdoCache) -> Result<()> {
    out.schema_attrs = child.attrs.clone();
    let Some(inner) = &child.inner else {
        bail!("the s:Schema block carries no s:ElementType");
    };
    let mut element_type: Option<ValChild> = None;
    val_children(inner, |c| {
        if c.name == "s:ElementType" && element_type.is_none() {
            element_type = Some(c);
        } else {
            out.schema_raw
                .push((element_type.is_some() as usize, c.to_raw()));
        }
        Ok(())
    })?;
    // The element type is collected and parsed after the loop — the
    // visitor closure holds the borrow until then.
    let Some(element_type) = element_type else {
        bail!("the s:Schema block carries no s:ElementType");
    };
    out.element_type_attrs = element_type.attrs;
    val_children(element_type.inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            "s:AttributeType" => {
                out.attribute_types.push(parse_cache_attribute_type(c)?);
            }
            "s:extends" if c.is_blank() && out.extends.is_none() => {
                out.extends = Some(c.attrs.clone());
            }
            // The count includes a parsed `s:extends`: the writer
            // counts it among the known children, so an unknown read
            // past it must record the higher count to replay after it.
            _ => out.element_type_raw.push((
                out.attribute_types.len() + out.extends.is_some() as usize,
                c.to_raw(),
            )),
        }
        Ok(())
    })?;
    Ok(())
}

/// One `<s:AttributeType>` of the schema block: its attributes, its
/// `<s:datatype>`, and anything else verbatim with its position
/// around the datatype (0 = before it, 1 = after).
fn parse_cache_attribute_type(c: ValChild) -> Result<CacheAttributeType> {
    let mut out = CacheAttributeType {
        attrs: c.attrs,
        ..Default::default()
    };
    val_children(c.inner.as_deref().unwrap_or(""), |d| {
        match d.name.as_str() {
            "s:datatype" if d.is_blank() && out.datatype.is_none() => {
                out.datatype = Some(d.attrs.clone());
            }
            _ => out.raw.push((out.datatype.is_some() as usize, d.to_raw())),
        }
        Ok(())
    })?;
    Ok(out)
}

/// The `<rs:data>` block: its rows.
fn parse_cache_data(child: &ValChild, out: &mut AdoCache) -> Result<()> {
    out.data_attrs = child.attrs.clone();
    val_children(child.inner.as_deref().unwrap_or(""), |c| {
        match c.name.as_str() {
            "z:row" if c.is_blank() => {
                out.rows.push(CacheRow { attrs: c.attrs });
            }
            _ => out.data_raw.push((out.rows.len(), c.to_raw())),
        }
        Ok(())
    })?;
    Ok(())
}
