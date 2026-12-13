//! Find-in-drawing search engine (GitHub #115, phase 1) — headless,
//! read-only over the [`vsdx`] document model. The Find dialog (phase
//! 2) and Find & Replace (phase 3) both sit on this one matcher, so
//! what they find and what they replace are the same set by
//! construction.
//!
//! Targets (spec 2's checkbox set, in that order):
//! - **Shape text** — the same full plain projection the spell check
//!   uses (GitHub #121): field (`<fld>`) cached displays included,
//!   offsets are plain CHARACTERS, and the seed follows the spell
//!   walk's convention (local raw → escaped local plain → the master's
//!   inherited raw → the master's escaped plain).
//! - **Shape data** — `Prop` row `Value` strings.
//! - **Shape name** — `NameU`.
//! - **User-defined cell** — `User` row `Value` strings.
//!
//! Cell targets read the EFFECTIVE rows the Shape Data dialog (#30)
//! shows: the shape's own rows first, then the master-inherited rows
//! (via [`vsdx::model::Document::instance_source`]) that no local
//! value-bearing row of the same name shadows — an `F='Inh'` local row
//! has no value of its own, so the master's stays visible. Locally
//! deleted rows (`Del='1'`, #293) are gone and never searched.
//!
//! Scope (spec 2's radios): Selection / Current page / All pages —
//! always traversing nested `sub_shapes` (a selected group puts its
//! whole subtree in scope). Options: match case, match character
//! width, find whole words only.
//!
//! The needle takes Visio's caret codes (the Find dialog's Special
//! menu inserts them): `^t` tab, `^p` manual return (a `\n` in the
//! text runs), `^-` optional hyphen (U+00AD), `^^` a literal caret,
//! `^?` any ONE character (a wildcard). A caret ahead of anything
//! else — or at the needle's end — is a literal caret. "Match
//! character width" is the East Asian width fold: the fullwidth
//! ASCII range (U+FF01..U+FF5E) compares against its halfwidth
//! counterpart and the ideographic space (U+3000) against the plain
//! space.
//!
//! Match records are the edit coordinates: a text match carries the
//! plain span [`crate::ReplaceTextRange`] splices (a field-bearing
//! shape never goes through [`crate::SetText`]'s flattening store); a
//! cell match carries the row NAME a [`crate::SetRowCell`]
//! `RowSel::Named` edit targets plus the char span inside the value
//! string, so phase 3's replace writes the whole spliced value back
//! through one command. Order is deterministic — page order,
//! shape-tree pre-order, target class, ascending span/row — so Find
//! Next cycles the same sequence every time.

use std::collections::HashSet;

use vsdx::model::{Document, Page, Shape};
use vsdx::text::text_pieces;

/// What a search covers (spec 2's "Search in" radios).
#[derive(Debug, Clone, Copy)]
pub enum FindScope<'a> {
    /// Only the selected shapes — `(page id, shape id)` pairs, the
    /// shell's `sel_set` shape — plus every shape nested inside a
    /// selected one (selecting a group selects its members).
    Selection(&'a [(i64, i64)]),
    /// One page by id (the current page).
    CurrentPage(i64),
    /// Every page in document order.
    AllPages,
}

/// Which target classes a search covers (spec 2's checkboxes; the
/// declaration order is also the per-shape match order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindTargets {
    pub text: bool,
    pub shape_data: bool,
    pub shape_name: bool,
    pub user_cell: bool,
}

impl Default for FindTargets {
    /// Shape text only — the Find dialog's default checked set
    /// (spec 2: "Shape text (Default checked)").
    fn default() -> Self {
        FindTargets {
            text: true,
            shape_data: false,
            shape_name: false,
            user_cell: false,
        }
    }
}

impl FindTargets {
    /// Every target class.
    pub fn all() -> Self {
        FindTargets {
            text: true,
            shape_data: true,
            shape_name: true,
            user_cell: true,
        }
    }
}

/// The search modifiers (spec 2's Options checkboxes). Defaults mirror
/// the dialog: case-insensitive substring search over shape text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FindOptions {
    pub targets: FindTargets,
    pub match_case: bool,
    /// East Asian width folding — fullwidth forms compare against
    /// their halfwidth counterparts (spec 2's "Match character
    /// width").
    pub match_width: bool,
    pub whole_words: bool,
}

/// One target class of a match (spec 2's checkbox set).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindTargetClass {
    Text,
    ShapeData,
    ShapeName,
    UserCell,
}

/// Where one match sits. Text spans are plain CHARACTERS over the
/// full plain projection (field cached displays included) — the
/// coordinates [`crate::ReplaceTextRange`] consumes. Cell spans are
/// characters within the row's `Value` string, and `row` is the name a
/// [`crate::SetRowCell`] `RowSel::Named` edit targets.
#[derive(Debug, Clone, PartialEq)]
pub enum FindTarget {
    Text {
        start: usize,
        len: usize,
    },
    ShapeData {
        /// The owning section's IX — a sheet can carry several `Prop`
        /// sections, and the write targets the one that matched
        /// (CodeRabbit round on the #115 PR).
        section: i64,
        row: String,
        start: usize,
        len: usize,
    },
    ShapeName {
        start: usize,
        len: usize,
    },
    UserCell {
        /// The owning section's IX (see [`FindTarget::ShapeData`]).
        section: i64,
        row: String,
        start: usize,
        len: usize,
    },
}

