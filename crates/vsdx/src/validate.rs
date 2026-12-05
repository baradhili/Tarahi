//! Package validation and repair (#361): the Open-and-Repair
//! diagnosis layer — every defect a named rule with a deterministic,
//! ordered output, never touching the save path. Two layers:
//!
//! - **Package rules** ([`validate_path`]) read the zip DIRECTLY, so a
//!   file that cannot parse at all (broken zip, missing content
//!   types, malformed XML) still gets a diagnosis: OPC integrity
//!   (`[Content_Types].xml` coverage, relationship resolution), XML
//!   well-formedness per part, then — when the model does parse — the
//!   reference rules over it.
//! - **Model rules** ([`validate_document`]): master references,
//!   per-sheet shape-ID uniqueness, page `BackPage` links.
//!
//! [`repair_package`] applies the safe, evidenced repairs (a missing
//! content-type entry, a dangling relationship pruned) to a package's
//! bytes and returns the fixed bytes beside the list of applied
//! repairs — the caller re-parses and re-opens, Visio's
//! Open-and-Repair flow. Anything deeper (broken zip, malformed XML)
//! needs the source; the untouched diagnostics say so.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::model::Document;
use crate::model::Shape;

/// One rule violation. `rule_id` is stable vocabulary
/// (`opc-dangling-rel`); severity maps to the report's sections
/// (errors block a clean open, warnings describe what a repair would
/// fix, info is observational).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub rule_id: &'static str,
    pub severity: Severity,
    /// The part the rule fired on ("" for package-level failures).
    pub part: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
}

/// One repair [`repair_package`] applied — the report dialog's rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedRepair {
    pub rule_id: &'static str,
    pub part: String,
    pub message: String,
}

/// One `<Relationship>` entry as written (Target unresolved,
/// TargetMode captured) — repair rebuilds parts from these verbatim.
struct RawRel {
    id: String,
    ty: String,
    target: String,
    external: bool,
}

// ---------------------------------------------------------------------------
// Package-level rules (read the zip directly)
// ---------------------------------------------------------------------------

/// Diagnose a package file: the zip/OPC/XML layers over the raw
/// parts, then the model rules when the document parses.
/// Deterministic — parts iterate in sorted (BTreeMap) order.
pub fn validate_path(path: &Path) -> Vec<Diagnostic> {
    match std::fs::read(path) {
        Ok(bytes) => validate_bytes(&bytes),
        Err(e) => vec![Diagnostic {
            rule_id: "io-read",
            severity: Severity::Error,
            part: String::new(),
            message: format!("cannot read {}: {e}", path.display()),
        }],
    }
}

/// [`validate_path`] over in-memory package bytes.
pub fn validate_bytes(bytes: &[u8]) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let parts = match read_parts(bytes) {
        Ok(parts) => parts,
        Err(message) => {
            out.push(Diagnostic {
                rule_id: "zip-open",
                severity: Severity::Error,
                part: String::new(),
                message,
            });
            return out;
        }
    };
    package_rules(&parts, &mut out);
    xml_rules(&parts, &mut out);
    // The model rules run only when the package parses — a structural
    // failure above already says why it cannot. A parse failure with
    // a CLEAN package report (a structurally fine zip whose model
    // still refuses: no pages relationship, an empty package) must
    // not read as "clean" — surface it as its own error.
    if !out.iter().any(|d| d.severity == Severity::Error) {
        match crate::parse::parse_bytes(bytes) {
            Ok(doc) => validate_document_into(&doc, &mut out),
            Err(e) => out.push(Diagnostic {
                rule_id: "parse-failed",
                severity: Severity::Error,
                part: String::new(),
                message: format!("the package does not parse: {e:#}"),
            }),
        }
    }
    out
}

/// Per-part expanded-size ceiling (a compressed part can declare a
/// gigabyte payload — the read must bound the allocation, the
/// archive-level read limits both validation and repair).
const PART_READ_LIMIT: u64 = 256 * 1024 * 1024;
/// Whole-archive expanded ceiling across every part.
const PACKAGE_READ_LIMIT: u64 = 1024 * 1024 * 1024;

