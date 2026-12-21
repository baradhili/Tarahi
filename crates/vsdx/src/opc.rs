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
    #[error("bad [Content_Types].xml: {0}")]
    BadContentTypes(String),
    #[error("two zip entries share one exact name")]
    DuplicateEntryName,
    #[error("two entries fold to the same OPC part name {0:?}")]
    CollidingPartName(String),
}

/// A parsed OPC package: part bytes plus the content-type map.
#[derive(Debug, Clone)]
pub struct Package {
    parts: HashMap<String, Vec<u8>>,
    /// The manifest's declarations, every one of them ([`TypeMaps`]).
    types: TypeMaps,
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
        let types = parse_content_types(&String::from_utf8_lossy(ct))?.maps;
        Ok(Self { parts, types })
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

    /// A part's effective content type, read by
    /// [`TypeMaps::effective_content_type`].
    pub fn content_type_of(&self, part: &str) -> Option<String> {
        self.types.effective_content_type(part).map(str::to_owned)
    }

    /// The raw part map, read-only, for the writer's data-parts graft
    /// (#604): the graft computes the parts and manifest entries it
    /// adds against the bytes as stored.
    pub(crate) fn parts_map(&self) -> &HashMap<String, Vec<u8>> {
        &self.parts
    }

    /// Replace the raw part map wholesale, re-reading the manifest's
    /// declarations so the content-type maps stay truthful for the
    /// parts the replacement added (#604's graft path — its only
    /// caller, whose manifest bytes it spliced from ones it parsed).
    pub(crate) fn replace_parts(
        &mut self,
        parts: HashMap<String, Vec<u8>>,
    ) -> Result<(), OpcError> {
        let ct = parts
            .get("[Content_Types].xml")
            .cloned()
            .ok_or_else(|| OpcError::MissingPart("[Content_Types].xml".into()))?;
        let types = parse_content_types(&String::from_utf8_lossy(&ct))?.maps;
        self.parts = parts;
        self.types = types;
        Ok(())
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
/// and its siblings) — case-FOLDED: media types are case-insensitive
/// tokens, so a declaration spelling the type in uppercase still
/// types its part as the main document, whatever case the settled
/// type reaches here in (CodeRabbit on #481).
pub(crate) fn is_main_document_type(ct: &str) -> bool {
    let ct = ct.to_ascii_lowercase();
    ct.starts_with("application/vnd.ms-visio.") && ct.ends_with(".main+xml")
}

/// How the OPENER's content-type walk can judge a part against the
/// main-document type — over every reading
/// [`TypeMaps::effective_content_type`] can give it.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum MainVerdict {
    /// No reading takes it as the main document part.
    No,
    /// Declarations fold to the part and DISAGREE about the
    /// main-document type itself, beyond any exact settlement — an
    /// exact collision included (#481). The opener reads such a group
    /// by one deterministic pick ([`TypeMaps::effective_content_type`]),
    /// stable across reads; the verdict still counts the part as in
    /// doubt, because the manifest's word is a dispute no pick
    /// settles.
    Contested,
    /// Every reading takes it as the main document part.
    Yes,
}

/// One key's declarations as the manifest carries them: the key as
/// each declaration spelled it, with the content type it carried, in
/// document order. One entry is the common case; several is either a
/// case-variant group (the spellings differ) or an exact collision
/// (they agree) — every declaration survives the parse either way
/// (#481): the last-wins keyed insert used to leave the survivor
/// posing as the group's only word, so a manifest contradicting
/// itself typed a part by document order alone.
pub(crate) type CtGroup = Vec<(String, String)>;

/// The `[Content_Types].xml` declarations as the opener's reader and
/// the validator's both keep them — ONE shared shape (#481 step 2, the
/// #484 lesson generalized from the kinding rule to the storage):
/// extension Defaults keyed by the folded (lowercased) extension, and
/// part Overrides keyed by the folded part name (leading `/`
/// trimmed), each key holding every declaration that claimed it.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(crate) struct TypeMaps {
    /// Folded extension → its `Default` declarations.
    pub(crate) defaults: HashMap<String, CtGroup>,
    /// Folded part name → its `Override` declarations, each keeping
    /// its stored spelling.
    pub(crate) overrides: HashMap<String, CtGroup>,
}

impl TypeMaps {
    /// A part's effective content type as the OPENER reads it: the
    /// Override declarations that fold to the part settle it when they
    /// can ([`override_voice`] — an exact spelling, or agreement),
    /// else the extension Default. The extension is everything after
    /// the last dot — the whole name when there is none. ONE lookup
    /// for both readers: the validator's main-part mirror goes through
    /// it too, instead of a copy of these rules that could type a part
    /// differently.
    ///
    /// A group the manifest leaves CONTESTED is settled here by a
    /// DETERMINISTIC pick: the group's first spelling in sorted order
    /// (exact spellings tie there, so the first of those in document
    /// order) — the `HashMap`-iteration visit the fallback used to
    /// take answered the same package differently per read (#481 step
    /// 1). The validator still reads a contested group as saying
    /// nothing ([`override_voice`]): this pick is only the opener's
    /// way through a package that must open, and
    /// [`TypeMaps::main_document_verdict`] keeps guarding the part for
    /// repair.
    pub(crate) fn effective_content_type(&self, part: &str) -> Option<&str> {
        let part = part.trim_start_matches('/');
        if let Some(group) = self.overrides.get(&part.to_ascii_lowercase()) {
            return match override_voice(group, part) {
                Some(CtVoice::Settled(ct)) => Some(ct),
                // Contested (or an empty group): the deterministic
                // pick.
                _ => group_pick(group),
            };
        }
        // The extension Default — the same deterministic pick for a
        // group of Defaults (all spellings fold to the key, so the
        // last declaration in document order wins, the last-wins
        // reading of duplicates the keyed map always had).
        let ext = part.rsplit('.').next()?;
        self.defaults
            .get(&ext.to_ascii_lowercase())
            .and_then(|group| group_pick(group))
    }