impl FindTarget {
    pub fn class(&self) -> FindTargetClass {
        match self {
            FindTarget::Text { .. } => FindTargetClass::Text,
            FindTarget::ShapeData { .. } => FindTargetClass::ShapeData,
            FindTarget::ShapeName { .. } => FindTargetClass::ShapeName,
            FindTarget::UserCell { .. } => FindTargetClass::UserCell,
        }
    }
}

/// One found occurrence: the owning page and shape plus the target
/// coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct FindMatch {
    pub page: i64,
    pub shape: i64,
    pub target: FindTarget,
}

/// Search `doc` for `needle` and return every match in Find-Next
/// order: page order, shape-tree pre-order, target class, ascending
/// span/row. An empty needle matches nothing (the dialog's Find Next
/// with an empty box is a no-op).
pub fn find_matches(
    doc: &Document,
    needle: &str,
    scope: FindScope<'_>,
    opts: &FindOptions,
) -> Vec<FindMatch> {
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    for (page, sel) in scoped_pages(doc, &scope) {
        let search = Search {
            doc,
            needle,
            opts,
            sel: sel.as_ref(),
        };
        let mut chain: Vec<&Shape> = Vec::new();
        visit(&search, page.id, &page.shapes, &mut chain, false, &mut out);
    }
    out
}

/// A bounded OBJECT search (GitHub #416, Greptile round on #552):
/// the FIRST match in each of the first `max_shapes` distinct
/// shapes, in exactly the order [`find_matches`] yields its
/// first-per-shape prefix — but the walk STOPS the moment the budget
/// is spent, instead of collecting every occurrence first. Built for
/// live typing (the Tell Me panel lists objects, not occurrences;
/// the full sweep belongs to the Find dialog's button-press
/// cadence). An empty needle or a zero budget matches nothing.
pub fn find_first_object_hits(
    doc: &Document,
    needle: &str,
    scope: FindScope<'_>,
    opts: &FindOptions,
    max_shapes: usize,
) -> Vec<FindMatch> {
    let mut out = Vec::new();
    if needle.is_empty() || max_shapes == 0 {
        return out;
    }
    let mut budget = max_shapes;
    for (page, sel) in scoped_pages(doc, &scope) {
        let search = Search {
            doc,
            needle,
            opts,
            sel: sel.as_ref(),
        };
        let mut chain: Vec<&Shape> = Vec::new();
        if visit_first(
            &search,
            page.id,
            &page.shapes,
            &mut chain,
            false,
            &mut budget,
            &mut out,
        ) {
            break;
        }
    }
    out
}

/// Scope → the pages to walk with each page's selection filter, in
/// document order (the shared plumbing of [`find_matches`] and
/// [`find_first_object_hits`]; the caller builds its [`Search`]
/// borrowing the filter it owns).
fn scoped_pages<'a>(
    doc: &'a Document,
    scope: &FindScope<'_>,
) -> Vec<(&'a Page, Option<HashSet<i64>>)> {
    let selected_pages: Option<HashSet<i64>> = match scope {
        FindScope::Selection(pairs) => Some(pairs.iter().map(|(p, _)| *p).collect()),
        _ => None,
    };
    doc.pages
        .iter()
        .filter(|p| match scope {
            FindScope::AllPages => true,
            FindScope::CurrentPage(id) => p.id == *id,
            FindScope::Selection(_) => selected_pages
                .as_ref()
                .is_some_and(|set| set.contains(&p.id)),
        })
        .map(|page| {
            let sel: Option<HashSet<i64>> = match scope {
                FindScope::Selection(pairs) => Some(
                    pairs
                        .iter()
                        .filter(|(p, _)| *p == page.id)
                        .map(|(_, s)| *s)
                        .collect(),
                ),
                _ => None,
            };
            (page, sel)
        })
        .collect()
}

/// The walk's immutable context: the document, the needle, the
/// options, and the page's selection filter (if any).
struct Search<'a> {
    doc: &'a Document,
    needle: &'a str,
    opts: &'a FindOptions,
    sel: Option<&'a HashSet<i64>>,
}

/// Depth-first pre-order walk of a shape tree. `inside` marks that an
/// ancestor is in a Selection scope (its whole subtree searches); a
/// shape with no selection filter at all is always visited.
fn visit<'a>(
    search: &Search<'_>,
    page: i64,
    shapes: &'a [Shape],
    chain: &mut Vec<&'a Shape>,
    inside: bool,
    out: &mut Vec<FindMatch>,
) {
    for s in shapes {
        let now = match search.sel {
            None => true,
            Some(set) => inside || set.contains(&s.id),
        };
        chain.push(s);
        if now {
            let ancestors = &chain[..chain.len() - 1];
            shape_matches(search, page, s, ancestors, out);
        }
        visit(search, page, &s.sub_shapes, chain, now, out);
        chain.pop();
    }
}