/// The zip's parts, name → bytes, in sorted order (deterministic
/// reports). The central directory is the zip crate's own read; a
/// corrupt archive (or one whose parts expand past the read limits)
/// fails here with the `zip-open` rule upstream — a failure also
/// stops repair, so an over-limit package is never rewritten.
fn read_parts(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("zip: {e}"))?;
    let mut parts = BTreeMap::new();
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("zip entry {i}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map(|n| n.into_owned())
            .map_err(|e| format!("zip entry {i}: {e}"))?;
        let mut buf = Vec::new();
        let mut entry = std::io::Read::take(&mut entry, PART_READ_LIMIT + 1);
        std::io::Read::read_to_end(&mut entry, &mut buf)
            .map_err(|e| format!("reading {name}: {e}"))?;
        if buf.len() as u64 > PART_READ_LIMIT {
            return Err(format!(
                "part {name} expands beyond the {}-byte read limit",
                PART_READ_LIMIT
            ));
        }
        total += buf.len() as u64;
        if total > PACKAGE_READ_LIMIT {
            return Err(format!(
                "the package expands beyond the {}-byte read limit",
                PACKAGE_READ_LIMIT
            ));
        }
        parts.insert(name.trim_start_matches('/').to_string(), buf);
    }
    Ok(parts)
}

/// OPC package integrity: `[Content_Types].xml` coverage of every
/// part, and every relationship resolving to an existing part.
fn package_rules(parts: &BTreeMap<String, Vec<u8>>, out: &mut Vec<Diagnostic>) {
    let Some(ct) = parts.get("[Content_Types].xml") else {
        out.push(Diagnostic {
            rule_id: "opc-content-types-missing",
            severity: Severity::Error,
            part: "[Content_Types].xml".into(),
            message: "the package has no [Content_Types].xml part".into(),
        });
        return;
    };
    let (defaults, overrides) = match parse_content_types(&String::from_utf8_lossy(ct)) {
        Ok(v) => v,
        Err(message) => {
            out.push(Diagnostic {
                rule_id: "opc-content-types-malformed",
                severity: Severity::Error,
                part: "[Content_Types].xml".into(),
                message,
            });
            return;
        }
    };
    for (name, data) in parts {
        if name == "[Content_Types].xml" {
            continue;
        }
        let covered = overrides.contains_key(name.as_str())
            || name
                .rsplit('.')
                .next()
                .is_some_and(|ext| defaults.contains_key(&ext.to_ascii_lowercase()));
        if !covered {
            out.push(Diagnostic {
                rule_id: "opc-content-type-missing",
                severity: Severity::Error,
                part: name.clone(),
                message: format!(
                    "no content type covers this part ({} bytes{})",
                    data.len(),
                    if name.ends_with(".xml") || name.ends_with(".rels") {
                        " — looks like XML"
                    } else {
                        ""
                    }
                ),
            });
        }
    }
    // Every relationship of every .rels part resolves to a part —
    // the same class of defect #434 described (a page rId the rels
    // part never defined opens the page empty); here it is a
    // diagnosis, not an eprintln warning.
    for (name, data) in parts {
        if !name.ends_with(".rels") {
            continue;
        }
        let text = String::from_utf8_lossy(data).into_owned();
        let base = rels_base_dir(name);
        for rel in relationships_raw(&text) {
            if rel.external {
                continue; // web links are not package parts
            }
            let abs = resolve_rel_target(&base, &rel.target);
            if !parts.contains_key(&abs) {
                out.push(Diagnostic {
                    rule_id: "opc-dangling-rel",
                    severity: Severity::Error,
                    part: name.clone(),
                    message: format!(
                        "relationship {} targets {abs:?}, which the package does not contain",
                        rel.id
                    ),
                });
            }
        }
    }
}