    /// [`MainVerdict`] for one part, by the opener's own reading of
    /// the manifest ([`parse_content_types`]). The validator protects
    /// a `Contested` part exactly as a `Yes` one: repair must never
    /// drop a part the opener may open as the main document.
    pub(crate) fn main_document_verdict(&self, part: &str) -> MainVerdict {
        use MainVerdict::{Contested, No, Yes};
        let part = part.trim_start_matches('/');
        let verdict = |ct: &str| if is_main_document_type(ct) { Yes } else { No };
        if let Some(group) = self.overrides.get(&part.to_ascii_lowercase()) {
            return match override_voice(group, part) {
                // An exact settlement — or a group that agrees —
                // decides the verdict.
                Some(CtVoice::Settled(ct)) => verdict(ct),
                // The group disagrees beyond any exact settlement.
                // When every declaration still gives the part the
                // SAME verdict there is nothing to protect: the opener
                // stops at the part, or passes over it, on every
                // read. Only a group disagreeing about the
                // main-document type itself stays in doubt.
                _ => {
                    let mut verdicts = group.iter().map(|(_, ct)| verdict(ct));
                    let first = verdicts.next().unwrap_or(No);
                    if verdicts.all(|v| v == first) {
                        first
                    } else {
                        Contested
                    }
                }
            };
        }
        // Nothing folds to the part: the Default is the last reading.
        self.effective_content_type(part).map_or(No, verdict)
    }
}

/// How a group of Override declarations speaks for one part. The
/// declaration spelling the part's name EXACTLY settles the group —
/// one such declaration, or several that agree (the exact-match
/// precedence the #487 rounds landed); failing an exact spelling, the
/// whole group settles it when its declarations AGREE on one distinct
/// type (case-folded — media types are case-insensitive tokens).
/// Anything else is [`CtVoice::Contested`]: the manifest disagrees
/// with itself, and no declaration's word is evidence — an exact
/// collision joins the case-variant dispute here (#481), where the
/// keyed insert's survivor used to pose as settled.
///
/// A declaration with an EMPTY ContentType is defective, not a
/// disputing word: it carries no type to settle or dispute with, so
/// it never counts toward either (CodeRabbit on #481) — a group whose
/// only non-empty declarations agree settles on them, and a group of
/// empties says the empty string.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum CtVoice<'a> {
    /// The group speaks with one voice: the content type.
    Settled(&'a str),
    /// The declarations disagree beyond any exact settlement.
    Contested,
}

/// The one distinct content type a group of declarations agrees on,
/// case-folded — media types are case-insensitive tokens — or `None`
/// when they disagree.
pub(crate) fn unanimous<'a, I>(declarations: I) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a (String, String)>,
{
    let mut iter = declarations.into_iter();
    let ct = iter.next()?.1.as_str();
    iter.all(|(_, other)| other.eq_ignore_ascii_case(ct))
        .then_some(ct)
}

/// [`CtVoice`] for one part over its Override group: `None` when the
/// group is empty (no Override speaks; the Default is the next word).
pub(crate) fn override_voice<'a>(group: &'a [(String, String)], part: &str) -> Option<CtVoice<'a>> {
    fn over<'a, I>(pool: I) -> CtVoice<'a>
    where
        I: IntoIterator<Item = &'a (String, String)>,
    {
        let words: Vec<&'a (String, String)> =
            pool.into_iter().filter(|(_, ct)| !ct.is_empty()).collect();
        let all_empty = words.is_empty();
        if let Some(ct) = unanimous(words.iter().copied()) {
            return CtVoice::Settled(ct);
        }
        if all_empty {
            // Every declaration is empty: the group's word is the
            // first entry's — the empty string, which types nothing.
            return CtVoice::Settled("");
        }
        CtVoice::Contested
    }
    let part = part.trim_start_matches('/');
    let exacts: Vec<&(String, String)> =
        group.iter().filter(|(pn, _)| pn.as_str() == part).collect();
    if !exacts.is_empty() {
        return Some(over(exacts));
    }
    (!group.is_empty()).then(|| over(group.iter()))
}

/// The opener's deterministic pick from a group the manifest leaves
/// contested or duplicated: the FIRST spelling in sorted order among
/// the declarations that carry a type, and among declarations sharing
/// that spelling the LAST in document order — the last-wins reading
/// of exact duplicates the keyed map always had, now by rule instead
/// of by insert order (#481 step 1). Declarations with an EMPTY
/// ContentType are skipped unless nothing else speaks: an empty
/// declaration types nothing, and the group's word then stays the
/// last one's (CodeRabbit on #481).
pub(crate) fn group_pick(group: &[(String, String)]) -> Option<&str> {
    let words: Vec<&(String, String)> = group.iter().filter(|(_, ct)| !ct.is_empty()).collect();
    let pool: &[&(String, String)] = if words.is_empty() {
        // Nothing carries a type: the last declaration's empty word.
        return group.last().map(|(_, ct)| ct.as_str());
    } else {
        &words
    };
    let lowest = pool.iter().map(|(k, _)| k.as_str()).min()?;
    pool.iter()
        .rev()
        .find(|(k, _)| k.as_str() == lowest)
        .map(|(_, ct)| ct.as_str())
}

/// How one content-types declaration binds — the ONE kinding rule,
/// shared by the opener's reader ([`parse_content_types`]) and the
/// validator's (`validate::parse_content_types`): the ATTRIBUTES
/// decide, the element's name does not (#484). An `Extension` makes
/// a Default; otherwise a `PartName` makes an Override; an attribute
/// set missing its value binds nothing.
pub(crate) enum CtDeclaration {
    /// An extension Default — the extension AS WRITTEN (extensions
    /// compare case-insensitively; the readers fold the KEY and keep
    /// the spelling, so a `DAT`/`dat` pair survives a rebuild with
    /// its original spellings, CodeRabbit on #481).
    Default(String, String),
    /// A part Override — the part name with any leading `/` trimmed,
    /// as written.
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
        (Some(ext), Some(ct), _) => Some(CtDeclaration::Default(ext, ct)),
        (None, Some(ct), Some(pn)) => Some(CtDeclaration::Override(
            pn.trim_start_matches('/').to_string(),
            ct,
        )),
        _ => None,
    }
}