/// The bounded walk behind [`find_first_object_hits`]: `visit`'s
/// tree discipline, but each shape's matches land in a scratch
/// buffer of which only the FIRST is kept, `budget` counts down per
/// hit-carrying shape, and `true` (done) unwinds the whole
/// recursion the moment it hits zero.
fn visit_first<'a>(
    search: &Search<'_>,
    page: i64,
    shapes: &'a [Shape],
    chain: &mut Vec<&'a Shape>,
    inside: bool,
    budget: &mut usize,
    out: &mut Vec<FindMatch>,
) -> bool {
    for s in shapes {
        let now = match search.sel {
            None => true,
            Some(set) => inside || set.contains(&s.id),
        };
        chain.push(s);
        if now {
            let ancestors = &chain[..chain.len() - 1];
            let mut scratch = Vec::new();
            shape_matches(search, page, s, ancestors, &mut scratch);
            if let Some(first) = scratch.first() {
                out.push(first.clone());
                *budget -= 1;
                if *budget == 0 {
                    chain.pop();
                    return true;
                }
            }
        }
        let done = visit_first(search, page, &s.sub_shapes, chain, now, budget, out);
        chain.pop();
        if done {
            return true;
        }
    }
    false
}

/// Every match inside one shape, in target-class order (spec 2's
/// checkbox order: text, shape data, shape name, user-defined cell).
fn shape_matches(
    search: &Search<'_>,
    page: i64,
    shape: &Shape,
    ancestors: &[&Shape],
    out: &mut Vec<FindMatch>,
) {
    let (doc, needle, opts) = (search.doc, search.needle, search.opts);
    if opts.targets.text {
        if let Some(raw) = effective_text_raw(doc, shape, ancestors) {
            let plain: String = text_pieces(&raw).iter().map(|p| p.plain()).collect();
            for (start, len) in spans(&plain, needle, opts) {
                out.push(FindMatch {
                    page,
                    shape: shape.id,
                    target: FindTarget::Text { start, len },
                });
            }
        }
    }
    if opts.targets.shape_data {
        for (section, row, start, len) in row_value_matches(
            doc,
            shape,
            ancestors,
            &vsdx::model::SHAPE_DATA_SECTIONS,
            needle,
            opts,
        ) {
            out.push(FindMatch {
                page,
                shape: shape.id,
                target: FindTarget::ShapeData {
                    section,
                    row,
                    start,
                    len,
                },
            });
        }
    }
    if opts.targets.shape_name {
        if let Some(name) = shape.name_u.as_deref() {
            for (start, len) in spans(name, needle, opts) {
                out.push(FindMatch {
                    page,
                    shape: shape.id,
                    target: FindTarget::ShapeName { start, len },
                });
            }
        }
    }
    if opts.targets.user_cell {
        for (section, row, start, len) in
            row_value_matches(doc, shape, ancestors, &["User"], needle, opts)
        {
            out.push(FindMatch {
                page,
                shape: shape.id,
                target: FindTarget::UserCell {
                    section,
                    row,
                    start,
                    len,
                },
            });
        }
    }
}