/// `…/_rels/[file].rels` → the owning part's directory (`""` at the
/// package root).
fn rels_base_dir(rels_part: &str) -> String {
    match rels_part.rsplit_once("/_rels/") {
        Some((dir, _)) => dir.to_string(),
        None => String::new(),
    }
}

/// Resolve a relationship Target against its part's directory — the
/// same lexical walk `opc.rs` applies (no filesystem). A target
/// beginning with `/` is PACKAGE-ROOT-relative (OPC): the owning
/// part's directory does not apply to it.
fn resolve_rel_target(base: &str, target: &str) -> String {
    let root_relative = target.starts_with('/');
    let target = target.trim_start_matches('/');
    let mut stack: Vec<&str> = if base.is_empty() || root_relative {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    stack.join("/")
}

/// `<Relationship>` entries of a `.rels` document, as written. Local
/// names only, so a namespace-prefixed element (`<ns0:Relationship>`,
/// the Python ElementTree spelling #434 diagnosed) reads the same as
/// the canonical one.
fn relationships_raw(xml: &str) -> Vec<RawRel> {
    use quick_xml::events::Event;
    let mut out = Vec::new();
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    while let Ok(event) = r.read_event_into(&mut buf) {
        let e = match &event {
            Event::Start(e) | Event::Empty(e) => e,
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };
        if e.local_name().as_ref() != "Relationship" {
            buf.clear();
            continue;
        }
        let mut rel = RawRel {
            id: String::new(),
            ty: String::new(),
            target: String::new(),
            external: false,
        };
        for a in e.attributes().flatten() {
            let value = || {
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map(|v| v.into_owned())
                    .unwrap_or_default()
            };
            match a.key.as_ref() {
                "Id" => rel.id = value(),
                "Type" => rel.ty = value(),
                "Target" => rel.target = value(),
                "TargetMode" => rel.external = value().eq_ignore_ascii_case("external"),
                _ => {}
            }
        }
        out.push(rel);
        buf.clear();
    }
    out
}

/// XML well-formedness per textual part (quick-xml scan).
fn xml_rules(parts: &BTreeMap<String, Vec<u8>>, out: &mut Vec<Diagnostic>) {
    for (name, data) in parts {
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        if let Err(message) = check_well_formed(&String::from_utf8_lossy(data)) {
            out.push(Diagnostic {
                rule_id: "xml-malformed",
                severity: Severity::Error,
                part: name.clone(),
                message,
            });
        }
    }
}

/// A full pull-parse of the document — well-formedness plus the ONE
/// document element XML requires (quick-xml is not a validating
/// parser: `<a/><b/>` pulls clean, and a checker that only balances
/// tags would pass it).
fn check_well_formed(xml: &str) -> Result<(), String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut roots = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if stack.is_empty() {
                    roots += 1;
                }
                stack.push(e.name().as_ref().to_string());
            }
            Ok(Event::Empty(e)) => {
                if stack.is_empty() {
                    roots += 1;
                }
                let _ = e;
            }
            Ok(Event::End(e)) => {
                let name = e.name().as_ref().to_string();
                if stack.pop().as_deref() != Some(name.as_str()) {
                    return Err(format!(
                        "mismatched end tag </{name}> at offset {}",
                        r.buffer_position()
                    ));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("{e} at offset {}", r.buffer_position())),
            _ => {}
        }
        buf.clear();
    }
    if let Some(open) = stack.last() {
        return Err(format!("unclosed element <{open}>"));
    }
    match roots {
        1 => Ok(()),
        0 => Err("no document element".into()),
        n => Err(format!("{n} document elements (XML allows exactly one)")),
    }
}

/// The content-types read: extension defaults + part overrides.
type ContentTypes = (BTreeMap<String, String>, BTreeMap<String, String>);