/// One scan of a `[Content_Types].xml` stream — the ONE reader the
/// opener, the validator, and the writer share (#490 steps 2–3; the
/// endgame the issue names: the rule PR #469 applied to relationship
/// parts). Everything any consumer can ask of the manifest comes off
/// this single pass, so the three can no longer disagree about which
/// declarations exist:
///
/// - [`CtScan::maps`] — the keyed lookups ([`TypeMaps`]) the opener's
///   [`Package`] and the validator's rules read;
/// - [`CtScan::defaults`] / [`CtScan::overrides`] — the same
///   declarations flattened in first-seen key order, document order
///   within a key, for the writer's canonical rebuild;
/// - [`CtScan::strict_maps`] — the DIRECT children that resolved into
///   the content-types namespace, as their own keyed view: the
///   declarations every strict reader — Visio's own included — agrees
///   on. Repair's DROP evidence, and nothing else, is read from
///   there (deletion follows the strictest reading, protection the
///   widest — the destructive dual of the opener-wide protection
///   list; CodeRabbit on #490);
/// - [`CtScan::root_binds_ct_ns`] — whether the stream's document
///   element is `Types` in the OPC content-types namespace (the fact
///   behind the validator's malformed report and the writer's
///   root-refusal, each kept as that consumer's own explicit check);
/// - [`CtScan::rebuild_safe`] — whether everything the scan bound is
///   one the canonical serialization re-emits AS READ (the fact behind
///   the writer's whole-stream refusals from the #532/#533/PR-#558
///   review rounds: a declaration whose attribute set binds nothing,
///   an attribute the iterator cannot give back — a DUPLICATED name
///   among them — an attribute value the bytes cannot give back, a
///   lenient bare-name binding a canonical rebuild cannot spell, a
///   second element at document depth, or a stream that truncated
///   before its elements closed).
pub(crate) struct CtScan {
    /// The keyed declaration maps — every lookup consumer's view.
    pub(crate) maps: TypeMaps,
    /// The `Default` declarations, flattened in first-seen key order,
    /// document order within a key (the rebuild order).
    pub(crate) defaults: Vec<(String, String)>,
    /// The `Override` declarations, the same flattening, each part
    /// name spelled with its leading `/` (the writer's list
    /// convention; the maps' groups keep the trimmed spelling).
    pub(crate) overrides: Vec<(String, String)>,
    /// The STRICT view — direct, namespace-resolved declarations only.
    /// See the struct documentation for who reads it.
    pub(crate) strict_maps: TypeMaps,
    /// Whether the document element is `Types` binding the OPC
    /// content-types namespace (as default or through any prefix).
    pub(crate) root_binds_ct_ns: bool,
    /// Whether some declaration attribute was PRESENT but its value
    /// did not decode (an undeclared entity, `ContentType="&unknown;"`):
    /// the opener binds the empty string — lenience, as it always has —
    /// and the fact stands apart from [`CtScan::rebuild_safe`], which
    /// many readable-but-unrebuildable manifests also clear. The
    /// validator's read is the one that refuses on it (the
    /// malformed-manifest diagnosis its strict reader always carried);
    /// the writer is already refused by `rebuild_safe`.
    pub(crate) undecodable_value: bool,
    /// Whether every bound declaration is one the canonical
    /// serialization re-emits as read — see the struct documentation.
    pub(crate) rebuild_safe: bool,
}

