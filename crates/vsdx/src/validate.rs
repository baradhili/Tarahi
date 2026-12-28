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
//! [`repair_package`] applies the safe, evidenced repairs to a
//! package's bytes and returns the fixed bytes beside the list of
//! applied repairs — the caller re-parses and re-opens, Visio's
//! Open-and-Repair flow. What repair CAN do: drop a malformed
//! NON-STRUCTURAL XML part (a damaged page reopens EMPTY — a
//! destructive salvage, reported per part), rebuild a decodable
//! well-formed `[Content_Types].xml`, and prune dangling
//! relationships from well-formed rels parts. What it leaves alone:
//! malformed structural parts (the document, the pages/masters
//! indexes, every `.rels` part) and broken zips — those need the
//! source; the untouched diagnostics say so.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::formula::{cell_references, parse_check, CellRef, SheetQual};
use crate::model::Cell;
use crate::model::Document;
use crate::model::Master;
use crate::model::Page;
use crate::model::Row;
use crate::model::Section;
use crate::model::Shape;
use crate::model::Sheet;
use crate::model::SheetChild;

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
    /// Whether the OPENER reads this entry — the shared eligibility
    /// rule ([`crate::opc::RelAttrs::is_read`]). A string field is
    /// empty for a MISSING attribute and for a present-but-empty one
    /// alike; the opener tells them apart (`Id=""` is read), so the
    /// verdict is recorded off the shared reader.
    opener_reads: bool,
}

// ---------------------------------------------------------------------------
// Package-level rules (read the zip directly)
// ---------------------------------------------------------------------------

/// Diagnose a package file: the zip/OPC/XML layers over the raw
/// parts, then the model rules when the document parses.
/// Deterministic — parts iterate in sorted (BTreeMap) order.
pub fn validate_path(path: &Path) -> Vec<Diagnostic> {
    match read_package_bytes(path) {
        Ok(bytes) => validate_bytes(&bytes),
        Err(message) => vec![Diagnostic {
            rule_id: "io-read",
            severity: Severity::Error,
            part: String::new(),
            message,
        }],
    }
}

/// Read a package file under [`FILE_READ_LIMIT`] — the bound applies
/// to the bytes actually READ (a `take`d stream), so a file that
/// grows past the limit after any metadata check still fails
/// (CodeRabbit round 4). Both [`validate_path`] and the CLI's
/// validate entry point read through here: neither loads an
/// over-limit file into memory to learn it is over the limit.
pub fn read_package_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let cannot = |e: String| format!("cannot read {}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(|e| cannot(e.to_string()))?;
    let mut buf = Vec::new();
    let mut limited = std::io::Read::take(file, FILE_READ_LIMIT + 1);
    std::io::Read::read_to_end(&mut limited, &mut buf).map_err(|e| cannot(e.to_string()))?;
    if buf.len() as u64 > FILE_READ_LIMIT {
        return Err(format!(
            "{} is larger than the {}-byte read limit",
            path.display(),
            FILE_READ_LIMIT
        ));
    }
    Ok(buf)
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
    let manifest = read_manifest(&parts);
    package_rules(&parts, &manifest, &mut out);
    xml_rules(&parts, &manifest, &mut out);
    index_rel_rules(&parts, &mut out);
    // Release this expanded inventory before the model parse builds
    // its own from the same bytes — both alive peaked at twice the
    // archive's expanded size on a large drawing (CodeRabbit round
    // 6); every rule above has finished with `parts` by here.
    drop(parts);
    // The model rules run whenever the package still parses — a
    // package defect that does not block parsing (an uncovered
    // unreferenced part) must not hide the reference warnings. A
    // parse FAILURE adds its own error only when no earlier error
    // already explains it (CodeRabbit round 3). `xml-illegal-char`
    // cannot explain one (#617): the opener reads those parts
    // leniently — the raw characters never blocked opening — so a
    // package whose document root is ALSO damaged must still say why
    // it cannot open, not point at page text alone (CodeRabbit on
    // #661).
    match crate::parse::parse_bytes(bytes) {
        Ok(doc) => validate_document_into(&doc, &mut out),
        Err(e) => {
            let explained = out
                .iter()
                .any(|d| d.severity == Severity::Error && d.rule_id != "xml-illegal-char");
            if !explained {
                out.push(Diagnostic {
                    rule_id: "parse-failed",
                    severity: Severity::Error,
                    part: String::new(),
                    message: format!("the package does not parse: {e:#}"),
                });
            }
        }
    }
    out
}

/// The whole-file read ceiling for [`validate_path`] — the expanded
/// archive limits apply once the zip opens; this one bounds the read
/// itself (matches the whole-archive limit).
const FILE_READ_LIMIT: u64 = 1024 * 1024 * 1024;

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
    // EXACT duplicate names collapse inside the archive reader (the
    // locked zip's central-directory map is name-keyed, round 9 on
    // #361 — the round-8 refutation read a different minor's source),
    // so the fold check below cannot see them; `archive.len()` counts
    // the survivors only, and one payload would silently vanish from
    // an unrelated repair. The archive's own duplicate count catches
    // the pair before the loop.
    if archive.has_duplicate_names() {
        return Err("two zip entries share one exact name".to_string());
    }
    let mut parts = BTreeMap::new();
    let mut seen_folds = BTreeSet::new();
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
        // The per-entry cap is the SMALLER of the part limit and the
        // archive budget still unspent (CodeRabbit round 4): with the
        // part limit alone, entries after a 900 MiB one could still
        // expand a further 256 MiB before the aggregate check fired.
        // An entry ending exactly at either limit still passes.
        let remaining = PACKAGE_READ_LIMIT.saturating_sub(total);
        let cap = PART_READ_LIMIT.min(remaining);
        let mut limited = std::io::Read::take(&mut entry, cap + 1);
        std::io::Read::read_to_end(&mut limited, &mut buf)
            .map_err(|e| format!("reading {name}: {e}"))?;
        if buf.len() as u64 > cap {
            return Err(if remaining < PART_READ_LIMIT {
                format!(
                    "the package expands beyond the {}-byte read limit",
                    PACKAGE_READ_LIMIT
                )
            } else {
                format!(
                    "part {name} expands beyond the {}-byte read limit",
                    PART_READ_LIMIT
                )
            });
        }
        total += buf.len() as u64;
        // Two entries folding to one OPC part name (`/visio/x.xml`
        // beside `visio/x.xml`, or `PAGE1.xml` beside `page1.xml` —
        // OPC names compare ASCII-case-insensitively) must not
        // silently discard a payload: the inventory would keep one
        // while the opener could still select the other through its
        // exact-first lookup, and an unrelated repair would write
        // only the survivor without reporting the loss (CodeRabbit
        // rounds 5 and 6). The collision fails the read: the
        // `zip-open` diagnostic owns it and repair is a no-op.
        let key = name.trim_start_matches('/').to_string();
        if !seen_folds.insert(key.to_ascii_lowercase()) {
            return Err(format!(
                "two entries fold to the same OPC part name {key:?}"
            ));
        }
        parts.insert(key, buf);
    }
    Ok(parts)
}

/// The content-types manifest, read once and shared by the package,
/// XML, and repair passes.
#[derive(Clone)]
enum Manifest {
    /// No `[Content_Types].xml` part at all.
    Absent,
    /// Present but not decodable (the encoding rule reports it).
    Undecodable,
    /// Present, decodable, but not a readable declarations stream.
    Malformed(String),
    Ready(ContentTypes),
}

/// Read the package's content-types manifest.
fn read_manifest(parts: &BTreeMap<String, Vec<u8>>) -> Manifest {
    match parts.get("[Content_Types].xml") {
        None => Manifest::Absent,
        Some(raw) => match decode_xml(raw) {
            Err(_) => Manifest::Undecodable,
            Ok(text) => match parse_content_types(&text) {
                Ok(v) => Manifest::Ready(v),
                Err(message) => Manifest::Malformed(message),
            },
        },
    }
}

/// The manifest entries when the part is safe to REBUILD from —
/// decodable, well-formed, and parseable. [`read_manifest`] accepts
/// a prefix-parseable stream for diagnosis; the repair pass must
/// not, because the rebuild would silently discard the unparsed
/// tail (CodeRabbit rounds 4 and 5).
fn manifest_rebuildable(parts: &BTreeMap<String, Vec<u8>>) -> Option<ContentTypes> {
    let raw = parts.get("[Content_Types].xml")?;
    let text = decode_xml(raw).ok()?;
    check_well_formed(&text).ok()?;
    // Only a manifest the serializer can re-emit WHOLE is rebuilt
    // (round 8, the rels safeguard): `rebuild_content_types`
    // serializes exactly Default/Override entries under a canonical
    // root — a comment documenting a custom override used to be
    // silently deleted by an unrelated coverage repair.
    if !ct_rebuildable(&text) {
        return None;
    }
    parse_content_types(&text).ok()
}

/// Whether a content-types stream carries ONLY what
/// [`rebuild_content_types`] can re-emit: the declaration, the
/// `Types` root (OPC content-types namespace, any prefix, nothing
/// but namespace declarations), and direct Default/Override
/// children in that namespace.
fn ct_rebuildable(xml: &str) -> bool {
    use quick_xml::events::Event;
    const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut bindings: Vec<(String, String)> = Vec::new();
    let mut depth = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Decl(_)) => {}
            Ok(Event::Text(t)) => {
                if !t.as_ref().bytes().all(|b| b.is_ascii_whitespace()) {
                    return false;
                }
            }
            Ok(Event::Start(e)) => {
                if depth == 0 {
                    bindings = crate::opc::ns_bindings(&e);
                    let name = e.name();
                    let qname: &str = name.as_ref();
                    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
                    if local != "Types"
                        || crate::opc::resolve_ns(qname, &bindings).as_deref() != Some(CT_NS)
                    {
                        return false;
                    }
                    for a in e.attributes().flatten() {
                        let key = a.key.as_ref();
                        if key != "xmlns" && !key.starts_with("xmlns:") {
                            return false; // an extension attribute
                        }
                    }
                } else if depth == 1 {
                    if !ct_declaration_ok(&e, &bindings, CT_NS) {
                        return false;
                    }
                } else {
                    return false; // nested markup under a declaration
                }
                depth += 1;
            }
            Ok(Event::Empty(e)) => {
                if depth == 0 {
                    let empty_bindings = crate::opc::ns_bindings(&e);
                    let name = e.name();
                    let qname: &str = name.as_ref();
                    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
                    if local != "Types"
                        || crate::opc::resolve_ns(qname, &empty_bindings).as_deref() != Some(CT_NS)
                    {
                        return false;
                    }
                    for a in e.attributes().flatten() {
                        let key = a.key.as_ref();
                        if key != "xmlns" && !key.starts_with("xmlns:") {
                            return false;
                        }
                    }
                } else if depth == 1 {
                    if !ct_declaration_ok(&e, &bindings, CT_NS) {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            // Comments, PIs, CDATA — real markup the rebuild drops.
            Ok(_) => return false,
            Err(_) => return false,
        }
        buf.clear();
    }
    true
}

/// One direct child of the Types root is a Default or Override in
/// the content-types namespace (any prefix) with only the attributes
/// the serializer re-emits — and with the attributes its kind is
/// read by: the manifest read takes a Default by Extension and
/// ContentType, an Override by PartName and ContentType, so a
/// declaration missing one would be dropped by the very parse the
/// rebuild serializes from. An Override carrying an Extension is
/// refused for the same reason: the opener reads that as a Default,
/// this read as nothing.
fn ct_declaration_ok(
    e: &quick_xml::events::BytesStart,
    root_bindings: &[(String, String)],
    ns: &str,
) -> bool {
    let mut in_scope = root_bindings.to_vec();
    for (prefix, uri) in crate::opc::ns_bindings(e) {
        match in_scope.iter_mut().find(|(p, _)| *p == prefix) {
            Some(slot) => slot.1 = uri,
            None => in_scope.push((prefix, uri)),
        }
    }
    let name = e.name();
    let qname: &str = name.as_ref();
    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
    if !matches!(local, "Default" | "Override")
        || crate::opc::resolve_ns(qname, &in_scope).as_deref() != Some(ns)
    {
        return false;
    }
    let mut seen = BTreeSet::new();
    let mut pn_value: Option<String> = None;
    for a in e.attributes() {
        let Ok(a) = a else {
            return false;
        };
        let key = a.key.as_ref();
        if !seen.insert(key.to_string()) {
            return false; // a duplicated attribute
        }
        let known = matches!(key, "Extension" | "ContentType" | "PartName")
            || key == "xmlns"
            || key.starts_with("xmlns:");
        if !known {
            return false; // an attribute the serializer drops
        }
        if key == "PartName" {
            // The value the rebuild would re-emit: one that does not
            // decode cannot be re-emitted at all, so the stream is
            // not rebuildable (the parse binds the empty string —
            // a rebuild would write `PartName="/"`).
            match a.normalized_value(quick_xml::XmlVersion::Implicit1_0) {
                Ok(v) => pn_value = Some(v.into_owned()),
                Err(_) => return false,
            }
        }
    }
    let has = |k: &str| seen.contains(k);
    match local {
        // Each kind carries its OWN attributes and no stray one from
        // the other (CodeRabbit round 3 on #490): a Default with a
        // PartName kinds as the extension's Default in the shared
        // lenient reading but is not strict drop evidence — and the
        // rebuild used to silently DROP the stray attribute,
        // laundering the declaration into evidence it never was. And
        // the Override's name is ABSOLUTE (CodeRabbit on PR #602): a
        // relative `PartName="payload.dat"` is one more lenience of
        // the opener's trim, and a rebuild that re-emitted it with
        // the synthesized `/` laundered it exactly the same way.
        "Default" => has("Extension") && has("ContentType") && !has("PartName"),
        _ => {
            !has("Extension")
                && has("PartName")
                && has("ContentType")
                && pn_value.is_some_and(|pn| pn.starts_with('/'))
        }
    }
}

/// A `.rels` sidecar part — extension case-insensitively
/// (`PAGE1.xml.RELS` is the same class, CodeRabbit round 6).
fn is_rels_part(name: &str) -> bool {
    part_ext(name).is_some_and(|e| e.eq_ignore_ascii_case("rels"))
}

/// Whether a NAME alone says XML — the fallback ONLY when no
/// readable manifest exists at all (a missing, malformed, or
/// undecodable one): there the name is all the evidence there is.
/// Under a readable manifest a part nothing covers is not XML by its
/// name (#487) — the coverage rule reports the gap instead.
fn name_says_xml(name: &str) -> bool {
    part_ext(name).is_some_and(|e| {
        let folded = e.to_ascii_lowercase();
        folded == "xml" || folded == "rels"
    })
}

/// The XML-membership verdict for every part under a readable
/// manifest, lowercased part name → verdict (CodeRabbit rounds 5
/// and 6): the part's own declaration — its Override (exact, else a
/// single folded declaration), else its extension Default — decides.
/// `application/xml` and `+xml` types are XML whatever the name
/// (`sheet.dat` with a page-XML Default is scanned); an explicit
/// non-XML type keeps a part OUT even with an XML name (`payload.xml`
/// typed octet-stream is binary). A part NOTHING declares is not XML
/// (#487): its name is not evidence under a readable manifest — the
/// coverage rule reports the gap — and neither is a CONTESTED
/// Override group ([`crate::opc::override_voice`]), which also blocks
/// the extension Default: the part has declarations, and they
/// disagree — an exact collision included (#481), whose survivor a
/// keyed insert used to pose as the group's settled word. A Default
/// group is read by the opener's own deterministic pick — a group of
/// duplicates reads last-wins, as the keyed map always read it.
fn xml_membership(
    parts: &BTreeMap<String, Vec<u8>>,
    manifest: &Manifest,
) -> BTreeMap<String, bool> {
    let mut membership = BTreeMap::new();
    if let Manifest::Ready(maps) = manifest {
        for name in parts.keys() {
            let declared = if let Some(group) = maps.overrides.get(&name.to_ascii_lowercase()) {
                // An Override group speaks alone — and a contested one
                // says nothing the Default may repair: one of the two
                // disagreeing words is that the part is binary.
                match crate::opc::override_voice(group, name) {
                    Some(crate::opc::CtVoice::Settled(ct)) => Some(ct),
                    _ => None,
                }
            } else {
                part_ext(name).and_then(|e| {
                    let group = maps.defaults.get(&e.to_ascii_lowercase())?;
                    // A Default group disputing the types it carries
                    // says nothing, like a contested Override group —
                    // one of its words is that the part is binary
                    // (#481). Otherwise the opener's own pick —
                    // last-wins over duplicates — is the reading: an
                    // EMPTY ContentType stays not-usable cover (#483's
                    // saved shape reads exactly as the opener takes
                    // it).
                    (disputed_default_words(group).len() <= 1)
                        .then(|| crate::opc::group_pick(group))?
                })
            };
            let verdict = match declared {
                Some(t) => xml_media_type(t),
                // Undeclared or contested: NOT XML. The name is the
                // fallback only when no readable manifest exists
                // ([`part_is_xml`]).
                None => false,
            };
            membership.insert(name.to_ascii_lowercase(), verdict);
        }
    }
    membership
}