/// Minimal `[Content_Types].xml` read (defaults + overrides); the
/// write path owns the authoritative parser, this reads for
/// diagnosis only.
fn parse_content_types(xml: &str) -> Result<ContentTypes, String> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut defaults = BTreeMap::new();
    let mut overrides = BTreeMap::new();
    let mut buf = Vec::new();
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() != "Default" && e.local_name().as_ref() != "Override" {
                    buf.clear();
                    continue;
                }
                let mut ext = None;
                let mut ct = None;
                let mut pn = None;
                for a in e.attributes().flatten() {
                    let value = || {
                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .map(|v| v.into_owned())
                            .map_err(|e| e.to_string())
                    };
                    match a.key.as_ref() {
                        "Extension" => ext = Some(value()?),
                        "ContentType" => ct = Some(value()?),
                        "PartName" => pn = Some(value()?),
                        _ => {}
                    }
                }
                match (e.local_name().as_ref(), ext, ct, pn) {
                    ("Default", Some(ext), Some(ct), _) => {
                        defaults.insert(ext.to_ascii_lowercase(), ct);
                    }
                    ("Override", _, Some(ct), Some(pn)) => {
                        overrides.insert(pn.trim_start_matches('/').to_string(), ct);
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("{e} at offset {}", r.buffer_position())),
            _ => {}
        }
        buf.clear();
    }
    Ok((defaults, overrides))
}

// ---------------------------------------------------------------------------
// Model rules (over a parsed document)
// ---------------------------------------------------------------------------

/// The reference rules over a parsed document — usable alone (a
/// successfully-opened drawing can still be diagnosed).
/// Deterministic: pages in model order, then masters.
pub fn validate_document(doc: &Document) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    validate_document_into(doc, &mut out);
    out
}

fn validate_document_into(doc: &Document, out: &mut Vec<Diagnostic>) {
    fn sheet_rules(label: &str, shapes: &[Shape], doc: &Document, out: &mut Vec<Diagnostic>) {
        // IDs are unique among SIBLINGS (Visio scopes sub-shape IDs
        // to their group) — one report per duplicated ID, not one per
        // occurrence.
        let mut seen = BTreeSet::new();
        for shape in shapes {
            if !seen.insert(shape.id) {
                out.push(Diagnostic {
                    rule_id: "ref-duplicate-shape-id",
                    severity: Severity::Warning,
                    part: label.to_string(),
                    message: format!("shape ID {} appears more than once", shape.id),
                });
            }
            if let Some(mid) = shape.master {
                if doc.master(mid).is_none() {
                    out.push(Diagnostic {
                        rule_id: "ref-master-missing",
                        severity: Severity::Warning,
                        part: label.to_string(),
                        message: format!(
                            "shape {} references master {mid}, which the masters index does not define",
                            shape.id
                        ),
                    });
                }
            }
            sheet_rules(label, &shape.sub_shapes, doc, out);
        }
    }
    for page in &doc.pages {
        let label = if page.part.is_empty() {
            format!("pages.xml#{}", page.name)
        } else {
            page.part.clone()
        };
        // A BackPage names a page ID in the same index (the #435
        // vocabulary — this layer reads the raw attr so a document no
        // model helper has seen still diagnoses).
        if let Some(back) = page
            .attrs
            .iter()
            .find(|(k, _)| k == "BackPage")
            .and_then(|(_, v)| v.parse::<i64>().ok())
        {
            if !doc.pages.iter().any(|p| p.id == back) {
                out.push(Diagnostic {
                    rule_id: "ref-backpage-missing",
                    severity: Severity::Warning,
                    part: label.clone(),
                    message: format!(
                        "page {} names BackPage {back}, which no page carries",
                        page.name
                    ),
                });
            }
        }
        sheet_rules(&label, &page.shapes, doc, out);
    }
    for m in &doc.masters {
        sheet_rules(&m.part, &m.shapes, doc, out);
    }
}

/// The `.rels` part name owning `part` (`_rels/.rels` at the root).
fn rels_name_for(part: &str) -> String {
    match part.rfind('/') {
        Some(i) => format!("{}/_rels/{}.rels", &part[..i], &part[i + 1..]),
        None => format!("_rels/{part}.rels"),
    }
}