/// The `[Content_Types].xml` declarations as the ONE shared reader
/// scans them (#490) — the opener's reading, which the validator's
/// and the writer's parses retired onto (their strictness survives as
/// each consumer's own checks over [`CtScan`]). Lenient, as this
/// reader always was: the root element is not examined for binding,
/// an UNPREFIXED `Default`/`Override` is known by its bare name
/// whatever its namespace or depth, and the kinding of a candidate is
/// the shared [`ct_declaration`] rule. A PREFIXED one (`<ct:Default
/// …/>`, the form Python's ElementTree writes and the writer splices
/// into a prefixed manifest, #483) binds when its prefix resolves to
/// the OPC content-types namespace through the bindings active where
/// it sits — a wrapper that rebinds the prefix takes it away, as XML
/// namespace scope does — #490's step 1; before it, a declaration
/// every other reader honoured was invisible here, and a picture
/// saved into a prefixed manifest came back with no content type
/// through [`Package::content_type_of`]. An XML error fails the scan
/// (the opener's caller propagates it, so a manifest this rejects has
/// no main part left to protect).
pub(crate) fn parse_content_types(xml: &str) -> Result<CtScan, OpcError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    // One bucket per folded key — DIRECT-child precedence and nested
    // last-wins live in [`CtKeyDecls`], every colliding direct
    // declaration kept (#481 step 2). The buckets sit in a Vec keyed
    // by an index map so the flattening below keeps FIRST-SEEN key
    // order — the order a canonical rebuild re-emits the document's
    // declarations in (the writer's collection rule, #490's
    // precedence, now this scan's own). The STRICT buckets below
    // collect the same declarations under the strict view's own gate.
    let mut defaults: Vec<(String, CtKeyDecls)> = Vec::new();
    let mut overrides: Vec<(String, CtKeyDecls)> = Vec::new();
    let mut default_at: HashMap<String, usize> = HashMap::new();
    let mut part_at: HashMap<String, usize> = HashMap::new();
    let mut strict_defaults: Vec<(String, CtKeyDecls)> = Vec::new();
    let mut strict_overrides: Vec<(String, CtKeyDecls)> = Vec::new();
    let mut strict_default_at: HashMap<String, usize> = HashMap::new();
    let mut strict_part_at: HashMap<String, usize> = HashMap::new();
    let mut root_binds_ct_ns = false;
    let mut undecodable_value = false;
    let mut rebuild_safe = true;
    // Whether a document element has been seen — the FIRST element at
    // document depth is the one the root fact is read from; a SECOND
    // one is markup a canonical rebuild would silently drop
    // (CodeRabbit on #490: `<Other/>` ahead of a properly namespaced
    // `Types` used to set the root flag from the second element).
    let mut saw_document_element = false;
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
    loop {
        let event = r.read_event_into(&mut buf);
        let is_start = matches!(&event, Ok(Event::Start(_)));
        match event {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                scopes.push(&e);
                let name = e.name();
                let qname: &str = name.as_ref();
                let (prefix, local) = qname.split_once(':').map_or(("", qname), |(p, l)| (p, l));
                let resolves_ct_ns = scopes.resolve(qname).as_deref() == Some(OPC_CT_NS);
                if depth == 0 {
                    if !saw_document_element {
                        // The document element is the FIRST one: it is
                        // the root the validator reports on and the
                        // writer rebuilds under. Something else — or a
                        // `Types` in another namespace — leaves the
                        // fact false, and each consumer takes its own
                        // stand on that.
                        saw_document_element = true;
                        root_binds_ct_ns = local == "Types" && resolves_ct_ns;
                    } else {
                        // A SECOND element at document depth: not
                        // well-formed XML, and markup the canonical
                        // rebuild would drop without a trace.
                        rebuild_safe = false;
                    }
                }
                let candidate = local == "Default" || local == "Override";
                let in_ct_ns = prefix.is_empty() || resolves_ct_ns;
                if candidate && in_ct_ns {
                    // A binding through the BARE-NAME lenience arm —
                    // unprefixed under a foreign or absent default
                    // namespace — cannot be re-emitted by a canonical
                    // rebuild without dropping the binding or silently
                    // moving it into this namespace (PR #558 review;
                    // the writer's refusal, now a fact the scan
                    // records). The strict view never sees it either.
                    if !resolves_ct_ns {
                        rebuild_safe = false;
                    }
                    let mut ext = None;
                    let mut ct: Option<String> = None;
                    let mut pn = None;
                    for a in e.attributes() {
                        let Ok(a) = a else {
                            // An attribute the iterator cannot give
                            // back — a DUPLICATED name among them
                            // (quick-xml errors on the second
                            // spelling) or a malformed one: the
                            // readable attributes still bind the
                            // opener's declaration (lenience), but the
                            // bytes carry a second word no re-emission
                            // can reproduce, and a rebuild that
                            // silently kept the first spelling would
                            // rewrite what it never understood
                            // (CodeRabbit on #490).
                            rebuild_safe = false;
                            continue;
                        };
                        let mut value = |rebuild_flag: &mut bool| -> String {
                            match a.normalized_value(quick_xml::XmlVersion::Implicit1_0) {
                                Ok(v) => v.into_owned(),
                                Err(_) => {
                                    // PRESENT but not decodable: the
                                    // opener binds the empty string
                                    // (lenience), while the bytes say
                                    // something no re-emission can give
                                    // back — the writer's #533 refusal,
                                    // and the validator's own malformed
                                    // diagnosis (CodeRabbit on PR #602)
                                    // — its strict reader always
                                    // refused here.
                                    undecodable_value = true;
                                    *rebuild_flag = false;
                                    String::new()
                                }
                            }
                        };
                        match a.key.as_ref() {
                            "Extension" => ext = Some(value(&mut rebuild_safe)),
                            "ContentType" => ct = Some(value(&mut rebuild_safe)),
                            "PartName" => pn = Some(value(&mut rebuild_safe)),
                            _ => {}
                        }
                    }
                    // The strict view's gate and kind are the
                    // ELEMENT's own (CodeRabbit round 2 on #490): a
                    // direct child that resolved into the
                    // content-types namespace, carrying the attribute
                    // set its element name requires — an Override a
                    // PartName, a Default an Extension (the spec's own
                    // rule). `ct_declaration`'s attribute-based
                    // re-kinding is the shared LENIENT reading (#484;
                    // a mis-kinded `<Override Extension=…/>` is the
                    // extension's Default there), and it stays that
                    // way — but a strict OPC reader never accepted
                    // such a spelling, so the strict maps kind by
                    // name and take only what the name's own
                    // attributes complete. And the Override's name is
                    // ABSOLUTE (CodeRabbit round 3): OPC part names
                    // begin with `/`, so a relative spelling is one
                    // more lenience the opener grants and the strict
                    // view must not.
                    let strict = depth == 1
                        && resolves_ct_ns
                        && match local {
                            "Default" => ext.is_some() && ct.is_some() && pn.is_none(),
                            _ => {
                                pn.as_deref().is_some_and(|p| p.starts_with('/'))
                                    && ct.is_some()
                                    && ext.is_none()
                            }
                        };
                    if strict {
                        if local == "Default" {
                            declare_key(
                                &mut strict_defaults,
                                &mut strict_default_at,
                                ext.clone().unwrap().to_ascii_lowercase(),
                                ext.clone().unwrap(),
                                ct.clone().unwrap(),
                                true,
                            );
                        } else {
                            // The same leading-`/` trim the shared
                            // kinding applies — the maps' keys and
                            // spellings carry the trimmed name.
                            let pn = pn.clone().unwrap();
                            let pn = pn.trim_start_matches('/').to_string();
                            declare_key(
                                &mut strict_overrides,
                                &mut strict_part_at,
                                pn.to_ascii_lowercase(),
                                pn,
                                ct.clone().unwrap(),
                                true,
                            );
                        }
                    }
                    match ct_declaration(ext, ct, pn) {
                        Some(CtDeclaration::Default(ext, ct)) => {
                            declare_key(
                                &mut defaults,
                                &mut default_at,
                                ext.to_ascii_lowercase(),
                                ext,
                                ct,
                                depth == 1,
                            );
                        }
                        Some(CtDeclaration::Override(pn, ct)) => {
                            declare_key(
                                &mut overrides,
                                &mut part_at,
                                pn.to_ascii_lowercase(),
                                pn,
                                ct,
                                depth == 1,
                            );
                        }
                        // An attribute set that binds nothing: the
                        // opener skips the declaration, but a rebuild
                        // would re-emit it with a synthesized empty
                        // attribute — the writer's #532 refusal, and
                        // the validator's own rebuild gate.
                        None => rebuild_safe = false,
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
            // Character data OUTSIDE the document element (CodeRabbit
            // round 2 on #490): junk text after — or before — the
            // root is bytes a canonical rebuild would drop without a
            // trace. Whitespace-only text stays rebuildable (the
            // serializer's own pretty-printing shape); CDATA and
            // general references are character data whatever they
            // contain, the same rule the validator's well-formedness
            // check applies outside the root.
            Ok(Event::Text(t)) => {
                if depth == 0 && !t.as_ref().bytes().all(|b| b.is_ascii_whitespace()) {
                    rebuild_safe = false;
                }
            }
            Ok(Event::CData(_)) | Ok(Event::GeneralRef(_)) => {
                if depth == 0 {
                    rebuild_safe = false;
                }
            }
            // A document declaration or DOCTYPE after the document
            // element (CodeRabbit round 3 on #490): XML permits both
            // only in the prolog, and a canonical rebuild would drop
            // the tail without a trace. Before the root they are the
            // ordinary prolog and stay rebuildable.
            Ok(Event::Decl(_)) | Ok(Event::DocType(_)) => {
                if saw_document_element {
                    rebuild_safe = false;
                }
            }
            Ok(Event::Eof) => {
                // EOF at nonzero depth is a TRUNCATED stream: the scan
                // holds a prefix of the declarations, and a rebuild
                // from a prefix silently replaces the stored bytes with
                // them (CodeRabbit round on #533). The opener keeps
                // what it read, as it always has.
                if depth != 0 {
                    rebuild_safe = false;
                }
                break;
            }
            Err(e) => {
                return Err(OpcError::BadContentTypes(format!(
                    "{e} at offset {}",
                    r.buffer_position()
                )))
            }
            _ => {}
        }
        buf.clear();
    }
    // The buckets flatten in first-seen key order, their declarations
    // in document order — the lists the writer's rebuild consumes —
    // and fold into the keyed maps every lookup consumer reads. ONE
    // collection: the declarations a save re-emits are exactly the
    // ones every reader binds, by construction (#490's harness rule).
    let mut maps_defaults: HashMap<String, CtGroup> = HashMap::new();
    let mut flat_defaults: Vec<(String, String)> = Vec::new();
    for (key, decls) in defaults {
        let group = decls.into_group();
        flat_defaults.extend(group.iter().cloned());
        maps_defaults.insert(key, group);
    }
    let mut maps_overrides: HashMap<String, CtGroup> = HashMap::new();
    let mut flat_overrides: Vec<(String, String)> = Vec::new();
    for (key, decls) in overrides {
        let group = decls.into_group();
        flat_overrides.extend(group.iter().map(|(pn, ct)| (format!("/{pn}"), ct.clone())));
        maps_overrides.insert(key, group);
    }
    // The strict view's buckets fold the same way (only direct
    // declarations ever entered them).
    let strict_maps = TypeMaps {
        defaults: strict_defaults
            .into_iter()
            .map(|(key, decls)| (key, decls.into_group()))
            .collect(),
        overrides: strict_overrides
            .into_iter()
            .map(|(key, decls)| (key, decls.into_group()))
            .collect(),
    };
    Ok(CtScan {
        maps: TypeMaps {
            defaults: maps_defaults,
            overrides: maps_overrides,
        },
        defaults: flat_defaults,
        overrides: flat_overrides,
        strict_maps,
        root_binds_ct_ns,
        undecodable_value,
        rebuild_safe,
    })
}

/// Record one declaration in its key's bucket, creating the bucket at
/// the key's first appearance so the flattening keeps first-seen key
/// order (the collection precedence itself lives in
/// [`CtKeyDecls::declare`]).
fn declare_key(
    buckets: &mut Vec<(String, CtKeyDecls)>,
    at: &mut HashMap<String, usize>,
    key: String,
    spelling: String,
    ct: String,
    direct: bool,
) {
    let index = match at.get(&key) {
        Some(&i) => i,
        None => {
            let i = buckets.len();
            at.insert(key.clone(), i);
            buckets.push((key, Default::default()));
            i
        }
    };
    buckets[index].1.declare(spelling, ct, direct);
}

/// One key's declarations under construction — the collection rule
/// the ONE shared scan reads (#490's precedence, widened by #481 to
/// keep colliding direct declarations): direct children are the
/// spec-conformant declarations and EVERY one of them is kept, in
/// document order; a NESTED one — read only in lenience — gives way
/// to any direct child of the same key, whichever came first in
/// document order, and among nested ones alone the last still wins.
#[derive(Default)]
pub(crate) struct CtKeyDecls {
    declarations: Vec<(String, String)>,
    direct: bool,
}

impl CtKeyDecls {
    /// Record one declaration of the key.
    pub(crate) fn declare(&mut self, spelling: String, ct: String, direct: bool) {
        if direct {
            if !self.direct {
                // The first direct child takes the key away from any
                // nested declaration collected before it.
                self.declarations.clear();
                self.direct = true;
            }
            self.declarations.push((spelling, ct));
        } else if !self.direct {
            // Nested alone: the last one wins, as before.
            self.declarations.clear();
            self.declarations.push((spelling, ct));
        }
    }

    /// The key's surviving declarations, in document order.
    pub(crate) fn into_group(self) -> CtGroup {
        self.declarations
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    const CT_XML: &str = "application/xml";
    const CT_BIN: &str = "application/octet-stream";

    /// #481 step 2: the keyed inserts used to keep only the LAST
    /// declaration of a key — two exact-colliding Overrides and two
    /// case-variant Default extensions reached every downstream reader
    /// as one declaration, its survivor posing as settled evidence.
    /// Every declaration now survives the parse, in document order.
    #[test]
    fn colliding_declarations_survive_the_parse() {
        let xml = r#"<?xml version="1.0"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="dat" ContentType="application/octet-stream"/>
<Default Extension="DAT" ContentType="application/xml"/>
<Override PartName="/visio/pages/payload.dat" ContentType="application/octet-stream"/>
<Override PartName="/visio/pages/payload.dat" ContentType="application/xml"/>
<Override PartName="/visio/pages/Payload.dat" ContentType="image/png"/>
</Types>"#;
        let maps = parse_content_types(xml).unwrap().maps;
        let dat = maps.defaults.get("dat").unwrap();
        assert_eq!(
            dat,
            &[
                ("dat".to_string(), CT_BIN.to_string()),
                ("DAT".to_string(), CT_XML.to_string()),
            ],
            "two case-variant Default extensions survive as two declarations, spellings intact"
        );
        let group = maps.overrides.get("visio/pages/payload.dat").unwrap();
        assert_eq!(
            group,
            &[
                ("visio/pages/payload.dat".to_string(), CT_BIN.to_string()),
                ("visio/pages/payload.dat".to_string(), CT_XML.to_string()),
                (
                    "visio/pages/Payload.dat".to_string(),
                    "image/png".to_string()
                ),
            ],
            "exact collisions and case variants survive together, in document order"
        );
    }

    /// #481 step 3: an exact collision joins the case-variant dispute —
    /// the keyed insert's survivor used to reach every reader as an
    /// exact-matching, settled declaration. One exact spelling still
    /// settles the group over disagreeing variants (#487's precedence).
    #[test]
    fn exact_collisions_are_contested_one_exact_settles() {
        let collision = vec![
            ("visio/pages/payload.dat".to_string(), CT_BIN.to_string()),
            ("visio/pages/payload.dat".to_string(), CT_XML.to_string()),
        ];
        assert!(matches!(
            override_voice(&collision, "visio/pages/payload.dat"),
            Some(CtVoice::Contested)
        ));
        let variants = vec![
            ("visio/pages/Payload.dat".to_string(), CT_BIN.to_string()),
            ("visio/pages/payload.dat".to_string(), CT_XML.to_string()),
        ];
        assert!(matches!(
            override_voice(&variants, "visio/pages/PAYLOAD.DAT"),
            Some(CtVoice::Contested)
        ));
        let exact_over_variants = vec![
            ("visio/pages/payload.dat".to_string(), CT_BIN.to_string()),
            ("visio/pages/Payload.dat".to_string(), CT_XML.to_string()),
        ];
        assert_eq!(
            override_voice(&exact_over_variants, "visio/pages/payload.dat"),
            Some(CtVoice::Settled(CT_BIN))
        );
        // Agreeing declarations — spellings whatever, media type case
        // folded — speak with one voice: the group's first spelling of
        // the agreed type (no declaration matches the query exactly).
        let agreeing = vec![
            (
                "visio/pages/Payload.dat".to_string(),
                "Application/XML".to_string(),
            ),
            ("visio/pages/payload.dat".to_string(), CT_XML.to_string()),
        ];
        assert_eq!(
            override_voice(&agreeing, "visio/pages/Payload.dat"),
            Some(CtVoice::Settled("Application/XML"))
        );
    }

    /// The CodeRabbit round on #481: an UPPERCASE media type still
    /// types its part as the main document (media types are
    /// case-insensitive tokens; the settled type reaches the check in
    /// whatever case the manifest carried, and the walk used to miss
    /// it when the first exact declaration spelled it upper).
    #[test]
    fn an_uppercase_main_document_type_still_walks() {
        let maps = parse_content_types(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Override PartName="/visio/a.xml" ContentType="APPLICATION/VND.MS-VISIO.DRAWING.MAIN+XML"/>
</Types>"#,
        )
        .unwrap()
        .maps;
        assert_eq!(maps.main_document_verdict("visio/a.xml"), MainVerdict::Yes);
        assert_eq!(
            maps.effective_content_type("visio/a.xml"),
            Some("APPLICATION/VND.MS-VISIO.DRAWING.MAIN+XML")
        );
    }

    /// The CodeRabbit round on #481: a declaration with an EMPTY
    /// ContentType is defective, not a disputing word — it neither
    /// settles nor disputes, and a pick skips it unless nothing else
    /// speaks.
    #[test]
    fn an_empty_content_type_neither_settles_nor_disputes() {
        let empty_and_xml = vec![
            ("visio/pages/payload.dat".to_string(), String::new()),
            ("visio/pages/payload.dat".to_string(), CT_XML.to_string()),
        ];
        assert_eq!(
            override_voice(&empty_and_xml, "visio/pages/payload.dat"),
            Some(CtVoice::Settled(CT_XML))
        );
        // Beside a real dispute the empty word still does not count —
        // the two non-empty types stay contested.
        let with_dispute = vec![
            ("visio/pages/payload.dat".to_string(), String::new()),
            ("visio/pages/payload.dat".to_string(), CT_XML.to_string()),
            ("visio/pages/payload.dat".to_string(), CT_BIN.to_string()),
        ];
        assert_eq!(
            override_voice(&with_dispute, "visio/pages/payload.dat"),
            Some(CtVoice::Contested)
        );
        // The pick skips empties: an earlier usable word is read even
        // when a later declaration is empty — and a `DAT`/`dat` group
        // picks by SPELLING (`DAT` sorts first), not by document order.
        let spellings = vec![
            ("dat".to_string(), CT_BIN.to_string()),
            ("DAT".to_string(), CT_XML.to_string()),
        ];
        assert_eq!(group_pick(&spellings), Some(CT_XML));
        let empties = vec![
            ("dat".to_string(), CT_BIN.to_string()),
            ("dat".to_string(), String::new()),
        ];
        assert_eq!(group_pick(&empties), Some(CT_BIN));
    }

    /// #481 step 1: a contested group settles the same way on every
    /// read — the first spelling in sorted order, so repeated parses of
    /// the same manifest answer identically (the HashMap-iteration
    /// visit the fallback used to take flipped between reads).
    #[test]
    fn a_contested_group_types_the_same_part_on_every_read() {
        let xml = r#"<?xml version="1.0"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="dat" ContentType="application/octet-stream"/>
<Default Extension="dat" ContentType="application/xml"/>
<Override PartName="/visio/A.XML" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/a.XML" ContentType="application/xml"/>
</Types>"#;
        for _ in 0..25 {
            let maps = parse_content_types(xml).unwrap().maps;
            // The Override group: neither spelling matches the stored
            // name exactly, and `/visio/A.XML` sorts before
            // `/visio/a.XML`, whatever their document order.
            assert_eq!(
                maps.effective_content_type("visio/a.xml"),
                Some("application/vnd.ms-visio.drawing.main+xml")
            );
            // The Default group: the spellings fold to the key, so
            // duplicates read LAST-wins — the keyed map's reading, now
            // by rule instead of insert order — the same every read.
            assert_eq!(maps.effective_content_type("x.dat"), Some(CT_XML));
        }
    }

    /// #490 steps 2–3: the scan records the root fact the strict
    /// consumers judge — `Types` in the OPC content-types namespace,
    /// by default or through any prefix — and keeps binding the
    /// declarations of a stream whose root fails it (the opener's
    /// lenience; the validator's malformed report and the writer's
    /// root-refusal are each consumer's own stand on the fact).
    #[test]
    fn the_scan_names_the_root_the_strict_consumers_judge() {
        let canonical = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
</Types>"#;
        let prefixed = r#"<ct:Types xmlns:ct="http://schemas.openxmlformats.org/package/2006/content-types">
<ct:Default Extension="rels" ContentType="application/xml"/>
</ct:Types>"#;
        for xml in [canonical, prefixed] {
            let scan = parse_content_types(xml).unwrap();
            assert!(scan.root_binds_ct_ns, "the root binds the namespace");
            assert!(scan.rebuild_safe, "nothing here blocks a rebuild");
        }
        // A root with no namespace at all, and one in a FOREIGN
        // namespace: both fail the strict consumers' root check while
        // the scan still binds their bare-name declarations.
        let bare = r#"<Types>
<Default Extension="rels" ContentType="application/xml"/>
</Types>"#;
        let foreign = r#"<Types xmlns="urn:example:other">
<Default Extension="rels" ContentType="application/xml"/>
</Types>"#;
        for xml in [bare, foreign] {
            let scan = parse_content_types(xml).unwrap();
            assert!(
                !scan.root_binds_ct_ns,
                "the strict consumers each refuse this root"
            );
            assert_eq!(
                scan.maps.effective_content_type("x.rels"),
                Some("application/xml"),
                "the opener's bare-name lenience still binds"
            );
            assert!(
                !scan.rebuild_safe,
                "an unprefixed declaration outside the namespace is not canonically re-emittable"
            );
        }
        // The DOCUMENT element is the FIRST one at document depth
        // (CodeRabbit on #490): a stray element ahead of a properly
        // namespaced `Types` does not lend the stream a root, and a
        // second element after the root makes the stream one the
        // canonical rebuild declines whole.
        let led_astray = r#"<Other/>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
</Types>"#;
        let trailing = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
</Types>
<Other/>"#;
        for xml in [led_astray, trailing] {
            let scan = parse_content_types(xml).unwrap();
            assert_eq!(
                scan.root_binds_ct_ns,
                xml == trailing,
                "only the first element speaks for the document"
            );
            assert!(
                !scan.rebuild_safe,
                "a second element at document depth is markup a rebuild would drop"
            );
            assert_eq!(
                scan.maps.effective_content_type("x.rels"),
                Some("application/xml"),
                "the opener still binds the declarations"
            );
        }
    }

    /// #490's strict view — the direct, namespace-resolved declarations
    /// repair may take as DROP evidence: everything the opener's
    /// lenience adds (bare-name bindings, nested spellings) reaches
    /// `maps` for coverage and discovery but not `strict_maps`
    /// (CodeRabbit on #490's convergence).
    #[test]
    fn the_strict_view_carries_the_declarations_every_strict_reader_agrees_on() {
        let xml = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="dat" ContentType="application/octet-stream"/>
<Default Extension="rels" ContentType="application/xml"/>
<Override PartName="/visio/a.xml" ContentType="application/xml"/>
<Override xmlns="urn:example:other" PartName="/payload.dat" ContentType="application/xml"/>
<Wrap><Override PartName="/nested.dat" ContentType="application/xml"/></Wrap>
<Override Extension="misk" ContentType="application/xml"/>
<Override PartName="relative.dat" ContentType="application/xml"/>
</Types>"#;
        let scan = parse_content_types(xml).unwrap();
        // The shared maps carry all of it — the lenient Override, the
        // nested one, the mis-kinded direct spelling (#484 reads it as
        // the extension's Default), and the RELATIVE part name
        // (CodeRabbit round 3: OPC names are absolute; the opener's
        // trim is one more lenience) included.
        assert_eq!(
            scan.maps.effective_content_type("payload.dat"),
            Some("application/xml"),
            "the opener's reading types the leniently-declared part XML"
        );
        assert_eq!(
            scan.maps.effective_content_type("nested.dat"),
            Some("application/xml"),
            "and the nested-declared one"
        );
        assert_eq!(
            scan.maps.effective_content_type("x.misk"),
            Some("application/xml"),
            "and the mis-kinded one, as the shared kinding reads it"
        );
        // The strict view: only direct, resolved, well-kinded-for-
        // its-name declarations (CodeRabbit round 2 on #490).
        assert_eq!(
            scan.strict_maps.effective_content_type("payload.dat"),
            Some("application/octet-stream"),
            "the lenient Override is not drop evidence; the Default's binary word stands"
        );
        assert_eq!(
            scan.strict_maps.effective_content_type("nested.dat"),
            Some("application/octet-stream"),
            "a nested declaration is not drop evidence either — the Default's binary word stands"
        );
        assert_eq!(
            scan.strict_maps.effective_content_type("x.misk"),
            None,
            "a mis-kinded direct spelling is not drop evidence — OPC never accepted it"
        );
        assert_eq!(
            scan.maps.effective_content_type("relative.dat"),
            Some("application/xml"),
            "the opener binds the relative part name, as its trim always did"
        );
        assert_eq!(
            scan.strict_maps.effective_content_type("relative.dat"),
            Some("application/octet-stream"),
            "a RELATIVE part name is not drop evidence — the Default's binary word stands"
        );
        assert_eq!(
            scan.strict_maps.effective_content_type("visio/a.xml"),
            Some("application/xml"),
            "a direct, resolved Override is"
        );
        assert_eq!(
            scan.strict_maps.effective_content_type("x.rels"),
            Some("application/xml"),
            "a direct, resolved Default is"
        );
    }

    /// #490 step 2: the writer's rebuild refusals are explicit checks
    /// over the scan's `rebuild_safe` fact — each refusal a landed
    /// ruling, each fact named here. The opener's reading binds what
    /// it can in every case; what changes is whether a canonical
    /// rebuild may re-emit the stream.
    #[test]
    fn the_scan_flags_what_a_canonical_rebuild_cannot_reemit() {
        // A declaration whose attribute set binds nothing (#532): the
        // opener skips it, and a rebuild would re-emit it with a
        // synthesized empty attribute.
        let unbindable = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
<Default Extension="png"/>
</Types>"#;
        // A PRESENT attribute that does not decode (CodeRabbit round
        // on #533): the opener binds the empty value.
        let undecodable = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
<Default Extension="&unknown;" ContentType="image/png"/>
</Types>"#;
        // A stream that truncates before its elements close (the same
        // round): the scan holds a prefix of the declarations.
        let truncated = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>"#;
        // A DUPLICATED attribute (CodeRabbit on #490): quick-xml
        // errors on the second spelling, the readable attributes still
        // bind the opener's declaration, and the bytes carry a second
        // word no re-emission can reproduce.
        let duplicated = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
<Default Extension="png" ContentType="image/png" ContentType="application/xml"/>
</Types>"#;
        // Character data outside the root (CodeRabbit round 2 on #490):
        // junk text a canonical rebuild would drop without a trace —
        // a whitespace-only tail stays rebuildable.
        let junk_tail = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
</Types>
junk after the root"#;
        // A document declaration or DOCTYPE AFTER the document element
        // (CodeRabbit round 3 on #490): prolog-only markup trailing the
        // root, dropped by a rebuild without a trace.
        let trailing_doctype = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/xml"/>
</Types>
<!DOCTYPE Types>"#;
        for xml in [
            unbindable,
            undecodable,
            truncated,
            duplicated,
            junk_tail,
            trailing_doctype,
        ] {
            let scan = parse_content_types(xml).unwrap();
            assert!(scan.root_binds_ct_ns, "the root is fine; the stream is not");
            assert!(
                !scan.rebuild_safe,
                "the canonical rebuild declines this stream whole"
            );
            assert_eq!(
                scan.maps.effective_content_type("x.rels"),
                Some("application/xml"),
                "the opener still binds what it read"
            );
        }
        // The truncated stream read a PREFIX: its one declaration is
        // bound, which is exactly why the refusal matters.
        assert_eq!(
            parse_content_types(truncated)
                .unwrap()
                .maps
                .effective_content_type("x.rels"),
            Some("application/xml")
        );
        // The duplicated-attribute declaration binds its READABLE word
        // — the first ContentType — which is why that refusal matters:
        // a rebuild would re-emit one spelling of a declaration the
        // bytes spell twice.
        assert_eq!(
            parse_content_types(duplicated)
                .unwrap()
                .maps
                .effective_content_type("x.png"),
            Some("image/png")
        );
    }

    /// #490 step 2's harness rule, by construction: the scan's
    /// flattened lists — what a save re-emits — carry every
    /// declaration the maps bind, in first-seen key order with
    /// document order within a key, Overrides spelled with their
    /// leading `/` (the writer's list convention).
    #[test]
    fn the_scan_flattens_declarations_in_first_seen_key_order() {
        let xml = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="png" ContentType="image/png"/>
<Override PartName="/visio/b.xml" ContentType="application/xml"/>
<Default Extension="png" ContentType="image/x-private"/>
<Override PartName="/visio/a.xml" ContentType="application/xml"/>
</Types>"#;
        let scan = parse_content_types(xml).unwrap();
        assert_eq!(
            scan.defaults,
            vec![
                ("png".to_string(), "image/png".to_string()),
                ("png".to_string(), "image/x-private".to_string()),
            ],
            "colliding Defaults flatten in document order under one first-seen key"
        );
        assert_eq!(
            scan.overrides,
            vec![
                ("/visio/b.xml".to_string(), "application/xml".to_string()),
                ("/visio/a.xml".to_string(), "application/xml".to_string()),
            ],
            "Overrides keep first-seen key order, leading slash spelled"
        );
        // And the maps bind exactly those declarations — one scan,
        // both shapes.
        assert_eq!(
            scan.maps.defaults.get("png").map(Vec::as_slice),
            Some(
                &[
                    ("png".to_string(), "image/png".to_string()),
                    ("png".to_string(), "image/x-private".to_string()),
                ][..]
            )
        );
        assert_eq!(scan.maps.overrides.len(), 2);
    }
}
