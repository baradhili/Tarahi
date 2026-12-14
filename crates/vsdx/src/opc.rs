//! Open Packaging Conventions (OPC) container access over a ZIP file.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum OpcError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("zip: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("missing required part: {0}")]
    MissingPart(String),
    #[error("bad relationship XML in {0}")]
    BadRels(String),
    #[error("two zip entries share one exact name")]
    DuplicateEntryName,
    #[error("two entries fold to the same OPC part name {0:?}")]
    CollidingPartName(String),
}

/// A parsed OPC package: part bytes plus the content-type map.
#[derive(Debug, Clone)]
pub struct Package {
    parts: HashMap<String, Vec<u8>>,
    /// extension ("png", "rels", …) -> content type
    defaults: HashMap<String, String>,
    /// part name (leading '/') -> content type override
    overrides: HashMap<String, String>,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self, OpcError> {
        Self::from_reader(std::fs::File::open(path)?)
    }

    /// Parse a package from any seekable stream (in-memory templates).
    pub fn from_reader(reader: impl Read + Seek) -> Result<Self, OpcError> {
        let mut archive = zip::ZipArchive::new(reader)?;
        // The validator's duplicate-name checks (`read_parts` in
        // validate.rs), mirrored so the opener rejects the archives
        // it rejects instead of loading a contested part. EXACT
        // duplicate names collapse inside the archive reader (its
        // central-directory map is name-keyed), so the fold check in
        // the loop cannot see them — the archive's own duplicate
        // count catches the pair first.
        if archive.has_duplicate_names() {
            return Err(OpcError::DuplicateEntryName);
        }
        let mut parts = HashMap::new();
        let mut seen_folds = HashSet::new();
        // zip 9: file_names() yields Result<Cow<str>, ZipError> (non-UTF-8
        // names can now fail); OPC part names are UTF-8, so propagate. The
        // names are owned before the loop — the iterator borrows the archive
        // while by_name below needs it mutably.
        for name in archive
            .file_names()
            .map(|n| n.map(|n| n.into_owned()))
            .collect::<Result<Vec<String>, zip::result::ZipError>>()?
        {
            // Directory entries are not parts (round 8 on #361):
            // skipping them here mirrors the validator's read, which
            // bounds every part's expansion — a directory entry with
            // a stored payload used to decompress OUTSIDE that
            // budget. The predicate is zip's own `is_dir`, which the
            // validator asks of the entry: a name ending in `\` is a
            // directory there as well as `/`.
            if name.ends_with('/') || name.ends_with('\\') {
                continue;
            }
            let key = name.trim_start_matches('/').to_string();
            // Two entries folding to one OPC part name (`PAGE1.xml`
            // beside `page1.xml`; OPC names compare ASCII-case-
            // insensitively) are ONE part with two payloads: the
            // exact-first lookup picked one, a case-variant query
            // picked the other at map order. One stored spelling per
            // folded name keeps `resolve_part`'s match deterministic.
            if !seen_folds.insert(key.to_ascii_lowercase()) {
                return Err(OpcError::CollidingPartName(key));
            }
            let mut f = archive.by_name(&name)?;
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            parts.insert(key, buf);
        }
        let ct = parts
            .get("[Content_Types].xml")
            .ok_or_else(|| OpcError::MissingPart("[Content_Types].xml".into()))?;
        let (defaults, overrides) = parse_content_types(&String::from_utf8_lossy(ct))?;
        Ok(Self {
            parts,
            defaults,
            overrides,
        })
    }

    pub fn part_names(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.parts.keys().map(String::as_str).collect();
        v.sort();
        v
    }