/// The raw text a shape effectively carries — the spell check's
/// projection (GitHub #121): local raw → escaped local plain → the
/// master's inherited raw → the master's escaped plain. Field markers
/// and cached displays stay in the string the match spans index.
fn effective_text_raw(doc: &Document, shape: &Shape, ancestors: &[&Shape]) -> Option<String> {
    let escape = |t: &str| {
        t.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    if let Some(raw) = &shape.sheet.text_raw {
        return Some(raw.clone());
    }
    if let Some(t) = &shape.sheet.text {
        return Some(escape(t));
    }
    let src = doc.instance_source(shape, ancestors)?;
    src.sheet
        .text_raw
        .clone()
        .or_else(|| src.sheet.text.clone().map(|t| escape(&t)))
}

/// Matches over one named-section family's row `Value` strings: the
/// shape's own rows (section IX order, then row order), then the
/// master-inherited rows no local value-bearing row of the same name
/// shadows — the Shape Data dialog's effective view (#30). Deleted
/// rows (#293) and value-less rows never match; a span's coordinates
/// are characters within the value string.
fn row_value_matches(
    doc: &Document,
    shape: &Shape,
    ancestors: &[&Shape],
    sections: &[&str],
    needle: &str,
    opts: &FindOptions,
) -> Vec<(i64, String, usize, usize)> {
    let mut out = Vec::new();
    let mut shadowed: HashSet<(i64, String)> = HashSet::new();
    // Every spelling scans the instance before any scans the master —
    // local rows (either spelling) shadow inherited ones — and the
    // caller orders the spellings canonical-first so a `Property` row
    // shadows a same-name legacy `Prop` row (#433).
    for section in sections {
        scan_rows(&shape.sheet, section, needle, opts, &mut shadowed, &mut out);
    }
    if let Some(src) = doc.instance_source(shape, ancestors) {
        for section in sections {
            scan_rows(&src.sheet, section, needle, opts, &mut shadowed, &mut out);
        }
    }
    out
}

/// Resolve a shape-data row across both spellings (#433) with the
/// matcher's precedence — local rows of every spelling before any
/// inherited one, canonical first within a sheet — and pick the
/// section a write to it targets: the section the row RESOLVED in.
/// A local row's own section carries its Type/Format cells (a
/// sheet-level choice would strand them on a bare forked row); an
/// inherited row materializes in the spelling the user SAW (round 2
/// review), and `SetRowCell`'s cross-spelling merge keeps local rows
/// of other names from being shadowed by the materialized section.
/// Returns `(write_section, resolve hit)`; `None` when neither
/// spelling resolves the row.
fn resolve_shape_data_row(
    doc: &Document,
    page: i64,
    shape: i64,
    ix: i64,
    row: &str,
) -> Option<(&'static str, (i64, String, vsdx::model::Cell))> {
    let (found, rix, value, cell) =
        resolve_cell(doc, page, shape, &vsdx::model::SHAPE_DATA_SECTIONS, ix, row)?;
    Some((
        vsdx::model::SHAPE_DATA_SECTIONS
            .iter()
            .find(|s| **s == found.as_str())
            .copied()
            .unwrap_or(vsdx::model::SHAPE_DATA_SECTIONS[0]),
        (rix, value, cell),
    ))
}

/// One sheet's rows of a named section, in section-IX then row order.
/// Every pass CLAIMS the keys its rows reach — live rows through the
/// emit path, tombstones through the deleted branch — so the master's
/// same-named rows drop out behind the instance's, and a legacy twin
/// drops out behind a canonical claim of either kind (#433: the
/// claim order is the scan order — local rows first, the canonical
/// spelling before the legacy one).
fn scan_rows(
    sheet: &vsdx::model::Sheet,
    section: &str,
    needle: &str,
    opts: &FindOptions,
    shadowed: &mut HashSet<(i64, String)>,
    out: &mut Vec<(i64, String, usize, usize)>,
) {
    for sec in sheet.sections_named(section) {
        for row in &sec.rows {
            let Some(name) = row.n.as_deref() else {
                continue;
            };
            if row.is_deleted() {
                // A tombstone CLAIMS its (IX, name) on every pass
                // (#293: Visio honors `Del` on open; local review
                // round 3): a local one deletes the master's row, and
                // an inherited CANONICAL one suppresses the master's
                // legacy twin of the same name — prop_rows already
                // hides exactly that row, and Find must agree or a
                // replace resurrects the deleted field through the
                // other spelling. Claim order is the scan order, so a
                // LIVE row that reached the key first stays
                // authoritative — a tombstone cannot un-claim it.
                shadowed.insert((sec.ix, name.to_string()));
                continue;
            }
            let Some(value) = value_of(row) else {
                continue;
            };
            // A key is CLAIMED by the first value-bearing row that
            // reaches it, in the caller's scan order — local rows
            // before inherited ones, the canonical spelling before
            // the legacy one within a sheet (#433 CodeRabbit round:
            // Property.Owner and Prop.Owner at the same IX both
            // carrying the needle used to emit twice, and Replace All
            // spliced the one bucket twice). The inherited pass also
            // records, so the second spelling's master row drops out
            // behind the first's.
            let key = (sec.ix, name.to_string());
            if !shadowed.insert(key) {
                continue; // a higher-precedence row of this name won
            }
            for (start, len) in spans(value, needle, opts) {
                out.push((sec.ix, name.to_string(), start, len));
            }
        }
    }
}

/// A row's `Value` cell value string, when the cell carries a value
/// of its own: a formula-only cell has nothing to match, and an
/// `F='Inh'` cell's cached `V` is a stale snapshot, not the effective
/// value — inheritance is marked by `F`, not by an absent `V`, so
/// both fall through to the master (CodeRabbit round on the #115
/// PR). Shared as the CLAIM half of the reader rule — a row claims
/// its (IX, name) when it is a tombstone or carries an effective
/// value — by the matcher, the replace resolver, and SetRowCell's
/// materialization merge (CodeRabbit round 5).
pub(crate) fn value_of(row: &vsdx::model::Row) -> Option<&str> {
    row.cell("Value").and_then(|c| {
        if c.is_inherited() {
            None
        } else {
            c.v.as_deref()
        }
    })
}

/// One needle token after caret-code compilation: a literal
/// character or the any-character wildcard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Lit(char),
    /// `^?` — matches exactly one character.
    Any,
}

/// Compile a needle into match tokens, interpreting the caret codes
/// the Special menu inserts: `^t` tab, `^p` manual return, `^-`
/// optional hyphen, `^^` literal caret, `^?` any one character. A
/// caret ahead of anything else — or trailing — stays literal.
fn compile(needle: &str) -> Vec<Tok> {
    let chars: Vec<char> = needle.chars().collect();
    let mut toks = Vec::with_capacity(chars.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '^' {
            let special = match chars.get(i + 1) {
                Some('t') => Some(Tok::Lit('\t')),
                Some('p') => Some(Tok::Lit('\n')),
                Some('-') => Some(Tok::Lit('\u{00AD}')),
                Some('^') => Some(Tok::Lit('^')),
                Some('?') => Some(Tok::Any),
                _ => None,
            };
            if let Some(tok) = special {
                toks.push(tok);
                i += 2;
                continue;
            }
            // else: a literal caret; the next char is its own token
        }
        toks.push(Tok::Lit(c));
        i += 1;
    }
    toks
}