/// The parts a repair must never drop, beside whether the discovery
/// itself was CLEAN (every rels part it consulted parsed — a
/// malformed root rels yields an unreliable set, and the caller must
/// not drop anything on it). Protected: the main document part and
/// the pages/masters indexes it points at — dropping one of those
/// leaves no document to reopen (everything else — a malformed page
/// or master part — opens empty in its absence, the stencil-page
/// semantics `parse` already carries).
fn index_parts(parts: &BTreeMap<String, Vec<u8>>) -> (BTreeSet<String>, bool) {
    let mut keep = BTreeSet::new();
    let Some(root_rels) = parts.get("_rels/.rels") else {
        return (keep, false); // no root rels: nothing discoverable
    };
    let root_text = String::from_utf8_lossy(root_rels).into_owned();
    // A malformed root rels parses only a prefix — the protected set
    // would be arbitrarily incomplete.
    if check_well_formed(&root_text).is_err() {
        return (keep, false);
    }
    let mut clean = true;
    for rel in relationships_raw(&root_text) {
        // The main part: the `/document` relationship of the package
        // root (how `parse::find_main_part` locates it).
        if rel.external || rel.ty.rsplit('/').next() != Some("document") {
            continue;
        }
        let doc = resolve_rel_target("", &rel.target);
        if !parts.contains_key(&doc) {
            continue;
        }
        keep.insert(doc.clone());
        let doc_rels = rels_name_for(&doc);
        if let Some(raw) = parts.get(&doc_rels) {
            let doc_text = String::from_utf8_lossy(raw).into_owned();
            // Same rule one level down: a malformed doc rels cannot
            // be trusted to name the indexes.
            if check_well_formed(&doc_text).is_err() {
                clean = false;
                continue;
            }
            for rel in relationships_raw(&doc_text) {
                if rel.external {
                    continue;
                }
                let suffix = rel.ty.rsplit('/').next().unwrap_or("");
                if suffix == "pages" || suffix == "masters" {
                    let target = resolve_rel_target(&rels_base_dir(&doc_rels), &rel.target);
                    if parts.contains_key(&target) {
                        keep.insert(target);
                    }
                }
            }
        }
    }
    (keep, clean)
}

// ---------------------------------------------------------------------------
// Repair
// ---------------------------------------------------------------------------