    /// The STORED spelling of a part name (round 7 on #361): exact
    /// first, then the case-insensitive OPC-equivalent match.
    /// Callers that RECORD a part name for the writer resolve
    /// through here, so a save replaces the existing zip entry
    /// instead of adding a case-variant twin beside it. The package
    /// holds at most one stored spelling per folded name
    /// ([`Self::from_reader`] rejects collisions), so the scan has
    /// at most one match to find.
    pub fn resolve_part(&self, name: &str) -> Option<&str> {
        let name = name.trim_start_matches('/');
        if let Some((stored, _)) = self.parts.get_key_value(name) {
            return Some(stored.as_str());
        }
        self.parts
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(k, _)| k.as_str())
    }

    /// A part's bytes. OPC part names compare ASCII-case-
    /// insensitively (round 5 on #361): a rel targeting `PAGE1.xml`
    /// reads the stored `page1.xml` — the exact hit stays first so
    /// the common path never scans.
    pub fn part(&self, name: &str) -> Option<&[u8]> {
        self.resolve_part(name)
            .and_then(|stored| self.parts.get(stored))
            .map(Vec::as_slice)
    }

    /// A part's effective content type, read by `effective_content_type`.
    pub fn content_type_of(&self, part: &str) -> Option<String> {
        effective_content_type(&self.defaults, &self.overrides, part).map(str::to_owned)
    }

    /// The opener's LAST resort for the main document part — the
    /// document relationship and the conventional `visio/document.xml`
    /// path come first (`find_main_part` in `parse.rs`): the first
    /// part, in sorted order, whose effective content type is the
    /// Visio main-document type. The validator's structural discovery
    /// walks the same parts through [`main_document_verdict`], over
    /// these same maps, so it protects what this selects.
    pub(crate) fn main_part_by_content_type(&self) -> Option<String> {
        self.part_names()
            .into_iter()
            .find(|name| {
                self.content_type_of(name)
                    .is_some_and(|ct| is_main_document_type(&ct))
            })
            .map(str::to_owned)
    }

    /// Relationships declared for `part` (looks up `<dir>/_rels/<name>.rels`).
    /// Returns (Id, Type, absolute target, external) quads — an
    /// external relationship's target is kept verbatim (a URL or a
    /// relative reference OUTSIDE the package), never resolved
    /// against the package paths (round 9 on #361).
    pub fn relationships(&self, part: &str) -> Vec<(String, String, String, bool)> {
        let part = part.trim_start_matches('/');
        let (dir, file) = match part.rfind('/') {
            Some(i) => (part[..i].to_string(), &part[i + 1..]),
            None => (String::new(), part),
        };
        let rels_name = if dir.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{dir}/_rels/{file}.rels")
        };
        let Some(raw) = self.part(&rels_name) else {
            return Vec::new();
        };
        parse_relationships(&String::from_utf8_lossy(raw), &dir)
    }

    /// Resolve the target of a relationship relative to the declaring
    /// part. INTERNAL relationships only (round 9): an external
    /// target is not a package part name, and treating one as such
    /// could load an unrelated archive entry that happens to share
    /// the name of a relative external reference.
    pub fn rel_target(&self, part: &str, rel_type_suffix: &str) -> Option<String> {
        self.relationships(part)
            .into_iter()
            .find(|(_, ty, _, external)| {
                !external && ty.rsplit('/').next() == Some(rel_type_suffix)
            })
            .map(|(_, _, target, _)| target)
    }
}

/// Normalize `base_dir` + target (which may contain `../`) to a package part name.
/// A target beginning with `/` is PACKAGE-ROOT-relative (OPC): the
/// owning part's directory does not apply to it (round 4 on #361 —
/// the validator resolved these root-relative while the opener
/// double-resolved `visio/` + `/visio/pages/page1.xml`). The writer
/// resolves targets through this function too, so a save names the
/// part the opener opens.
pub(crate) fn resolve_relative(base_dir: &str, target: &str) -> String {
    let root_relative = target.starts_with('/');
    let target = target.trim_start_matches('/');
    let mut stack: Vec<&str> = if base_dir.is_empty() || root_relative {
        Vec::new()
    } else {
        base_dir.split('/').collect()
    };
    for seg in target.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                stack.pop();
            }
            s => stack.push(s),
        }
    }
    stack.join("/")
}