/// Whether a content type is an XML media type — the membership test
/// under a readable manifest. Media types are case-insensitive
/// tokens, and `text/xml` is XML exactly like `application/xml`
/// (round 7).
fn xml_media_type(ct: &str) -> bool {
    let folded = ct.to_ascii_lowercase();
    folded == "application/xml" || folded == "text/xml" || folded.ends_with("+xml")
}

/// The opener's own reading of a part's declarations, as a DROP veto
/// (CodeRabbit round 2 on #490): the strict view alone must not
/// delete a part the opener reads as BINARY — a lenient Override the
/// strict maps never saw, winning over the direct XML Default beside
/// it — or one whose declarations the opener reads as CONTESTED.
/// Deletion needs both readings' agreement; an EMPTY settled word
/// types nothing and vetoes the same way. Protection already follows
/// the widest reading; this is its destructive dual's other half.
///
/// CONTESTED reaches further than the Override groups (CodeRabbit
/// round 3 on #490): a Default group whose declarations DISAGREE — a
/// canonical `DAT` XML beside a lenient foreign-namespace `dat`
/// binary, folded to one key — settles for the opener by its
/// deterministic pick, and that pick is a way THROUGH a package that
/// must open, not agreement. The pick never authorizes a deletion.
fn opener_vetoes_drop(manifest: &Manifest, part: &str) -> bool {
    let Manifest::Ready(maps) = manifest else {
        return false;
    };
    let folded = part.to_ascii_lowercase();
    if let Some(group) = maps.overrides.get(&folded) {
        // An Override group speaks ALONE: it shadows the extension
        // Default in the opener's own precedence
        // (`effective_content_type`), so disagreeing dat Defaults
        // must not veto a part whose exact Override settles it
        // (CodeRabbit on PR #602) — the drop verdict is the
        // Override's, contested or binary as it may be.
        return match crate::opc::override_voice(group, part) {
            Some(crate::opc::CtVoice::Contested) => true,
            _ => matches!(
                maps.effective_content_type(part),
                Some(ct) if !xml_media_type(ct)
            ),
        };
    }
    // No Override speaks: the extension Default's own dispute is the
    // disagreement the opener carries.
    let ext = part.rsplit('.').next().unwrap_or(part);
    if let Some(group) = maps.defaults.get(&ext.to_ascii_lowercase()) {
        if disputed_default_words(group).len() > 1 {
            return true;
        }
    }
    matches!(
        maps.effective_content_type(part),
        Some(ct) if !xml_media_type(ct)
    )
}

/// Whether a part belongs in the XML scan (and the repair drop
/// pass), by its membership verdict — [`xml_membership`] under a
/// readable manifest, the name when nothing better is known.
///
/// A relationship sidecar and the manifest are XML by ROLE, whatever
/// the manifest declares them: the opener parses both without asking
/// the content type, so a `rels` Default typed octet-stream cannot
/// take an ill-formed sidecar out of the scan — nothing else reports
/// one. (The drop pass keeps its own exemption for both.)
fn part_is_xml(name: &str, membership: &BTreeMap<String, bool>) -> bool {
    is_rels_part(name)
        || name == "[Content_Types].xml"
        || membership
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or_else(|| name_says_xml(name))
}