/// Apply the safe, evidenced repairs to a package's bytes:
///
/// - a part whose XML is malformed is DROPPED (with its rels part
///   and content-type override) unless it is a structural index —
///   a missing page/master part opens empty, the same semantics
///   stencils already rely on;
/// - a part with no content-type coverage gains an `Override` entry
///   (typed by extension, Visio's own part vocabulary);
/// - a relationship whose target is missing from the package (dropped
///   above, or absent from the start) is pruned from its `.rels`
///   part.
///
/// Returns the repaired bytes (the input bytes when nothing applied)
/// and the list of applied repairs for the report. The main document
/// part and the pages/masters indexes are never dropped — a malformed
/// one of those stays a reported error; the broken zip case the
/// caller's diagnostics already own.
pub fn repair_package(bytes: &[u8]) -> (Vec<u8>, Vec<AppliedRepair>) {
    let mut applied = Vec::new();
    let Ok(mut parts) = read_parts(bytes) else {
        // The caller's validate_* already reported the zip failure —
        // nothing here can be applied.
        return (bytes.to_vec(), applied);
    };
    // The no-op promise (checked before the rewrite below): nothing
    // applied means nothing rewritten — a healthy package's bytes
    // come back identical (every mutation records itself in
    // `applied`, so empty means unchanged).
    // -- malformed parts --------------------------------------------------
    // Drops run ONLY on a clean structural discovery: a malformed
    // `_rels/.rels` (or the document part's own rels) makes the
    // protected set unreliable, and an unreliable set could name the
    // main document part as droppable (CodeRabbit round 2).
    let (protected, discovery_ok) = index_parts(&parts);
    let malformed: Vec<(String, String)> = if discovery_ok {
        parts
            .iter()
            .filter_map(|(name, data)| {
                // Droppable: an ordinary XML part outside the structural
                // indexes. NEVER a `.rels` part — `_rels/.rels` malformed
                // would strand the package-to-document relationship
                // itself (the error stays reported; repair just cannot
                // help), and a malformed structural-index rels strands
                // the index the same way.
                if !name.ends_with(".xml")
                    || name == "[Content_Types].xml"
                    || protected.contains(name)
                {
                    return None;
                }
                check_well_formed(&String::from_utf8_lossy(data))
                    .err()
                    .map(|message| (name.clone(), message))
            })
            .collect()
    } else {
        Vec::new()
    };
    for (name, why) in &malformed {
        applied.push(AppliedRepair {
            rule_id: "xml-malformed",
            part: name.clone(),
            message: format!("dropped the part ({why})"),
        });
        parts.remove(name);
        // The dropped part's own rels goes with it (its content-type
        // override is stripped by the unified pass below).
        parts.remove(&rels_name_for(name));
    }
    // -- content types (one unified pass) ---------------------------------
    // Stale overrides (their part dropped above) and missing coverage
    // are fixed by REBUILDING the part from its parsed entries — no
    // string surgery on the original bytes (a paired-spelling
    // `<Override></Override>` or a trailing comment used to defeat
    // the substring edits, CodeRabbit round 2). The rebuilt document
    // carries the canonical content-types namespace, so additions are
    // real OPC declarations whatever prefix the source used.
    if let Some(ct) = parts.get("[Content_Types].xml") {
        let text = String::from_utf8_lossy(ct).into_owned();
        if let Ok((defaults, overrides)) = parse_content_types(&text) {
            let mut overrides = overrides;
            let mut changed = false;
            // A leftover Override names a part that no longer exists.
            let stale: Vec<String> = overrides
                .keys()
                .filter(|pn| !parts.contains_key(pn.as_str()))
                .cloned()
                .collect();
            for pn in &stale {
                overrides.remove(pn);
                changed = true;
            }
            // Parts iterate sorted, so the additions land in the same
            // order a fresh package would carry.
            let missing: Vec<String> = parts
                .keys()
                .filter(|name| {
                    **name != "[Content_Types].xml"
                        && !overrides.contains_key(name.as_str())
                        && !name
                            .rsplit('.')
                            .next()
                            .is_some_and(|ext| defaults.contains_key(&ext.to_ascii_lowercase()))
                })
                .cloned()
                .collect();
            for name in &missing {
                let ct = sniff_content_type(name);
                overrides.insert(name.clone(), ct.to_string());
                changed = true;
                applied.push(AppliedRepair {
                    rule_id: "opc-content-type-missing",
                    part: name.clone(),
                    message: format!("added a content-type override ({ct})"),
                });
            }
            if changed {
                let rebuilt = rebuild_content_types(&defaults, &overrides);
                parts.insert("[Content_Types].xml".to_string(), rebuilt.into_bytes());
            }
        }
    }
    // -- dangling relationships -------------------------------------------
    for rels_name in parts
        .keys()
        .filter(|n| n.ends_with(".rels"))
        .cloned()
        .collect::<Vec<_>>()
    {
        let text = String::from_utf8_lossy(&parts[&rels_name]).into_owned();
        // A MALFORMED rels part is never rebuilt: the raw reader
        // returns only the prefix that parsed, and rebuilding from
        // that would silently discard the unparsed tail — a repair
        // beyond what the evidence supports (CodeRabbit round 2).
        // Its diagnostic stands; only well-formed parts get pruned.
        if check_well_formed(&text).is_err() {
            continue;
        }
        let base = rels_base_dir(&rels_name);
        let all = relationships_raw(&text);
        let keep: Vec<&RawRel> = all
            .iter()
            .filter(|rel| {
                if rel.external {
                    return true;
                }
                let abs = resolve_rel_target(&base, &rel.target);
                if parts.contains_key(&abs) {
                    true
                } else {
                    applied.push(AppliedRepair {
                        rule_id: "opc-dangling-rel",
                        part: rels_name.clone(),
                        message: format!(
                            "pruned relationship {} (target {abs:?} is missing)",
                            rel.id
                        ),
                    });
                    false
                }
            })
            .collect();
        if keep.len() != all.len() {
            let rebuilt = rebuild_rels(&keep);
            parts.insert(rels_name, rebuilt.into_bytes());
        }
    }
    if applied.is_empty() {
        return (bytes.to_vec(), Vec::new());
    }
    let mut w = std::io::Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut w);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &parts {
            if zw.start_file(name.as_str(), opts).is_err() {
                return (bytes.to_vec(), applied); // keep the original bytes
            }
            use std::io::Write as _;
            if zw.write_all(data).is_err() {
                return (bytes.to_vec(), applied);
            }
        }
        if zw.finish().is_err() {
            return (bytes.to_vec(), applied);
        }
    }
    (w.into_inner(), applied)
}