/// A part's effective content type as the OPENER reads it: the exact
/// Override, else the first Override whose PartName folds to the part
/// (OPC names compare ASCII-case-insensitively), else the extension
/// Default. The extension is everything after the last dot — the
/// whole name when there is none. ONE lookup for both readers: the
/// validator's main-part mirror goes through it too, instead of a
/// copy of these rules that could type a part differently.
pub(crate) fn effective_content_type<'a>(
    defaults: &'a HashMap<String, String>,
    overrides: &'a HashMap<String, String>,
    part: &str,
) -> Option<&'a str> {
    let part = part.trim_start_matches('/');
    if let Some(t) = overrides.get(part) {
        return Some(t);
    }
    // Override PartNames compare case-insensitively (round 9 on #361,
    // OPC part-name equivalence): the exact hit stays first so the
    // common path never scans, but a manifest declaring `/A.xml` must
    // type the stored `a.xml`. Case-variant declarations that
    // DISAGREE are settled by map order here — which is why
    // [`main_document_verdict`] counts that case as in doubt.
    overrides
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(part))
        .map(|(_, t)| t.as_str())
        .or_else(|| {
            part.rsplit('.')
                .next()
                .and_then(|ext| defaults.get(&ext.to_ascii_lowercase()))
                .map(String::as_str)
        })
}

/// OPC main-document content types for the three macro-free Visio
/// package kinds: drawing (`.vsdx`), template (`.vstx`), stencil
/// (`.vssx`).
pub const CT_DRAWING_MAIN: &str = "application/vnd.ms-visio.drawing.main+xml";
pub const CT_TEMPLATE_MAIN: &str = "application/vnd.ms-visio.template.main+xml";
pub const CT_STENCIL_MAIN: &str = "application/vnd.ms-visio.stencil.main+xml";

/// Main-document content type implied by a standard Visio file
/// extension (`.vsdx` / `.vstx` / `.vssx`), or `None` for anything
/// else (macro-enabled packages, custom extensions).
pub fn main_content_type_for_ext(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("vsdx") {
        Some(CT_DRAWING_MAIN)
    } else if ext.eq_ignore_ascii_case("vstx") {
        Some(CT_TEMPLATE_MAIN)
    } else if ext.eq_ignore_ascii_case("vssx") {
        Some(CT_STENCIL_MAIN)
    } else {
        None
    }
}

/// The Visio main-document content types (`…visio.drawing.main+xml`
/// and its siblings).
pub(crate) fn is_main_document_type(ct: &str) -> bool {
    ct.starts_with("application/vnd.ms-visio.") && ct.ends_with(".main+xml")
}

/// How the OPENER's content-type walk can judge a part against the
/// main-document type — over every reading [`effective_content_type`]
/// can give it.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum MainVerdict {
    /// No reading takes it as the main document part.
    No,
    /// Overrides fold to the part and DISAGREE, with no exact one to
    /// settle them: the opener returns whichever its map visits first,
    /// so the part is its main document part on one read and not on
    /// the next.
    Contested,
    /// Every reading takes it as the main document part.
    Yes,
}

/// [`MainVerdict`] for one part, by the opener's own reading of the
/// manifest ([`parse_content_types`]). The validator protects a
/// `Contested` part exactly as a `Yes` one: repair must never drop a
/// part the opener may open as the main document.
pub(crate) fn main_document_verdict(
    defaults: &HashMap<String, String>,
    overrides: &HashMap<String, String>,
    part: &str,
) -> MainVerdict {
    use MainVerdict::{Contested, No, Yes};
    let part = part.trim_start_matches('/');
    let verdict = |ct: &str| if is_main_document_type(ct) { Yes } else { No };
    // An exact Override settles the lookup.
    if let Some(ct) = overrides.get(part) {
        return verdict(ct);
    }
    let folding: Vec<&String> = overrides
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(part))
        .map(|(_, ct)| ct)
        .collect();
    match folding.first() {
        // Nothing folds to the part: the Default is the last reading.
        None => effective_content_type(defaults, overrides, part).map_or(No, verdict),
        // Disagreeing case-variant Overrides.
        Some(ct)
            if folding
                .iter()
                .any(|other| verdict(other.as_str()) != verdict(ct.as_str())) =>
        {
            Contested
        }
        Some(ct) => verdict(ct.as_str()),
    }
}