/// Every occurrence of `needle` in `hay`, leftmost-first and
/// non-overlapping, as CHARACTER spans. Case-insensitive matching uses
/// a simple per-character fold (`char::to_lowercase`'s first char —
/// 1:1, so span offsets stay aligned with the original characters);
/// whole-word matching requires a non-word neighbor (or an edge) on
/// both sides, with word characters being Unicode alphanumerics plus
/// `_`. Every caret-code token — including the `^?` wildcard — is one
/// character, so a span's length is always the needle's.
pub fn spans(hay: &str, needle: &str, opts: &FindOptions) -> Vec<(usize, usize)> {
    let toks = compile(needle);
    let mut out = Vec::new();
    if toks.is_empty() {
        return out;
    }
    let hay: Vec<char> = hay.chars().collect();
    let eq = |a: char, t: &Tok| match t {
        Tok::Any => true,
        Tok::Lit(b) => {
            if a == *b {
                return true;
            }
            let (a, b) = if opts.match_width {
                (fold_width(a), fold_width(*b))
            } else {
                (a, *b)
            };
            if a == b {
                return true;
            }
            !opts.match_case && fold_case(a) == fold_case(b)
        }
    };
    let n = toks.len();
    let mut i = 0usize;
    while i + n <= hay.len() {
        let hit = hay[i..i + n].iter().zip(&toks).all(|(a, t)| eq(*a, t));
        if hit && (!opts.whole_words || word_edge(&hay, i, i + n)) {
            out.push((i, n));
            i += n; // non-overlapping: the next scan starts past the hit
        } else {
            i += 1;
        }
    }
    out
}

/// A short display snippet for one match (GitHub #416's Tell Me
/// document rows): the matched span plus `radius` characters of
/// flanking context from its containing string, whitespace runs
/// collapsed to single spaces and truncated edges marked with `…`.
/// The panel row shows WHAT matched, not where — the Find dialog
/// owns coordinates and occurrence cycling. Returns the empty string
/// when the match does not resolve: a missing page or shape, or a
/// span sitting past the resolved string's end — shape IDs are only
/// unique among SIBLINGS, so a document that re-uses an ID across
/// groups makes [`haystack_span`] resolve a hit against a same-ID
/// shape's SHORTER string (Greptile round on #552); that is an
/// identity collision inside one snapshot, not staleness.
pub fn match_snippet(doc: &Document, m: &FindMatch, radius: usize) -> String {
    let Some(page) = doc.pages.iter().find(|p| p.id == m.page) else {
        return String::new();
    };
    let mut chain: Vec<&Shape> = Vec::new();
    let Some((hay, start, len)) = haystack_span(doc, page.id, &page.shapes, &mut chain, m) else {
        return String::new();
    };
    window(&hay, start, len, radius)
}

/// The containing string one match's span indexes, plus the span:
/// the shape's plain text projection for `Text`, its `NameU` for
/// `ShapeName`, and the row's effective `Value` for the cell
/// classes — each exactly the string [`find_matches`] searched. The
/// `chain` accumulates the ancestor walk so inherited text resolves
/// through the master like the search itself did.
fn haystack_span<'a>(
    doc: &'a Document,
    page: i64,
    shapes: &'a [Shape],
    chain: &mut Vec<&'a Shape>,
    m: &FindMatch,
) -> Option<(String, usize, usize)> {
    for s in shapes {
        chain.push(s);
        if s.id == m.shape {
            let ancestors = &chain[..chain.len() - 1];
            let (hay, start, len) = match &m.target {
                FindTarget::Text { start, len } => {
                    let raw = effective_text_raw(doc, s, ancestors)?;
                    let plain: String = text_pieces(&raw).iter().map(|p| p.plain()).collect();
                    (plain, *start, *len)
                }
                FindTarget::ShapeName { start, len } => (s.name_u.clone()?, *start, *len),
                FindTarget::ShapeData {
                    section,
                    row,
                    start,
                    len,
                }
                | FindTarget::UserCell {
                    section,
                    row,
                    start,
                    len,
                } => {
                    let sections: &[&str] = match m.target.class() {
                        FindTargetClass::ShapeData => &vsdx::model::SHAPE_DATA_SECTIONS,
                        _ => &["User"],
                    };
                    let (_, _, value, _) = resolve_cell(doc, page, s.id, sections, *section, row)?;
                    (value, *start, *len)
                }
            };
            return Some((hay, start, len));
        }
        if let Some(hit) = haystack_span(doc, page, &s.sub_shapes, chain, m) {
            return Some(hit);
        }
        chain.pop();
    }
    None
}