/// OPC package integrity: `[Content_Types].xml` coverage of every
/// part, and every relationship resolving to an existing part.
fn package_rules(
    parts: &BTreeMap<String, Vec<u8>>,
    manifest: &Manifest,
    out: &mut Vec<Diagnostic>,
) {
    // An unreadable manifest skips ONLY the coverage checks
    // (CodeRabbit round 5): a dangling relationship is an
    // independent defect and still reports beside it.
    match manifest {
        Manifest::Absent => out.push(Diagnostic {
            rule_id: "opc-content-types-missing",
            severity: Severity::Error,
            part: "[Content_Types].xml".into(),
            message: "the package has no [Content_Types].xml part".into(),
        }),
        Manifest::Malformed(message) => out.push(Diagnostic {
            rule_id: "opc-content-types-malformed",
            severity: Severity::Error,
            part: "[Content_Types].xml".into(),
            message: message.clone(),
        }),
        // An undecodable manifest is `xml_rules`' encoding rule to
        // report; coverage cannot be judged through the replacement
        // characters a lossy decode would invent.
        Manifest::Undecodable => {}
        Manifest::Ready(maps) => {
            // One case-folded declaration index for the whole pass — a
            // per-part scan of the override keys made coverage
            // quadratic in the inventory (CodeRabbit round 4).
            for (name, data) in parts {
                if name == "[Content_Types].xml" {
                    continue;
                }
                if let Some(group) = maps.overrides.get(&name.to_ascii_lowercase()) {
                    // Covered by an Override — but a group of
                    // declarations that DISAGREE beyond any exact
                    // settlement leaves the content type unresolved
                    // (#487; an exact collision joins the dispute,
                    // #481): the dispute itself is the report, not a
                    // verdict either side could lend the XML scan or
                    // the repair drop.
                    if matches!(
                        crate::opc::override_voice(group, name),
                        Some(crate::opc::CtVoice::Contested)
                    ) {
                        let mut types: Vec<String> = group
                            .iter()
                            .map(|(_, ct)| ct.to_ascii_lowercase())
                            .collect();
                        types.sort_unstable();
                        types.dedup();
                        out.push(Diagnostic {
                            rule_id: "opc-content-type-contested",
                            severity: Severity::Error,
                            part: name.clone(),
                            message: format!(
                                "colliding Override declarations disagree ({}) — the content type is unresolved",
                                types.join(" vs ")
                            ),
                        });
                    }
                } else {
                    match part_ext(name)
                        .and_then(|ext| maps.defaults.get(&ext.to_ascii_lowercase()))
                    {
                        // Covered by a Default — unless the extension's
                        // declarations disagree over the types they
                        // actually carry (#481): the extension stays
                        // covered, so no gap report, but no side's word
                        // may lend the XML scan or the drop pass
                        // either. An EMPTY ContentType is a defective
                        // declaration, not a disputing word — the
                        // media pass saves a usable Default beside one
                        // (#483's shape), and that package is clean.
                        Some(group) => {
                            let words = disputed_default_words(group);
                            if words.len() > 1 {
                                out.push(Diagnostic {
                                    rule_id: "opc-content-type-contested",
                                    severity: Severity::Error,
                                    part: name.clone(),
                                    message: format!(
                                        "colliding Default declarations disagree ({}) — the content type is unresolved",
                                        words.join(" vs ")
                                    ),
                                });
                            }
                        }
                        None => {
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
                }
            }
        }
    }
    // Every relationship of every .rels part resolves to a part —
    // the same class of defect #434 described (a page rId the rels
    // part never defined opens the page empty); here it is a
    // diagnosis, not an eprintln warning. OPC part names compare
    // ASCII-case-insensitively, so the lookups go through the
    // lowercased index (CodeRabbit round 3).
    let ci = ci_index(parts);
    for (name, data) in parts {
        if !is_rels_part(name) {
            continue;
        }
        // Undecodable rels parts are the encoding rule's to report —
        // never lossily decoded into relationships here.
        let Ok(text) = decode_xml(data) else {
            continue;
        };
        let base = rels_base_dir(name);
        for rel in relationships_raw(&text) {
            if rel.external {
                continue; // web links are not package parts
            }
            let abs = resolve_rel_target(&base, &rel.target);
            if !ci.contains_key(&abs.to_ascii_lowercase()) {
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

/// A part's extension — from a dot in the FINAL path segment only
/// (a part literally named `xml` has no extension; treating the
/// whole name as one let `Default Extension="xml"` cover it,
/// CodeRabbit round 3).
fn part_ext(name: &str) -> Option<&str> {
    name.rsplit('/')
        .next()
        .and_then(|seg| seg.rsplit_once('.').map(|(_, ext)| ext))
}

/// The distinct content types a Default group actually carries —
/// folded, deduplicated, empties skipped: more than one word is a
/// DISPUTE (#481). An empty ContentType is a defective declaration,
/// not a disputing word — the media pass saves a usable Default
/// beside one (#483's shape).
fn disputed_default_words(group: &[(String, String)]) -> Vec<String> {
    let mut words: Vec<String> = group
        .iter()
        .map(|(_, ct)| ct.to_ascii_lowercase())
        .filter(|ct| !ct.is_empty())
        .collect();
    words.sort_unstable();
    words.dedup();
    words
}

/// OPC part-name equivalence: lowercased name → stored spelling.
fn ci_index(parts: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    parts
        .keys()
        .map(|n| (n.to_ascii_lowercase(), n.clone()))
        .collect()
}

/// Case-folded Override lookup (OPC part-name equivalence, ASCII
/// case-insensitive; the grouped [`crate::opc::TypeMaps`] keys are
/// already folded, `/` trimmed).
fn override_covers(
    overrides: &std::collections::HashMap<String, crate::opc::CtGroup>,
    part: &str,
) -> bool {
    overrides.contains_key(&part.to_ascii_lowercase())
}

/// The #434 defect class as its own rule: an index part's `<Rel
/// r:id>` entry naming a relationship its `.rels` part does not
/// define — the page/master opens EMPTY (main's parse semantics), so
/// a WARNING, never a blocker. The warning stays for as long as the
/// package lives with it: an entry whose relationship is undefined
/// has no part, the writer skips it, and a save invents no contents
/// that could clear the warning.
fn index_rel_rules(parts: &BTreeMap<String, Vec<u8>>, out: &mut Vec<Diagnostic>) {
    let structural = index_parts(parts);
    let ci = ci_index(parts);
    // Only the pages/masters indexes carry entries with relationship
    // ids — the doc part has none, so it never reaches this rule.
    // Each index lints with ITS OWN entry tag, because the opener
    // parses `<Page>` children in the pages index and `<Master>`
    // children in the masters index (round 8).
    let indexes = [
        (structural.pages.as_deref().unwrap_or(""), "Page"),
        (structural.masters.as_deref().unwrap_or(""), "Master"),
    ];
    for (name, entry_tag) in indexes {
        if name.is_empty() {
            continue;
        }
        let Some(data) = parts.get(name) else {
            continue;
        };
        let rels_part = rels_name_for(name);
        // A MISSING sidecar defines nothing — the same warning as an
        // empty one (CodeRabbit round 4); an index with no `Rel`
        // entries still warns about nothing. The lookup resolves
        // through the case-folded inventory (round 5).
        let defined: std::collections::BTreeSet<String> = stored_part(parts, &ci, &rels_part)
            .map(|raw| {
                relationships_raw(&decode_xml(raw).unwrap_or_default())
                    .into_iter()
                    // Only INTERNAL entries the OPENER reads define
                    // an id: an index entry selects by string
                    // equality, so `r:id=''` resolves an entry with
                    // `Id=""` (present-but-empty passes the shared
                    // rule, a missing attribute does not), and the
                    // pages and masters reads skip external entries.
                    // An id the opener will not resolve must not
                    // count as defined here, or a page that opens
                    // EMPTY would pass unwarned.
                    .filter(|r| !r.external && r.opener_reads)
                    .map(|r| r.id)
                    .collect()
            })
            .unwrap_or_default();
        for rid in index_rel_ids(&String::from_utf8_lossy(data), entry_tag) {
            if !defined.contains(&rid) {
                out.push(Diagnostic {
                    rule_id: "opc-index-rel-unresolved",
                    severity: Severity::Warning,
                    part: name.to_string(),
                    message: format!(
                        "the index references relationship {rid:?}, which {rels_part} does not define — the entry opens empty"
                    ),
                });
            }
        }
    }
}

/// The relationship id each index entry opens with — the OPENER'S
/// selection (`r:id` on the entry itself, else its first `<Rel>`
/// child; round 8), so the warning names the id that actually
/// resolves: an entry carrying both an attribute id and a `<Rel>`
/// child id opens by the attribute, and only that one warns. A part
/// the shared parser refuses is left to the `xml-malformed` rule.
fn index_rel_ids(xml: &str, entry: &str) -> Vec<String> {
    match crate::parse::parse_index_entries(xml, entry) {
        Ok((_, entries)) => entries
            .iter()
            .filter_map(|e| crate::parse::index_rid(&e.attrs, &e.children))
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// `…/_rels/[file].rels` → the owning part's directory (`""` at the
/// package root).
fn rels_base_dir(rels_part: &str) -> String {
    // The `_rels` segment matches case-insensitively (round 7): an
    // archive storing `visio/pages/_RELS/pages.xml.rels` is the same
    // sidecar, and treating its targets as package-root-relative
    // pruned healthy page links. ASCII folding preserves byte
    // offsets, so the slice comes off the ORIGINAL spelling.
    let folded = rels_part.to_ascii_lowercase();
    match folded.rfind("/_rels/") {
        Some(i) => rels_part[..i].to_string(),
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

/// `<Relationship>` entries of a `.rels` document, as written. The
/// ROOT must be in the OPC relationships namespace (bound as default
/// or via any prefix — the #434 `ns0:` spelling), and only DIRECT
/// children in that same namespace — by resolved URI, not prefix
/// spelling — are relationships (CodeRabbit rounds 3 and 4: a
/// prefixed entry under a default-bound root used to be skipped, so
/// a prune could silently drop it from the rebuilt part, while a
/// foreign-namespace `<x:Relationship>` extension element or a
/// nested one never promotes).
fn relationships_raw(xml: &str) -> Vec<RawRel> {
    use crate::opc::OPC_RELS_NS;
    use quick_xml::events::Event;
    let mut out = Vec::new();
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut bindings: Vec<(String, String)> = Vec::new();
    let mut depth = 0usize;
    loop {
        let event = r.read_event_into(&mut buf);
        match &event {
            Ok(Event::Start(e)) => {
                if depth == 0 {
                    bindings = crate::opc::ns_bindings(e);
                    if !crate::opc::is_rels_root(e, &bindings) {
                        return out; // not a relationships document we can read
                    }
                } else if depth == 1 {
                    if let Some(rel) = rel_from(e, &bindings, OPC_RELS_NS) {
                        out.push(rel);
                    }
                }
                depth += 1;
            }
            Ok(Event::Empty(e)) => {
                if depth == 0 {
                    // An empty root: the root check only — it has no
                    // children.
                    let empty_bindings = crate::opc::ns_bindings(e);
                    if !crate::opc::is_rels_root(e, &empty_bindings) {
                        return out;
                    }
                    break;
                } else if depth == 1 {
                    if let Some(rel) = rel_from(e, &bindings, OPC_RELS_NS) {
                        out.push(rel);
                    }
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            Err(_) => break, // the well-formedness rule owns the detail
            _ => {}
        }
        buf.clear();
    }
    out
}

/// One DIRECT child of the rels root as a [`RawRel`] — `None` unless
/// the element resolves into the OPC relationships namespace with
/// the `Relationship` local name. A child rebinding its own prefix
/// to the same URI still qualifies (the merge), so every spelling of
/// the namespace is one namespace.
fn rel_from(
    e: &quick_xml::events::BytesStart,
    root_bindings: &[(String, String)],
    ns: &str,
) -> Option<RawRel> {
    let mut bindings = root_bindings.to_vec();
    for (prefix, uri) in crate::opc::ns_bindings(e) {
        match bindings.iter_mut().find(|(p, _)| *p == prefix) {
            Some(slot) => slot.1 = uri,
            None => bindings.push((prefix, uri)),
        }
    }
    let name = e.name();
    let qname: &str = name.as_ref();
    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
    if local != "Relationship" || crate::opc::resolve_ns(qname, &bindings).as_deref() != Some(ns) {
        return None;
    }
    // The attributes come off the opener's own reader, so an entry
    // the opener does not read is not eligible here either.
    let attrs = crate::opc::RelAttrs::read(e);
    let opener_reads = attrs.is_read();
    Some(RawRel {
        id: attrs.id.unwrap_or_default(),
        ty: attrs.ty.unwrap_or_default(),
        target: attrs.target.unwrap_or_default(),
        external: attrs.external,
        opener_reads,
    })
}

/// XML well-formedness per XML part (quick-xml scan), plus the two
/// content findings a structure-clean scan carries: undeclared entity
/// references (#493, warnings) and raw characters XML 1.0 forbids
/// (#617, errors) — neither a repair-drop criterion (see the arms
/// below). `part_is_xml`
/// decides membership: the rels sidecars and the manifest by role,
/// plus anything whose own declaration types it an XML media type
/// (CodeRabbit round 5). A part nothing declares is not scanned by
/// its name (#487) — the coverage or dispute rule reports it — and
/// neither is any part when no readable manifest exists to speak
/// (the name fallback covers that case only).
/// Parts in an encoding this layer cannot decode (a UTF-16 page —
/// lossy decoding would mangle it into NUL-riddled pseudo-markup,
/// and repair could DROP a healthy page, CodeRabbit round 3) get
/// their own diagnosis and are never touched.
fn xml_rules(parts: &BTreeMap<String, Vec<u8>>, manifest: &Manifest, out: &mut Vec<Diagnostic>) {
    let membership = xml_membership(parts, manifest);
    for (name, data) in parts {
        if !part_is_xml(name, &membership) {
            continue;
        }
        match decode_xml(data) {
            Ok(text) => match check_well_formed(&text) {
                Err(message) => out.push(Diagnostic {
                    rule_id: "xml-malformed",
                    severity: Severity::Error,
                    part: name.clone(),
                    message,
                }),
                // The Ok payload is the part's undeclared-entity
                // references (#493) and its raw forbidden characters
                // (#617). Both ride Ok because a part that reports
                // itself malformed does not also carry an arbitrary
                // partial list from the aborted scan — and neither is
                // a drop criterion: the opener reads these parts
                // leniently by design (the references verbatim, the
                // characters as ordinary text), so repair must leave
                // them for the source, not delete readable content.
                // They differ in severity: an undeclared reference at
                // least has a legal spelling once declared, so it
                // WARNS; a character outside XML 1.0's `Char`
                // production has no conforming reading at all — every
                // conforming processor refuses the file — so it is an
                // ERROR, the class of defect the errors section exists
                // to name.
                Ok(findings) => {
                    out.extend(findings.undeclared.into_iter().map(|message| Diagnostic {
                        rule_id: "xml-entity-undeclared",
                        severity: Severity::Warning,
                        part: name.clone(),
                        message,
                    }));
                    out.extend(
                        findings
                            .illegal_chars
                            .into_iter()
                            .map(|message| Diagnostic {
                                rule_id: "xml-illegal-char",
                                severity: Severity::Error,
                                part: name.clone(),
                                message,
                            }),
                    );
                }
            },
            Err(why) => out.push(Diagnostic {
                rule_id: "xml-encoding-unsupported",
                severity: Severity::Error,
                part: name.clone(),
                message: why,
            }),
        }
    }
}

/// Decode a part for XML checking: UTF-8 (BOM tolerated), with
/// UTF-16/UTF-32 rejected as unsupported rather than lossily
/// mangled. Invalid UTF-8 is REJECTED too (CodeRabbit round 4) — a
/// lossy decode would replace stray bytes with U+FFFD and the scan
/// would never see the encoding error, letting repair rewrite the
/// part from invented characters.
fn decode_xml(data: &[u8]) -> Result<String, String> {
    let unsupported = |what: &str| {
        format!("{what} part — this validator reads UTF-8 XML only; the part is left untouched")
    };
    match data {
        // The four-byte BOMs first (FF FE 00 00 would otherwise read
        // as the two-byte UTF-16 BOM).
        [0xFF, 0xFE, 0x00, 0x00, ..] | [0x00, 0x00, 0xFE, 0xFF, ..] => Err(unsupported("UTF-32")),
        [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..] => Err(unsupported("UTF-16")),
        // A UTF-16 part without a BOM: "<" beside a NUL (either
        // endianness) is its signature.
        [0x3C, 0x00, ..] | [0x00, 0x3C, ..] => Err(unsupported("UTF-16")),
        _ => String::from_utf8(data.to_vec()).map_err(|_| unsupported("invalid UTF-8 in a")),
    }
}

/// Iterate one element's attributes to completion — the pull parse
/// surfaces forbidden markup (a DUPLICATED attribute, an unquoted
/// value) only through this iterator, and callers that `flatten()ed`
/// it away never saw the error (CodeRabbit round 6). While iterating,
/// collect two scans of the RAW values: the undeclared entity
/// references (#493) as `(attribute key, reference name)` pairs —
/// quick-xml leaves attribute references unexpanded, so only this
/// scan sees them — and the raw characters XML 1.0's `Char`
/// production forbids (#617) as `(attribute key, char)` pairs, the
/// character-data analogue that no later unescape would surface
/// faithfully. The [`MAX_FINDINGS_NAMED`] cap applies BEFORE the key
/// copy (CodeRabbit on #631) in both lists: only pairs the bounded
/// report can still name are retained — a pathological element (a
/// huge attribute key beside thousands of references) must not
/// amplify a small part into unbounded retained pairs. The rest are
/// counted into the `seen` counters, and iteration always continues
/// so a malformed attribute still errors.
fn check_attributes(
    e: &quick_xml::events::BytesStart,
    undeclared: &mut Vec<(String, String)>,
    named_so_far: usize,
    seen: &mut usize,
    illegal: &mut Vec<(String, char)>,
    illegal_named_so_far: usize,
    illegal_seen: &mut usize,
) -> Result<(), quick_xml::events::attributes::AttrError> {
    let mut attributes = e.attributes();
    loop {
        match attributes.next() {
            Some(Ok(a)) => {
                scan_undeclared_refs(a.value.as_ref(), |name| {
                    if named_so_far + undeclared.len() < MAX_FINDINGS_NAMED {
                        undeclared.push((
                            abbreviate(a.key.as_ref()).to_string(),
                            abbreviate(name).to_string(),
                        ));
                    }
                    *seen += 1;
                });
                scan_illegal_chars(a.value.as_ref(), |_, c| {
                    if illegal_named_so_far + illegal.len() < MAX_FINDINGS_NAMED {
                        illegal.push((abbreviate(a.key.as_ref()).to_string(), c));
                    }
                    *illegal_seen += 1;
                });
                continue;
            }
            Some(Err(e)) => return Err(e),
            None => return Ok(()),
        }
    }
}

/// How many findings of each bounded list one part's report names —
/// the undeclared references (#493) and the forbidden raw characters
/// (#617): each list is diagnostic, not an inventory — a crafted part
/// of repeated references or control characters must not grow the
/// report (and its allocations) without bound the way the part-read
/// limits bound the parts themselves. Past the cap the scan keeps
/// counting and reports the remainder once.
const MAX_FINDINGS_NAMED: usize = 100;

/// Diagnostic context abbreviates the part's own names: element and
/// attribute names are attacker-sized bytes, and 100 capped warnings
/// that each copy a megabyte-scale name amplify into memory
/// exhaustion during validation (PR #631's CodeRabbit round 2). The
/// preview keeps the warning readable; the part itself carries the
/// full name.
fn abbreviate(name: &str) -> &str {
    match name.char_indices().nth(64) {
        Some((i, _)) => &name[..i],
        None => name,
    }
}

/// The undeclared entity references in a raw value run, reported
/// left-to-right. Pairing mirrors the reader's own tokenizer: `&`
/// forms a reference only when a `;` precedes any other `&` or a `<`,
/// so `a & b &foo;` reports `foo` alone and `&amp;foo;` reports
/// nothing (its one reference is `amp`; `foo;` is plain text).
fn scan_undeclared_refs(value: &str, mut found: impl FnMut(&str)) {
    let mut rest = value;
    while let Some(i) = rest.bytes().position(|b| b == b'&') {
        let after = &rest[i + 1..];
        match after.bytes().position(|b| matches!(b, b';' | b'&' | b'<')) {
            Some(j) if after.as_bytes()[j] == b';' => {
                let name = &after[..j];
                if is_undeclared(name) {
                    found(name);
                }
                rest = &after[j + 1..];
            }
            // Not a reference — a lone `&` or markup before any `;`.
            // Resume from the found byte: the loop's `position` pairs
            // the next `&` exactly as the tokenizer would.
            Some(j) => rest = &after[j..],
            None => return,
        }
    }
}

/// Whether `name` — what stands between `&` and `;` — is a reference
/// XML itself declares: the five predefined entities (case-sensitive;
/// `&AMP;` is as undeclared as `&foo;`) or a WELL-FORMED character
/// reference (`#65`, `#x41`) — `#xZZ;`, `#abc;`, `#;` and `#0;` are
/// not ones (CodeRabbit on #631): quick-xml emits them unchecked and
/// the opener reconstructs them verbatim, Visio refuses the file. The
/// opener resolves exactly the declared forms and keeps anything else
/// verbatim ([`crate::opc::unescape`]).
fn is_undeclared(name: &str) -> bool {
    !matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") && !is_char_ref_name(name)
}

/// Whether `name` is a well-formed numeric character reference body:
/// `#` plus decimal digits, or `#x` plus hex digits, naming a code
/// point the XML `Char` production allows — not U+0000, not the
/// surrogates, not U+FFFE/U+FFFF, and none of the C0 controls beyond
/// tab/LF/CR. quick-xml emits `&#1;` unchecked, and a form-only check
/// let it — with `&#xFFFE;` — pass silently while Visio refuses the
/// file: the reference must be VALID, not merely shaped (CodeRabbit
/// on #631). The validity word is the same [`crate::parse::is_xml_char`]
/// the raw-character scan (#617) judges character data with.
fn is_char_ref_name(name: &str) -> bool {
    let (digits, radix) = match name.strip_prefix("#x") {
        Some(hex) => (hex, 16),
        None => match name.strip_prefix('#') {
            Some(dec) => (dec, 10),
            None => return false,
        },
    };
    !digits.is_empty()
        && digits.chars().all(|c| c.is_digit(radix))
        && u32::from_str_radix(digits, radix)
            .ok()
            .and_then(char::from_u32)
            .is_some_and(crate::parse::is_xml_char)
}

/// The raw characters of one character-data run — a text or CDATA
/// event, an attribute value — that XML 1.0's `Char` production
/// forbids (#617), reported left-to-right with each character's BYTE
/// offset within the run, so every occurrence carries its own
/// position rather than the event's end (CodeRabbit on #661).
/// quick-xml is not a validating parser: it emits a raw U+0001 or
/// U+FFFE as an ordinary text event, so a structure-only checker
/// reported a file clean that every conforming processor refuses to
/// open. Escaped spellings never appear here (`&#1;` surfaces as a
/// reference event, already warned by #493's validity check): this
/// scan sees exactly the raw occurrences, and the predicate is the
/// opener's own ([`crate::parse::is_xml_char`]). The caller bounds
/// the named occurrences ([`MAX_FINDINGS_NAMED`]) and counts the
/// rest.
fn scan_illegal_chars(value: &str, mut found: impl FnMut(usize, char)) {
    for (i, c) in value.char_indices() {
        if !crate::parse::is_xml_char(c) {
            found(i, c);
        }
    }
}

/// What a WELL-FORMED part's scan found beyond structure — both ride
/// the Ok payload (a part reporting itself malformed does not carry
/// an arbitrary partial list from the aborted scan, #493's
/// precedent), and neither is a repair-drop criterion: the opener
/// reads these parts leniently, so repair must leave them for the
/// source.
struct WfFindings {
    /// The undeclared entity references, formatted messages (#493) —
    /// warnings.
    undeclared: Vec<String>,
    /// The raw characters outside XML 1.0's `Char` production,
    /// formatted messages (#617) — errors.
    illegal_chars: Vec<String>,
}

/// A full pull-parse of the document — well-formedness plus the ONE
/// document element XML requires (quick-xml is not a validating
/// parser: `<a/><b/>` pulls clean, and a checker that only balances
/// tags would pass it). The Ok payload carries what a structure-clean
/// scan met that structure alone never judges: the undeclared-entity
/// references (#493) — WARNINGs, the opener keeps them verbatim and
/// an `xml-malformed` verdict would make repair DROP readable
/// content — and the raw characters XML 1.0 forbids (#617) — ERRORs,
/// for the same reason: no conforming processor opens the file, but
/// the part still parses HERE, and dropping it would destroy
/// recoverable content.
fn check_well_formed(xml: &str) -> Result<WfFindings, String> {
    use quick_xml::events::Event;
    // A UTF-8 BOM is legal before the document; strip it so the
    // outside-root text rule does not flag it. Its length rides with
    // every reported offset: the reader sees the STRIPPED string, and
    // the report's positions must stay byte offsets into the part as
    // stored (CodeRabbit on #661).
    let (bom_len, xml) = match xml.strip_prefix('\u{feff}') {
        Some(stripped) => ('\u{feff}'.len_utf8(), stripped),
        None => (0, xml),
    };
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut roots = 0usize;
    let mut root_closed = false;
    let mut saw_element = false;
    let mut undeclared: Vec<String> = Vec::new();
    let mut undeclared_seen = 0usize;
    let mut attr_refs: Vec<(String, String)> = Vec::new();
    let mut illegal: Vec<String> = Vec::new();
    let mut illegal_seen = 0usize;
    let mut attr_illegal: Vec<(String, char)> = Vec::new();
    let mut saw_doctype = false;
    loop {
        // Where this event starts — the reader's position has moved
        // PAST the event by the time its arm runs, and the exact
        // per-character offsets are built from here (CodeRabbit on
        // #661).
        let event_start = r.buffer_position() as usize;
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if stack.is_empty() {
                    if root_closed {
                        return Err("content after the document element".into());
                    }
                    roots += 1;
                }
                // Attribute iteration errors are WELL-FORMEDNESS
                // errors XML forbids — a duplicated attribute among
                // them — and the pull parse surfaces them only here,
                // so a checker that never looked let a
                // `Target="a" Target="b"` relationship pass (CodeRabbit
                // round 6).
                if let Err(ae) = check_attributes(
                    &e,
                    &mut attr_refs,
                    undeclared.len(),
                    &mut undeclared_seen,
                    &mut attr_illegal,
                    illegal.len(),
                    &mut illegal_seen,
                ) {
                    return Err(format!(
                        "{ae} in <{}> at offset {}",
                        e.name().as_ref(),
                        bom_len + r.buffer_position() as usize
                    ));
                }
                // The pairs arrive already capped (see check_attributes),
                // so each drain fits the report's remaining budget.
                for (key, name) in attr_refs.drain(..) {
                    undeclared.push(format!(
                        "undeclared entity reference &{name}; in attribute {key} of <{}> at offset {}",
                        abbreviate(e.name().as_ref()),
                        bom_len + r.buffer_position() as usize
                    ));
                }
                for (key, c) in attr_illegal.drain(..) {
                    illegal.push(format!(
                        "illegal character U+{:04X} in attribute {key} of <{}> at offset {}",
                        c as u32,
                        abbreviate(e.name().as_ref()),
                        bom_len + r.buffer_position() as usize
                    ));
                }
                saw_element = true;
                stack.push(e.name().as_ref().to_string());
            }
            Ok(Event::Empty(e)) => {
                if stack.is_empty() {
                    if root_closed {
                        return Err("content after the document element".into());
                    }
                    roots += 1;
                }
                if let Err(ae) = check_attributes(
                    &e,
                    &mut attr_refs,
                    undeclared.len(),
                    &mut undeclared_seen,
                    &mut attr_illegal,
                    illegal.len(),
                    &mut illegal_seen,
                ) {
                    return Err(format!(
                        "{ae} in <{}> at offset {}",
                        e.name().as_ref(),
                        bom_len + r.buffer_position() as usize
                    ));
                }
                for (key, name) in attr_refs.drain(..) {
                    undeclared.push(format!(
                        "undeclared entity reference &{name}; in attribute {key} of <{}> at offset {}",
                        abbreviate(e.name().as_ref()),
                        bom_len + r.buffer_position() as usize
                    ));
                }
                for (key, c) in attr_illegal.drain(..) {
                    illegal.push(format!(
                        "illegal character U+{:04X} in attribute {key} of <{}> at offset {}",
                        c as u32,
                        abbreviate(e.name().as_ref()),
                        bom_len + r.buffer_position() as usize
                    ));
                }
                saw_element = true;
            }
            Ok(Event::End(e)) => {
                let name = e.name().as_ref().to_string();
                if stack.pop().as_deref() != Some(name.as_str()) {
                    return Err(format!(
                        "mismatched end tag </{name}> at offset {}",
                        bom_len + r.buffer_position() as usize
                    ));
                }
                if stack.is_empty() {
                    root_closed = true;
                }
            }
            Ok(Event::Eof) => break,
            // A second XML declaration — after any element — is a
            // malformed tail the grammar does not allow (round 7:
            // the event used to fall through unjudged, so
            // `</Relationships><?xml …?>` passed and a rebuild
            // discarded it).
            Ok(Event::Decl(_)) if saw_element => {
                return Err("XML declaration after the document element".into());
            }
            // A DOCTYPE belongs before the root element — after it
            // is trailing markup a rebuild would silently discard
            // (round 8; the event used to fall through unjudged
            // like Decl).
            Ok(Event::DocType(_)) if saw_element => {
                return Err("document type declaration after the document element".into());
            }
            // A DOCTYPE before the root may DECLARE entities this scan
            // cannot read (quick-xml never expands them either), so the
            // undeclared-reference rule stays silent for the part
            // rather than guess at declarations it does not parse
            // (#493).
            Ok(Event::DocType(_)) => saw_doctype = true,
            // Text outside the root must be whitespace: trailing
            // `garbage` after a balanced root used to pass, letting
            // repair rebuild the part and discard the tail
            // (CodeRabbit round 3).
            Ok(Event::Text(t))
                if stack.is_empty() && !t.as_ref().bytes().all(|b| b.is_ascii_whitespace()) =>
            {
                return Err("non-whitespace text outside the document element".into());
            }
            // Character data inside the root — the run is judged for
            // the raw characters XML 1.0's `Char` production forbids
            // (#617): quick-xml emits a raw control character as an
            // ordinary text event, and without this arm the file
            // validated clean while every conforming processor
            // refused it. Whitespace outside the root lands here too;
            // it is always legal, so the scan reports nothing.
            Ok(Event::Text(t)) => {
                scan_illegal_chars(t.as_ref(), |i, c| {
                    if illegal.len() < MAX_FINDINGS_NAMED {
                        illegal.push(format!(
                            "illegal character U+{:04X} in text content at offset {}",
                            c as u32,
                            // The event's content is its source slice
                            // verbatim, so the character's index within
                            // the run places it in the part.
                            bom_len + event_start + i
                        ));
                    }
                    illegal_seen += 1;
                });
            }
            // CDATA after the root is markup, never legal trailing
            // content (CodeRabbit round 5: the event used to fall
            // through unjudged, so `</Relationships><![CDATA[tail]]>`
            // passed and a rebuild discarded the tail).
            Ok(Event::CData(_)) if stack.is_empty() => {
                return Err("CDATA outside the document element".into());
            }
            // CDATA is character data as much as a Text event is — a
            // raw forbidden character inside one is the same #617
            // defect no conforming processor reads, and skipping this
            // event would let `<![CDATA[…U+0001…]]>` validate clean.
            Ok(Event::CData(t)) => {
                scan_illegal_chars(t.as_ref(), |i, c| {
                    if illegal.len() < MAX_FINDINGS_NAMED {
                        illegal.push(format!(
                            "illegal character U+{:04X} in CDATA content at offset {}",
                            c as u32,
                            // The event starts at `<![CDATA[` — nine
                            // bytes the content sits behind, exactly as
                            // it is stored.
                            bom_len + event_start + "<![CDATA[".len() + i
                        ));
                    }
                    illegal_seen += 1;
                });
            }
            // A general reference — `&#65;`, `&amp;` — outside the root
            // is character data as much as raw text is. quick-xml
            // emits it as its own event, which fell through unjudged
            // beside CData.
            Ok(Event::GeneralRef(_)) if stack.is_empty() => {
                return Err("character reference outside the document element".into());
            }
            // Inside the document element, a reference XML does not
            // declare itself is one the OPENER keeps verbatim (it reads
            // these parts) and Visio refuses — collected here as a
            // warning naming the reference (#493), never an error. A
            // reference inside CDATA or a comment never surfaces as
            // this event: there it is literal text, correctly unjudged.
            Ok(Event::GeneralRef(reference)) => {
                let name: &str = reference.as_ref();
                if is_undeclared(name) {
                    if undeclared.len() < MAX_FINDINGS_NAMED {
                        undeclared.push(format!(
                            "undeclared entity reference &{}; in text content at offset {}",
                            abbreviate(name),
                            bom_len + r.buffer_position() as usize
                        ));
                    }
                    undeclared_seen += 1;
                }
            }
            Err(e) => {
                return Err(format!(
                    "{e} at offset {}",
                    bom_len + r.buffer_position() as usize
                ))
            }
            _ => {}
        }
        buf.clear();
    }
    if let Some(open) = stack.last() {
        return Err(format!("unclosed element <{open}>"));
    }
    match roots {
        1 => {}
        0 => return Err("no document element".into()),
        n => return Err(format!("{n} document elements (XML allows exactly one)")),
    }
    // A DOCTYPE part may declare what quick-xml never expands — its
    // references go unjudged (see the DocType arm).
    if saw_doctype {
        undeclared.clear();
    } else if undeclared_seen > undeclared.len() {
        undeclared.push(format!(
            "...and {} more undeclared entity references in this part (list truncated at {MAX_FINDINGS_NAMED})",
            undeclared_seen - undeclared.len()
        ));
    }
    if illegal_seen > illegal.len() {
        illegal.push(format!(
            "...and {} more illegal characters in this part (list truncated at {MAX_FINDINGS_NAMED})",
            illegal_seen - illegal.len()
        ));
    }
    Ok(WfFindings {
        undeclared,
        illegal_chars: illegal,
    })
}

/// The content-types read — the ONE shared grouped shape (#481 step
/// 2): every declaration a key's direct children make survives, so a
/// colliding or case-variant group reaches the rules as the dispute
/// it is instead of the survivor a keyed insert used to keep.
type ContentTypes = crate::opc::TypeMaps;

/// Minimal `[Content_Types].xml` read (defaults + overrides) — a
/// read through the ONE shared scan ([`crate::opc::parse_content_types`],
/// #490 step 3), so the validator judges the very declarations the
/// opener binds and the writer re-emits. The strictness this pass
/// keeps is its REPORT, an explicit check and not an accident of a
/// second parser: a stream whose document element is not `Types`
/// binding the OPC content-types namespace is the
/// `opc-content-types-malformed` diagnosis it always was (a
/// foreign-namespace `x:Override` used to be stored by local name
/// and could cover a part — CodeRabbit round 4), a stream that
/// fails mid-way is the same report, and a declaration value that
/// does not decode is too (CodeRabbit on PR #602) — the strict
/// reader this retired always refused there. Everything else
/// converges on
/// the opener's reading: declarations at ANY depth (direct-child
/// precedence, nested last-wins — the shared
/// [`crate::opc::CtKeyDecls`] rule; this reader used to ignore
/// depth > 1 while the opener and the writer read it), and an
/// UNPREFIXED declaration in a foreign default namespace binds by
/// the bare-name lenience the opener always had.
fn parse_content_types(xml: &str) -> Result<ContentTypes, String> {
    let scan = crate::opc::parse_content_types(xml).map_err(|e| e.to_string())?;
    if !scan.root_binds_ct_ns {
        return Err("the stream does not bind the OPC content-types namespace".into());
    }
    // A declaration value that does not decode (CodeRabbit on PR
    // #602): this reader's strict predecessor refused the manifest
    // here — a `ContentType="&unknown;"` is not a word the rules may
    // read as the empty string, and a coverage rebuild replacing it
    // with `ContentType=""` would launder the defect.
    if scan.undecodable_value {
        return Err("a declaration attribute value does not decode".into());
    }
    Ok(scan.maps)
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
        // occurrence (three same-ID siblings report ONCE).
        let mut seen = BTreeSet::new();
        let mut warned = BTreeSet::new();
        for shape in shapes {
            if !seen.insert(shape.id) && warned.insert(shape.id) {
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
        // #497 reference-integrity layer: every formula on the page's
        // own sheet and shape trees parses, every cell reference the
        // formulas carry resolves, and the page's Connects rows name
        // real shapes through resolvable cells. The PageSheet lives in
        // the PAGES INDEX part (pages.xml), not the page contents —
        // its diagnostics carry the part they were read from.
        let scope = Scope::Page { page };
        let index_label = if doc.pages_part.is_empty() {
            "pages.xml".to_string()
        } else {
            doc.pages_part.clone()
        };
        formula_rules(doc, page.sheet(), &[], &scope, &index_label, "", out);
        formula_rules(doc, None, &page.shapes, &scope, &label, "", out);
        connects_rules(doc, page, &label, out);
    }
    for m in &doc.masters {
        sheet_rules(&m.part, &m.shapes, doc, out);
        let scope = Scope::Master { master: m };
        // The MasterSheet rides the masters index part; the shapes and
        // the (rare) contents sheet ride the master's own part.
        let index_label = doc
            .masters_part
            .clone()
            .unwrap_or_else(|| "visio/masters/masters.xml".to_string());
        formula_rules(doc, m.sheet(), &[], &scope, &index_label, "", out);
        formula_rules(doc, None, &m.shapes, &scope, &m.part, "", out);
        formula_rules(doc, Some(&m.contents_sheet), &[], &scope, &m.part, "", out);
    }
    // The document sheet and the stylesheets live in the main part;
    // their formulas parse and their references resolve against the
    // document sheet (no shape trees exist there, so a `Sheet.N!`
    // reference has nothing to bind on and reports).
    formula_rules(
        doc,
        Some(&doc.sheet),
        &[],
        &Scope::Document,
        &doc.doc_part,
        "",
        out,
    );
    for s in &doc.stylesheets {
        // The part name stays the main part (the Diagnostic.part
        // contract); the stylesheet the cell belongs to rides the
        // message.
        let subject = format!("stylesheet {}: ", s.name_u.as_deref().unwrap_or("?"));
        formula_rules(
            doc,
            Some(&s.sheet),
            &[],
            &Scope::Document,
            &doc.doc_part,
            &subject,
            out,
        );
    }
}

// ---------------------------------------------------------------------------
// Reference-integrity rules (#497)
// ---------------------------------------------------------------------------

/// Where a formula lives: the scope its `Sheet.N!` references bind
/// against. A page part resolves them over the page's shape tree; a
/// master part over that master's own tree (shape IDs are part-scoped,
/// so a master's formulas address its own sub-shapes). The document
/// sheet and the stylesheets carry no shape tree at all.
enum Scope<'a> {
    Page { page: &'a Page },
    Master { master: &'a Master },
    Document,
}

/// One formula-carrying cell, with the shape that owns it (and the
/// ancestor chain the inheritance resolution reads) when the cell sits
/// on a shape's sheet, the sheet being walked (the sheet-only owners'
/// own resolution target), the part label every diagnostic carries,
/// and the subject prefix the message names the cell by (a
/// stylesheet's name, when the sheet is one).
struct CellCtx<'a> {
    sheet: Option<&'a Sheet>,
    owner: Option<(&'a Shape, &'a [&'a Shape])>,
    scope: &'a Scope<'a>,
    label: &'a str,
    subject: &'a str,
}

/// Walk one sheet's cells (top-level, section-level, and every row's)
/// plus a shape tree's sheets, running the two formula rules over each
/// cell's formula. `sheet` is the part's own sheet when it carries one
/// (a page's PageSheet, a master's MasterSheet); `shapes` the trees;
/// `subject` prefixes each diagnostic's message ("" or a stylesheet's
/// name).
fn formula_rules(
    doc: &Document,
    sheet: Option<&Sheet>,
    shapes: &[Shape],
    scope: &Scope,
    label: &str,
    subject: &str,
    out: &mut Vec<Diagnostic>,
) {
    if let Some(sheet) = sheet {
        let ctx = CellCtx {
            sheet: Some(sheet),
            owner: None,
            scope,
            label,
            subject,
        };
        for_cell_sheet(doc, sheet, &ctx, out);
    }
    let mut chain = Vec::new();
    for shape in shapes {
        chain.clear();
        shape_formulas(doc, shape, &mut chain, scope, label, subject, out);
    }
}

/// One shape's sheet, then its sub-shapes — the ancestor chain grows
/// down the tree so each cell's inherited rows resolve the way the
/// model resolver reads them (the enclosing groups stay in the chain
/// while their children are visited — `instance_source` reads the
/// nearest master-bearing ancestor for a child with only
/// `MasterShape`). Locally deleted shapes are skipped with their whole
/// subtrees: deleted content answers no reference.
#[allow(clippy::too_many_arguments)]
fn shape_formulas<'a>(
    doc: &Document,
    shape: &'a Shape,
    chain: &mut Vec<&'a Shape>,
    scope: &Scope,
    label: &str,
    subject: &str,
    out: &mut Vec<Diagnostic>,
) {
    if shape_deleted(shape) {
        return;
    }
    chain.push(shape);
    let ctx = CellCtx {
        sheet: Some(&shape.sheet),
        owner: Some((shape, &chain[..])),
        scope,
        label,
        subject,
    };
    for_cell_sheet(doc, &shape.sheet, &ctx, out);
    for sub in &shape.sub_shapes {
        shape_formulas(doc, sub, chain, scope, label, subject, out);
    }
    chain.pop();
}

/// The two formula rules over one sheet's cells. Every cell's `F` that
/// is a real formula (not the `Inh` / `No Formula` sentinels, not
/// empty) must parse (`ref-formula-parse`); a formula that parses must
/// resolve every cell reference it carries (`ref-cell-unresolved` — a
/// formula that does not parse has no checkable references, and rule 1
/// already said so).
fn for_cell_sheet(doc: &Document, sheet: &Sheet, ctx: &CellCtx, out: &mut Vec<Diagnostic>) {
    fn one(doc: &Document, name: &str, cell: &Cell, ctx: &CellCtx, out: &mut Vec<Diagnostic>) {
        let Some(f) = real_formula(cell) else {
            return;
        };
        let owner = match ctx.owner {
            Some((shape, _)) => format!(" of shape {}", shape.id),
            None => String::new(),
        };
        if let Err(e) = parse_check(f) {
            out.push(Diagnostic {
                rule_id: "ref-formula-parse",
                severity: Severity::Warning,
                part: ctx.label.to_string(),
                message: format!(
                    "{}cell {name}{owner}: formula does not parse: {e}",
                    ctx.subject
                ),
            });
            return;
        }
        let Ok(refs) = cell_references(f) else {
            return;
        };
        for r in refs {
            if !ref_resolves(doc, ctx, &r) {
                out.push(Diagnostic {
                    rule_id: "ref-cell-unresolved",
                    severity: Severity::Warning,
                    part: ctx.label.to_string(),
                    message: format!(
                        "{}cell {name}{owner}: reference {} does not resolve",
                        ctx.subject,
                        display_ref(&r)
                    ),
                });
            }
        }
    }
    for child in &sheet.children {
        match child {
            SheetChild::Cell(name, cell) => one(doc, name, cell, ctx, out),
            SheetChild::Section(s) => {
                // A deleted section is gone — its cells answer no
                // reference and its formulas parse for nobody.
                if section_deleted(s) {
                    continue;
                }
                for (name, cell) in &s.cells {
                    one(doc, name, cell, ctx, out);
                }
                for row in &s.rows {
                    // Deleted rows stay absent (#293) — their cells
                    // are not judged either.
                    if row.is_deleted() {
                        continue;
                    }
                    for (name, cell) in &row.cells {
                        one(doc, name, cell, ctx, out);
                    }
                }
            }
            SheetChild::Raw(_) => {}
        }
    }
}

/// The formula text a cell really carries: absent, empty, or one of
/// the sentinel values (`F='Inh'` inherits; `F='No Formula'` says so)
/// means no formula to judge.
fn real_formula(cell: &Cell) -> Option<&str> {
    let f = cell.f.as_deref()?;
    let f = f.trim();
    if f.is_empty() || f == "Inh" || f == "No Formula" {
        return None;
    }
    Some(f)
}

/// The reference with its qualifier spelled back out, for messages.
fn display_ref(r: &CellRef) -> String {
    match r.sheet {
        SheetQual::Local => r.path.clone(),
        SheetQual::Page => format!("ThePage!{}", r.path),
        SheetQual::Doc => format!("TheDoc!{}", r.path),
        SheetQual::Sheet(n) => format!("Sheet.{n}!{}", r.path),
        SheetQual::Dynamic => format!("<sheet>!{}", r.path),
    }
}

/// Whether one cell reference binds. The qualifier picks the target
/// sheet; the path resolves against it — with the owner's inheritance
/// (master chain, style cascade, terminal defaults) when the cell sits
/// on a shape, bare local lookup for the sheet-only owners.
fn ref_resolves(doc: &Document, ctx: &CellCtx, r: &CellRef) -> bool {
    // The pseudo-names that are not cells: the sheet's own text and
    // the page/document-sheet reference spellings used BARE. A
    // qualified `Sheet.5!TheText` still resolves its sheet first —
    // the text reference does not excuse a missing target shape.
    if r.sheet == SheetQual::Local
        && (r.path.is_empty()
            || r.path == "TheText"
            || r.path == "ThePage"
            || r.path == "TheDoc"
            || !r.path.contains('.'))
    {
        return true;
    }
    // A computed-sheet binding (`CONTAINERSHEETREF(1,"X")!User.Y`)
    // answers at composition time — no static model carries it, so it
    // is never judged here.
    if r.sheet == SheetQual::Dynamic {
        return true;
    }
    // A bare local cell name is outside this rule's scope (issue #497:
    // `Sheet.N!` and section/row references report) — bare names
    // resolve through inheritance chains and built-in vocabulary this
    // layer does not model, so judging them would only guess.
    if r.sheet == SheetQual::Local && !r.path.contains('.') {
        return true;
    }
    let (owner_sheet, owner) = match ctx.owner {
        Some((shape, chain)) => (Some(&shape.sheet), Some((shape, chain))),
        // The sheet-only owners (document sheet, stylesheets, a
        // master's own sheet) resolve against the sheet being walked —
        // the CellCtx carries it, since the scope alone does not know
        // which of the walked sheets a formula sits on.
        None => (ctx.sheet, None),
    };
    match r.sheet {
        SheetQual::Local => path_resolves(doc, owner_sheet, owner, &r.path),
        SheetQual::Doc => path_resolves(doc, Some(&doc.sheet), None, &r.path),
        // `ThePage!` inside a master part binds only at instancing
        // time (a master has no page of its own) — never judged here.
        SheetQual::Page => match ctx.scope {
            Scope::Page { page } => {
                if r.path.contains('.') {
                    path_resolves(doc, page.sheet(), None, &r.path)
                } else {
                    // The page sheet resolves its cells through its
                    // style chain (the #294 layout readers walk the
                    // same path) — an inherited `LineJumpFactorX` is
                    // not an unresolved reference.
                    doc.resolve_page_layout_cell(page, &r.path).is_some()
                }
            }
            _ => true,
        },
        // Handled by the early return above; the arm keeps the match
        // exhaustive.
        SheetQual::Dynamic => true,
        SheetQual::Sheet(n) => {
            let tree: &[Shape] = match ctx.scope {
                Scope::Page { page } => &page.shapes,
                Scope::Master { master } => &master.shapes,
                Scope::Document => &[],
            };
            let mut chain = Vec::new();
            match find_shape_chain(tree, n, &mut chain) {
                Some(shape) => {
                    path_resolves(doc, Some(&shape.sheet), Some((shape, &chain[..])), &r.path)
                }
                None => false,
            }
        }
    }
}

/// Resolve one dotted reference path against a target sheet. The bare
/// form reads a cell (through the owner's full inheritance when there
/// is an owner); the section forms read a section's rows, cells, or
/// section-level cells across the master chain.
fn path_resolves(
    doc: &Document,
    sheet: Option<&Sheet>,
    owner: Option<(&Shape, &[&Shape])>,
    path: &str,
) -> bool {
    let parts: Vec<&str> = path.split('.').collect();
    if parts.len() == 1 {
        // The text pseudo-name on a QUALIFIED reference resolves once
        // the sheet itself did (ref_resolves only skips it bare).
        if path == "TheText" {
            return true;
        }
        return match owner {
            // `resolve_cell` walks shape → master → style cascade →
            // terminal defaults — the same chain the renderer's own
            // evaluation reads, so inherited references stay clean.
            Some((shape, ancestors)) => doc.resolve_cell(shape, ancestors, path).is_some(),
            None => sheet.is_some_and(|s| s.cell(path).is_some()),
        };
    }
    let secs = section_candidates(doc, sheet, owner, parts[0]);
    if secs.is_empty() {
        // No section of this name anywhere in the chain. A section the
        // sheet itself DELETED is not an absent one — its defaults do
        // not answer, and a reference into it reports. Only the
        // sections the application itself supplies — the text
        // formatting sections and the gradient-stop lists (the blank
        // starter's `Para.HorzAlign` in an Actions row; the datflo/lgnd
        // gradient references stored nowhere) — resolve on the name
        // alone, and only for the supported address form (a known cell
        // of the section, two-part): defaults supply values for KNOWN
        // cells, they do not make arbitrary names or shapes valid. A
        // user-defined section (User, Prop, Scratch, …) or a stored
        // geometry that exists nowhere has no defaults at all, and a
        // reference into it reports. The three-part form carries a row
        // the absent section cannot answer, so it reports too.
        let deleted_here = !section_deletions(
            doc,
            sheet,
            owner,
            &stored_section_names(split_section_head(parts[0]).0),
        )
        .is_empty();
        // The application-supplied text sections live on shapes and
        // styles — a document sheet or page sheet carries no
        // Character/Paragraph section at all, so `TheDoc!Char.Size`
        // has nothing to default into and reports.
        return owner.is_some()
            && !deleted_here
            && parts.len() == 2
            && is_defaulted_section(parts[0])
            && defaulted_section_cell(parts[0], parts[1]);
    }
    // A row the target sheet itself deletes (`Del='1'`) is gone for
    // resolution even where a master or style still carries it — the
    // deletion removes the row the inheritance would have supplied
    // ([MS-VSDX] Row_Type's Del; the #293 evaluator tombstones read it
    // the same way). An indexed head names its section, so only that
    // section's deletions shadow.
    let tomb = tombstones(doc, sheet, owner, parts[0]);
    let (base, _) = split_section_head(parts[0]);
    match parts.len() {
        2 => tail_one(&secs, parts[1], &tomb, base),
        3 => tail_two(&secs, parts[1], parts[2], &tomb),
        _ => false,
    }
}

/// The deleted-row tombstones in effect for one reference head: the
/// deleted rows' names (named rows are recorded by NAME only — a
/// named row shares the IX 0 default with its neighbors), and the
/// unnamed rows' (stored section name, row IX) pairs. The LOCAL sheet's
/// deletions always shadow; the master chain's deletions shadow too,
/// except where the local sheet re-establishes the row live. An
/// indexed head (`Geometry2`) scopes the (section, ix) tombstones to
/// that section alone.
fn tombstones(
    doc: &Document,
    sheet: Option<&Sheet>,
    owner: Option<(&Shape, &[&Shape])>,
    head: &str,
) -> (BTreeSet<String>, BTreeMap<String, BTreeSet<i64>>) {
    let mut names = BTreeSet::new();
    let mut ixs: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    let (base, index) = split_section_head(head);
    let stored = stored_section_names(base);
    let collect =
        |s: &Sheet, names: &mut BTreeSet<String>, ixs: &mut BTreeMap<String, BTreeSet<i64>>| {
            for stored in &stored {
                for sec in s.sections_named(stored) {
                    if let Some(n) = index {
                        if sec.ix != n.saturating_sub(1) {
                            continue;
                        }
                    }
                    for row in sec.rows.iter().filter(|r| r.is_deleted()) {
                        match &row.n {
                            Some(n) => {
                                names.insert(n.clone());
                            }
                            None => {
                                ixs.entry(sec.name.clone()).or_default().insert(row.ix);
                            }
                        }
                    }
                }
            }
        };
    if let Some(s) = sheet {
        collect(s, &mut names, &mut ixs);
    }
    if let Some((shape, ancestors)) = owner {
        if let Some(src) = doc.instance_source(shape, ancestors) {
            let mut m_names = BTreeSet::new();
            let mut m_ixs: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
            collect(&src.sheet, &mut m_names, &mut m_ixs);
            // Precedence: a row the LOCAL sheet re-establishes live
            // answers despite the master's deletion of the same
            // identity.
            let local_live_named = |n: &str| {
                stored.iter().any(|stored| {
                    sheet.is_some_and(|s| {
                        s.sections_named(stored).iter().any(|sec| {
                            sec.rows
                                .iter()
                                .any(|r| !r.is_deleted() && r.n.as_deref() == Some(n))
                        })
                    })
                })
            };
            let local_live_ix = |sec_name: &str, ix: i64| {
                stored.iter().any(|stored| {
                    sheet.is_some_and(|s| {
                        s.sections_named(stored).iter().any(|sec| {
                            sec.name == sec_name
                                && sec.rows.iter().any(|r| !r.is_deleted() && r.ix == ix)
                        })
                    })
                })
            };
            for n in m_names {
                if !local_live_named(&n) {
                    names.insert(n);
                }
            }
            for (sec_name, set) in m_ixs {
                for ix in set {
                    if !local_live_ix(&sec_name, ix) {
                        ixs.entry(sec_name.clone()).or_default().insert(ix);
                    }
                }
            }
        }
    }
    (names, ixs)
}

/// Whether a section that exists NOWHERE in the shape's chain resolves
/// on its name alone: only the sections the application itself
/// supplies (text formatting, gradient stops) do, and only under their
/// plain (never indexed) spellings — `Char999` is not another `Char`.
fn is_defaulted_section(head: &str) -> bool {
    let (base, index) = split_section_head(head);
    index.is_none()
        && matches!(
            base,
            "Character" | "Char" | "Paragraph" | "Para" | "FillGradientStops" | "LineGradientStops"
        )
}

/// The cell vocabulary the application-supplied sections carry — the
/// fiat above (and an INCOMPLETE stored Character/Paragraph section's
/// missing cells) accept only these names, spelled as the shipped
/// files store them (`DblUnderline`, not DoubleUnderline): the corpus
/// corpus cells are the evidence. `Char.Size` resolves with no stored
/// section anywhere; `Char.NoSuchCell` still reports.
fn defaulted_section_cell(head: &str, cell: &str) -> bool {
    let (base, index) = split_section_head(head);
    if index.is_some() {
        return false;
    }
    let known: &[&str] = match base {
        "Character" | "Char" => &[
            "AsianFont",
            "Case",
            "Color",
            "ColorTrans",
            "ComplexScriptFont",
            "ComplexScriptSize",
            "DblUnderline",
            "DoubleStrikethrough",
            "Font",
            "FontScale",
            "LangID",
            "Letterspace",
            "Overline",
            "Pos",
            "Size",
            "Strikethru",
            "Style",
        ],
        "Paragraph" | "Para" => &[
            "Bullet",
            "BulletFont",
            "BulletFontSize",
            "BulletStr",
            "Flags",
            "HorzAlign",
            "IndFirst",
            "IndLeft",
            "IndRight",
            "SpAfter",
            "SpBefore",
            "SpLine",
            "TextPosAfterBullet",
        ],
        "FillGradientStops" | "LineGradientStops" | "FillGradient" | "LineGradient" => &[
            "GradientStopColor",
            "GradientStopPosition",
            "GradientStopColorTrans",
        ],
        _ => &[],
    };
    known.contains(&cell)
}

/// The stored section names behind a reference head's spelling (the
/// corpus spellings `Connections.X48`, `Controls.Row_1`, `Char.Size`,
/// `Para.HorzAlign`, `Fields.Value` address the stored `Connection`,
/// `Control`, `Character`, `Paragraph`, `Field` sections; `Prop` reads
/// either shape-data spelling, canonical first; `SmartTags` rides the
/// ActionTag section, `Layers` the Layer one, and the gradient-stop
/// reference spellings try their own names beside the stored ones).
fn stored_section_names(base: &str) -> Vec<&str> {
    match base {
        "Connections" => vec!["Connection"],
        "Controls" => vec!["Control"],
        "Char" => vec!["Character"],
        "Para" => vec!["Paragraph"],
        "Fields" => vec!["Field"],
        "Prop" => vec!["Property", "Prop"],
        "SmartTags" => vec!["ActionTag", "SmartTag"],
        "Layers" => vec!["Layer"],
        "FillGradientStops" => vec!["FillGradientStops", "FillGradient"],
        "LineGradientStops" => vec!["LineGradientStops", "LineGradient"],
        _ => vec![base],
    }
}

/// The sections a reference head resolves against, and — for an owning
/// shape — the FULL inheritance chain merged in: the master's rows of
/// a section the shape carries locally too ([`crate::model::Document::
/// effective_user_row`]'s #191 layering — a local User section does
/// not hide the master's User rows), then the style chain's sections
/// (`Char.Style` resolves against a Character row the shape itself
/// only partially carries). An unknown head names no section anywhere,
/// and the empty candidate list reports it.
fn section_candidates<'a>(
    doc: &'a Document,
    sheet: Option<&'a Sheet>,
    owner: Option<(&'a Shape, &'a [&'a Shape])>,
    head: &str,
) -> Vec<&'a Section> {
    let (base, index) = split_section_head(head);
    let names = stored_section_names(base);
    let extend = |secs: &mut Vec<&'a Section>, s: &'a Sheet| {
        for name in &names {
            secs.extend(s.sections_named(name));
        }
    };
    let mut secs: Vec<&'a Section> = Vec::new();
    // A section deleted in the chain (`Del='1'` on the Section) removes
    // that whole collection from resolution ([MS-VSDX] Section_Type's
    // Del) — with PRECEDENCE: the local sheet's deletion suppresses
    // the inherited and style sections of the same name and IX; the
    // master's deletion suppresses the style cascade's, but never the
    // live section the instance itself carries (a local section
    // overrides its master).
    let local_deleted = section_deletions(doc, sheet, None, &names);
    let master_deleted = section_deletions(doc, None, owner, &names);
    let local_live = |sec: &'a Section| {
        !section_deleted(sec) && !local_deleted.contains(&(sec.name.clone(), sec.ix))
    };
    let style_live = |sec: &'a Section| {
        !section_deleted(sec)
            && !local_deleted.contains(&(sec.name.clone(), sec.ix))
            && !master_deleted.contains(&(sec.name.clone(), sec.ix))
    };
    if let Some(s) = sheet {
        extend(&mut secs, s);
        secs.retain(|sec| local_live(sec));
    }
    if let Some((shape, ancestors)) = owner {
        if let Some(src) = doc.instance_source(shape, ancestors) {
            for name in &names {
                secs.extend(
                    src.sheet
                        .sections_named(name)
                        .into_iter()
                        .filter(|sec| local_live(sec)),
                );
            }
        }
        // The style cascade: sections the shape and its master carry
        // only partially — the renderer's char_cell reads the same
        // chain. The three style classes are probed with
        // representative names; a reference has no cell class of its
        // own.
        for st in style_sources(doc, shape, ancestors) {
            for name in &names {
                secs.extend(
                    st.sheet
                        .sections_named(name)
                        .into_iter()
                        .filter(|sec| style_live(sec)),
                );
            }
        }
    }
    // An indexed head addresses the section by its stored IX
    // (`Geometry2` = the Geometry section carrying IX 1) — position in
    // the merged candidate list must not consume numbers across
    // inheritance sources (a local Geometry IX 0 and a master's
    // IX 0/1 pair are one Geometry1 and one Geometry2 together, not
    // three sections).
    secs.sort_by_key(|s| s.ix);
    match index {
        Some(n) => secs
            .into_iter()
            .filter(|s| s.ix == n.saturating_sub(1))
            .collect(),
        None => secs,
    }
}

/// `Del='1'` on a Section element — the xsd:boolean spellings the Row
/// reader accepts; a deleted section removes the whole collection,
/// inherited ones included.
fn section_deleted(sec: &Section) -> bool {
    sec.attrs
        .iter()
        .find(|(n, _)| n == "Del")
        .and_then(|(_, v)| match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// The styles a shape's three style ids and their parent links reach,
/// bounded — the section sources beyond a shape's own and master
/// sheets (#497: `Char.Size` resolves against the TextStyle chain the
/// same way the renderer's char_cell does). A style's parent is the
/// linking `LineStyle` cell when it carries one, else the style-kind
/// attributes it names.
fn style_sources<'a>(
    doc: &'a Document,
    shape: &Shape,
    ancestors: &[&Shape],
) -> Vec<&'a crate::model::StyleSheet> {
    // Representative names pick each style class (`LineColor` the line
    // style, `FillForegnd` the fill style, `TxtWidth` the text style —
    // `shape_style_for`'s own classification).
    let mut ids: Vec<i64> = ["LineColor", "FillForegnd", "TxtWidth"]
        .iter()
        .map(|n| doc.shape_style_for(shape, ancestors, n))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut out: Vec<&crate::model::StyleSheet> = Vec::new();
    let mut i = 0;
    while i < ids.len() && out.len() < 12 {
        let Some(st) = doc.stylesheet(ids[i]) else {
            i += 1;
            continue;
        };
        out.push(st);
        // The linking `LineStyle` cell takes precedence over the
        // style-kind attributes, like the resolver's own cascade;
        // the attributes answer only when no linking cell exists.
        let parents: Vec<i64> = match st.sheet.cell("LineStyle").and_then(|c| c.numeric()) {
            Some(v) => vec![v as i64],
            None => ["LineStyle", "FillStyle", "TextStyle"]
                .iter()
                .filter_map(|attr| {
                    st.attrs
                        .iter()
                        .find(|(n, _)| n == attr)
                        .and_then(|(_, v)| v.parse::<i64>().ok())
                })
                .collect(),
        };
        for p in parents {
            if !ids.contains(&p) {
                ids.push(p);
            }
        }
        i += 1;
    }
    out
}

/// The (stored section name, IX) keys a source deletes (`Del='1'` on
/// a Section) for one reference head. `sheet` collects the checked
/// sheet's own deletions; `owner` (without the sheet) collects the
/// master chain's, which ride down over the style cascade but never
/// suppress the instance's own live section.
fn section_deletions(
    doc: &Document,
    sheet: Option<&Sheet>,
    owner: Option<(&Shape, &[&Shape])>,
    stored_names: &[&str],
) -> BTreeSet<(String, i64)> {
    let mut deleted: BTreeSet<(String, i64)> = BTreeSet::new();
    let mut collect = |s: &Sheet| {
        for name in stored_names {
            for sec in s.sections_named(name) {
                if section_deleted(sec) {
                    deleted.insert((sec.name.clone(), sec.ix));
                }
            }
        }
    };
    if let Some(s) = sheet {
        collect(s);
    }
    if sheet.is_none() {
        if let Some((shape, ancestors)) = owner {
            if let Some(src) = doc.instance_source(shape, ancestors) {
                collect(&src.sheet);
            }
        }
    }
    deleted
}

/// Split a reference head into its section base and 1-based index
/// (`Geometry2` → `("Geometry", Some(2))`; a head with no trailing
/// digits carries no index). Character-boundary safe: the split lands
/// after the found char's own UTF-8 length, so a multibyte non-digit
/// (`é12`) never splits mid-char. A trailing digit run that cannot
/// parse (`Geometry<i64::MAX>+1`) keeps NO index of any real section —
/// it carries `i64::MIN`, which no stored section IX answers, instead
/// of silently degrading to an unindexed lookup.
fn split_section_head(head: &str) -> (&str, Option<i64>) {
    match head.char_indices().rev().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, c)) if i + c.len_utf8() < head.len() => {
            let (base, digits) = head.split_at(i + c.len_utf8());
            (base, Some(digits.parse::<i64>().unwrap_or(i64::MIN)))
        }
        _ => (head, None),
    }
}

/// Split a row-numbered cell reference (`X48` → `("X", 48)`) —
/// letters then digits, the ShapeSheet addressing every row-numbered
/// reference in the corpus carries.
fn split_row_cell(s: &str) -> Option<(&str, i64)> {
    let i = s.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = s.split_at(i);
    if letters.is_empty() || !letters.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    digits.parse::<i64>().ok().map(|n| (letters, n))
}

/// The one-part tail after a section head (`Section.B`): a named row
/// (`User.Corner`, `Controls.Row_1` — names may end in digits,
/// `User.Corner6`), then a cell the section's rows carry
/// (`Char.Size`), then a section-level cell (`Geometry.NoFill`), then
/// the row-numbered form (`Connections.X48` — cell `X` of row 48;
/// Scratch references are 1-based, `Scratch.X1` the first row's, so
/// both numberings are tried). Deleted rows stay absent (#293's
/// resolution semantics), and a tombstone from the checked sheet
/// shadows an inherited row of the same name or IX.
fn tail_one(
    secs: &[&Section],
    b: &str,
    tomb: &(BTreeSet<String>, BTreeMap<String, BTreeSet<i64>>),
    base: &str,
) -> bool {
    let (tomb_names, tomb_ixs) = tomb;
    // A row the checked sheet deleted is gone from resolution: named
    // rows by their NAME (an inherited row of that name is shadowed
    // too), unnamed rows by their IX in the same stored section.
    let row_live = |s: &Section, r: &Row| {
        !r.is_deleted()
            && !r.n.as_deref().is_some_and(|n| tomb_names.contains(n))
            && (r.n.is_some() || !tomb_ixs.get(&s.name).is_some_and(|set| set.contains(&r.ix)))
    };
    if !tomb_names.contains(b)
        && secs.iter().any(|s| {
            s.rows
                .iter()
                .any(|r| !r.is_deleted() && r.n.as_deref() == Some(b))
        })
    {
        return true;
    }
    // The column-only form (`Char.Size`, `Fields.Value`) addresses the
    // row-typed sections' formula row 1 — the stored row IX 0 — and
    // only those sections take it: the sections whose references name
    // rows (User, Actions, Control, Hyperlink, …) do not (`Actions.Menu`
    // names a row, not the Menu column of whichever row carries one).
    if secs.iter().any(|s| {
        matches!(
            s.name.as_str(),
            "Character"
                | "Paragraph"
                | "Field"
                | "FillGradientStops"
                | "FillGradient"
                | "LineGradientStops"
                | "LineGradient"
        ) && s
            .rows
            .iter()
            .any(|r| r.ix == 0 && row_live(s, r) && r.cell(b).is_some())
    }) {
        return true;
    }
    if secs.iter().any(|s| s.cell(b).is_some()) {
        return true;
    }
    // `Path` is a geometry section's implicit path object, the
    // POINTALONGPATH/PATHLENGTH argument shape (`Geometry2.Path`, the
    // bpmn masters) — no stored cell backs it, and only a Geometry
    // section carries one.
    if b == "Path" && secs.iter().any(|s| s.name == "Geometry") {
        return true;
    }
    // An unnamed Control row is addressed by its synthetic name
    // (`Controls.Row_2`, the connect-endpoint shape) — the two-part
    // form must answer it the way [`tail_two`] does.
    if let Some(n) = b.strip_prefix("Row_").and_then(|d| d.parse::<i64>().ok()) {
        if secs.iter().any(|s| {
            s.name == "Control"
                && s.rows.iter().any(|r| {
                    row_live(s, r)
                        && r.n.is_none()
                        && r.ix == n
                        && (r.cell("X").is_some() || named_row_default_cell("Control", "X"))
                })
        }) {
            return true;
        }
    }
    if let Some((cell, n)) = split_row_cell(b) {
        if secs.iter().any(|s| {
            // One index mapping per section type: the shipped
            // Visio-authored files number Connection and Scratch rows
            // from 1 in FORMULAS while the XML indexes them from 0
            // (connectors1's shape 9 carries Connection rows IX 0..63
            // under `Connections.X1..X64` references), so those
            // references read n-1; Geometry rows carry IX from 1 in
            // the XML and their `Geometry1.X1` reads raw.
            let want = match s.name.as_str() {
                "Connection" | "Scratch" => n - 1,
                _ => n,
            };
            s.rows
                .iter()
                .any(|r| row_live(s, r) && r.ix == want && r.cell(cell).is_some())
        }) {
            return true;
        }
    }
    // The application-supplied sections answer known cells even when
    // a stored section carries only SOME of them (a Character row of
    // only Color still lets `Char.Size` resolve to the default) — but
    // not when the addressed row itself is tombstoned: deleting the
    // section's formula row 1 (stored IX 0) removes the default with
    // it.
    let first_row_tombstoned = stored_section_names(base)
        .iter()
        .any(|stored| tomb_ixs.get(*stored).is_some_and(|set| set.contains(&0)));
    !first_row_tombstoned && defaulted_section_cell(base, b)
}

/// The two-part tail (`Section.Row.Cell`): the row by name — or the
/// synthetic `Row_N` spelling, which only the Control section answers
/// (unnamed Control rows are addressed as `Row_{ix}`; a User row named
/// `Existing` must not be reachable as `User.Row_0` just because its
/// absent IX defaults to zero) — then the cell in that row.
/// Tombstones shadow like [`tail_one`].
fn tail_two(
    secs: &[&Section],
    b: &str,
    c: &str,
    tomb: &(BTreeSet<String>, BTreeMap<String, BTreeSet<i64>>),
) -> bool {
    let (tomb_names, tomb_ixs) = tomb;
    let synthetic = b.strip_prefix("Row_").and_then(|d| d.parse::<i64>().ok());
    for s in secs {
        for r in &s.rows {
            if r.is_deleted() {
                continue;
            }
            let named = r.n.as_deref() == Some(b);
            // The synthetic `Row_N` spelling answers the raw IX of an
            // UNNAMED row only (the renderer seeds unnamed Controls
            // rows as `Row_{ix}`) — a named row (`Handle`) is reached
            // by its name, not by whatever IX it happens to carry.
            let by_ix =
                synthetic.is_some_and(|n| r.ix == n) && s.name == "Control" && r.n.is_none();
            if (named || by_ix)
                && !tomb_names.contains(b)
                && (r.n.is_some() || !tomb_ixs.get(&s.name).is_some_and(|set| set.contains(&r.ix)))
                && (r.cell(c).is_some() || named_row_default_cell(&s.name, c))
            {
                return true;
            }
        }
    }
    false
}

/// The cells a NAMED row carries by SCHEMA even when the file omits
/// them — a User/Prop row's `Prompt` defaults empty beside its `Value`,
/// a Control row's four position cells (Visio supplies the omitted
/// cells' defaults, so `LEN(User.X.Prompt)` on a Value-only row is
/// valid, not a dangling reference).
fn named_row_default_cell(section: &str, cell: &str) -> bool {
    match section {
        // A User row carries Value and Prompt.
        "User" => matches!(cell, "Value" | "Prompt"),
        // A Shape Data row's own schema: the cells the shipped files
        // store beside Value (measured over the corpus).
        "Property" | "Prop" => matches!(
            cell,
            "Value"
                | "Prompt"
                | "Label"
                | "Type"
                | "Format"
                | "SortKey"
                | "Invisible"
                | "Calendar"
                | "LangID"
                | "Verify"
                | "DataLinked"
        ),
        "Control" => matches!(cell, "X" | "Y" | "XDyn" | "YDyn"),
        _ => false,
    }
}

/// The shape with `id` anywhere in the tree, with the ancestor chain
/// that reaches it (the inheritance resolution of its referenced cells
/// reads the same chain the formula walk builds). Locally deleted
/// shapes (`Del='1'`) answer no reference — a Connect row naming one
/// reports, like one naming an absent ID.
fn find_shape_chain<'a>(
    shapes: &'a [Shape],
    id: i64,
    chain: &mut Vec<&'a Shape>,
) -> Option<&'a Shape> {
    for s in shapes {
        if shape_deleted(s) {
            continue;
        }
        chain.push(s);
        if s.id == id {
            return Some(s);
        }
        if let Some(found) = find_shape_chain(&s.sub_shapes, id, chain) {
            return Some(found);
        }
        chain.pop();
    }
    None
}

/// `Del='1'` on a Shape element — the same xsd:boolean spellings the
/// section reader accepts.
fn shape_deleted(shape: &Shape) -> bool {
    shape
        .attrs
        .iter()
        .find(|(n, _)| n == "Del")
        .and_then(|(_, v)| match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// The local name of an element as captured: the raw capture keeps
/// any namespace prefix, so a `<v:Connects>` element reads
/// `v:Connects` and the comparison must strip it.
fn local_name(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, l)) => l,
        None => name,
    }
}

/// One `<Connect>` row's endpoints as written (`FromSheet`/`FromCell`/
/// `ToSheet`/`ToCell`; the part indexes are not reference vocabulary).
struct ConnectEntry {
    from_sheet: Option<String>,
    from_cell: Option<String>,
    to_sheet: Option<String>,
    to_cell: Option<String>,
}

/// The `<Connect>` rows of a `<Connects>` element's raw inner XML.
/// The model keeps `<Connects>` verbatim ([`crate::model::Page]'s
/// `contents_raw`), so this rule reads the entries straight out of the
/// captured text — `Connect_Type` is an empty element in [MS-VSDX],
/// so only its four reference attributes matter here.
fn connect_entries(inner: &str) -> Vec<ConnectEntry> {
    let mut r = quick_xml::Reader::from_str(inner);
    let mut out = Vec::new();
    loop {
        let mut buf = Vec::new();
        match r.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) | Ok(quick_xml::events::Event::Empty(e)) => {
                if local_name(e.name().as_ref()) != "Connect" {
                    continue;
                }
                let mut entry = ConnectEntry {
                    from_sheet: None,
                    from_cell: None,
                    to_sheet: None,
                    to_cell: None,
                };
                for a in e.attributes().flatten() {
                    let v = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .unwrap_or_default()
                        .into_owned();
                    match a.key.as_ref() {
                        "FromSheet" => entry.from_sheet = Some(v),
                        "FromCell" => entry.from_cell = Some(v),
                        "ToSheet" => entry.to_sheet = Some(v),
                        "ToCell" => entry.to_cell = Some(v),
                        _ => {}
                    }
                }
                out.push(entry);
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Ok(_) => continue,
            Err(_) => break, // captured text that does not re-parse stays unjudged
        }
    }
    out
}

/// The Connects rule: every row's FromSheet/ToSheet must name a shape
/// on that page, and a present FromCell/ToCell must resolve as a cell
/// reference on the sheet it names (the corpus spellings: a 1-D
/// connector's own `BeginX`/`EndX`, a control handle row
/// `Controls.Row_2`, a connection point `Connections.X48`). Warning,
/// not error: the connector still draws — the opener reads these parts
/// and tolerates a stray row (issue #497). A Connects element that
/// does not re-parse stays unjudged (the XML rules own that defect).
fn connects_rules(doc: &Document, page: &Page, label: &str, out: &mut Vec<Diagnostic>) {
    for raw in &page.contents_raw {
        if local_name(&raw.name) != "Connects" {
            continue;
        }
        for (i, entry) in connect_entries(&raw.inner).into_iter().enumerate() {
            connect_endpoint(doc, page, label, i + 1, "From", &entry, out);
            connect_endpoint(doc, page, label, i + 1, "To", &entry, out);
        }
    }
}

/// One endpoint of one Connect row: the sheet side must name a shape
/// on the page, and a present cell side must resolve on that shape
/// (the same reference walk the formula rules use — through master
/// inheritance, so an instanced connector's `BeginX` still binds).
fn connect_endpoint(
    doc: &Document,
    page: &Page,
    label: &str,
    row: usize,
    which: &str,
    entry: &ConnectEntry,
    out: &mut Vec<Diagnostic>,
) {
    let (sheet, cell) = match which {
        "From" => (&entry.from_sheet, &entry.from_cell),
        _ => (&entry.to_sheet, &entry.to_cell),
    };
    let Some(id_text) = sheet else {
        // The cell attributes are optional; the sheet attributes are
        // not ([MS-VSDX] Connect_Type) — a row without one is a
        // defect like a row naming a shape nothing carries.
        out.push(Diagnostic {
            rule_id: "ref-connects-target-missing",
            severity: Severity::Warning,
            part: label.to_string(),
            message: format!("Connect row {row}: no {which}Sheet attribute"),
        });
        return;
    };
    let mut chain = Vec::new();
    let found = id_text
        .trim()
        .parse::<i64>()
        .ok()
        .and_then(|id| find_shape_chain(&page.shapes, id, &mut chain));
    let Some(shape) = found else {
        out.push(Diagnostic {
            rule_id: "ref-connects-target-missing",
            severity: Severity::Warning,
            part: label.to_string(),
            message: format!(
                "Connect row {row}: {which}Sheet {id_text}, which no shape on the page carries"
            ),
        });
        return;
    };
    let Some(cell) = cell.as_deref().map(str::trim).filter(|c| !c.is_empty()) else {
        return;
    };
    if !path_resolves(doc, Some(&shape.sheet), Some((shape, &chain[..])), cell) {
        out.push(Diagnostic {
            rule_id: "ref-connects-target-missing",
            severity: Severity::Warning,
            part: label.to_string(),
            message: format!(
                "Connect row {row}: {which}Cell {cell} does not resolve on shape {}",
                shape.id
            ),
        });
    }
}

/// The `.rels` part name owning `part` (`_rels/.rels` at the root).
fn rels_name_for(part: &str) -> String {
    match part.rfind('/') {
        Some(i) => format!("{}/_rels/{}.rels", &part[..i], &part[i + 1..]),
        None => format!("_rels/{part}.rels"),
    }
}

/// The structural discovery: the main document part and the
/// pages/masters indexes, with `clean` saying every rels part it
/// consulted parsed (a malformed root rels yields an unreliable set,
/// and repair must not drop anything on it; the walk candidates'
/// sidecars meet the same gate, #491). The main part carries
/// the opener's own fallbacks (`parse::find_main_part`) — the
/// `/document` relationship, then the conventional `visio/document.xml`
/// path, then the content-type walk — so repair never drops a part the
/// opener would still open (CodeRabbit round 3). Where that walk's
/// pick is in doubt, every part the opener could take is protected
/// too ([`Structural::also_structural`]). Every recorded name is the
/// archive's STORED spelling — discovery resolves case-insensitively
/// (OPC part-name equivalence) and protection must compare against
/// what the archive actually holds, not the relationship's own casing
/// (round 4).
#[derive(Default)]
struct Structural {
    doc: Option<String>,
    pages: Option<String>,
    masters: Option<String>,
    /// Further STRUCTURAL parts the opener could read in place of the
    /// three above: when its content-type walk can stop at more than
    /// one main document part, every other part it may stop at, and
    /// the pages/masters index each of those resolves.
    also_structural: BTreeSet<String>,
    /// Pages/masters indexes resolved from a SECONDARY main part's
    /// relationships (the split of `also_structural` above): the
    /// relationship from that part establishes the role, so a
    /// coverage repair types them with the same plural media types as
    /// the primary indexes (CodeRabbit on #487 — the sniff fell to
    /// octet-stream where the old `.xml` name branch had said
    /// `pages+xml`). Stored-spelling names.
    also_pages: BTreeSet<String>,
    also_masters: BTreeSet<String>,
    /// Page/master CONTENT parts their index ENTRIES open — selected
    /// by relationship Id, the opener's own lookup (round 4) — the
    /// role that types a coverage repair, ahead of the path
    /// conventions. Stored-spelling names.
    page_parts: BTreeSet<String>,
    master_parts: BTreeSet<String>,
    /// The core-properties part the package rels name (round 5) —
    /// its coverage repair carries the core-properties media type,
    /// not generic XML.
    core_properties: Option<String>,
    clean: bool,
}

impl Structural {
    /// Every protected part name.
    fn protected(&self) -> BTreeSet<String> {
        self.also_structural
            .iter()
            .cloned()
            .chain(
                [&self.doc, &self.pages, &self.masters]
                    .into_iter()
                    .flatten()
                    .cloned(),
            )
            .collect()
    }
}

fn index_parts(parts: &BTreeMap<String, Vec<u8>>) -> Structural {
    let mut out = Structural {
        clean: true,
        ..Structural::default()
    };
    let ci = ci_index(parts);
    // The main part, with the opener's fallbacks.
    let mut doc: Option<String> = None;
    if let Some(root_rels) = stored_part(parts, &ci, "_rels/.rels") {
        // An undecodable or malformed root rels parses only a prefix
        // (or nothing) — discovery is unreliable, and the caller must
        // not drop anything on it.
        let Ok(root_text) = decode_xml(root_rels) else {
            out.clean = false;
            return out;
        };
        if check_well_formed(&root_text).is_err() {
            out.clean = false;
            return out;
        }
        for rel in relationships_raw(&root_text) {
            // Only entries the OPENER reads participate in selection
            // (round 10): an id-LESS decoy first in document order
            // must not claim the protection the opener never gives
            // it — `Package::rel_target` and `find_main_part` both
            // skip it. An entry with an EMPTY Id is read there all
            // the same and selects the part the opener opens, so it
            // carries the protection.
            if !rel.opener_reads {
                continue;
            }
            // The opener's document spelling test is
            // `ends_with("/document")`, not a bare token (round 10):
            // `Type="document"` selects nothing there and must not
            // divert protection from the real main part here.
            let is_doc = rel.ty.ends_with("/document") || rel.ty.ends_with("/officeDocument");
            let target = resolve_rel_target("", &rel.target).to_ascii_lowercase();
            let stored = ci.get(&target);
            if is_doc && !rel.external && doc.is_none() {
                doc = stored.cloned();
            } else if rel.ty.rsplit('/').next() == Some("core-properties")
                && !rel.external
                && stored.is_some()
            {
                out.core_properties = stored.cloned();
            }
        }
    }
    if doc.is_none() {
        doc = ci.get("visio/document.xml").cloned();
    }
    if doc.is_none() {
        // The opener's LAST resort is its content-type walk, read
        // through the opener's own manifest parser.
        let mains = opener_main_parts(parts);
        // A pick in doubt protects every part the opener could stop
        // at, and the index each of those resolves — not just the
        // first.
        for other in mains.iter().skip(1) {
            let rels = rels_name_for(other);
            out.also_structural.insert(other.clone());
            // The primary candidate's gate, one candidate out (#491):
            // an undecodable or malformed sidecar cannot be trusted
            // to name this candidate's indexes, so the pages or
            // masters part behind it would stay unprotected and the
            // drop pass could delete it as malformed — discovery goes
            // unclean (the drop pass stands down) and the candidate
            // is SKIPPED, while every readable candidate, and the
            // primary below, keep feeding the coverage pass their
            // roles: `clean` gates drops alone, not the typing
            // repairs that still run (CodeRabbit on #491). A MISSING
            // sidecar names nothing: there is no index to protect.
            if let Some(raw) = stored_part(parts, &ci, &rels) {
                let Ok(text) = decode_xml(raw) else {
                    out.clean = false;
                    continue;
                };
                if check_well_formed(&text).is_err() {
                    out.clean = false;
                    continue;
                }
                let (pages, masters) = indexes_from_rels(&ci, &rels, &text);
                if let Some(p) = pages {
                    out.also_pages.insert(p.clone());
                    out.also_structural.insert(p);
                }
                if let Some(m) = masters {
                    out.also_masters.insert(m.clone());
                    out.also_structural.insert(m);
                }
            }
        }
        doc = mains.first().cloned();
    }
    let Some(doc) = doc else {
        return out;
    };
    out.doc = Some(doc.clone());
    let doc_rels = rels_name_for(&doc);
    // The sidecar lookup resolves through the case-folded inventory
    // (round 5): an archive storing `visio/_rels/DOCUMENT.xml.rels`
    // is the same part as the generated spelling, and missing it
    // used to leave discovery `clean` while the indexes it would
    // have named went unprotected.
    if let Some(raw) = stored_part(parts, &ci, &doc_rels) {
        // Same rule one level down: a malformed doc rels cannot be
        // trusted to name the indexes — but only ITS indexes. The
        // readable candidates above keep their roles, so discovery
        // marks itself unclean and falls through to the content-role
        // union below instead of returning (CodeRabbit on #491's
        // round: the early return left an uncovered alternate page
        // typed octet-stream where its own index named it a page).
        match decode_xml(raw) {
            Ok(doc_text) if check_well_formed(&doc_text).is_ok() => {
                let (pages, masters) = indexes_from_rels(&ci, &doc_rels, &doc_text);
                out.pages = pages;
                out.masters = masters;
            }
            _ => out.clean = false,
        }
    }
    // Page/master content roles straight from the index
    // relationships (round 4): a page at ANY path carries the
    // singular page type when its index links it — the path
    // conventions are only the fallback.
    out.page_parts = index_roles(parts, &ci, out.pages.as_ref(), "Page");
    out.master_parts = index_roles(parts, &ci, out.masters.as_ref(), "Master");
    // Secondary indexes select contents too (CodeRabbit on #487): the
    // opener can stop at the secondary main part and follow ITS page
    // and master relationships, so their entries' targets join the
    // content roles — union with the primary sets; unselected targets
    // keep no role either way.
    for index in out.also_pages.clone() {
        out.page_parts
            .extend(index_roles(parts, &ci, Some(&index), "Page"));
    }
    for index in out.also_masters.clone() {
        out.master_parts
            .extend(index_roles(parts, &ci, Some(&index), "Master"));
    }
    out
}

/// Every main document part the OPENER's content-type walk may stop
/// at: its parts in sorted order up to and including the first one
/// certainly typed as the main document (the walk never reaches past
/// a certain one). A part whose Overrides dispute the main-document
/// type — case-variant or an exact collision (#481) — comes before
/// that point and is listed too: the opener reads it by one
/// deterministic pick, and the verdict still guards it.
///
/// The manifest is read by the opener's own parser, whatever the
/// validator's stricter reader makes of it: a package the opener
/// opens is a package whose main part needs protecting. Empty when
/// that parser rejects the manifest — the opener cannot open then,
/// and there is no main part left to protect.
fn opener_main_parts(parts: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    use crate::opc::MainVerdict;
    let Some(raw) = parts.get("[Content_Types].xml") else {
        return Vec::new();
    };
    // The same lossy text the opener hands its parser.
    let Ok(maps) =
        crate::opc::parse_content_types(&String::from_utf8_lossy(raw)).map(|scan| scan.maps)
    else {
        return Vec::new();
    };
    let mut mains = Vec::new();
    for name in parts.keys() {
        match maps.main_document_verdict(name) {
            MainVerdict::No => continue,
            MainVerdict::Contested => mains.push(name.clone()),
            MainVerdict::Yes => {
                mains.push(name.clone());
                break;
            }
        }
    }
    mains
}

/// The pages and masters indexes the OPENER resolves from a main
/// part's relationships (`Package::rel_target`'s selection): the FIRST
/// internal entry of each type that its reader reads, in stored
/// spelling, and only when the part is in the package.
fn indexes_from_rels(
    ci: &BTreeMap<String, String>,
    doc_rels: &str,
    text: &str,
) -> (Option<String>, Option<String>) {
    let (mut pages, mut masters) = (None, None);
    for rel in relationships_raw(text) {
        // Opener-visible entries only (round 10 — see the root loop
        // of `index_parts`): `Package::rel_target` resolves through
        // the opener's reader.
        if rel.external || !rel.opener_reads {
            continue;
        }
        let suffix = rel.ty.rsplit('/').next().unwrap_or("");
        let target = resolve_rel_target(&rels_base_dir(doc_rels), &rel.target);
        let Some(stored) = ci.get(&target.to_ascii_lowercase()) else {
            continue;
        };
        // FIRST existing target wins — the opener's own
        // `Package::rel_target` takes the first typed relationship,
        // so protection must land on the index the opener actually
        // reads, not the last one (CodeRabbit round 6).
        match suffix {
            "pages" if pages.is_none() => pages = Some(stored.clone()),
            "masters" if masters.is_none() => masters = Some(stored.clone()),
            _ => {}
        }
    }
    (pages, masters)
}

/// A part lookup that resolves through the case-folded inventory
/// (OPC part-name equivalence): the archive may spell the name
/// differently than the caller generated it (round 5).
fn stored_part<'a>(
    parts: &'a BTreeMap<String, Vec<u8>>,
    ci: &BTreeMap<String, String>,
    name: &str,
) -> Option<&'a Vec<u8>> {
    ci.get(&name.to_ascii_lowercase())
        .and_then(|stored| parts.get(stored))
}

/// The parts an index's ENTRIES can open, in stored spelling — every
/// PRESENT target of a relationship Id an entry selects, resolved the
/// way the opener resolves it (`parse.rs` looks the Id up among the
/// sidecar's internal relationships and never consults the Type).
/// The loader opens the FIRST same-Id match, and repair's prune
/// removes entries one at a time, so a later same-Id target can be
/// PROMOTED to that first match — every present target of a selected
/// Id carries the role, and a malformed one anywhere in the chain
/// drops instead of surfacing unscanned after the prune (CodeRabbit
/// on #487). A typed sidecar entry whose Id NO entry selects — a
/// leftover from a deleted page — confers nothing and its target
/// keeps no role. Empty when the index or its rels is absent or not
/// reliably readable (the path fallbacks type those parts instead).
fn index_roles(
    parts: &BTreeMap<String, Vec<u8>>,
    ci: &BTreeMap<String, String>,
    index: Option<&String>,
    entry: &str,
) -> BTreeSet<String> {
    let Some(index) = index else {
        return BTreeSet::new();
    };
    // The Ids the index's own entries open with — the opener's
    // selection; a malformed index opens nothing.
    let Some(raw_index) = stored_part(parts, ci, index) else {
        return BTreeSet::new();
    };
    let selected: BTreeSet<String> = index_rel_ids(&String::from_utf8_lossy(raw_index), entry)
        .into_iter()
        .collect();
    if selected.is_empty() {
        return BTreeSet::new();
    }
    let rels = rels_name_for(index);
    let Some(raw) = stored_part(parts, ci, &rels) else {
        return BTreeSet::new();
    };
    let Ok(text) = decode_xml(raw) else {
        return BTreeSet::new();
    };
    if check_well_formed(&text).is_err() {
        return BTreeSet::new();
    }
    let base = rels_base_dir(&rels);
    // Opener-visible internal entries only (round 10 — see the root
    // loop of `index_parts`). Every PRESENT target of a selected Id
    // carries the role, not just the loader's first match: the prune
    // removes entries one by one (an absent target here, a dropped
    // part there), and each removal promotes the NEXT same-Id entry
    // to the loader's pick — a malformed part shadowed behind
    // another used to surface unscanned there (CodeRabbit on #487).
    // Typing the whole chain keeps the post-prune first match a
    // healthy page or nothing; absent targets stay out (`ci` fails
    // to resolve them), and payloads of ids no entry selects keep no
    // role.
    let rels: Vec<_> = relationships_raw(&text)
        .into_iter()
        .filter(|rel| rel.opener_reads && !rel.external)
        .collect();
    selected
        .iter()
        .flat_map(|rid| rels.iter().filter(|rel| rel.id == *rid))
        .map(|rel| resolve_rel_target(&base, &rel.target).to_ascii_lowercase())
        .filter_map(|t| ci.get(&t).cloned())
        .collect()
}

// ---------------------------------------------------------------------------
// Repair
// ---------------------------------------------------------------------------

/// Apply the safe, evidenced repairs to a package's bytes:
///
/// - a part whose XML is malformed is DROPPED (with its rels part
///   and content-type override) unless it is a structural index —
///   a missing page/master part opens empty, the same semantics
///   stencils already rely on. The drop needs EVIDENCE of an XML
///   role (#487): the part's own declaration, or a relationship the
///   opener follows — a part its name alone calls `.xml` is kept,
///   its coverage gap or contested declaration reported;
/// - a part with no content-type coverage gains an `Override` entry
///   (typed by role, Visio's own part vocabulary — never an XML type
///   guessed from a name nothing links);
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
    // `_rels/.rels` (or the document part's own rels — any candidate
    // the content-type walk protects, #491) makes the protected set
    // unreliable, and an unreliable set could name the main document
    // part as droppable (CodeRabbit round 2).
    let structural = index_parts(&parts);
    let protected = structural.protected();
    // The manifest, read BEFORE any drop — both the drop filter (what
    // is an XML part, rounds 5–6) and the coverage pass below use it.
    let manifest = read_manifest(&parts);
    // A manifest that is not WELL-FORMED is diagnosis, not evidence
    // (round 10): `read_manifest` accepts a prefix-parseable stream,
    // but its trailing garbage means the declarations were read on
    // faith — an Override typing a binary `payload.dat` as XML from
    // such a manifest must not make a part droppable, and the
    // manifest-rebuild gate below already refuses to rewrite it.
    // Under it the drop scan asks a relationship, not the part's name
    // (see the filter below).
    let manifest_wf = matches!(&manifest, Manifest::Ready(_))
        && parts
            .get("[Content_Types].xml")
            .and_then(|raw| decode_xml(raw).ok())
            .is_some_and(|text| check_well_formed(&text).is_ok());
    // The drop scan's manifest is the STRICT view — the direct,
    // namespace-resolved declarations alone (`CtScan::strict_maps`):
    // deletion follows the strictest reading the way protection
    // follows the widest (#490; CodeRabbit on its convergence). A
    // declaration only the opener's lenience reads — bare-named in a
    // foreign namespace, or nested — used to stay outside this
    // reader's evidence; the one shared scan binds it for coverage
    // and discovery, but a part whose XML-ness rests on it alone is
    // not deletable on the manifest's word (the canonical Default
    // beside it may type the very same part binary).
    let drop_manifest = if manifest_wf {
        parts
            .get("[Content_Types].xml")
            .and_then(|raw| decode_xml(raw).ok())
            .and_then(|text| {
                crate::opc::parse_content_types(&text)
                    .ok()
                    .map(|scan| Manifest::Ready(scan.strict_maps))
            })
            .unwrap_or(Manifest::Absent)
    } else {
        Manifest::Absent
    };
    // The OPENER's maps, read independently of the report above
    // (CodeRabbit round 2 on PR #602): the report refuses a manifest
    // whose declaration values do not decode — a refusal this scan's
    // convergence newly reaches, because the shared reader now reads
    // the NESTED declaration carrying the bad value the old validator
    // never saw. Under that refusal the drop filter below falls back
    // to relationship vouching, and the binary Default sitting beside
    // the nested declaration used to lose its veto there. The opener
    // scan is lenient where the report is strict — it flags an
    // undecodable value and keeps reading — so its maps still carry
    // the manifest's words; on the relationship-only path those maps
    // PREVENT a deletion the same way they do under a trusted
    // manifest, and never authorize one (a stream even the lenient
    // scan cannot parse stays Absent and vetoes nothing).
    let opener_manifest = parts
        .get("[Content_Types].xml")
        .and_then(|raw| decode_xml(raw).ok())
        .and_then(|text| {
            crate::opc::parse_content_types(&text)
                .ok()
                .map(|scan| Manifest::Ready(scan.maps))
        })
        .unwrap_or(Manifest::Absent);
    let mut membership = xml_membership(&parts, &drop_manifest);
    // An UNCOVERED part's drop verdict comes from a RELATIONSHIP, not
    // its name or a guessed type (round 8, #487): an index-linked
    // `sheet.dat` with no override is malformed-droppable in the SAME
    // repair pass — the drop scan's name/manifest verdict alone used
    // to skip it, and the CLI would write a package that still failed
    // to open. But the sniff that typed every uncovered part also
    // typed `visio/pages/notes.xml` page XML by its PATH — a part
    // nothing links — and a plain-text payload was droppable on that
    // guess. Only a page/master part its index ENTRIES select (the
    // opener's Id lookup — a typed sidecar entry nothing selects
    // vouches for nothing), or the
    // core-properties part the package rels name (CodeRabbit on #487
    // — the coverage pass types that one core-properties+xml, and a
    // role the repair types XML but never drops makes a malformed
    // part a SECOND repair's deletion), vouches for a part here; the
    // part's own declaration already spoke (or contested) in the
    // manifest verdict above.
    if let Manifest::Ready(maps) = &drop_manifest {
        for name in parts.keys() {
            let covered = override_covers(&maps.overrides, name)
                || part_ext(name)
                    .is_some_and(|e| maps.defaults.contains_key(&e.to_ascii_lowercase()));
            if !covered && name != "[Content_Types].xml" {
                membership.insert(
                    name.to_ascii_lowercase(),
                    structural.page_parts.contains(name)
                        || structural.master_parts.contains(name)
                        || structural
                            .core_properties
                            .as_deref()
                            .is_some_and(|c| c.eq_ignore_ascii_case(name)),
                );
            }
        }
    }
    let malformed: Vec<(String, String)> = if structural.clean {
        parts
            .iter()
            .filter_map(|(name, data)| {
                // Droppable: an ordinary XML part outside the structural
                // indexes. NEVER a rels part — `_rels/.rels` malformed
                // would strand the package-to-document relationship
                // itself (the error stays reported; repair just cannot
                // help), and a malformed structural-index rels strands
                // the index the same way. An encoding the layer cannot
                // decode is never judged malformed (CodeRabbit round 3:
                // a UTF-16 page must not be dropped on lossy pseudo-XML).
                // XML membership follows the part's own declaration
                // (rounds 5–6): an index-linked `sheet.dat` page is
                // droppable salvage, a `payload.xml` typed octet-stream
                // is binary — and the rels check is case-insensitive
                // (`pages.xml.RELS` is a sidecar, round 6). Under the
                // trusted manifest an UNDECLARED part is never XML by
                // its name (#487) — the relationship overwrite above is
                // the only word that can vouch for an uncovered one.
                //
                // Under an UNRELIABLE manifest neither the manifest nor
                // the part's name is evidence of an XML role: an
                // unlinked `payload.xml`, declared octet-stream by the
                // very manifest that cannot be trusted, used to be
                // dropped on its name alone. Only a relationship the
                // index ENTRIES select — read from the index, never
                // the manifest — vouches for a part there.
                //
                // And under a reliable one, the strict view alone is
                // still not the whole word: the OPENER's own reading
                // vetoes a part it types binary or contested
                // ([`opener_vetoes_drop`], CodeRabbit round 2 on #490)
                // — deletion needs both readings' agreement. The same
                // veto guards the relationship-only path (CodeRabbit
                // round 2 on PR #602): a relationship vouches XML-hood,
                // it does not overrule the opener typing the part
                // binary.
                let xml_role = if manifest_wf {
                    part_is_xml(name, &membership) && !opener_vetoes_drop(&manifest, name)
                } else {
                    (structural.page_parts.contains(name) || structural.master_parts.contains(name))
                        && !opener_vetoes_drop(&opener_manifest, name)
                };
                if !xml_role
                    || is_rels_part(name)
                    || name == "[Content_Types].xml"
                    || protected.contains(name)
                {
                    return None;
                }
                decode_xml(data)
                    .ok()
                    .and_then(|text| check_well_formed(&text).err())
                    .map(|message| (name.clone(), message))
            })
            .collect()
    } else {
        Vec::new()
    };
    let pre_drop_ci = ci_index(&parts);
    for (name, why) in &malformed {
        applied.push(AppliedRepair {
            rule_id: "xml-malformed",
            part: name.clone(),
            message: format!("dropped the part ({why})"),
        });
        parts.remove(name);
        // The dropped part's own rels goes with it (its content-type
        // override is stripped by the unified pass below) — resolved
        // through the case-folded inventory: a sidecar stored as
        // `_rels/PAGE1.xml.rels` is the dropped page's sidecar too
        // (CodeRabbit round 6). The removal is REPORTED as its own
        // salvage row (round 7): deleting an orphaned sidecar is a
        // separate decision from leaving a malformed standalone one
        // alone, and the report said only "page dropped".
        let sidecar = rels_name_for(name);
        let stored_sidecar = pre_drop_ci
            .get(&sidecar.to_ascii_lowercase())
            .cloned()
            .unwrap_or(sidecar);
        if parts.remove(&stored_sidecar).is_some() {
            applied.push(AppliedRepair {
                rule_id: "xml-malformed",
                part: stored_sidecar.clone(),
                message: "dropped the part's rels sidecar (the part was dropped)".into(),
            });
        }
    }
    // -- content types (one unified pass) ---------------------------------
    // Stale overrides (their part dropped above) and missing coverage
    // are fixed by REBUILDING the part from its parsed entries — no
    // string surgery on the original bytes (a paired-spelling
    // `<Override></Override>` or a trailing comment used to defeat
    // the substring edits, CodeRabbit round 2). The rebuilt document
    // carries the canonical content-types namespace, so additions are
    // real OPC declarations whatever prefix the source used. The
    // rebuild reads a DECODABLE, WELL-FORMED part only (CodeRabbit
    // round 4): a malformed content-types stream (trailing text after
    // `</Types>`) parses a prefix of its declarations, and rebuilding
    // from it would silently discard the tail — the same rule the
    // rels prune follows. The malformed diagnostic stands; a
    // well-formed part can still gain a missing override below.
    let ci = ci_index(&parts);
    if let Some(mut maps) = manifest_rebuildable(&parts) {
        let mut changed = false;
        // A leftover Override names a part that no longer exists
        // (OPC part-name equivalence for the lookup) — the group key
        // is the folded name, so every declaration of the stale group
        // goes together. Sorted, so the reported repairs are
        // deterministic whatever the map's iteration order (CodeRabbit
        // on #481).
        let mut stale: Vec<String> = maps
            .overrides
            .keys()
            .filter(|pn| !ci.contains_key(*pn))
            .cloned()
            .collect();
        stale.sort_unstable();
        for pn in &stale {
            maps.overrides.remove(pn);
            changed = true;
            applied.push(AppliedRepair {
                rule_id: "opc-content-type-stale",
                part: pn.clone(),
                message: "removed the override (the part is not in the package)".into(),
            });
        }
        // Parts iterate sorted, so the additions land in the same
        // order a fresh package would carry. The case-folded
        // override index makes coverage a lookup per part
        // (CodeRabbit round 4).
        let missing: Vec<String> = parts
            .keys()
            .filter(|name| {
                **name != "[Content_Types].xml"
                    && !override_covers(&maps.overrides, name)
                    && !part_ext(name)
                        .is_some_and(|ext| maps.defaults.contains_key(&ext.to_ascii_lowercase()))
            })
            .cloned()
            .collect();
        for name in &missing {
            let ct = sniff_content_type(name, &structural);
            maps.overrides
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push((name.clone(), ct.to_string()));
            changed = true;
            applied.push(AppliedRepair {
                rule_id: "opc-content-type-missing",
                part: name.clone(),
                message: format!("added a content-type override ({ct})"),
            });
        }
        if changed {
            let rebuilt = rebuild_content_types(&maps);
            parts.insert("[Content_Types].xml".to_string(), rebuilt.into_bytes());
        }
    }
    // -- dangling relationships -------------------------------------------
    for rels_name in parts
        .keys()
        .filter(|n| is_rels_part(n))
        .cloned()
        .collect::<Vec<_>>()
    {
        // An UNDECODABLE, MALFORMED, or NON-CANONICAL rels part is
        // never rebuilt: the raw reader returns only the prefix that
        // parsed, and rebuilding from that (or from lossy replacement
        // characters) would silently discard the tail — a repair
        // beyond what the evidence supports (CodeRabbit rounds 2 and
        // 4). Round 5 adds `rels_rebuildable`: OPC lets a
        // relationships part carry extension elements and attributes
        // the canonical rebuild cannot re-emit, so a part holding any
        // is left untouched and its diagnostic stands; only
        // well-formed, rebuildable parts get pruned.
        let Ok(text) = decode_xml(&parts[&rels_name]) else {
            continue;
        };
        if check_well_formed(&text).is_err() || !rels_rebuildable(&text) {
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
                if ci.contains_key(&abs.to_ascii_lowercase()) {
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
        // All-or-nothing: the archive builds in memory, and a write
        // that cannot complete reports NOTHING applied — the caller
        // must never save original bytes beside a repairs-applied
        // report (CodeRabbit round 3).
        let written = (|| {
            for (name, data) in &parts {
                zw.start_file(name.as_str(), opts)?;
                use std::io::Write as _;
                zw.write_all(data)?;
            }
            zw.finish()?;
            Ok::<(), zip::result::ZipError>(())
        })();
        if written.is_err() {
            return (bytes.to_vec(), Vec::new());
        }
    }
    (w.into_inner(), applied)
}

/// A content-type guess for a coverage repair — Visio's own part
/// vocabulary, keyed to the part's ROLE: the pages/masters INDEX
/// parts carry the plural `pages+xml`/`masters+xml` types while a
/// page or master CONTENT part carries the singular (Visio drops a
/// page declared with the index type, #345). Roles come from the
/// structural discovery — a page linked from its index gets the page
/// type at ANY path (CodeRabbit round 4); the package rels name the
/// core-properties part (round 5). A part with no role gets its
/// IMAGE type by extension or the honest unknown — never an XML
/// type guessed from its name or path (#487): an Override this pass
/// invented as `application/xml` would be the very evidence a later
/// pass drops the part on.
fn sniff_content_type(name: &str, structural: &Structural) -> &'static str {
    // The structural ROLE wins first — a main document part at a
    // non-conventional path still gets the drawing type (CodeRabbit
    // round 3), the indexes keep their plural types, the index LINKS
    // type page/master content parts (round 4) before any path
    // convention is consulted, and the package rels name the
    // core-properties part (round 5). Both sides of every set
    // membership carry the archive's STORED spelling, so the
    // lookups are exact (round 5: no per-part scans).
    if structural
        .doc
        .as_deref()
        .is_some_and(|d| d.eq_ignore_ascii_case(name))
    {
        return "application/vnd.ms-visio.drawing.main+xml";
    }
    if structural
        .pages
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case(name))
    {
        return "application/vnd.ms-visio.pages+xml";
    }
    if structural
        .masters
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case(name))
    {
        return "application/vnd.ms-visio.masters+xml";
    }
    // A SECONDARY main part's indexes carry the same plural types:
    // their relationship from that part establishes the role
    // (CodeRabbit on #487 — these fell to octet-stream).
    if structural.also_pages.contains(name) {
        return "application/vnd.ms-visio.pages+xml";
    }
    if structural.also_masters.contains(name) {
        return "application/vnd.ms-visio.masters+xml";
    }
    if structural.page_parts.contains(name) {
        return "application/vnd.ms-visio.page+xml";
    }
    if structural.master_parts.contains(name) {
        return "application/vnd.ms-visio.master+xml";
    }
    if structural
        .core_properties
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case(name))
    {
        return "application/vnd.openxmlformats-package.core-properties+xml";
    }
    // The extension folds to lowercase for the match (round 6):
    // `image.PNG` gets the PNG type, not octet-stream. A `.rels`
    // name says XML by ROLE, not by guess. An `.xml` name says
    // nothing here — a part nothing links has no XML role under a
    // readable manifest (#487), and the coverage repair must not
    // invent one.
    match part_ext(name).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("rels") => "application/vnd.openxmlformats-package.relationships+xml",
        Some("png") => "image/png",
        Some("jpeg" | "jpg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("tif" | "tiff") => "image/tiff",
        _ => "application/octet-stream",
    }
}