/// The manifest's extension Defaults and part Overrides.
pub(crate) type TypeMaps = (HashMap<String, String>, HashMap<String, String>);

/// How one content-types declaration binds — the ONE kinding rule,
/// shared by the opener's reader ([`parse_content_types`]) and the
/// validator's (`validate::parse_content_types`): the ATTRIBUTES
/// decide, the element's name does not (#484). An `Extension` makes
/// a Default; otherwise a `PartName` makes an Override; an attribute
/// set missing its value binds nothing.
pub(crate) enum CtDeclaration {
    /// An extension Default — the key is the LOWERCASED extension
    /// (extensions compare case-insensitively).
    Default(String, String),
    /// A part Override — the key is the part name with any leading
    /// `/` trimmed.
    Override(String, String),
}

/// The declaration a `Default`/`Override` element's attributes make,
/// by the shared kinding rule ([`CtDeclaration`]). This is how the
/// opener has ALWAYS read a declaration, so a mis-kinded
/// `<Override Extension="rels" …/>` types the sidecars in both
/// readers alike — the validator used to key on the local name and
/// reported the parts such a declaration covers as uncovered.
pub(crate) fn ct_declaration(
    ext: Option<String>,
    ct: Option<String>,
    pn: Option<String>,
) -> Option<CtDeclaration> {
    match (ext, ct, pn) {
        (Some(ext), Some(ct), _) => Some(CtDeclaration::Default(ext.to_ascii_lowercase(), ct)),
        (None, Some(ct), Some(pn)) => Some(CtDeclaration::Override(
            pn.trim_start_matches('/').to_string(),
            ct,
        )),
        _ => None,
    }
}