/// Window `hay` around the `[start, start + len)` span: `radius`
/// characters of context each side, whitespace runs collapsed, `…`
/// where the string continues beyond the window. A span starting
/// past the string's end does not resolve (the sibling-ID collision
/// of [`match_snippet`]'s doc comment) — the empty string, never a
/// slice with `lo > hi`.
fn window(hay: &str, start: usize, len: usize, radius: usize) -> String {
    let chars: Vec<char> = hay.chars().collect();
    if start > chars.len() {
        return String::new();
    }
    let end = (start + len).min(chars.len());
    let lo = start.saturating_sub(radius);
    let hi = (end + radius).min(chars.len());
    let mut mid = String::new();
    let mut pending_space = false;
    for &c in &chars[lo..hi] {
        if c.is_whitespace() {
            if !mid.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                mid.push(' ');
                pending_space = false;
            }
            mid.push(c);
        }
    }
    let mut out = String::new();
    if lo > 0 {
        out.push('…');
    }
    out.push_str(&mid);
    if hi < chars.len() {
        out.push('…');
    }
    out
}

fn fold_case(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The East Asian width fold ("match character width"): fullwidth
/// ASCII (U+FF01..U+FF5E, ！..～) maps onto its halfwidth counterpart
/// and the ideographic space (U+3000) onto the plain space.
fn fold_width(c: char) -> char {
    let cp = c as u32;
    match cp {
        0xFF01..=0xFF5E => char::from_u32(cp - 0xFF00 + 0x20).unwrap_or(c),
        0x3000 => ' ',
        _ => c,
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_edge(hay: &[char], start: usize, end: usize) -> bool {
    (start == 0 || !is_word_char(hay[start - 1])) && (end == hay.len() || !is_word_char(hay[end]))
}

// ---------------------------------------------------------------------------
// Replace (#115 phase 3) — match records become commands. Text matches
// splice through [`crate::ReplaceTextRange`] (field markers survive);
// cell matches write the spliced value through [`crate::SetRowCell`]
// on the instance row by name (a master-inherited row materializes).
// ---------------------------------------------------------------------------

/// Decode a REPLACEMENT string's caret codes into the literal
/// characters written into the document: `^t` tab, `^p` manual
/// return, `^-` optional hyphen, `^^` caret. `^?` is a search
/// wildcard and stays the two typed characters here; any other caret
/// sequence keeps its caret literal (the needle compiler's rule).
pub fn decode_replacement(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c == '^' {
            let lit = match chars.get(i + 1) {
                Some('t') => Some('\t'),
                Some('p') => Some('\n'),
                Some('-') => Some('\u{00AD}'),
                Some('^') => Some('^'),
                _ => None,
            };
            if let Some(l) = lit {
                out.push(l);
                i += 2;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Resolve the exact cell a match's row names, for the replace path:
/// `(section name, section IX, value string, the owning cell)` — the
/// local value-bearing row first, else the master-inherited row of
/// the same (IX, name) (the matcher's layering). With several
/// spellings (#433) the LOCAL rows of EVERY spelling resolve before
/// any inherited one — the matcher scans them that way, and the
/// replace must splice the value that matched. The owning cell rides
/// along so the write keeps its unit and formula (CodeRabbit round on
/// the #115 PR). A locally deleted row resolves nowhere (the
/// tombstone shadows).
fn resolve_cell(
    doc: &Document,
    page: i64,
    shape: i64,
    sections: &[&str],
    section_ix: i64,
    row: &str,
) -> Option<(String, i64, String, vsdx::model::Cell)> {
    let p = doc.pages.iter().find(|p| p.id == page)?;
    let sh = vsdx::model::find_shape_by_id(&p.shapes, shape)?;
    let hit = |sheet: &vsdx::model::Sheet| -> Option<(String, i64, String, vsdx::model::Cell)> {
        for section in sections {
            for sec in sheet.sections_named(section) {
                if sec.ix != section_ix {
                    continue;
                }
                for r in &sec.rows {
                    if r.n.as_deref() == Some(row) && !r.is_deleted() {
                        if let Some(v) = value_of(r) {
                            let cell = r.cell("Value").cloned()?;
                            return Some((sec.name.clone(), sec.ix, v.to_string(), cell));
                        }
                    }
                }
            }
        }
        None
    };
    // A tombstone is terminal (#293, the matcher's rule): the row is
    // deleted in the effective view, and the inherited fallback must
    // not resurrect it into a replace write (CodeRabbit round on
    // phase 3). The DECIDING row is the first one CLAIMING the name
    // in the matcher's order — a tombstone, or a row with an
    // effective value — local sheet first, then the master root,
    // the canonical spelling before the legacy one within each
    // (#433 round 2; local review round 3 extended the walk past the
    // local sheet: an inherited canonical tombstone must suppress the
    // master's legacy twin exactly as the matcher and prop_rows do,
    // or a stale hand-fed match would splice the deleted field back
    // in through the other spelling). A row without a Value (F='Inh')
    // is invisible to the claim and falls through (CodeRabbit round
    // 4: a canonical placeholder used to stop the walk "live" before
    // the legacy tombstone of the same name, and the stale match then
    // wrote the master's value into the locally deleted field).
    let chain = crate::scope::shape_chain(doc, page, shape).ok()?;
    let ancestors: Vec<_> = chain.into_iter().filter(|c| c.id != shape).collect();
    let master_sheet = doc.instance_source(sh, &ancestors).map(|src| &src.sheet);
    let mut tombstoned = false;
    for sheet in std::iter::once(&sh.sheet).chain(master_sheet) {
        let mut decided = false;
        for section in sections {
            if let Some(sec) = sheet.section(section, section_ix) {
                let claims = |r: &&vsdx::model::Row| {
                    r.n.as_deref() == Some(row) && (r.is_deleted() || value_of(r).is_some())
                };
                if let Some(r) = sec.rows.iter().find(claims) {
                    tombstoned = r.is_deleted();
                    decided = true;
                    break;
                }
            }
        }
        if decided {
            break;
        }
    }
    if tombstoned {
        return None;
    }
    hit(&sh.sheet).or_else(|| {
        let src = doc.instance_source(sh, &ancestors)?;
        hit(&src.sheet)
    })
}

/// The replacement cell for a spliced value: a copy of the owning
/// cell with only `V` changed — the unit and formula survive the
/// write. Empty attrs so the writer synthesizes N/V/U/F from the
/// typed fields (the `Sheet::set_cell` rebuild convention; parsed
/// attrs would re-emit the OLD value verbatim).
fn spliced_cell(old: &vsdx::model::Cell, value: String) -> vsdx::model::Cell {
    vsdx::model::Cell {
        v: Some(value),
        u: old.u.clone(),
        f: old.f.clone(),
        ..vsdx::model::Cell::default()
    }
}

/// The command replacing ONE match (one undo step). `None` when the
/// match's row no longer resolves (the document moved under the
/// dialog — the caller recomputes).
pub fn replace_command(
    doc: &Document,
    m: &FindMatch,
    replacement: &str,
) -> Option<Box<dyn crate::Command>> {
    let scope = crate::Scope::Shape {
        page: m.page,
        shape: m.shape,
    };
    let replacement = decode_replacement(replacement);
    match &m.target {
        FindTarget::Text { start, len } => {
            // A span that crosses a formatting-marker or CDATA region
            // boundary cannot splice (`map_plain_span` refuses — a
            // splice would delete the marker): not replaceable, like
            // a name match (CodeRabbit round on the #115 PR).
            if !splicable(doc, m, *start, *len) {
                return None;
            }
            Some(Box::new(crate::ReplaceTextRange::new(
                scope,
                *start,
                *len,
                replacement,
            )))
        }
        FindTarget::ShapeData {
            section: ix,
            row,
            start,
            len,
        }
        | FindTarget::UserCell {
            section: ix,
            row,
            start,
            len,
        } => {
            // Shape data resolves across both spellings and the write
            // follows the shape's existing section (#433); User rows
            // are single-spelled.
            let (section, hit) = match m.target.class() {
                FindTargetClass::ShapeData => {
                    resolve_shape_data_row(doc, m.page, m.shape, *ix, row)?
                }
                _ => {
                    let (_, uix, value, cell) =
                        resolve_cell(doc, m.page, m.shape, &["User"], *ix, row)?;
                    ("User", (uix, value, cell))
                }
            };
            let (_, value, cell) = hit;
            let new = splice(&value, *start, *len, &replacement);
            Some(Box::new(crate::SetRowCell::new(
                scope,
                section,
                *ix,
                crate::commands::RowSel::Named(row.clone()),
                "Value",
                spliced_cell(&cell, new),
            )))
        }
        // A name match replaces nothing editable (NameU is authored,
        // not replaceable text) — the Replace buttons skip it.
        FindTarget::ShapeName { .. } => None,
    }
}

/// Whether a text match's plain span maps onto the raw text as ONE
/// replaceable region (`map_plain_span` succeeds) — a span crossing
/// a marker/CDATA boundary stays searchable but is not replaceable.
fn splicable(doc: &Document, m: &FindMatch, start: usize, len: usize) -> bool {
    let Some(p) = doc.pages.iter().find(|p| p.id == m.page) else {
        return false;
    };
    let Some(sh) = vsdx::model::find_shape_by_id(&p.shapes, m.shape) else {
        return false;
    };
    let Ok(chain) = crate::scope::shape_chain(doc, m.page, m.shape) else {
        return false;
    };
    let ancestors: Vec<_> = chain.into_iter().filter(|c| c.id != m.shape).collect();
    effective_text_raw(doc, sh, &ancestors)
        .is_some_and(|raw| vsdx::text::map_plain_span(&raw, start, start + len).is_some())
}

/// One text with `[start, start+len)` replaced (CHAR offsets).
fn splice(value: &str, start: usize, len: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(value.len());
    out.extend(value.chars().take(start));
    out.push_str(replacement);
    out.extend(value.chars().skip(start + len));
    out
}

/// The single-undo Replace All sweep (#115 phase 3): every scoped
/// match, in the deterministic walk order, as ONE [`crate::Macro`] —
/// one undo step restores the exact prior state. Within one shape
/// the text splices run LAST-match-first so earlier spans keep their
/// offsets; a row with several matches becomes ONE full-value write.
/// Name matches are skipped (not replaceable). The count of
/// replacements the sweep will make (for the status note).
pub fn replace_all_command(
    doc: &Document,
    matches: &[FindMatch],
    replacement: &str,
) -> (Option<crate::Macro>, usize) {
    let replacement = decode_replacement(replacement);
    let mut cmds: Vec<Box<dyn crate::Command>> = Vec::new();
    let mut count = 0usize;
    // Per shape: the text matches (descending start) and the per-row
    // cell splices, in walk order.
    let mut i = 0usize;
    while i < matches.len() {
        let (page, shape) = (matches[i].page, matches[i].shape);
        let mut texts: Vec<(usize, usize)> = Vec::new(); // (start, len)
        let mut cells: Vec<CellRow> = Vec::new();
        while i < matches.len() && matches[i].page == page && matches[i].shape == shape {
            match &matches[i].target {
                FindTarget::Text { start, len } => texts.push((*start, *len)),
                FindTarget::ShapeData {
                    section: ix,
                    row,
                    start,
                    len,
                } => {
                    // The sweep's shape-data buckets follow the same
                    // rule as the single replace (#433): resolve across
                    // both spellings, write where the shape's shape
                    // data already lives. Unresolvable rows (should
                    // not happen — the match came from somewhere) are
                    // skipped, as `bucket_cell` skips them.
                    if let Some((section, (_, value, cell))) =
                        resolve_shape_data_row(doc, page, shape, *ix, row)
                    {
                        match cells
                            .iter_mut()
                            .find(|c| c.row == *row && c.section == section && c.ix == *ix)
                        {
                            Some(bucket) => bucket.spans.push((*start, *len)),
                            None => cells.push(CellRow {
                                row: row.clone(),
                                section,
                                ix: *ix,
                                value,
                                cell,
                                spans: vec![(*start, *len)],
                            }),
                        }
                    }
                }
                FindTarget::UserCell {
                    section: ix,
                    row,
                    start,
                    len,
                } => {
                    bucket_cell(
                        doc,
                        &mut cells,
                        (page, shape, "User", *ix, row),
                        *start,
                        *len,
                    );
                }
                FindTarget::ShapeName { .. } => {}
            }
            i += 1;
        }
        let scope = crate::Scope::Shape { page, shape };
        // A span that cannot splice (marker/CDATA crossing) stays
        // untouched and UNCOUNTED — the sweep's reported count is
        // what it really writes, and the macro never contains a
        // command that would roll the whole sweep back
        // (CodeRabbit round on the #115 PR).
        let m0 = FindMatch {
            page,
            shape,
            target: FindTarget::Text { start: 0, len: 0 },
        };
        texts.retain(|(start, len)| splicable(doc, &m0, *start, *len));
        // Text: descending start — each splice leaves earlier spans'
        // offsets untouched.
        texts.sort_by_key(|(start, _)| std::cmp::Reverse(*start));
        for (start, len) in texts {
            cmds.push(Box::new(crate::ReplaceTextRange::new(
                scope.clone(),
                start,
                len,
                replacement.clone(),
            )));
            count += 1;
        }
        // Cells: one full-value write per row, all its spans spliced.
        for cell in &mut cells {
            cell.spans
                .sort_by_key(|(start, _)| std::cmp::Reverse(*start));
            let mut value = cell.value.clone();
            for (start, len) in cell.spans.clone() {
                value = splice(&value, start, len, &replacement);
                count += 1;
            }
            cmds.push(Box::new(crate::SetRowCell::new(
                scope.clone(),
                cell.section,
                cell.ix,
                crate::commands::RowSel::Named(cell.row.clone()),
                "Value",
                spliced_cell(&cell.cell, value),
            )));
        }
    }
    let macro_ = if cmds.is_empty() {
        None
    } else {
        Some(crate::Macro::new(
            format!("replace all {:?}", replacement),
            cmds,
        ))
    };
    (macro_, count)
}

/// One row's pending Replace All writes: the section, its IX, the
/// effective value the spans index, the owning cell (units and
/// formulas survive the write), and the spans.
struct CellRow {
    row: String,
    section: &'static str,
    ix: i64,
    value: String,
    cell: vsdx::model::Cell,
    spans: Vec<(usize, usize)>,
}

/// Add one match's span to its row's bucket — keyed by (section,
/// IX, row), so same-named rows in different sections never merge
/// (CodeRabbit round on the #115 PR).
fn bucket_cell(
    doc: &Document,
    cells: &mut Vec<CellRow>,
    at: (i64, i64, &'static str, i64, &str),
    start: usize,
    len: usize,
) {
    let (page, shape, section, ix, row) = at;
    if let Some(bucket) = cells
        .iter_mut()
        .find(|c| c.row == row && c.section == section && c.ix == ix)
    {
        bucket.spans.push((start, len));
        return;
    }
    if let Some((_, _, value, cell)) = resolve_cell(doc, page, shape, &[section], ix, row) {
        cells.push(CellRow {
            row: row.to_string(),
            section,
            ix,
            value,
            cell,
            spans: vec![(start, len)],
        });
    }
}