/// Rebuild `[Content_Types].xml` from its parsed entries — the
/// canonical content-types namespace (so added overrides are real OPC
/// declarations whatever prefix the source document used, CodeRabbit
/// round 2), entries sorted, attribute values escaped. A CONTESTED
/// group rides verbatim — every declaration of the key is re-emitted
/// as-is, never collapsed to the survivor (#481 step 4): the rebuild
/// must not take a side in the manifest's own dispute.
fn rebuild_content_types(maps: &crate::opc::TypeMaps) -> String {
    let mut out = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    out.push_str(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#);
    // The grouped maps have no iteration order of their own; the keys
    // sort, the declarations within a key keep their document order.
    let mut groups: Vec<(&String, &crate::opc::CtGroup)> = maps.defaults.iter().collect();
    groups.sort_unstable_by(|a, b| a.0.cmp(b.0));
    for (_, declarations) in groups {
        for (ext, ct) in declarations {
            let _ = write!(
                out,
                r#"<Default Extension="{}" ContentType="{}"/>"#,
                xml_attr_escape(ext),
                xml_attr_escape(ct)
            );
        }
    }
    let mut groups: Vec<(&String, &crate::opc::CtGroup)> = maps.overrides.iter().collect();
    groups.sort_unstable_by(|a, b| a.0.cmp(b.0));
    for (_, declarations) in groups {
        for (pn, ct) in declarations {
            let _ = write!(
                out,
                r#"<Override PartName="/{}" ContentType="{}"/>"#,
                xml_attr_escape(pn),
                xml_attr_escape(ct)
            );
        }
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

/// Whether a well-formed rels part carries ONLY what
/// [`rebuild_rels`] can re-emit: the XML declaration, whitespace,
/// the OPC-root (nothing but namespace declarations on it — any
/// prefix spelling), and direct OPC `Relationship` children whose
/// attributes are exactly the four the writer knows. OPC permits
/// extension elements, comments, and extra attributes in a
/// relationships part; a prune that rewrote one of those would
/// silently discard markup, so [`rels_rebuildable`] false leaves
/// the part untouched and its diagnostic stands (CodeRabbit round
/// 5).
fn rels_rebuildable(xml: &str) -> bool {
    use crate::opc::OPC_RELS_NS;
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut bindings: Vec<(String, String)> = Vec::new();
    let mut depth = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Decl(_)) => {}
            // Non-whitespace TEXT is content the rebuild would drop.
            Ok(Event::Text(t)) => {
                if !t.as_ref().bytes().all(|b| b.is_ascii_whitespace()) {
                    return false;
                }
            }
            Ok(Event::Start(e)) => {
                if depth == 0 {
                    bindings = crate::opc::ns_bindings(&e);
                    if !crate::opc::is_rels_root(&e, &bindings) {
                        return false;
                    }
                    for a in e.attributes().flatten() {
                        let key = a.key.as_ref();
                        if key != "xmlns" && !key.starts_with("xmlns:") {
                            return false; // an extension attribute
                        }
                    }
                } else if depth == 1 {
                    if !rel_attrs_known(&e, &bindings, OPC_RELS_NS) {
                        return false;
                    }
                } else {
                    return false; // nested markup under a Relationship
                }
                depth += 1;
            }
            Ok(Event::Empty(e)) => {
                if depth == 0 {
                    // An empty root: nothing to preserve beyond itself.
                    let empty_bindings = crate::opc::ns_bindings(&e);
                    if !crate::opc::is_rels_root(&e, &empty_bindings) {
                        return false;
                    }
                    for a in e.attributes().flatten() {
                        let key = a.key.as_ref();
                        if key != "xmlns" && !key.starts_with("xmlns:") {
                            return false;
                        }
                    }
                } else if depth == 1 {
                    if !rel_attrs_known(&e, &bindings, OPC_RELS_NS) {
                        return false;
                    }
                } else {
                    return false;
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            // Comments, PIs, CDATA — real markup the rebuild drops.
            Ok(_) => return false,
            Err(_) => return false,
        }
        buf.clear();
    }
    true
}

/// One direct child of the rels root is an OPC `Relationship`
/// (namespace-resolved, any prefix spelling) carrying only the four
/// attributes the rebuild re-emits (namespace declarations aside) —
/// each ONCE: a duplicated attribute is forbidden markup the
/// rebuild would silently collapse to one value (CodeRabbit round
/// 6).
fn rel_attrs_known(
    e: &quick_xml::events::BytesStart,
    root_bindings: &[(String, String)],
    ns: &str,
) -> bool {
    let mut in_scope = root_bindings.to_vec();
    for (prefix, uri) in crate::opc::ns_bindings(e) {
        match in_scope.iter_mut().find(|(p, _)| *p == prefix) {
            Some(slot) => slot.1 = uri,
            None => in_scope.push((prefix, uri)),
        }
    }
    let name = e.name();
    let qname: &str = name.as_ref();
    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
    if local != "Relationship" || crate::opc::resolve_ns(qname, &in_scope).as_deref() != Some(ns) {
        return false;
    }
    let mut seen = BTreeSet::new();
    // The three REQUIRED attributes must all be PRESENT (round 9):
    // `rebuild_rels` re-emits Id/Type/Target unconditionally, so an
    // entry carrying only two would come back with a synthesized
    // `Type=""` the source never had — the opener dropped such an
    // entry before the repair and must not accept it after.
    let (mut id, mut ty, mut target) = (false, false, false);
    for a in e.attributes() {
        let Ok(a) = a else {
            return false; // the iterator owns the error `flatten` dropped
        };
        let key = a.key.as_ref();
        if !seen.insert(key.to_string()) {
            return false; // a duplicated attribute
        }
        // PRESENT is not enough: the value must DECODE. The opener
        // takes one it cannot decode as a missing attribute, and
        // `rel_from` — reading through the same decoder — stores it
        // empty, so a kept entry came back with the same synthesized
        // `Type=""` as an absent one.
        if a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .is_err()
        {
            return false;
        }
        match key {
            "Id" => id = true,
            "Type" => ty = true,
            "Target" => target = true,
            _ => {}
        }
        if !(matches!(key, "Id" | "Type" | "Target" | "TargetMode")
            || key == "xmlns"
            || key.starts_with("xmlns:"))
        {
            return false;
        }
    }
    id && ty && target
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