/// The `[Content_Types].xml` declarations as the OPENER reads them —
/// and, the validator's main-part mirror sharing it, the one reading
/// protection follows. Lenient, as this reader always was: the root
/// element is not examined, an UNPREFIXED `Default`/`Override` is
/// known by its bare name whatever its namespace or depth, and the
/// kinding of a candidate is the shared [`ct_declaration`] rule. A
/// PREFIXED one (`<ct:Default …/>`, the form Python's ElementTree
/// writes and the writer splices into a prefixed manifest, #483) binds
/// when its prefix resolves to the OPC content-types namespace through
/// the bindings active where it sits — a wrapper that rebinds the
/// prefix takes it away, as XML namespace scope does — #490's step 1;
/// before it, a declaration every other reader honoured was invisible
/// here, and a picture saved into a prefixed manifest came back with
/// no content type through [`Package::content_type_of`]. An XML error
/// fails the OPEN (the caller's `?`), so a manifest this rejects has
/// no main part left to protect.
pub(crate) fn parse_content_types(xml: &str) -> Result<TypeMaps, OpcError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut defaults = HashMap::new();
    let mut overrides = HashMap::new();
    // Namespace SCOPE, pushed and popped with the elements (CodeRabbit
    // round on #490 step 1): a wrapper that rebinds a prefix takes it
    // away from everything inside it, and a prefixed declaration
    // resolves through the bindings active WHERE IT SITS — resolving
    // through the root's declarations alone misread a wrapper's
    // `<ct:Default>` as this namespace's and let a foreign declaration
    // overwrite the real one in the maps below.
    let mut scopes = NsScopes::new();
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut depth = 0usize;
    // DIRECT-child precedence (CodeRabbit round on #490 step 1): a
    // declaration nested in a wrapper used to replace a direct child's
    // for the same extension or part — the map insert is last-wins —
    // so a nested `ct:Override` retyping the main drawing to
    // `application/xml` stopped the open where the pre-prefixed reader
    // found the part. The direct child is the spec-conformant
    // declaration; nested ones (which this reader takes only in
    // lenience) may not displace it, either direction in document
    // order. Among nested ones alone the last still wins, as before.
    let mut direct_exts: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut direct_parts: std::collections::HashSet<String> = std::collections::HashSet::new();
    loop {
        let event = r.read_event_into(&mut buf);
        let is_start = matches!(&event, Ok(Event::Start(_)));
        match event {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                scopes.push(&e);
                let name = e.name();
                let qname: &str = name.as_ref();
                let (prefix, local) = qname.split_once(':').map_or(("", qname), |(p, l)| (p, l));
                let candidate = local == "Default" || local == "Override";
                let in_ct_ns =
                    prefix.is_empty() || scopes.resolve(qname).as_deref() == Some(OPC_CT_NS);
                if candidate && in_ct_ns {
                    let mut ext = None;
                    let mut ct: Option<String> = None;
                    let mut pn = None;
                    for a in e.attributes().flatten() {
                        match a.key.as_ref() {
                            "Extension" => {
                                ext = Some(
                                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                        .unwrap_or_default()
                                        .into_owned(),
                                )
                            }
                            "ContentType" => {
                                ct = Some(
                                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                        .unwrap_or_default()
                                        .into_owned(),
                                )
                            }
                            "PartName" => {
                                pn = Some(
                                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                        .unwrap_or_default()
                                        .into_owned(),
                                )
                            }
                            _ => {}
                        }
                    }
                    if let Some(binding) = ct_declaration(ext, ct, pn) {
                        let direct = depth == 1;
                        match binding {
                            CtDeclaration::Default(ext, ct) => {
                                if direct || !direct_exts.contains(&ext) {
                                    defaults.insert(ext.clone(), ct);
                                    if direct {
                                        direct_exts.insert(ext);
                                    }
                                }
                            }
                            CtDeclaration::Override(pn, ct) => {
                                let key = pn.to_ascii_lowercase();
                                if direct || !direct_parts.contains(&key) {
                                    overrides.insert(pn, ct);
                                    if direct {
                                        direct_parts.insert(key);
                                    }
                                }
                            }
                        }
                    }
                }
                if is_start {
                    depth += 1;
                } else {
                    // An empty element's declarations do not outlive it.
                    scopes.pop();
                }
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
                scopes.pop();
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(OpcError::BadRels(format!("content types: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Ok((defaults, overrides))
}

fn parse_relationships(xml: &str, base_dir: &str) -> Vec<(String, String, String, bool)> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut out = Vec::new();
    let mut r = Reader::from_str(xml);
    let mut buf = Vec::new();
    // Namespace-truth (round 7 on #361, mirroring the validator's
    // reader): the ROOT must be `Relationships` in the OPC
    // relationships namespace — bound as default or via ANY prefix —
    // and only DIRECT children resolving into that namespace are
    // relationships. The old name checks promoted an unprefixed
    // `Relationship` under a FOREIGN default namespace (the
    // validator's reader rejected it — the two readers could select
    // different entries); the exact-name spelling missed prefixed
    // rels entirely, and the bare local-name match #434 added for
    // them (Python's ElementTree rewrites a rels part as
    // `<ns0:Relationship>`) still accepted a same-named element in
    // any namespace.
    let mut bindings: Vec<(String, String)> = Vec::new();
    let mut depth = 0usize;
    loop {
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                if depth == 0 {
                    bindings = ns_bindings(&e);
                    if !is_rels_root(&e, &bindings) {
                        return out; // not a relationships document
                    }
                } else if depth == 1 && rel_element(&e, &bindings) {
                    read_rel_attrs(&e, base_dir, &mut out);
                }
                depth += 1;
            }
            Ok(Event::Empty(e)) => {
                if depth == 0 {
                    let empty_bindings = ns_bindings(&e);
                    if !is_rels_root(&e, &empty_bindings) {
                        return out;
                    }
                } else if depth == 1 && rel_element(&e, &bindings) {
                    read_rel_attrs(&e, base_dir, &mut out);
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// The OPC relationships namespace.
pub(crate) const OPC_RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// The OPC content-types namespace — the namespace a
/// `[Content_Types].xml` element sits in when it sits in one at all
/// (the lenient manifest reader also takes the unprefixed spelling;
/// a PREFIXED declaration binds only under this URI, #490 step 1).
pub(crate) const OPC_CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

/// The rels-root check: the LOCAL name must be `Relationships` AND
/// the element must sit in the OPC relationships namespace (any
/// prefix spelling bound to it).
pub(crate) fn is_rels_root(
    e: &quick_xml::events::BytesStart,
    bindings: &[(String, String)],
) -> bool {
    let name = e.name();
    let qname: &str = name.as_ref();
    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
    local == "Relationships" && resolve_ns(qname, bindings).as_deref() == Some(OPC_RELS_NS)
}

/// One direct child of the rels root resolves into the OPC
/// relationships namespace with the `Relationship` local name (its
/// own prefix bindings merged over the root's).
fn rel_element(e: &quick_xml::events::BytesStart, root_bindings: &[(String, String)]) -> bool {
    let mut in_scope = root_bindings.to_vec();
    for (prefix, uri) in ns_bindings(e) {
        match in_scope.iter_mut().find(|(p, _)| *p == prefix) {
            Some(slot) => slot.1 = uri,
            None => in_scope.push((prefix, uri)),
        }
    }
    let name = e.name();
    let qname: &str = name.as_ref();
    let local = qname.rsplit_once(':').map_or(qname, |(_, l)| l);
    local == "Relationship" && resolve_ns(qname, &in_scope).as_deref() == Some(OPC_RELS_NS)
}

/// One `<Relationship>` element's attributes as the OPENER reads them
/// — the reader the validator shares, so the two select the same
/// entries. `None` is a MISSING attribute; `Some("")` is one present
/// and empty: the opener resolves `Id=""` and drops only an entry
/// with an attribute absent.
#[derive(Debug, Default)]
pub(crate) struct RelAttrs {
    pub(crate) id: Option<String>,
    pub(crate) ty: Option<String>,
    pub(crate) target: Option<String>,
    /// `TargetMode="External"` (round 8 on #361, matching the
    /// validator): the target is a URL kept as-is — the old
    /// type-substring check sent a hyperlink's `https://…` target
    /// through the package path resolver.
    pub(crate) external: bool,
}

impl RelAttrs {
    /// Read the relationship attributes off one element.
    pub(crate) fn read(e: &quick_xml::events::BytesStart) -> Self {
        let mut attrs = Self::default();
        for a in e.attributes().flatten() {
            let value = || {
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .ok()
                    .map(|v| v.into_owned())
            };
            match a.key.as_ref() {
                "Id" => attrs.id = value(),
                "Type" => attrs.ty = value(),
                "Target" => attrs.target = value(),
                "TargetMode" => {
                    attrs.external = value().is_some_and(|v| v.eq_ignore_ascii_case("external"))
                }
                _ => {}
            }
        }
        attrs
    }

    /// The eligibility rule both readers share: an entry is read when
    /// its Id, Type and Target are all PRESENT — an empty value
    /// passes, a missing attribute does not.
    pub(crate) fn is_read(&self) -> bool {
        self.id.is_some() && self.ty.is_some() && self.target.is_some()
    }

    /// The entry's Id, Type, Target and externality — `None` for an
    /// entry the opener does not read.
    pub(crate) fn into_entry(self) -> Option<(String, String, String, bool)> {
        if !self.is_read() {
            return None;
        }
        Some((self.id?, self.ty?, self.target?, self.external))
    }
}

/// Read one relationship entry into `out`: only an entry the shared
/// reader says the opener reads ([`RelAttrs::is_read`]) gets a
/// target resolved.
fn read_rel_attrs(
    e: &quick_xml::events::BytesStart,
    base_dir: &str,
    out: &mut Vec<(String, String, String, bool)>,
) {
    let Some((id, ty, target, external)) = RelAttrs::read(e).into_entry() else {
        return;
    };
    let abs = if external {
        target.to_string()
    } else {
        resolve_relative(base_dir, &target)
    };
    out.push((id, ty, abs, external));
}

/// The `xmlns`/`xmlns:p` declarations of one element, as (prefix,
/// URI) pairs — the empty prefix is the default namespace.
pub(crate) fn ns_bindings(e: &quick_xml::events::BytesStart) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .filter_map(|a| {
            let key = a.key.as_ref();
            let prefix = if key == "xmlns" {
                ""
            } else {
                key.strip_prefix("xmlns:")?
            };
            let uri = a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            Some((prefix.to_string(), uri))
        })
        .collect()
}

/// A qualified name's namespace URI under the in-scope bindings —
/// `None` is NO namespace (an unprefixed name with no default
/// binding), distinct from a bound-to-other URI.
pub(crate) fn resolve_ns(qname: &str, bindings: &[(String, String)]) -> Option<String> {
    let prefix = qname.split_once(':').map_or("", |(p, _)| p);
    bindings
        .iter()
        .find(|(p, _)| p == prefix)
        .map(|(_, uri)| uri.clone())
}

/// Namespace bindings with XML SCOPE: one active map, each pushed
/// element recording only the bindings it changed and [`NsScopes::pop`]
/// restoring them. A snapshot per element — the other way to hold
/// scope — copies the full map into every one of them, B×D tuples for a
/// manifest B bindings deep, where an element's own declarations are
/// all it contributes; the map keeps a push O(its own declarations),
/// not O(every binding in scope).
pub(crate) struct NsScopes {
    active: std::collections::HashMap<String, String>,
    /// Per pushed element: the bindings it replaced, with the value
    /// each had before — `None` for a prefix it introduced.
    undo: Vec<Vec<(String, Option<String>)>>,
}

impl NsScopes {
    pub(crate) fn new() -> Self {
        NsScopes {
            active: std::collections::HashMap::new(),
            undo: Vec::new(),
        }
    }

    /// Enter `e`'s scope: its declarations replace the active bindings
    /// for their prefixes, the previous ones recorded for
    /// [`NsScopes::pop`]. Call BEFORE resolving the element's own name
    /// — its declarations are in scope for itself.
    pub(crate) fn push(&mut self, e: &quick_xml::events::BytesStart) {
        let mut changed = Vec::new();
        for (p, uri) in ns_bindings(e) {
            // `insert` hands back the binding being replaced.
            let prev = self.active.insert(p.clone(), uri);
            changed.push((p, prev));
        }
        self.undo.push(changed);
    }

    /// Leave the innermost pushed scope, restoring what it changed.
    pub(crate) fn pop(&mut self) {
        let Some(changed) = self.undo.pop() else {
            return;
        };
        for (p, prev) in changed {
            match prev {
                Some(uri) => {
                    self.active.insert(p, uri);
                }
                None => {
                    self.active.remove(&p);
                }
            }
        }
    }

    /// The namespace `qname`'s prefix resolves to through the bindings
    /// active where it sits.
    pub(crate) fn resolve(&self, qname: &str) -> Option<String> {
        let prefix = qname.split_once(':').map_or("", |(p, _)| p);
        self.active.get(prefix).cloned()
    }
}

/// Minimal XML attribute-value unescape: the five predefined entities plus
/// decimal/hex numeric character references (`&#65;`, `&#x41;`).
pub(crate) fn unescape(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '&' {
            let mut ent = String::new();
            for c2 in chars.by_ref() {
                if c2 == ';' {
                    break;
                }
                ent.push(c2);
                if ent.len() > 10 {
                    break;
                }
            }
            let resolved = match ent.as_str() {
                "amp" => "&".to_string(),
                "lt" => "<".to_string(),
                "gt" => ">".to_string(),
                "quot" => "\"".to_string(),
                "apos" => "'".to_string(),
                _ => {
                    let code = ent
                        .strip_prefix("#x")
                        .or_else(|| ent.strip_prefix("#X"))
                        .and_then(|h| u32::from_str_radix(h, 16).ok())
                        .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()));
                    match code.and_then(char::from_u32) {
                        Some(c) => c.to_string(),
                        // Unknown entity: reconstruct it verbatim.
                        None => format!("&{ent};"),
                    }
                }
            };
            out.push_str(&resolved);
        } else {
            out.push(c);
        }
    }
    out
}