/// A content-type guess for a coverage repair — Visio's own part
/// vocabulary, keyed to the part's ROLE (the pages/masters INDEX
/// parts carry the plural `pages+xml`/`masters+xml` types; a page or
/// master CONTENT part carries the singular — Visio drops a page
/// declared with the index type, #345), XML as the generic fallback.
fn sniff_content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "rels" => "application/vnd.openxmlformats-package.relationships+xml",
        "xml" => {
            if name == "visio/document.xml" {
                "application/vnd.ms-visio.drawing.main+xml"
            } else if name.ends_with("/pages/pages.xml") || name == "pages/pages.xml" {
                "application/vnd.ms-visio.pages+xml"
            } else if name.starts_with("visio/pages/") {
                "application/vnd.ms-visio.page+xml"
            } else if name.ends_with("/masters/masters.xml") || name == "masters/masters.xml" {
                "application/vnd.ms-visio.masters+xml"
            } else if name.starts_with("visio/masters/") {
                "application/vnd.ms-visio.master+xml"
            } else {
                "application/xml"
            }
        }
        "png" => "image/png",
        "jpeg" | "jpg" => "image/jpeg",
        "gif" => "image/gif",
        "tif" | "tiff" => "image/tiff",
        _ => "application/octet-stream",
    }
}

/// Rebuild `[Content_Types].xml` from its parsed entries — the
/// canonical content-types namespace (so added overrides are real OPC
/// declarations whatever prefix the source document used, CodeRabbit
/// round 2), entries sorted, attribute values escaped.
fn rebuild_content_types(
    defaults: &BTreeMap<String, String>,
    overrides: &BTreeMap<String, String>,
) -> String {
    let mut out = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#);
    for (ext, ct) in defaults {
        let _ = write!(
            out,
            r#"<Default Extension="{}" ContentType="{}"/>"#,
            xml_attr_escape(ext),
            xml_attr_escape(ct)
        );
    }
    for (pn, ct) in overrides {
        let _ = write!(
            out,
            r#"<Override PartName="/{}" ContentType="{}"/>"#,
            xml_attr_escape(pn),
            xml_attr_escape(ct)
        );
    }
    out.push_str("</Types>");
    out
}

/// Escape a string for an XML attribute value — repair re-serializes
/// values the reader has already entity-DECODED (a target carrying a
/// literal quote or ampersand must not corrupt the rebuilt part).
fn xml_attr_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Rebuild a `.rels` part from its kept entries — the canonical
/// unprefixed spelling, original order preserved, attribute values
/// escaped (they were read entity-decoded).
fn rebuild_rels(entries: &[&RawRel]) -> String {
    let mut out = String::from(r#"<?xml version="1.0" encoding="utf-8" standalone="yes"?>"#);
    out.push_str(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for rel in entries {
        let mode = if rel.external {
            r#" TargetMode="External""#
        } else {
            ""
        };
        let _ = write!(
            out,
            r#"<Relationship Id="{}" Type="{}" Target="{}"{mode}/>"#,
            xml_attr_escape(&rel.id),
            xml_attr_escape(&rel.ty),
            xml_attr_escape(&rel.target)
        );
    }
    out.push_str("</Relationships>");
    out
}
