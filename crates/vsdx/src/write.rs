//! Write path: serialize a [`Document`] back to VSDX XML parts and an OPC
//! zip package.
//!
//! Round-trip contract (v0.2):
//! - modeled parts (`document.xml`, pages/masters indexes, page and master
//!   parts, and the validation part a package carries) are re-serialized
//!   from the model, which preserves element order, every attribute, and
//!   raw markup (`<Text>`, `<Icon>`, unknown document children);
//! - every other part of the source package is copied byte-for-byte
//!   (content types and relationships included — the part set is
//!   unchanged);
//! - documents built in code (`package: None`) get a complete generated
//!   package: content types, rels, and standard part names. The
//!   validation part is the exception (#470): only the one a source
//!   package carried is written.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

use crate::model::{
    AdoCache, Attrs, AuthoredDataParts, CacheAttributeType, CacheRow, Cell, DataColumn,
    DataColumns, DataParts, DataRecordSet, Document, IndexChild, Issue, Master, Page, PrimaryKey,
    RawEl, RecordsetRel, RefreshConflict, RowKeyValue, RowMap, Rule, RuleSet, Section, Shape,
    ShapeFlow, Sheet, Validation, ValidationProperties,
};

const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
/// The namespace of `[Content_Types].xml` — `CT_` alone names content
/// types; this one names their element namespace.
const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const NS_MAIN: &str = "http://schemas.microsoft.com/office/visio/2012/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const VISIO_REL: &str = "http://schemas.microsoft.com/visio/2010/relationships";

const CT_RELS: &str = "application/vnd.openxmlformats-package.relationships+xml";
const CT_XML: &str = "application/xml";

// ---------------------------------------------------------------------------
// XML primitives
// ---------------------------------------------------------------------------

fn esc_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn esc_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Whether `c` is a character XML 1.0 forbids in EVERY position — the
/// C0 controls other than tab, LF and CR, and the noncharacters
/// U+FFFE/U+FFFF. No character reference can spell them either
/// (`&#1;` is ill-formed), so text carrying one cannot be escaped or
/// encoded into a well-formed part: it must be refused before it
/// reaches the model (#616 — the same predicate the datalink boundary
/// applies at import/refresh).
pub fn xml_illegal_char(c: char) -> bool {
    let u = c as u32;
    (u < 0x20 && !matches!(u, 0x9 | 0xA | 0xD)) || matches!(u, 0xFFFE | 0xFFFF)
}

/// The first XML-1.0-illegal character of `s`, if any — the check
/// every user-text command door and the save path run.
pub fn first_xml_illegal_char(s: &str) -> Option<char> {
    s.chars().find(|&c| xml_illegal_char(c))
}

fn push_open(out: &mut String, name: &str, attrs: &[(String, String)], self_close: bool) {
    out.push('<');
    out.push_str(name);
    for (k, v) in attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(&esc_attr(v));
        out.push('"');
    }
    out.push_str(if self_close { "/>" } else { ">" });
}

fn push_close(out: &mut String, name: &str) {
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

fn push_raw_el(out: &mut String, raw: &RawEl) {
    if raw.inner.is_empty() {
        push_open(out, &raw.name, &raw.attrs, true);
    } else {
        push_open(out, &raw.name, &raw.attrs, false);
        out.push_str(&raw.inner);
        push_close(out, &raw.name);
    }
}

fn push_cell(out: &mut String, name: &str, cell: &Cell) {
    let attrs = if cell.attrs.is_empty() {
        let mut a: Attrs = vec![("N".into(), name.to_string())];
        if let Some(v) = &cell.v {
            a.push(("V".into(), v.clone()));
        }
        if let Some(u) = &cell.u {
            a.push(("U".into(), u.clone()));
        }
        if let Some(f) = &cell.f {
            a.push(("F".into(), f.clone()));
        }
        a
    } else {
        cell.attrs.clone()
    };
    match &cell.raw_inner {
        Some(raw) if !raw.is_empty() => {
            push_open(out, "Cell", &attrs, false);
            out.push_str(raw);
            push_close(out, "Cell");
        }
        _ => push_open(out, "Cell", &attrs, true),
    }
}

fn synth_attrs(pairs: &[(&str, Option<String>)]) -> Attrs {
    pairs
        .iter()
        .filter_map(|(k, v)| v.clone().map(|v| (k.to_string(), v)))
        .collect()
}

/// The cells and sections of a sheet body (opening/closing tags belong to
/// the caller — `PageSheet`, `StyleSheet`, …).
fn push_sheet_body(out: &mut String, sheet: &Sheet) {
    for child in &sheet.children {
        match child {
            crate::model::SheetChild::Cell(n, c) => push_cell(out, n, c),
            crate::model::SheetChild::Section(sec) => push_section(out, sec),
            crate::model::SheetChild::Raw(raw) => push_raw_el(out, raw),
        }
    }
}

fn push_section(out: &mut String, sec: &Section) {
    let attrs = if sec.attrs.is_empty() {
        let mut a: Attrs = vec![("N".into(), sec.name.clone())];
        if sec.ix != 0 {
            a.push(("IX".into(), sec.ix.to_string()));
        }
        a
    } else {
        sec.attrs.clone()
    };
    let empty = sec.rows.is_empty() && sec.cells.is_empty();
    push_open(out, "Section", &attrs, empty);
    if empty {
        return;
    }
    for (n, c) in &sec.cells {
        push_cell(out, n, c);
    }
    for row in &sec.rows {
        let rattrs = if row.attrs.is_empty() {
            synth_attrs(&[
                ("T", row.t.clone()),
                (
                    "IX",
                    if row.ix != 0 {
                        Some(row.ix.to_string())
                    } else {
                        None
                    },
                ),
                ("N", row.n.clone()),
            ])
        } else {
            row.attrs.clone()
        };
        if row.cells.is_empty() {
            push_open(out, "Row", &rattrs, true);
        } else {
            push_open(out, "Row", &rattrs, false);
            for (n, c) in &row.cells {
                push_cell(out, n, c);
            }
            push_close(out, "Row");
        }
    }
    push_close(out, "Section");
}

fn push_shape(out: &mut String, s: &Shape) {
    let attrs = if s.attrs.is_empty() {
        synth_attrs(&[
            ("ID", Some(s.id.to_string())),
            ("Type", s.type_.clone()),
            ("Master", s.master.map(|v| v.to_string())),
            ("MasterShape", s.master_shape.map(|v| v.to_string())),
            ("LineStyle", s.line_style.map(|v| v.to_string())),
            ("FillStyle", s.fill_style.map(|v| v.to_string())),
            ("TextStyle", s.text_style.map(|v| v.to_string())),
            ("NameU", s.name_u.clone()),
        ])
    } else {
        s.attrs.clone()
    };
    push_open(out, "Shape", &attrs, false);
    push_sheet_body(out, &s.sheet);
    let push_text = |out: &mut String| {
        if let Some(raw) = &s.sheet.text_raw {
            out.push_str("<Text>");
            out.push_str(raw);
            push_close(out, "Text");
        }
    };
    let push_raws = |out: &mut String| {
        for raw in &s.raw_children {
            push_raw_el(out, raw);
        }
    };
    let push_subs = |out: &mut String| {
        if !s.sub_shapes.is_empty() {
            out.push_str("<Shapes>");
            for sub in &s.sub_shapes {
                push_shape(out, sub);
            }
            push_close(out, "Shapes");
        }
    };
    if s.flow.is_empty() {
        // Constructed shape: schema order Text → raws → sub-shapes.
        push_text(out);
        push_raws(out);
        push_subs(out);
    } else {
        // A parsed shape that had no `<Text>` element records no Text
        // step, so a text set afterwards (#393 — `SetText` on a group
        // or foreign shape with children but no text of its own) would
        // never be written: the replay below only emits at a Text step.
        // The schema order puts `<Text>` before the raw children and
        // sub-shapes, so a missing step paints the text ahead of the
        // recorded flow.
        if !s.flow.contains(&ShapeFlow::Text) {
            push_text(out);
        }
        for step in &s.flow {
            match step {
                ShapeFlow::Text => push_text(out),
                ShapeFlow::Raw(i) => {
                    if let Some(raw) = s.raw_children.get(*i) {
                        push_raw_el(out, raw);
                    }
                }
                ShapeFlow::Shapes => push_subs(out),
            }
        }
    }
    push_close(out, "Shape");
}

fn push_shapes(out: &mut String, shapes: &[Shape]) {
    out.push_str("<Shapes>");
    for s in shapes {
        push_shape(out, s);
    }
    push_close(out, "Shapes");
}

fn push_index_children(out: &mut String, children: &[IndexChild]) {
    for c in children {
        match c {
            IndexChild::Sheet { tag, sheet } => {
                push_open(out, tag, &sheet.attrs, false);
                push_sheet_body(out, sheet);
                push_close(out, tag);
            }
            IndexChild::Rel(a) => push_open(out, "Rel", a, true),
            IndexChild::Raw(r) => push_raw_el(out, r),
        }
    }
}

/// The rId an index entry itself declares: its `r:id` attribute or
/// `<Rel r:id>` child — exactly the binding parse uses to find the
/// entry's contents part. `None` when the model entry declares
/// neither (an in-code-built or freshly imported entry).
fn own_rid(attrs: &Attrs, children: &[IndexChild]) -> Option<String> {
    attrs
        .iter()
        .find(|(k, _)| k.len() > 2 && k.ends_with(":id"))
        .map(|(_, v)| v.clone())
        .or_else(|| {
            children.iter().find_map(|c| match c {
                IndexChild::Rel(a) => a
                    .iter()
                    .find(|(k, _)| k.len() > 2 && k.ends_with(":id"))
                    .map(|(_, v)| v.clone()),
                _ => None,
            })
        })
}

/// Rewrite one index entry's own rId selection to `rid` (#489) —
/// exactly the attribute or child [`own_rid`] reads it from: the first
/// `*:id` attribute on the `<Page>`/`<Master>` element itself, else
/// the first one on its first `<Rel>` child carrying one. The rewrite
/// stops at that first match and leaves every other attribute alone
/// (CodeRabbit round on #489): a second `*:id` under an unrelated
/// prefix (`x:id` bound to a custom namespace) is metadata the model
/// keeps verbatim, and a prefix bound to the relationships namespace
/// IS the selection — the reader (`parse::rid_of`) resolves the
/// selection by the same first-match rule, so parse and write agree by
/// construction. (A flip is only recorded for an entry that HAS an
/// own id — a synthesized one sits past every stored entry's id, so
/// the guard that flips never fires without one; if that ever changed,
/// a rewrite that finds nothing simply does nothing and the page keeps
/// its honest unresolved warning.)
fn set_own_rid(attrs: &mut Attrs, children: &mut [IndexChild], rid: &str) {
    if let Some((_, v)) = attrs
        .iter_mut()
        .find(|(k, _)| k.len() > 2 && k.ends_with(":id"))
    {
        *v = rid.to_string();
        return;
    }
    for c in children.iter_mut() {
        if let IndexChild::Rel(a) = c {
            if let Some((_, v)) = a
                .iter_mut()
                .find(|(k, _)| k.len() > 2 && k.ends_with(":id"))
            {
                *v = rid.to_string();
                return;
            }
        }
    }
}

/// rIds for `own.len()` index entries: the declared one when present,
/// else a fresh one allocated free among `used` — every id the index
/// sidecar's entries already bind plus every id the entries themselves
/// declare — under the [`next_free_rid`] discipline: a checked
/// increment past the numeric max, falling back to the first hole when
/// the space is exhausted (#536: the old `1 + max` over a numeric
/// floor met a sidecar naming `rId4294967295` and overflowed — a
/// debug panic mid-save, a wrapped `rId0` re-walking the stored
/// numbering in release ones). Each synthesis joins the used set, so
/// consecutive own-less entries stay consecutive past the max — the
/// normal regime's output is unchanged. Deterministic — every consumer
/// of a document's index rIds (the index serializer, the rels
/// reconciliation, the fresh-path rels generation) derives them from
/// this one function and therefore agrees.
fn index_rids(own: Vec<Option<String>>, used: &[String]) -> Vec<String> {
    // The numeric max and the membership set are built ONCE per call
    // (calling [`next_free_rid`] per own-less entry re-scanned the id
    // list for every pick — quadratic over a long run, local
    // CodeRabbit round); the discipline is the same. A cursor walks
    // the successor numbers while the space holds; once a sidecar
    // naming `rId4294967295` exhausts it, each allocation takes the
    // first hole (deterministically the smallest free number). Holes
    // are allocated in increasing order and the set only grows, so a
    // hole cursor resumes where the last search left off instead of
    // re-walking the taken prefix from 1 — no two entries ever share
    // an id.
    let mut set: HashSet<String> = own.iter().flatten().chain(used.iter()).cloned().collect();
    let mut n = set
        .iter()
        .filter_map(|id| id.strip_prefix("rId").and_then(|s| s.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    // `None` until the first exhausted pick; reset to `None` when the
    // cursor sat at the last number, which can only mean every id is
    // now taken and the next pick finds no free one (its walk panics
    // at the same bound).
    let mut hole: Option<u32> = None;
    own.into_iter()
        .map(|o| {
            o.unwrap_or_else(|| {
                let id = match n.checked_add(1) {
                    Some(k) => {
                        n = k;
                        format!("rId{k}")
                    }
                    None => {
                        let mut k = hole.unwrap_or(1);
                        let id = loop {
                            let id = format!("rId{k}");
                            if !set.contains(&id) {
                                break id;
                            }
                            k = k
                                .checked_add(1)
                                .expect("a finite id list leaves a free rId");
                        };
                        hole = k.checked_add(1);
                        id
                    }
                };
                set.insert(id.clone());
                id
            })
        })
        .collect()
}

/// The masters index part a save writes: the document's own when
/// parsed, else a synthesized default for a retained package that
/// shipped without one but gained masters by import (#84/CodeRabbit:
/// without this, imported masters silently dropped on save).
pub(crate) fn effective_masters_part(doc: &Document) -> Option<String> {
    if let Some(mp) = &doc.masters_part {
        return Some(mp.clone());
    }
    (!doc.masters.is_empty()).then(|| "visio/masters/masters.xml".to_string())
}

/// Per-master rIds of the masters index (`used` = the ids the source
/// masters rels already bind, so synthesis skips them; empty for fresh
/// documents).
pub(crate) fn master_index_rids(doc: &Document, used: &[String]) -> Vec<String> {
    index_rids(
        doc.masters
            .iter()
            .map(|m| own_rid(&m.attrs, &m.children))
            .collect(),
        used,
    )
}

/// Per-page rIds of the pages index — the page analog of
/// [`master_index_rids`].
pub(crate) fn page_index_rids(doc: &Document, used: &[String]) -> Vec<String> {
    index_rids(
        doc.pages
            .iter()
            .map(|p| own_rid(&p.attrs, &p.children))
            .collect(),
        used,
    )
}

/// Highest numeric rId among a rels part's entries (0 when none) —
/// the synthesis floor for a retained package.
fn rels_rid_floor<'a>(ids: impl Iterator<Item = &'a str>) -> u32 {
    ids.filter_map(|id| id.strip_prefix("rId").and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0)
}

/// The next `rIdN` past every used id, the shared allocator of the
/// rels appends (#488 review): the plain `1 + max` met a sidecar
/// naming `rId4294967295` — `u32::MAX` — and overflowed, a panic in
/// debug builds and a wrapped `rId0` (a duplicate waiting) in release
/// ones. The increment is checked; when the numeric space is
/// exhausted the first HOLE among the used ids is taken — a finite
/// id list always leaves one — so an appended entry never shares an
/// id with a stored one however hostile the sidecar.
fn next_free_rid(used: &[String]) -> String {
    match rels_rid_floor(used.iter().map(String::as_str)).checked_add(1) {
        Some(n) => format!("rId{n}"),
        None => (1u32..)
            .map(|n| format!("rId{n}"))
            .find(|id| !used.contains(id))
            .expect("a finite id list leaves a free rId"),
    }
}

/// The ids every rId of one index is synthesized free of: all of the
/// relationships the OPENER reads on the index part, complete-attr
/// entries included — externals too (#536: their `TargetMode` reserves
/// nothing in the opener's walk, but the written sidecar re-emits the
/// entry under its own `Id`, so synthesizing onto it would emit a
/// duplicate). The index serializer and the rels reconciliation both
/// allocate from this one function, so an entry the model adds is
/// bound under ONE id in both. It is the opener's list and nothing
/// else — an entry the opener does not read reserves nothing, since a
/// rebuild never re-emits it; an entry it does read reserves its id
/// even when a value is empty (`Type=""`), since the rebuild re-emits
/// that entry as stored.
fn index_used_rids(pkg: &crate::opc::Package, index_part: &str) -> Vec<String> {
    pkg.relationships(index_part)
        .iter()
        .map(|(id, _, _, _)| id.clone())
        .collect()
}

// ---------------------------------------------------------------------------
// Part serializers
// ---------------------------------------------------------------------------

fn decl() -> &'static str {
    "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n"
}

/// Standard VSDX namespaces, injected into roots of constructed documents
/// whose attribute lists predate parsing (parsed roots keep their own).
fn with_xmlns(attrs: &Attrs) -> Cow<'_, Attrs> {
    if attrs.iter().any(|(k, _)| k == "xmlns") {
        return Cow::Borrowed(attrs);
    }
    let mut v = vec![
        ("xmlns".to_string(), NS_MAIN.to_string()),
        ("xmlns:r".to_string(), NS_REL.to_string()),
    ];
    v.extend(attrs.iter().cloned());
    Cow::Owned(v)
}

/// Serialize the main document part (`document.xml`).
pub fn document_xml(doc: &Document) -> String {
    let mut out = String::from(decl());
    push_open(
        &mut out,
        "VisioDocument",
        &with_xmlns(&doc.root_attrs),
        false,
    );
    for item in &doc.items {
        match item {
            crate::model::DocItem::StyleSheets => {
                out.push_str("<StyleSheets>");
                for ss in &doc.stylesheets {
                    push_open(&mut out, "StyleSheet", &ss.attrs, false);
                    push_sheet_body(&mut out, &ss.sheet);
                    push_close(&mut out, "StyleSheet");
                }
                push_close(&mut out, "StyleSheets");
            }
            crate::model::DocItem::Colors => {
                out.push_str("<Colors>");
                for (ix, rgb) in &doc.colors {
                    push_open(
                        &mut out,
                        "ColorEntry",
                        &[("IX".into(), ix.to_string()), ("RGB".into(), rgb.clone())],
                        true,
                    );
                }
                push_close(&mut out, "Colors");
            }
            crate::model::DocItem::DocumentSheet => {
                push_open(&mut out, "DocumentSheet", &doc.sheet.attrs, false);
                push_sheet_body(&mut out, &doc.sheet);
                push_close(&mut out, "DocumentSheet");
            }
            crate::model::DocItem::Raw(r) => push_raw_el(&mut out, r),
        }
    }
    push_close(&mut out, "VisioDocument");
    out
}

/// Serialize the pages index part (`pages.xml`) — fresh-path behavior:
/// every page lacking its own `<Rel>`/r:id gets a synthesized binding
/// (the fresh path assigns all pages parts).
pub fn pages_index_xml(doc: &Document) -> String {
    pages_index_xml_with(doc, &page_index_rids(doc, &[]), true, &[])
}

/// [`pages_index_xml`] for a retained package: `used` holds the ids the
/// source pages rels already bind, and pages with no part of their own
/// (stencil pages — index-only entries with no contents part) get no
/// synthesized binding, keeping a pure round-trip byte-stable. `flips`
/// carries the selection moves the pages reconcile chose (#489) —
/// (true ordinal, the id of the entry naming that page's part).
pub(crate) fn pages_index_xml_floored(
    doc: &Document,
    used: &[String],
    flips: &[(usize, String)],
) -> String {
    pages_index_xml_with(doc, &page_index_rids(doc, used), false, flips)
}

fn pages_index_xml_with(
    doc: &Document,
    rids: &[String],
    fresh: bool,
    flips: &[(usize, String)],
) -> String {
    let mut out = String::from(decl());
    push_open(&mut out, "Pages", &with_xmlns(&doc.pages_attrs), false);
    for (i, page) in doc.pages.iter().enumerate() {
        let mut attrs = if page.attrs.is_empty() {
            synth_attrs(&[
                ("ID", Some(page.id.to_string())),
                ("NameU", Some(page.name.clone())),
            ])
        } else {
            page.attrs.clone()
        };
        // A flipped page's own selection is rewritten at serialization
        // (#489): the model stays as parsed, the index names the entry
        // that already targets the page's part. (A flip only ever
        // targets a page WITH an own id — see the reconcile's guards.)
        // The children clone is paid on the flipped page alone.
        let children = match flips.iter().find(|(o, _)| *o == i) {
            Some((_, held)) => {
                let mut owned = page.children.clone();
                set_own_rid(&mut attrs, &mut owned, held);
                std::borrow::Cow::Owned(owned)
            }
            None => std::borrow::Cow::Borrowed(&page.children[..]),
        };
        push_open(&mut out, "Page", &attrs, false);
        push_index_children(&mut out, &children);
        // A page the model built without a `<Rel>` child still needs a
        // binding to its contents part — parse resolves contents
        // strictly through this rId and would otherwise load the page
        // empty. Synthesized ids match the rels part because both
        // derive from [`page_index_rids`]. A retained package keeps
        // part-less stencil pages exactly as parsed.
        if own_rid(&page.attrs, &page.children).is_none() && (fresh || !page.part.is_empty()) {
            push_open(
                &mut out,
                "Rel",
                &[("r:id".to_string(), rids[i].clone())],
                true,
            );
        }
        push_close(&mut out, "Page");
    }
    push_close(&mut out, "Pages");
    out
}

/// Serialize one page's contents part.
pub fn page_xml(page: &Page) -> String {
    let mut out = String::from(decl());
    push_open(
        &mut out,
        "PageContents",
        &with_xmlns(&page.contents_attrs),
        false,
    );
    if !page.shapes.is_empty() {
        push_shapes(&mut out, &page.shapes);
    }
    for raw in &page.contents_raw {
        push_raw_el(&mut out, raw);
    }
    push_close(&mut out, "PageContents");
    out
}

/// Serialize the masters index part (`masters.xml`) — fresh-path
/// behavior: every master lacking its own `<Rel>`/r:id gets a
/// synthesized binding.
pub fn masters_index_xml(doc: &Document) -> String {
    masters_index_xml_with(doc, &master_index_rids(doc, &[]), true, &[])
}

/// [`masters_index_xml`] for a retained package (`used` = the ids the
/// source masters rels already bind; part-less masters get no
/// synthesized binding, keeping a pure round-trip byte-stable).
/// `flips` carries the selection moves the masters reconcile chose
/// (#489) — the masters analog of [`pages_index_xml_floored`].
pub(crate) fn masters_index_xml_floored(
    doc: &Document,
    used: &[String],
    flips: &[(usize, String)],
) -> String {
    masters_index_xml_with(doc, &master_index_rids(doc, used), false, flips)
}

fn masters_index_xml_with(
    doc: &Document,
    rids: &[String],
    fresh: bool,
    flips: &[(usize, String)],
) -> String {
    let mut out = String::from(decl());
    push_open(&mut out, "Masters", &with_xmlns(&doc.masters_attrs), false);
    for (i, m) in doc.masters.iter().enumerate() {
        let mut attrs = if m.attrs.is_empty() {
            synth_attrs(&[("ID", Some(m.id.to_string())), ("NameU", m.name_u.clone())])
        } else {
            m.attrs.clone()
        };
        // A flipped master's own selection is rewritten at
        // serialization, as in the pages loop (#489); the children
        // clone is paid on the flipped master alone.
        let children = match flips.iter().find(|(o, _)| *o == i) {
            Some((_, held)) => {
                let mut owned = m.children.clone();
                set_own_rid(&mut attrs, &mut owned, held);
                std::borrow::Cow::Owned(owned)
            }
            None => std::borrow::Cow::Borrowed(&m.children[..]),
        };
        push_open(&mut out, "Master", &attrs, false);
        push_index_children(&mut out, &children);
        // Same binding requirement as pages: a master without its own
        // `<Rel>` child (in-code built, or imported from a stencil —
        // ImportMaster drops the borrowed stencil rel) gets a
        // synthesized one so its contents part survives save→parse.
        if own_rid(&m.attrs, &m.children).is_none() && (fresh || !m.part.is_empty()) {
            push_open(
                &mut out,
                "Rel",
                &[("r:id".to_string(), rids[i].clone())],
                true,
            );
        }
        push_close(&mut out, "Master");
    }
    push_close(&mut out, "Masters");
    out
}

/// Serialize one master's contents part.
pub fn master_xml(m: &Master) -> String {
    let mut out = String::from(decl());
    push_open(
        &mut out,
        "MasterContents",
        &with_xmlns(&m.contents_attrs),
        false,
    );
    if !m.shapes.is_empty() {
        push_shapes(&mut out, &m.shapes);
    }
    for raw in &m.contents_raw {
        push_raw_el(&mut out, raw);
    }
    let sheet = &m.contents_sheet;
    if !sheet.attrs.is_empty() || !sheet.children.is_empty() {
        push_open(&mut out, "MasterSheet", &sheet.attrs, false);
        push_sheet_body(&mut out, sheet);
        push_close(&mut out, "MasterSheet");
    }
    push_close(&mut out, "MasterContents");
    out
}

/// Serialize the validation part (`validation.xml`, #470). The known
/// children of each container go back in schema order; the unknown ones
/// follow the count each recorded (see [`push_raws_before`]).
pub fn validation_xml(v: &Validation) -> String {
    let mut out = String::from(decl());
    push_open(&mut out, "Validation", &with_xmlns(&v.attrs), false);
    let mut known = 0usize;
    if let Some(properties) = &v.properties {
        push_raws_before(&mut out, &v.raw, known);
        push_validation_properties(&mut out, properties);
        known += 1;
    }
    if let Some(sets) = &v.rule_sets {
        push_raws_before(&mut out, &v.raw, known);
        known += 1;
        push_validation_list(
            &mut out,
            "RuleSets",
            &sets.attrs,
            &sets.raw,
            &sets.rule_sets,
            push_rule_set,
        );
    }
    if let Some(issues) = &v.issues {
        push_raws_before(&mut out, &v.raw, known);
        known += 1;
        push_validation_list(
            &mut out,
            "Issues",
            &issues.attrs,
            &issues.raw,
            &issues.issues,
            push_issue,
        );
    }
    push_trailing_raws(&mut out, &v.raw, known);
    push_close(&mut out, "Validation");
    out
}

/// The unknown children a validation container carried after exactly `n`
/// of its known children (#470): each verbatim child records that count,
/// so a save puts it back where the source had it.
fn push_raws_before(out: &mut String, raw: &[(usize, RawEl)], n: usize) {
    for (after, el) in raw {
        if *after == n {
            push_raw_el(out, el);
        }
    }
}

/// [`push_raws_before`] for the end of the container — every unknown
/// child past its last known one, counted or not: a model that dropped
/// known children keeps them, at the end.
fn push_trailing_raws(out: &mut String, raw: &[(usize, RawEl)], n: usize) {
    for (after, el) in raw {
        if *after >= n {
            push_raw_el(out, el);
        }
    }
}

/// `<RuleSets>`/`<Issues>`: a list element whose known children are all
/// of one kind.
fn push_validation_list<T>(
    out: &mut String,
    tag: &str,
    attrs: &Attrs,
    raw: &[(usize, RawEl)],
    items: &[T],
    push_item: fn(&mut String, &T),
) {
    push_open(out, tag, attrs, false);
    for (n, item) in items.iter().enumerate() {
        push_raws_before(out, raw, n);
        push_item(out, item);
    }
    push_trailing_raws(out, raw, items.len());
    push_close(out, tag);
}

/// An `xsd:boolean` attribute in Visio's own spelling (the shipped parts
/// write `ShowIgnored='0'`).
fn bool_attr(value: bool) -> String {
    if value { "1" } else { "0" }.to_string()
}

fn push_validation_properties(out: &mut String, properties: &ValidationProperties) {
    let attrs = if properties.attrs.is_empty() {
        synth_attrs(&[
            ("LastValidated", properties.last_validated.clone()),
            ("ShowIgnored", properties.show_ignored.map(bool_attr)),
        ])
    } else {
        properties.attrs.clone()
    };
    push_open(out, "ValidationProperties", &attrs, true);
}

fn push_rule_set(out: &mut String, set: &RuleSet) {
    let attrs = if set.attrs.is_empty() {
        synth_attrs(&[
            ("ID", Some(set.id.to_string())),
            ("Name", set.name.clone()),
            ("NameU", set.name_u.clone()),
            ("Description", set.description.clone()),
            ("Enabled", set.enabled.map(bool_attr)),
        ])
    } else {
        set.attrs.clone()
    };
    push_open(out, "RuleSet", &attrs, false);
    let mut known = 0usize;
    if let Some(flags) = &set.flags {
        push_raws_before(out, &set.raw, known);
        known += 1;
        let attrs = if flags.attrs.is_empty() {
            synth_attrs(&[("Hidden", flags.hidden.map(bool_attr))])
        } else {
            flags.attrs.clone()
        };
        push_open(out, "RuleSetFlags", &attrs, true);
    }
    for (n, rule) in set.rules.iter().enumerate() {
        push_raws_before(out, &set.raw, n + known);
        push_rule(out, rule);
    }
    push_trailing_raws(out, &set.raw, set.rules.len() + known);
    push_close(out, "RuleSet");
}

fn push_rule(out: &mut String, rule: &Rule) {
    let attrs = if rule.attrs.is_empty() {
        synth_attrs(&[
            ("ID", Some(rule.id.to_string())),
            ("NameU", rule.name_u.clone()),
            ("Category", rule.category.clone()),
            ("Description", rule.description.clone()),
            ("RuleTarget", rule.rule_target.map(|v| v.to_string())),
            ("Ignored", rule.ignored.map(bool_attr)),
        ])
    } else {
        rule.attrs.clone()
    };
    let bare = rule.rule_filter.is_none() && rule.rule_test.is_none() && rule.raw.is_empty();
    push_open(out, "Rule", &attrs, bare);
    if bare {
        return;
    }
    let mut known = 0usize;
    for (tag, formula) in [
        ("RuleFilter", &rule.rule_filter),
        ("RuleTest", &rule.rule_test),
    ] {
        if let Some(formula) = formula {
            push_raws_before(out, &rule.raw, known);
            known += 1;
            push_formula(out, tag, formula);
        }
    }
    push_trailing_raws(out, &rule.raw, known);
    push_close(out, "Rule");
}

/// A string-content element, `<RuleFilter>` or `<RuleTest>`; an empty
/// one as `<RuleFilter/>`, the shipped spelling. Carriage returns are
/// emitted as `&#13;` so XML line-end normalization does not fold them
/// to LF on a later read.
fn push_formula(out: &mut String, tag: &str, formula: &str) {
    if formula.is_empty() {
        push_open(out, tag, &[], true);
    } else {
        push_open(out, tag, &[], false);
        out.push_str(&esc_text(formula).replace('\r', "&#13;"));
        push_close(out, tag);
    }
}

fn push_issue(out: &mut String, issue: &Issue) {
    let attrs = if issue.attrs.is_empty() {
        synth_attrs(&[
            ("ID", Some(issue.id.to_string())),
            ("Ignored", issue.ignored.map(bool_attr)),
        ])
    } else {
        issue.attrs.clone()
    };
    let bare = issue.target.is_none() && issue.rule_info.is_none() && issue.raw.is_empty();
    push_open(out, "Issue", &attrs, bare);
    if bare {
        return;
    }
    let mut known = 0usize;
    if let Some(target) = &issue.target {
        push_raws_before(out, &issue.raw, known);
        known += 1;
        let target_attrs = if target.attrs.is_empty() {
            synth_attrs(&[
                ("PageID", Some(target.page_id.to_string())),
                ("ShapeID", Some(target.shape_id.to_string())),
            ])
        } else {
            target.attrs.clone()
        };
        push_open(out, "IssueTarget", &target_attrs, true);
    }
    if let Some(info) = &issue.rule_info {
        push_raws_before(out, &issue.raw, known);
        known += 1;
        let info_attrs = if info.attrs.is_empty() {
            synth_attrs(&[
                ("RuleSetID", Some(info.rule_set_id.to_string())),
                ("RuleID", Some(info.rule_id.to_string())),
            ])
        } else {
            info.attrs.clone()
        };
        push_open(out, "RuleInfo", &info_attrs, true);
    }
    push_trailing_raws(out, &issue.raw, known);
    push_close(out, "Issue");
}

// ---------------------------------------------------------------------------
// Data-linking parts (#32 W2.3)
// ---------------------------------------------------------------------------

/// One attribute VALUE in a data part: the five entity escapes plus
/// NUMERIC character references for tab/newline/carriage-return.
/// Unlike [`esc_attr`], literal control whitespace is never written:
/// attribute-value normalization would flatten it to a space at any
/// conformant reader — and dc-data authors cells that carry it as
/// references precisely so the value survives ([`crate::parse`]'s
/// attribute reader keeps a referenced character where it replaces a
/// literal one). The canonical form both spellings decode to is the
/// same either way; the stored bytes keep the value.
fn esc_data_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    out
}

/// [`push_open`] with the data parts' attribute escaping (see
/// [`esc_data_attr`]). Element and attribute NAMES are pushed as
/// stored — they parsed out of XML, prefixes and all, so they are
/// valid where they were.
fn push_data_open(out: &mut String, name: &str, attrs: &[(String, String)], self_close: bool) {
    out.push('<');
    out.push_str(name);
    for (k, v) in attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(&esc_data_attr(v));
        out.push('"');
    }
    out.push_str(if self_close { "/>" } else { ">" });
}

fn push_data_close(out: &mut String, name: &str) {
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

/// [`push_raw_el`] with the data parts' attribute escaping; the inner
/// XML stays verbatim, exactly as read.
fn push_data_raw_el(out: &mut String, raw: &RawEl) {
    if raw.inner.is_empty() {
        push_data_open(out, &raw.name, &raw.attrs, true);
    } else {
        push_data_open(out, &raw.name, &raw.attrs, false);
        out.push_str(&raw.inner);
        push_data_close(out, &raw.name);
    }
}

/// The unknown children of one data container, replayed by a forward
/// cursor ([`push_raws_before`]'s per-child rescan is quadratic on
/// row-sized lists — a 50,000-row cache with interleaved unknowns
/// would rescan the raw list once per row). The counts are
/// non-decreasing by construction (children are recorded in document
/// order and each count is the known-children total at read time), so
/// one pass visits every entry exactly once, equal counts in their
/// recorded order.
struct DataRawCursor<'a> {
    raw: &'a [(usize, RawEl)],
    pos: usize,
}

impl<'a> DataRawCursor<'a> {
    fn new(raw: &'a [(usize, RawEl)]) -> Self {
        Self { raw, pos: 0 }
    }

    /// The unknown children recorded past exactly `n` of the
    /// container's known children — call before emitting known child
    /// `n`.
    fn emit_before(&mut self, out: &mut String, n: usize) {
        while self.pos < self.raw.len() && self.raw[self.pos].0 == n {
            push_data_raw_el(out, &self.raw[self.pos].1);
            self.pos += 1;
        }
    }

    /// Every remaining unknown child — call after the last known one.
    fn emit_trailing(&mut self, out: &mut String, n: usize) {
        while self.pos < self.raw.len() && self.raw[self.pos].0 >= n {
            push_data_raw_el(out, &self.raw[self.pos].1);
            self.pos += 1;
        }
    }
}

/// Serialize the data recordsets container (`visio/data/recordsets.xml`,
/// #32 W2.3): known children replay in schema order, unknown ones where
/// their recorded counts put them — the same contract as
/// [`validation_xml`].
pub fn data_recordsets_xml(data: &DataParts) -> String {
    let mut out = String::from(decl());
    push_data_open(&mut out, "DataRecordSets", &data.attrs, false);
    let mut known = 0usize;
    let mut raws = DataRawCursor::new(&data.raw);
    for recordset in &data.recordsets {
        raws.emit_before(&mut out, known);
        push_data_record_set(&mut out, recordset);
        known += 1;
    }
    raws.emit_trailing(&mut out, known);
    push_data_close(&mut out, "DataRecordSets");
    out
}

fn push_data_record_set(out: &mut String, recordset: &DataRecordSet) {
    let attrs = if recordset.attrs.is_empty() {
        synth_attrs(&[
            ("ID", Some(recordset.id.to_string())),
            (
                "ConnectionID",
                recordset.connection_id.map(|v| v.to_string()),
            ),
            ("TimeRefreshed", recordset.time_refreshed.clone()),
            ("Name", recordset.name.clone()),
            ("NextRowID", recordset.next_row_id.map(|v| v.to_string())),
            ("Checksum", recordset.checksum.clone()),
        ])
    } else {
        recordset.attrs.clone()
    };
    push_data_open(out, "DataRecordSet", &attrs, false);
    let mut known = 0usize;
    let mut raws = DataRawCursor::new(&recordset.raw);
    if let Some(rel) = &recordset.rel {
        raws.emit_before(out, known);
        // The parsed attribute list replays whole — a source that
        // binds the `r` prefix on the element itself, or spells the
        // id with another prefix, keeps its spelling; the bare
        // `r:id` synth is for a Rel built in code.
        let attrs = if rel.attrs.is_empty() {
            synth_attrs(&[("r:id", rel.r_id.clone())])
        } else {
            rel.attrs.clone()
        };
        push_data_open(out, "Rel", &attrs, true);
        known += 1;
    }
    if let Some(columns) = &recordset.columns {
        raws.emit_before(out, known);
        push_data_columns(out, columns);
        known += 1;
    }
    if let Some(key) = &recordset.primary_key {
        raws.emit_before(out, known);
        push_primary_key(out, key);
        known += 1;
    }
    for map in &recordset.row_maps {
        raws.emit_before(out, known);
        push_row_map(out, map);
        known += 1;
    }
    // After the RowMaps — the conflicts reference placed rows. The
    // parser is order-tolerant, so a foreign source spelling them
    // earlier re-serializes here (the round-trip verifier's
    // canonical-form diff flags the move).
    for conflict in &recordset.refresh_conflicts {
        raws.emit_before(out, known);
        push_refresh_conflict(out, conflict);
        known += 1;
    }
    raws.emit_trailing(out, known);
    push_data_close(out, "DataRecordSet");
}

fn push_data_columns(out: &mut String, columns: &DataColumns) {
    let attrs = if columns.attrs.is_empty() {
        synth_attrs(&[("SortColumn", columns.sort_column.clone())])
    } else {
        columns.attrs.clone()
    };
    push_data_open(out, "DataColumns", &attrs, false);
    let mut known = 0usize;
    let mut raws = DataRawCursor::new(&columns.raw);
    for column in &columns.columns {
        raws.emit_before(out, known);
        push_data_column(out, column);
        known += 1;
    }
    raws.emit_trailing(out, known);
    push_data_close(out, "DataColumns");
}

fn push_data_column(out: &mut String, column: &DataColumn) {
    let attrs = if column.attrs.is_empty() {
        synth_attrs(&[
            ("ColumnNameID", Some(column.column_name_id.clone())),
            ("Name", column.name.clone()),
            ("Label", column.label.clone()),
            ("DataType", column.data_type.clone()),
        ])
    } else {
        column.attrs.clone()
    };
    push_data_open(out, "DataColumn", &attrs, true);
}

fn push_primary_key(out: &mut String, key: &PrimaryKey) {
    let attrs = if key.attrs.is_empty() {
        synth_attrs(&[("ColumnNameID", key.column_name_id.clone())])
    } else {
        key.attrs.clone()
    };
    push_data_open(out, "PrimaryKey", &attrs, false);
    let mut known = 0usize;
    let mut raws = DataRawCursor::new(&key.raw);
    for value in &key.row_values {
        raws.emit_before(out, known);
        push_row_key_value(out, value);
        known += 1;
    }
    raws.emit_trailing(out, known);
    push_data_close(out, "PrimaryKey");
}

fn push_row_key_value(out: &mut String, value: &RowKeyValue) {
    let attrs = if value.attrs.is_empty() {
        synth_attrs(&[
            ("RowID", Some(value.row_id.to_string())),
            ("Value", Some(value.value.clone())),
        ])
    } else {
        value.attrs.clone()
    };
    push_data_open(out, "RowKeyValue", &attrs, true);
}

fn push_row_map(out: &mut String, map: &RowMap) {
    let attrs = if map.attrs.is_empty() {
        synth_attrs(&[
            ("RowID", Some(map.row_id.to_string())),
            ("PageID", Some(map.page_id.to_string())),
            ("ShapeID", Some(map.shape_id.to_string())),
        ])
    } else {
        map.attrs.clone()
    };
    push_data_open(out, "RowMap", &attrs, true);
}

fn push_refresh_conflict(out: &mut String, conflict: &RefreshConflict) {
    let attrs = if conflict.attrs.is_empty() {
        synth_attrs(&[
            ("RowID", Some(conflict.row_id.to_string())),
            ("PageID", Some(conflict.page_id.to_string())),
            ("ShapeID", Some(conflict.shape_id.to_string())),
        ])
    } else {
        conflict.attrs.clone()
    };
    push_data_open(out, "RefreshConflict", &attrs, true);
}

/// Serialize one ADO snapshot cache (`visio/data/recordset1.xml`). No
/// XML declaration — the witness opens with its `<xml>` root directly,
/// and dc-data's authoring writes none; a declaration here would be a
/// spelling Visio has never been witnessed to accept on this part.
pub fn ado_cache_xml(cache: &AdoCache) -> String {
    let mut out = String::new();
    push_data_open(&mut out, "xml", &cache.attrs, false);
    let mut root_raws = DataRawCursor::new(&cache.raw);
    let mut schema_raws = DataRawCursor::new(&cache.schema_raw);
    // Root child 0: the schema block.
    root_raws.emit_before(&mut out, 0);
    push_data_open(&mut out, "s:Schema", &cache.schema_attrs, false);
    schema_raws.emit_before(&mut out, 0);
    push_data_open(&mut out, "s:ElementType", &cache.element_type_attrs, false);
    let mut known = 0usize;
    let mut raws = DataRawCursor::new(&cache.element_type_raw);
    for attribute_type in &cache.attribute_types {
        raws.emit_before(&mut out, known);
        push_cache_attribute_type(&mut out, attribute_type);
        known += 1;
    }
    if let Some(extends) = &cache.extends {
        raws.emit_before(&mut out, known);
        push_data_open(&mut out, "s:extends", extends, true);
        known += 1;
    }
    raws.emit_trailing(&mut out, known);
    push_data_close(&mut out, "s:ElementType");
    schema_raws.emit_trailing(&mut out, 1);
    push_data_close(&mut out, "s:Schema");
    // Root child 1: the data block.
    root_raws.emit_before(&mut out, 1);
    push_data_open(&mut out, "rs:data", &cache.data_attrs, false);
    let mut known = 0usize;
    let mut raws = DataRawCursor::new(&cache.data_raw);
    for row in &cache.rows {
        raws.emit_before(&mut out, known);
        push_cache_row(&mut out, row);
        known += 1;
    }
    raws.emit_trailing(&mut out, known);
    push_data_close(&mut out, "rs:data");
    root_raws.emit_trailing(&mut out, 2);
    push_data_close(&mut out, "xml");
    out
}

fn push_cache_attribute_type(out: &mut String, attribute_type: &CacheAttributeType) {
    push_data_open(out, "s:AttributeType", &attribute_type.attrs, false);
    // The unknown children replay on both sides of the datatype, by
    // the count each recorded (0 before it, 1 after).
    let mut raws = DataRawCursor::new(&attribute_type.raw);
    raws.emit_before(out, 0);
    if let Some(datatype) = &attribute_type.datatype {
        push_data_open(out, "s:datatype", datatype, true);
    }
    raws.emit_trailing(out, 1);
    push_data_close(out, "s:AttributeType");
}

fn push_cache_row(out: &mut String, row: &CacheRow) {
    push_data_open(out, "z:row", &row.attrs, true);
}

// ---------------------------------------------------------------------------
// Package assembly
// ---------------------------------------------------------------------------

/// The part names this document models (and therefore re-serializes).
/// Pages/masters without a part (stencil pages) are absent, and so is a
/// validation the source package did not carry: the fresh path writes
/// none (#470).
pub fn modeled_parts(doc: &Document) -> Vec<String> {
    let mut v = vec![doc.doc_part.clone(), doc.pages_part.clone()];
    for p in &doc.pages {
        if !p.part.is_empty() {
            v.push(p.part.clone());
        }
    }
    if let Some(mp) = effective_masters_part(doc) {
        v.push(mp);
    }
    for m in &doc.masters {
        if !m.part.is_empty() {
            v.push(m.part.clone());
        }
    }
    if let (Some(validation), Some(pkg)) = (&doc.validation, &doc.package) {
        if !validation.part.is_empty() && pkg.part(&validation.part).is_some() {
            v.push(validation.part.clone());
        }
    }
    // The data-linking parts (#32 W2.3): the container and every cache
    // the model holds AND the package carries (an unparsed cache rides
    // verbatim). A document built in code carries none — the fresh
    // path writes data parts only through `authored_data` (W2.2).
    if let (Some(data), Some(pkg)) = (&doc.data_parts, &doc.package) {
        if !data.part.is_empty() && pkg.part(&data.part).is_some() {
            v.push(data.part.clone());
        }
        for cache in &data.caches {
            if !cache.part.is_empty() && pkg.part(&cache.part).is_some() {
                v.push(cache.part.clone());
            }
        }
    }
    v
}

/// A view of `doc` in which no page — and no master — claims a part
/// name an entry ANCHORED to that name already holds.
///
/// Names compare ASCII-case-insensitively: a page stored as
/// `PAGE1.XML` holds the name a later `page1.xml` claims. Both then
/// resolve to the one stored part, and the save took the second for
/// a rewrite of the first — it grew no relationship of its own, and
/// its bytes replaced the stored page's.
///
/// An entry is ANCHORED to a name when the package stores its part
/// under that very spelling or a stored relationship targets it. Two
/// pages anchored to one name are the package's own arrangement — two
/// relationships to one part — and both keep it. An entry that only
/// CLAIMS a name (nothing stores or targets it there) is written
/// under the next free `{stem}{N}.xml` instead and grows a
/// relationship of its own in the reconcile; among unanchored
/// claimants of one name the first in model order keeps it.
///
/// Borrowed — nothing is copied — unless a name is claimed twice.
fn with_distinct_part_names(doc: &Document) -> Cow<'_, Document> {
    let page_parts: Vec<String> = doc.pages.iter().map(|p| p.part.clone()).collect();
    let master_parts: Vec<String> = doc.masters.iter().map(|m| m.part.clone()).collect();
    if ![&page_parts, &master_parts]
        .iter()
        .any(|parts| claimed_twice(parts))
    {
        return Cow::Borrowed(doc);
    }
    let stored: Vec<&str> = doc
        .package
        .as_ref()
        .map(|p| p.part_names())
        .unwrap_or_default();
    // Every name a fresh one must step past: each stored part, and
    // each part the model names — a claimant's own included.
    let mut taken: std::collections::BTreeSet<String> = stored
        .iter()
        .map(|n| n.to_ascii_lowercase())
        .chain(
            page_parts
                .iter()
                .chain(&master_parts)
                .map(|p| p.to_ascii_lowercase()),
        )
        .collect();
    let masters_targets = effective_masters_part(doc)
        .map(|mp| internal_rel_targets(doc.package.as_ref(), &mp))
        .unwrap_or_default();
    let page_settled = settled_parts(
        &page_parts,
        &anchors(
            &page_parts,
            &stored,
            &internal_rel_targets(doc.package.as_ref(), &doc.pages_part),
        ),
        "visio/pages/",
        "page",
        &mut taken,
    );
    let master_settled = settled_parts(
        &master_parts,
        &anchors(&master_parts, &stored, &masters_targets),
        "visio/masters/",
        "master",
        &mut taken,
    );
    let mut out = doc.clone();
    for (page, part) in out.pages.iter_mut().zip(page_settled) {
        page.part = part;
    }
    for (master, part) in out.masters.iter_mut().zip(master_settled) {
        master.part = part;
    }
    Cow::Owned(out)
}

/// Whether two of these names compare equal under OPC equivalence.
fn claimed_twice(parts: &[String]) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    parts
        .iter()
        .filter(|p| !p.is_empty())
        .any(|p| !seen.insert(p.to_ascii_lowercase()))
}

/// The targets of the INTERNAL relationships stored for `index_part`,
/// resolved as the opener resolves them.
fn internal_rel_targets(pkg: Option<&crate::opc::Package>, index_part: &str) -> Vec<String> {
    pkg.map(|p| {
        p.relationships(index_part)
            .into_iter()
            .filter(|(_, _, _, external)| !external)
            .map(|(_, _, target, _)| target)
            .collect()
    })
    .unwrap_or_default()
}

/// Which of these parts a folded name is anchored to: spelled exactly
/// as the package stores it, or as a stored relationship targets it.
fn anchors(parts: &[String], stored: &[&str], rel_targets: &[String]) -> Vec<bool> {
    parts
        .iter()
        .map(|p| stored.contains(&p.as_str()) || rel_targets.iter().any(|t| t == p))
        .collect()
}

/// The part each entry is written under: its own, unless the entry
/// only CLAIMS a name — it is not anchored there, and the name is
/// already another's: anchored elsewhere, or an earlier claimant's.
/// Such an entry takes the next free `{dir}{stem}{N}.xml`, recorded
/// in `taken`.
fn settled_parts(
    parts: &[String],
    anchored: &[bool],
    dir: &str,
    stem: &str,
    taken: &mut std::collections::BTreeSet<String>,
) -> Vec<String> {
    let mut first_claimant: BTreeMap<String, usize> = BTreeMap::new();
    let mut anchored_names = std::collections::BTreeSet::new();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        first_claimant.entry(part.to_ascii_lowercase()).or_insert(i);
        if anchored[i] {
            anchored_names.insert(part.to_ascii_lowercase());
        }
    }
    let mut out = parts.to_vec();
    for (i, part) in parts.iter().enumerate() {
        let name = part.to_ascii_lowercase();
        if part.is_empty()
            || anchored[i]
            || (first_claimant[&name] == i && !anchored_names.contains(&name))
        {
            continue;
        }
        let mut n = 1;
        while !taken.insert(format!("{dir}{stem}{n}.xml").to_ascii_lowercase()) {
            n += 1;
        }
        out[i] = format!("{dir}{stem}{n}.xml");
    }
    out
}

/// Build the full part map for writing.
///
/// With a retained source package, unmodeled parts are copied verbatim and
/// modeled parts re-serialized. Without one, a complete package (content
/// types + rels + parts) is generated from the model.
pub fn build_parts(doc: &Document) -> Result<BTreeMap<String, Vec<u8>>> {
    let settled = with_distinct_part_names(doc);
    let doc: &Document = &settled;
    let mut parts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    if let Some(pkg) = &doc.package {
        let snapshot: Vec<String> = pkg.part_names().into_iter().map(str::to_owned).collect();
        for name in &snapshot {
            let bytes = pkg.part(name).map(<[u8]>::to_vec).unwrap_or_default();
            parts.insert(name.to_string(), bytes);
        }
        // Editing (M4) may have added or removed pages or masters
        // relative to the source package: materialize new parts, drop
        // removed ones, and keep the index rels and [Content_Types].xml
        // in sync — BEFORE any index part is serialized, so a selection
        // the reconcile FLIPS (#489) is the one the serializer writes.
        // Pure round-trips (no page-set change) leave all three
        // untouched. Each reconcile returns the flips it chose: the
        // (ordinal, id) pairs of moved entries whose own selection
        // moves to the id of the entry already naming their part.
        let page_flips = reconcile_page_parts(&mut parts, doc, pkg)?;
        let master_flips = reconcile_master_parts(&mut parts, doc, pkg)?;
        parts.insert(doc.doc_part.clone(), document_xml(doc).into_bytes());
        parts.insert(
            doc.pages_part.clone(),
            pages_index_xml_floored(doc, &index_used_rids(pkg, &doc.pages_part), &page_flips)
                .into_bytes(),
        );
        for p in &doc.pages {
            if !p.part.is_empty() && pkg.part(&p.part).is_some() {
                parts.insert(p.part.clone(), page_xml(p).into_bytes());
            }
        }
        if let Some(mp) = effective_masters_part(doc) {
            parts.insert(
                mp.clone(),
                masters_index_xml_floored(doc, &index_used_rids(pkg, &mp), &master_flips)
                    .into_bytes(),
            );
            // A synthesized index (the package shipped without a masters
            // part) also needs its document relationship — the fresh
            // path's generate_rels writes one; the retained path copies
            // the source rels verbatim, so append it here.
            if doc.masters_part.is_none() {
                let doc_rels = rels_part_of(&doc.doc_part);
                // The stored sidecar may spell its name differently
                // than the derived one (round 8): read under OPC
                // equivalence or the append rebuilds from NOTHING and
                // drops the pages relationship.
                let stored = get_folded(&parts, &doc_rels);
                let mut entries = match stored {
                    Some(bytes) => parse_rels(bytes),
                    None => Vec::new(),
                };
                // An INTERNAL relationship alone links the index
                // (#488): a sidecar whose only masters entry is
                // external stands in for no link — the opener
                // ignores it, so the synthesized index would open
                // unbound.
                let have_masters = entries
                    .iter()
                    .any(|e| !e.external && e.type_ == rel_type("masters"));
                if !have_masters {
                    // Past EVERY stored entry, an incomplete one too: the
                    // splice keeps them all under their own ids.
                    let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
                    let entry = RelEntry {
                        id: next_free_rid(&ids),
                        type_: rel_type("masters"),
                        target: relative_target(&dir_of(&doc.doc_part), &mp),
                        external: false,
                        read: true,
                    };
                    // SURGICAL first (round 9): splice the entry into
                    // the stored bytes so comments, prefix spellings,
                    // and unknown attributes survive; rebuild only
                    // when the sidecar has no closing tag to splice
                    // in front of.
                    let new_bytes = stored
                        .and_then(|bytes| append_rel_surgically(bytes, &entry))
                        .unwrap_or_else(|| {
                            entries.push(entry);
                            build_rels(&entries)
                        });
                    insert_claiming(&mut parts, &doc_rels, new_bytes);
                }
            }
        }
        for m in &doc.masters {
            if !m.part.is_empty() && pkg.part(&m.part).is_some() {
                parts.insert(m.part.clone(), master_xml(m).into_bytes());
            }
        }
        // The validation part (#470), like the masters loop above: only
        // the part the source package carried is re-serialized, and a
        // document without one stays without one.
        if let Some(validation) = &doc.validation {
            if !validation.part.is_empty() && pkg.part(&validation.part).is_some() {
                parts.insert(
                    validation.part.clone(),
                    validation_xml(validation).into_bytes(),
                );
            }
        }
        // The data-linking parts (#32 W2.3): the container and every
        // cache that parsed, re-serialized from the model — the
        // canonical-XML equality the round-trip verifier upgrades to
        // for them. A cache that did not parse stays the verbatim copy
        // the package loop made (and out of `modeled_parts`).
        if let Some(data) = &doc.data_parts {
            if !data.part.is_empty() && pkg.part(&data.part).is_some() {
                parts.insert(data.part.clone(), data_recordsets_xml(data).into_bytes());
            }
            for cache in &data.caches {
                if !cache.part.is_empty() && pkg.part(&cache.part).is_some() {
                    parts.insert(cache.part.clone(), ado_cache_xml(cache).into_bytes());
                }
            }
        }
        // Media rides the same tail as before (the page/master
        // reconciles ran at the top of this block, ahead of every
        // index-part serialization — #489).
        reconcile_media(&mut parts, doc, pkg);
        embed_authored_data(&mut parts, &doc.doc_part, doc.authored_data.as_ref())?;
        ensure_visio_parts(
            &mut parts,
            &doc.doc_part,
            &doc.pages_part,
            !doc.pages.is_empty(),
        );
        // Case-variant twins (round 8 on #361): the copy above kept
        // the archive's own spellings while the passes above write
        // under names derived from the model — a sidecar stored as
        // `_RELS/PAGES.xml.RELS` would survive beside the rewritten
        // derived spelling, and the saved package would carry two
        // entries its own validator folds to one part. Every key
        // WRITTEN past the copy claims its stored twin's slot: the
        // fresh bytes move into the archive's spelling.
        let copied: std::collections::HashSet<String> = snapshot.clone().into_iter().collect();
        for key in parts.keys().cloned().collect::<Vec<_>>() {
            if copied.contains(&key) {
                continue; // a verbatim copy (or an in-place rewrite) keeps its slot
            }
            if let Some(twin) = copied
                .iter()
                .find(|c| c.as_str() != key.as_str() && c.eq_ignore_ascii_case(&key))
            {
                // Only claim a twin that is still present — a pass
                // above may have dropped it deliberately.
                if parts.contains_key(twin) {
                    if let Some(bytes) = parts.remove(&key) {
                        parts.insert(twin.clone(), bytes);
                    }
                }
            }
        }
        // The kind rides the retained manifest too (see
        // reconcile_main_kind): the copy above carries the SOURCE
        // package's declaration, which a kind change must override —
        // LAST, past the twin-claim loop, so the manifest it edits is
        // under the archive's own spelling (CodeRabbit round).
        reconcile_main_kind(
            &mut parts,
            &doc.doc_part,
            doc.main_content_type.as_deref(),
            pkg.part("[Content_Types].xml"),
        )?;
        let modeled = modeled_xml_parts(doc);
        for (name, data) in &parts {
            check_part_writable(name, &modeled, data)?;
        }
        return Ok(parts);
    }

    // Fresh document: standard part layout.
    let doc_part = if doc.doc_part.is_empty() {
        "visio/document.xml".to_string()
    } else {
        doc.doc_part.clone()
    };
    let pages_part = if doc.pages_part.is_empty() {
        "visio/pages/pages.xml".to_string()
    } else {
        doc.pages_part.clone()
    };
    parts.insert(doc_part.clone(), document_xml(doc).into_bytes());
    parts.insert(pages_part.clone(), pages_index_xml(doc).into_bytes());
    // The rIds the pages index was just serialized with — the rels part
    // must record exactly these (both derive from [`page_index_rids`]).
    let page_rids = page_index_rids(doc, &[]);

    // Assign part names to pages/masters that lack one (1-based, in order).
    let mut page_parts: Vec<(String, String)> = Vec::new(); // (part, rId)
    for (i, p) in doc.pages.iter().enumerate() {
        let part = if p.part.is_empty() {
            format!("visio/pages/page{}.xml", i + 1)
        } else {
            p.part.clone()
        };
        let rid = own_rid(&p.attrs, &p.children).unwrap_or_else(|| page_rids[i].clone());
        parts.insert(part.clone(), page_xml(p).into_bytes());
        page_parts.push((part, rid));
    }

    let mut master_parts: Vec<(String, String)> = Vec::new();
    let masters_part_default = "visio/masters/masters.xml".to_string();
    if !doc.masters.is_empty() {
        let masters_part = doc
            .masters_part
            .clone()
            .unwrap_or_else(|| masters_part_default.clone());
        parts.insert(masters_part.clone(), masters_index_xml(doc).into_bytes());
        // Same agreement requirement as the pages rels above.
        let master_rids = master_index_rids(doc, &[]);
        for (i, m) in doc.masters.iter().enumerate() {
            let part = if m.part.is_empty() {
                format!("visio/masters/master{}.xml", m.id)
            } else {
                m.part.clone()
            };
            let rid = own_rid(&m.attrs, &m.children).unwrap_or_else(|| master_rids[i].clone());
            parts.insert(part.clone(), master_xml(m).into_bytes());
            master_parts.push((part, rid));
        }
        generate_rels(
            &mut parts,
            &doc_part,
            vec![
                ("pages", pages_part.clone()),
                ("masters", masters_part.clone()),
            ],
        );
        generate_index_rels(&mut parts, &masters_part, &master_parts, "master");
    } else {
        generate_rels(&mut parts, &doc_part, vec![("pages", pages_part.clone())]);
    }

    generate_index_rels(&mut parts, &pages_part, &page_parts, "page");

    parts.insert(
        "[Content_Types].xml".to_string(),
        content_types_xml(&parts, &doc_part, &pages_part, doc).into_bytes(),
    );
    embed_authored_data(&mut parts, &doc_part, doc.authored_data.as_ref())?;
    ensure_visio_parts(&mut parts, &doc_part, &pages_part, !doc.pages.is_empty());
    let modeled = modeled_xml_parts(doc);
    for (name, data) in &parts {
        check_part_writable(name, &modeled, data)?;
    }
    Ok(parts)
}

fn rel_type(kind: &str) -> String {
    format!("{VISIO_REL}/{kind}")
}

/// `_rels/.rels` plus the document part's rels.
fn generate_rels(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc_part: &str,
    targets: Vec<(&str, String)>,
) {
    let mut root_rels = String::from(decl());
    root_rels.push_str(&format!("<Relationships xmlns=\"{REL_NS}\">"));
    root_rels.push_str(&format!(
        "<Relationship Id=\"rId1\" Type=\"{}\" Target=\"{}\"/>",
        rel_type("document"),
        relative_target("", doc_part)
    ));
    root_rels.push_str("</Relationships>");
    parts.insert("_rels/.rels".to_string(), root_rels.into_bytes());

    let mut doc_rels = String::from(decl());
    doc_rels.push_str(&format!("<Relationships xmlns=\"{REL_NS}\">"));
    for (i, (kind, target)) in targets.iter().enumerate() {
        doc_rels.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"{}\" Target=\"{}\"/>",
            i + 1,
            rel_type(kind),
            relative_target(&dir_of(doc_part), target)
        ));
    }
    doc_rels.push_str("</Relationships>");
    parts.insert(rels_part_of(doc_part), doc_rels.into_bytes());
}

/// Rels of a pages/masters index part: one `<Relationship>` per (part, rId)
/// declared by the index entries' `<Rel>` children (falling back to
/// sequential rIds).
fn generate_index_rels(
    parts: &mut BTreeMap<String, Vec<u8>>,
    index_part: &str,
    entries: &[(String, String)],
    kind: &str,
) {
    let mut rels = String::from(decl());
    rels.push_str(&format!("<Relationships xmlns=\"{REL_NS}\">"));
    for (target, rid) in entries {
        rels.push_str(&format!(
            "<Relationship Id=\"{rid}\" Type=\"{}\" Target=\"{}\"/>",
            rel_type(kind),
            relative_target(&dir_of(index_part), target)
        ));
    }
    rels.push_str("</Relationships>");
    parts.insert(rels_part_of(index_part), rels.into_bytes());
}

fn content_types_xml(
    parts: &BTreeMap<String, Vec<u8>>,
    doc_part: &str,
    pages_part: &str,
    doc: &Document,
) -> String {
    let masters_part = doc.masters_part.clone();
    let mut page_set = std::collections::HashSet::new();
    page_set.insert(pages_part.to_string());
    for p in &doc.pages {
        if !p.part.is_empty() {
            page_set.insert(p.part.clone());
        }
    }
    let mut out = String::from(decl());
    out.push_str("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    if parts.keys().any(|n| n.ends_with(".rels")) {
        out.push_str(&format!(
            "<Default Extension=\"rels\" ContentType=\"{CT_RELS}\"/>"
        ));
    }
    out.push_str(&format!(
        "<Default Extension=\"xml\" ContentType=\"{CT_XML}\"/>"
    ));
    fn override_part(part: &str, ct: &str, out: &mut String) {
        out.push_str(&format!(
            "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
            part, ct
        ));
    }
    // The package KIND: a parsed document preserves the main part's
    // source content type (template/drawing/stencil — #111 review: a
    // round-tripped `.vstx` must stay a template); a document built
    // in code carries none and the heuristic decides — masters but no
    // pages is a stencil (the synthetic built-in catalog, #87), else
    // a drawing.
    let doc_ct = doc.main_content_type.as_deref().unwrap_or(
        if !doc.masters.is_empty() && doc.pages.is_empty() {
            crate::opc::CT_STENCIL_MAIN
        } else {
            crate::opc::CT_DRAWING_MAIN
        },
    );
    override_part(doc_part, doc_ct, &mut out);
    for part in &page_set {
        // The pages INDEX is `pages+xml`; each page part is `page+xml`
        // (#345: Visio drops a page declared with the index type).
        let ct = if part == pages_part {
            CT_PAGES
        } else {
            CT_PAGE
        };
        override_part(part, ct, &mut out);
    }
    if let Some(mp) = &masters_part {
        override_part(mp, "application/vnd.ms-visio.masters+xml", &mut out);
    }
    for m in &doc.masters {
        if !m.part.is_empty() {
            override_part(&m.part, "application/vnd.ms-visio.master+xml", &mut out);
        }
    }
    out.push_str("</Types>");
    out
}

fn dir_of(part: &str) -> String {
    match part.rfind('/') {
        Some(i) => part[..i].to_string(),
        None => String::new(),
    }
}

fn rels_part_of(part: &str) -> String {
    let dir = dir_of(part);
    let file = &part[dir.len() + if dir.is_empty() { 0 } else { 1 }..];
    if dir.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{dir}/_rels/{file}.rels")
    }
}

/// `parts.get` under OPC part-name equivalence (round 8 on #361):
/// a pass rebuilding a rels part by its DERIVED name must read the
/// archive's own spelling when the two differ only by case — an
/// exact-key miss reads as "no sidecar" and the rebuild starts from
/// an empty entry list, silently discarding every relationship the
/// stored part carried.
fn get_folded<'a>(
    parts: &'a std::collections::BTreeMap<String, Vec<u8>>,
    key: &str,
) -> Option<&'a Vec<u8>> {
    if let Some(bytes) = parts.get(key) {
        return Some(bytes);
    }
    parts
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
}

/// Relative path from a part's directory to another part (rels Target form).
fn relative_target(base_dir: &str, target: &str) -> String {
    let base: Vec<&str> = if base_dir.is_empty() {
        Vec::new()
    } else {
        base_dir.split('/').collect()
    };
    let tgt: Vec<&str> = target.split('/').collect();
    let mut i = 0usize;
    while i < base.len() && i + 1 < tgt.len() && base[i] == tgt[i] {
        i += 1;
    }
    let ups = base.len() - i;
    format!("{}{}", "../".repeat(ups), tgt[i..].join("/"))
}

/// Write the document to `path` as an OPC zip package.
pub fn save(doc: &Document, path: &Path) -> Result<()> {
    let parts = build_parts(doc)?;
    let file =
        std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?;
    write_parts(&parts, file)
}

/// Serialize into any seekable writer (used by the atomic save path:
/// the writer is craft-atomic's staged file).
pub fn save_with<W: std::io::Write + std::io::Seek>(doc: &Document, w: W) -> Result<()> {
    let parts = build_parts(doc)?;
    write_parts(&parts, w)
}

/// The save-path backstop (#616): refuse an XML part that still
/// carries a character XML 1.0 cannot encode — the C0 controls other
/// than tab/LF/CR and the noncharacters U+FFFE/U+FFFF. Every
/// conforming processor rejects such a part outright (the writer
/// cannot escape them and no character reference can spell them), so
/// the save refuses instead of writing a file the ecosystem cannot
/// open. The command-layer doors refuse user text before it reaches
/// the model; this catches anything that slips past one.
///
/// The scan judges CHARACTERS, not bytes, and runs on the decoded
/// text: a BOM-prefixed UTF-16 part (XML 1.0's other legal encoding;
/// unmodeled parts like `customXml/item1.xml` round-trip verbatim)
/// carries an ordinary 0x00 byte in every second position, which is
/// markup, not a forbidden control. Extension matching is
/// case-insensitive — the writer preserves a source part's own
/// spelling (`page1.XML` rounds through unchanged). Media and font
/// entries are binary and may legitimately carry any byte.
fn check_part_writable(name: &str, modeled: &[&str], data: &[u8]) -> Result<()> {
    // XML parts: by extension (case-insensitive — the writer preserves
    // a source part's own spelling, `page1.XML` rounds through
    // unchanged) OR by modeled role, matched without ASCII case
    // either (the retained path moves rewritten bytes into the
    // STORED entry's spelling, which need not share the model's
    // case). Media and font entries are binary and may legitimately
    // carry any byte.
    let lower = name.to_ascii_lowercase();
    let modeled_role = modeled.iter().any(|m| m.eq_ignore_ascii_case(name));
    if !lower.ends_with(".xml") && !lower.ends_with(".rels") && !modeled_role {
        return Ok(());
    }
    // XML requires the BOM for UTF-16, so FF FE / FE FF opens the part;
    // anything else is UTF-8 (lossy — an invalid sequence is not ours
    // to judge beyond what decodes).
    let utf16 = data.len() >= 2
        && ((data[0], data[1]) == (0xFF, 0xFE) || (data[0], data[1]) == (0xFE, 0xFF));
    let decoded: String;
    let text: &str = if utf16 {
        let big_endian = data[0] == 0xFE;
        let units: Vec<u16> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if big_endian {
                    u16::from_be_bytes(*c)
                } else {
                    u16::from_le_bytes(*c)
                }
            })
            .collect();
        decoded = String::from_utf16_lossy(&units);
        &decoded
    } else {
        decoded = String::from_utf8_lossy(data).into_owned();
        &decoded
    };
    if let Some(bad) = first_xml_illegal_char(text) {
        anyhow::bail!(
            "part {name} carries the character U+{:04X} — XML 1.0 \
             cannot carry it in any position; the save was refused",
            bad as u32
        );
    }
    if let Some(bad) = first_forbidden_active_char_ref(text) {
        anyhow::bail!(
            "part {name} carries the character reference {bad} — XML 1.0 \
             cannot carry it in any position; the save was refused"
        );
    }
    Ok(())
}

/// The model-given names of the parts build_parts SERIALIZES as XML —
/// a page or master lands at whatever name its model carries, so the
/// scan follows the role, not just the `.xml` spelling. The
/// retained-package path's other serialized roles ride along: the
/// validation part, the data-recordsets container and its ADO caches.
fn modeled_xml_parts(doc: &Document) -> Vec<&str> {
    let mut v = vec![doc.doc_part.as_str(), doc.pages_part.as_str()];
    v.extend(doc.pages.iter().map(|p| p.part.as_str()));
    v.extend(doc.masters.iter().map(|m| m.part.as_str()));
    if let Some(mp) = &doc.masters_part {
        v.push(mp.as_str());
    }
    if let Some(validation) = &doc.validation {
        if !validation.part.is_empty() {
            v.push(validation.part.as_str());
        }
    }
    if let Some(data) = &doc.data_parts {
        if !data.part.is_empty() {
            v.push(data.part.as_str());
        }
        v.extend(
            data.caches
                .iter()
                .filter(|c| !c.part.is_empty())
                .map(|c| c.part.as_str()),
        );
    }
    v
}

/// The code point of the first ACTIVE numeric character reference an
/// XML 1.0 document cannot carry (`&#1;`, `&#xFFFF;`, …) — every byte
/// of the spelling is a legal character, but a conforming processor
/// resolving the reference hits an ill-formed character (#616 review
/// on PR #646: a lenient parser accepts such a file on open, and
/// `text_raw`/raw content round-trip verbatim). Character data only:
/// inside a comment, CDATA section or processing instruction a
/// `&#…;` spelling is literal text, not a reference — skipping those
/// regions keeps a legal file carrying the literals saveable.
/// Named/unknown entities are not our class (a processor resolves
/// them or errors as undefined entities — a different conformance
/// failure than an unspellable character). The returned fragment
/// names the offending value (`U+0001`, `U+D800`, `U+110000`, the
/// literal digits past `u128`), for the refusal message.
fn first_forbidden_active_char_ref(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' if text[i..].starts_with("<!--") => {
                i = text[i + 4..]
                    .find("-->")
                    .map_or(text.len(), |p| i + 4 + p + 3);
            }
            b'<' if text[i..].starts_with("<![CDATA[") => {
                i = text[i + 9..]
                    .find("]]>")
                    .map_or(text.len(), |p| i + 9 + p + 3);
            }
            b'<' if text[i..].starts_with("<?") => {
                i = text[i + 2..]
                    .find("?>")
                    .map_or(text.len(), |p| i + 2 + p + 2);
            }
            b'&' if text[i..].starts_with("&#") => {
                let rest = &text[i + 2..];
                let Some(end) = rest.find(';') else {
                    // No semicolon ahead: no COMPLETE numeric
                    // reference exists in the remaining text — stop
                    // scanning instead of re-searching the same
                    // suffix per unterminated spelling.
                    break;
                };
                let digits = &rest[..end];
                let (hex, body) = match digits.strip_prefix(['x', 'X']) {
                    Some(b) => (true, b),
                    None => (false, digits),
                };
                let trimmed = body.trim_start_matches('0');
                // The legal range tops out at U+10FFFF — six hex or
                // seven decimal digits. Longer spellings are out of
                // range by construction, however they'd parse.
                let max_digits = if hex { 6 } else { 7 };
                let value = if trimmed.chars().count() <= max_digits {
                    if hex {
                        u128::from_str_radix(trimmed, 16).ok()
                    } else {
                        trimmed.parse::<u128>().ok()
                    }
                } else {
                    None
                };
                let legal = match value {
                    Some(v) if v <= 0x10FFFF => {
                        char::from_u32(v as u32).is_some_and(|c| !xml_illegal_char(c))
                    }
                    _ => false,
                };
                if !legal {
                    return Some(match value {
                        Some(v) => format!("U+{v:04X}"),
                        None => format!("U+{}{}", if hex { "0x" } else { "" }, trimmed),
                    });
                }
                i += 2 + end + 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn write_parts<W: std::io::Write + std::io::Seek>(
    parts: &std::collections::BTreeMap<String, Vec<u8>>,
    w: W,
) -> Result<()> {
    let mut w = zip::ZipWriter::new(w);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts {
        w.start_file(name.as_str(), opts)
            .with_context(|| format!("starting zip entry {name}"))?;
        w.write_all(data)
            .with_context(|| format!("writing {name}"))?;
    }
    w.finish().context("finishing zip")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Page-set reconciliation (editing support, M4)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct RelEntry {
    id: String,
    type_: String,
    target: String,
    /// `TargetMode="External"` (round 10): rebuilds re-emit it — a
    /// rebuilt sidecar used to internalize an external hyperlink.
    external: bool,
    /// Whether the OPENER reads the entry — Id, Type and Target all
    /// PRESENT, an empty value included. An entry it does not read is
    /// never rebuilt: re-emitting one meant synthesizing the attribute
    /// the source lacks, and the opener then accepted an entry it had
    /// refused. `true` for every entry the writer creates.
    read: bool,
}

/// Parse a `.rels` part into its `<Relationship>` entries — every one
/// the document holds, each marked with whether the opener reads it
/// ([`RelEntry::read`]).
/// Namespace-aware (round 9 on #361): the exact-name match missed a
/// `<rel:Relationship>` under a prefixed root, so the have-checks
/// read an EMPTY list and an append wrote the sidecar without the
/// pages relationship it already carried.
fn parse_rels(bytes: &[u8]) -> Vec<RelEntry> {
    use quick_xml::events::Event;
    let text = String::from_utf8_lossy(bytes);
    let mut r = quick_xml::Reader::from_str(&text);
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let mut bindings: Vec<(String, String)> = Vec::new();
    let mut depth = 0usize;
    loop {
        buf.clear();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                match classify_rels_element(&e, &bindings) {
                    // Only the document's own root fixes the bindings
                    // its direct children resolve through, as in the
                    // opener: a `Relationships` element NESTED in the
                    // root, re-declaring a namespace, must not change
                    // how the root's later children read.
                    RelClass::Root(effective) if depth == 0 => bindings = effective,
                    RelClass::Entry if depth == 1 => push_rel_entry(&e, &mut out),
                    _ => {}
                }
                depth += 1;
            }
            Ok(Event::Empty(e)) => {
                // An empty element's own declarations are merged over
                // the ROOT's — a self-closing unprefixed
                // `<Relationship/>` under a default-bound root is the
                // COMMON spelling and resolves through the root's
                // default namespace.
                if depth == 1 && matches!(classify_rels_element(&e, &bindings), RelClass::Entry) {
                    push_rel_entry(&e, &mut out);
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// Classification of one rels-part element against the root's
/// namespace bindings (merged with the element's own declarations):
/// the `Relationships` root — carrying the effective bindings its
/// children resolve through — or a `Relationship` entry.
enum RelClass {
    Root(Vec<(String, String)>),
    Entry,
    Other,
}

fn classify_rels_element(
    e: &quick_xml::events::BytesStart<'_>,
    root_bindings: &[(String, String)],
) -> RelClass {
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
    let ns = crate::opc::resolve_ns(qname, &in_scope);
    match local {
        "Relationships" if ns.as_deref() == Some(REL_NS) => RelClass::Root(in_scope),
        "Relationship" if ns.as_deref() == Some(REL_NS) => RelClass::Entry,
        _ => RelClass::Other,
    }
}

/// Read one entry through the reader the opener and the validator share
/// ([`crate::opc::RelAttrs`]), so the writer selects what they select.
/// A missing attribute and an empty value both land as `""` in the
/// fields; `read` alone says which of the two the source carried.
fn push_rel_entry(e: &quick_xml::events::BytesStart<'_>, out: &mut Vec<RelEntry>) {
    let attrs = crate::opc::RelAttrs::read(e);
    let read = attrs.is_read();
    out.push(RelEntry {
        id: attrs.id.unwrap_or_default(),
        type_: attrs.ty.unwrap_or_default(),
        target: attrs.target.unwrap_or_default(),
        external: attrs.external,
        read,
    });
}

/// Splice one `<Relationship …/>` in front of the root's closing tag,
/// keeping every other byte of the stored sidecar (round 9 on #361;
/// round 10 tightened the tail and namespace rules). The splice point
/// is where the XML reader finds the ROOT's closing tag — never an end
/// tag that merely looks like one inside a comment or a processing
/// instruction, terminated or not — and whatever follows that tag stays
/// as stored, chrome or not. The child is emitted in the prefix the
/// root itself binds the OPC relationships namespace to (unprefixed
/// under a default binding, prefixed otherwise), or a prefixed-root
/// sidecar would gain a child in no namespace the opener reads. `None`
/// when the sidecar has no closing tag to splice in front of (the
/// caller rebuilds).
fn append_rel_surgically(bytes: &[u8], entry: &RelEntry) -> Option<Vec<u8>> {
    // Lossless text or rebuild (CodeRabbit round on #533): a lossy
    // decode replaces the bytes it cannot read, and a splice whose
    // promise is that every OTHER byte keeps its place must not ship
    // replacement characters in them.
    let text = std::str::from_utf8(bytes).ok()?;
    let (prefix, root_end) = rels_root(text)?;
    Some(spliced(text, root_end, &rel_markup(&prefix, entry)))
}

/// One `<Relationship>` entry's markup, in the prefix the root binds
/// the OPC relationships namespace to.
fn rel_markup(prefix: &str, entry: &RelEntry) -> String {
    let qname = if prefix.is_empty() {
        "Relationship".to_string()
    } else {
        format!("{prefix}:Relationship")
    };
    let mode = if entry.external {
        r#" TargetMode="External""#
    } else {
        ""
    };
    format!(
        r#"<{qname} Id="{}" Type="{}" Target="{}"{mode}/>"#,
        esc_attr(&entry.id),
        esc_attr(&entry.type_),
        esc_attr(&entry.target)
    )
}

/// `text` with `child` inserted at byte offset `at` — the splice both
/// surgical appends are made of: a pure insertion, every stored byte
/// kept on its side of it.
fn spliced(text: &str, at: usize, child: &str) -> Vec<u8> {
    let mut out = String::with_capacity(text.len() + child.len());
    out.push_str(&text[..at]);
    out.push_str(child);
    out.push_str(&text[at..]);
    out.into_bytes()
}

/// The rels ROOT of a stored sidecar: the prefix it binds the OPC
/// relationships namespace to ("" for a default binding) and the byte
/// offset of its closing tag — the terms of [`root_closing_tag`].
fn rels_root(text: &str) -> Option<(String, usize)> {
    root_closing_tag(text, "Relationships", REL_NS)
}

/// The `Types` ROOT of a stored manifest, on the same terms: the prefix
/// it binds the OPC content-types namespace to, and the byte offset of
/// its closing tag.
fn types_root(text: &str) -> Option<(String, usize)> {
    root_closing_tag(text, "Types", CT_NS)
}

/// The ROOT of a stored part as the XML reader finds it: the prefix it
/// binds `ns` to ("" for a default binding) and the byte offset of its
/// closing tag. `None` when the first element is not `local` in `ns`,
/// when that root is self-closing (no closing tag to splice in front
/// of), or when the input ends or fails to parse before the reader
/// meets the root's closing tag — the caller rebuilds.
fn root_closing_tag(text: &str, local: &str, ns: &str) -> Option<(String, usize)> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(text);
    let mut buf = Vec::new();
    let prefix = loop {
        buf.clear();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => break root_prefix(&e, local, ns)?,
            Ok(Event::Empty(_)) | Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
    };
    // One level inside the root: the first end tag that brings the
    // depth back to zero is its own. End tags inside comments and
    // processing instructions never count — the reader does not emit
    // them as end tags.
    let mut depth = 1usize;
    loop {
        buf.clear();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::End(_)) => {
                depth -= 1;
                if depth == 0 {
                    // `buffer_position` sits just past the tag's `>`,
                    // and an end tag holds no `<`, so the tag's own `<`
                    // is the last one before that.
                    let end = usize::try_from(r.buffer_position()).ok()?;
                    let start = text[..end].rfind('<')?;
                    return text[start..].starts_with("</").then_some((prefix, start));
                }
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
    }
}

/// The prefix the document's FIRST element binds `ns` to — the prefix
/// of its OWN name ("" for an unprefixed element, through the default
/// namespace) — `None` for any other element, and for one whose own
/// name resolves elsewhere: a root that merely DECLARES the namespace
/// under another prefix (`<r:Relationships xmlns:r="…foreign…"
/// xmlns:opcr="…the namespace…"/>`) is not a root in it, and a child
/// spliced there — in any prefix — lands in a document no reader
/// matches. The caller rebuilds.
fn root_prefix(e: &quick_xml::events::BytesStart<'_>, local: &str, ns: &str) -> Option<String> {
    let name = e.name();
    let qname: &str = name.as_ref();
    if qname.rsplit_once(':').map_or(qname, |(_, l)| l) != local {
        return None;
    }
    let own = qname.split_once(':').map_or("", |(p, _)| p);
    crate::opc::ns_bindings(e)
        .into_iter()
        .find(|(p, uri)| p == own && uri == ns)
        .map(|(prefix, _)| prefix)
}

/// Splice the pictures' `<Default …/>` declarations in front of the
/// manifest root's closing tag, by the rule of
/// [`append_rel_surgically`] (#483): every other byte of the stored
/// manifest keeps its place, and whatever follows the root's closing
/// tag stays as stored. Each declaration is emitted in the prefix the
/// root itself binds the OPC content-types namespace to — unprefixed
/// under a default binding, `ct:`-prefixed under a `ct:` root, where
/// an unprefixed child would sit in no namespace. `None` when the root
/// has no closing tag to splice in front of (the caller rebuilds).
fn append_ct_children_surgically(
    text: &str,
    defaults: &[(&str, &str)],
    overrides: &[(&str, &str)],
) -> Option<Vec<u8>> {
    let (prefix, root_end) = types_root(text)?;
    let qname = |local: &str| {
        if prefix.is_empty() {
            local.to_string()
        } else {
            format!("{prefix}:{local}")
        }
    };
    let mut added = String::new();
    for (ext, ct) in defaults {
        added.push_str(&format!(
            r#"<{} Extension="{}" ContentType="{}"/>"#,
            qname("Default"),
            esc_attr(ext),
            esc_attr(ct)
        ));
    }
    for (part, ct) in overrides {
        added.push_str(&format!(
            r#"<{} PartName="/{}" ContentType="{}"/>"#,
            qname("Override"),
            esc_attr(part),
            esc_attr(ct)
        ));
    }
    Some(spliced(text, root_end, &added))
}

/// Insert `bytes` at `key`, CLAIMING the stored spelling when the
/// map already carries a case-variant twin of `key` (round 9): two
/// absent rel targets differing only by case used to materialize as
/// two fold-equivalent zip entries the reader rejects.
fn insert_claiming(parts: &mut BTreeMap<String, Vec<u8>>, key: &str, bytes: Vec<u8>) {
    let existing = parts
        .keys()
        .find(|k| k.eq_ignore_ascii_case(key))
        .cloned()
        .unwrap_or_else(|| key.to_string());
    parts.insert(existing, bytes);
}

/// Resolve a rels `Target` (relative to the part owning the rels) to a
/// package part name — through the opener's own resolver, so the writer
/// and the opener agree on which part a target names. A package-ROOT-
/// relative target (`/visio/pages/page1.xml`) lands on that part; a
/// copy of these rules without that case resolved it against the owning
/// part's directory a second time, and a removal missed the part.
fn resolve_target(index_dir: &str, target: &str) -> String {
    crate::opc::resolve_relative(index_dir, target)
}

/// Serialize a sidecar from `entries`. Only an entry the opener reads
/// is emitted ([`RelEntry::read`]): an incomplete one would come back
/// with the attribute the source lacks.
fn build_rels(entries: &[RelEntry]) -> Vec<u8> {
    let mut out = String::from(decl());
    out.push_str(&format!("<Relationships xmlns=\"{REL_NS}\">"));
    for e in entries.iter().filter(|e| e.read) {
        let mode = if e.external {
            " TargetMode=\"External\""
        } else {
            ""
        };
        out.push_str(&format!(
            "<Relationship Id=\"{}\" Type=\"{}\" Target=\"{}\"{mode}/>",
            esc_attr(&e.id),
            esc_attr(&e.type_),
            esc_attr(&e.target)
        ));
    }
    out.push_str("</Relationships>");
    out.into_bytes()
}

/// One (extension-or-part, content type) pair from
/// `[Content_Types].xml`.
type ContentTypePair = (String, String);

/// Parse `[Content_Types].xml` into (defaults, overrides) — a read
/// through the ONE shared scan ([`crate::opc::parse_content_types`],
/// #490 step 2), so the declarations a save re-emits are exactly the
/// ones every reader binds, by construction. The refusals this pass
/// carries are EXPLICIT checks over the scan's facts, each one a
/// landed ruling the writer keeps its own stand on — not accidents of
/// a second parser:
///
/// - the bytes must decode as UTF-8 (a rebuild would rewrite them
///   from a LOSSY read, replacing what they say);
/// - the scan must not have failed (a stream that errors mid-way
///   yields a prefix of its declarations — not a manifest to rebuild
///   from);
/// - the document element must be `Types` in the OPC content-types
///   namespace, any prefix (round 9 on #361: the exact-name match
///   parsed a `ct:`-prefixed manifest as EMPTY, and the first rebuild
///   touching it rewrote it carrying only the NEW declaration,
///   silently dropping every existing one);
/// - every bound declaration must be one the canonical rebuild
///   re-emits AS READ ([`crate::opc::CtScan::rebuild_safe`]): a
///   declaration whose attribute set binds nothing (#532 — a rebuild
///   would re-emit it with a synthesized empty attribute, a
///   declaration the opener then bound), an attribute value the bytes
///   cannot give back (CodeRabbit round on #533), a stream truncated
///   before its elements closed (the same round), or an UNPREFIXED
///   declaration in a foreign default namespace — bound by the
///   opener's bare-name lenience, which a canonical rebuild cannot
///   represent without dropping the binding or silently moving it
///   into the content-types namespace (PR #558 review).
///
/// `Some` with empty lists is a manifest that is genuinely empty;
/// `None` is one the caller must leave as stored.
fn parse_content_types(bytes: &[u8]) -> Option<(Vec<ContentTypePair>, Vec<ContentTypePair>)> {
    // Not lossy: a rebuild writes what this returns, and a lossy read
    // would replace the undecodable bytes it never understood.
    let Ok(text) = std::str::from_utf8(bytes) else {
        return None;
    };
    let scan = crate::opc::parse_content_types(text).ok()?;
    // The refusals, each its own ruling (see the function comment):
    // a root the canonical rebuild cannot replace, and a declaration
    // it cannot re-emit as read.
    if !scan.root_binds_ct_ns || !scan.rebuild_safe {
        return None;
    }
    Some((scan.defaults, scan.overrides))
}

/// Whether `part`'s Override group in the opener's maps already
/// carries exactly `ct` — at least one declaration folding to the
/// part, none disagreeing (CodeRabbit on PR #602). Media types are
/// case-insensitive tokens, folded here as the opener's own agreement
/// check folds them — an UPPERCASE spelling of the right type is the
/// right type. The have-check the passes below run when the manifest
/// cannot be REBUILT: what is already declared is then all the save
/// gets, so `Some(true)` means an edit that needs nothing,
/// `Some(false)` a conflict the save must refuse, `None` a
/// declaration still missing.
fn override_declared(maps: &crate::opc::TypeMaps, part: &str, ct: &str) -> Option<bool> {
    let part = part.trim_start_matches('/');
    let group = maps.overrides.get(&part.to_ascii_lowercase())?;
    Some(
        group.iter().any(|(_, c)| c.eq_ignore_ascii_case(ct))
            && !group.iter().any(|(_, c)| !c.eq_ignore_ascii_case(ct)),
    )
}

/// The opener's manifest maps for a stream the writer refuses to
/// REBUILD — the have-check's reading (CodeRabbit on PR #602): the
/// opener binds what the rebuild cannot re-emit (a lenient spelling,
/// a duplicated attribute), so a save whose declarations are already
/// correct can preserve the manifest instead of failing on markup it
/// never needed to touch.
fn opener_manifest(bytes: &[u8]) -> Option<crate::opc::TypeMaps> {
    let scan = crate::opc::parse_content_types(&String::from_utf8_lossy(bytes)).ok()?;
    Some(scan.maps)
}

/// Splice `missing` Override declarations in front of the manifest
/// root's closing tag, in the prefix the root itself binds the
/// content-types namespace to — the byte-preserving declaration
/// surgery (CodeRabbit on PR #602): every other byte keeps its
/// place, so it is the one addition path that never needs the
/// manifest to be REBUILDABLE. `None` when the root offers no
/// closing tag to splice in front of.
fn splice_overrides(text: &str, missing: &[(&str, &str)]) -> Option<Vec<u8>> {
    let (prefix, at) = types_root(text)?;
    let additions: String = missing
        .iter()
        .map(|(part, ct)| {
            let qname = if prefix.is_empty() {
                "Override".to_string()
            } else {
                format!("{prefix}:Override")
            };
            format!(r#"<{qname} PartName="/{part}" ContentType="{ct}"/>"#)
        })
        .collect();
    Some(spliced(text, at, &additions))
}

/// See to it that `part` carries an Override of type `ct`: the
/// declarations already naming it under OPC name equivalence are reused —
/// EVERY one of them retyped, so a colliding or case-variant group
/// stops disagreeing for a part the model now owns (#481; a single
/// retype used to leave the twin's word standing beside it) — and a
/// new one is appended only when none does. An exact comparison used
/// to miss a case-variant spelling and declare one part twice.
fn ensure_override(overrides: &mut Vec<ContentTypePair>, part: &str, ct: &str) {
    let mut hit = false;
    for entry in overrides.iter_mut() {
        if entry.0.trim_start_matches('/').eq_ignore_ascii_case(part) {
            entry.1 = ct.to_string();
            hit = true;
        }
    }
    if !hit {
        overrides.push((format!("/{part}"), ct.to_string()));
    }
}

fn build_content_types(defaults: &[(String, String)], overrides: &[(String, String)]) -> Vec<u8> {
    let mut out = String::from(decl());
    out.push_str("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    for (ext, ct) in defaults {
        out.push_str(&format!(
            "<Default Extension=\"{}\" ContentType=\"{}\"/>",
            esc_attr(ext),
            esc_attr(ct)
        ));
    }
    for (part, ct) in overrides {
        out.push_str(&format!(
            "<Override PartName=\"{}\" ContentType=\"{}\"/>",
            esc_attr(part),
            esc_attr(ct)
        ));
    }
    out.push_str("</Types>");
    out.into_bytes()
}

const CT_PAGE: &str = "application/vnd.ms-visio.page+xml";
const CT_PAGES: &str = "application/vnd.ms-visio.pages+xml";
const CT_WINDOWS: &str = "application/vnd.ms-visio.windows+xml";

/// An empty windows part — what Visio's own shipped stencils persist.
const EMPTY_WINDOWS: &str = "<Windows xmlns=\"http://schemas.microsoft.com/office/visio/2012/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"/>";

/// The package KIND (#111 review): keep the main part's effective content
/// type in a RETAINED package's `[Content_Types].xml` aligned with
/// `doc.main_content_type`.
///
/// - Same-kind saves — including when the main part gets its type from an
///   extension `<Default>` rather than an `<Override>` — leave the stored
///   manifest bytes untouched.
/// - Format conversions (e.g. Save As `.vstx` or `.vsdx`) edit ONLY the
///   main part's binding surgically — retyping existing matching Override
///   tag(s) in place, or splicing one new `<Override>` before the `Types`
///   closing tag when only a `<Default>` covered it — so unrelated
///   declarations (foreign-namespace `<Default>`s, comments, incomplete
///   entries, other `.xml` parts' `<Default>`) survive untouched.
/// - If a conversion cannot be applied cleanly or fails post-edit
///   verification against the opener's own parser, return an error before
///   the file is created or published.
fn reconcile_main_kind(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc_part: &str,
    kind: Option<&str>,
    source_ct: Option<&[u8]>,
) -> Result<()> {
    let Some(kind) = kind else {
        return Ok(());
    };
    let doc_part_norm = doc_part.trim_start_matches('/');
    let Some(ct_bytes) = get_folded(parts, "[Content_Types].xml").cloned() else {
        anyhow::bail!(
            "cannot update package content type to {kind}: [Content_Types].xml is missing"
        );
    };
    let lossy = String::from_utf8_lossy(&ct_bytes);
    let old_maps = crate::opc::parse_content_types(&lossy)
        .map_err(|e| anyhow::anyhow!("cannot read [Content_Types].xml: {e}"))?
        .maps;
    let doc_fold = doc_part_norm.to_ascii_lowercase();
    // Only take the byte-preserving no-edit path when the main part's
    // effective type unambiguously matches `kind`: if the declarations
    // folding to the part (`/Visio/document.xml` vs
    // `/visio/Document.xml`, or an exact collision, #481) disagree, a
    // single reading could say `kind` while another contradicts it —
    // fall through so every matching Override is unified to `kind`
    // (PR #558 review).
    let folded_conflict = old_maps
        .overrides
        .get(&doc_fold)
        .is_some_and(|g| g.iter().any(|(_, ct)| ct != kind));
    if !folded_conflict && old_maps.effective_content_type(doc_part_norm) == Some(kind) {
        return Ok(());
    }
    let text = std::str::from_utf8(&ct_bytes).map_err(|_| {
        anyhow::anyhow!(
            "cannot convert package content type to {kind}: [Content_Types].xml is not valid UTF-8"
        )
    })?;
    let updated = rewrite_main_content_type_surgically(text, doc_part_norm, kind)?;
    let new_maps = crate::opc::parse_content_types(&updated)
        .map_err(|e| {
            anyhow::anyhow!(
                "cannot convert package content type to {kind}: updated [Content_Types].xml failed to parse: {e}"
            )
        })?
        .maps;
    if new_maps.effective_content_type(doc_part_norm) != Some(kind)
        || new_maps
            .overrides
            .get(&doc_fold)
            .is_some_and(|g| g.iter().any(|(_, ct)| ct != kind))
    {
        anyhow::bail!(
            "cannot convert package content type to {kind}: manifest did not unambiguously resolve /{doc_part_norm} to {kind}"
        );
    }
    if new_maps.defaults != old_maps.defaults
        || old_maps
            .overrides
            .iter()
            .any(|(k, g)| *k != doc_fold && new_maps.overrides.get(k) != Some(g))
        || new_maps
            .overrides
            .keys()
            .any(|k| *k != doc_fold && !old_maps.overrides.contains_key(k))
    {
        anyhow::bail!(
            "cannot convert package content type to {kind}: unrelated declarations in [Content_Types].xml could not be preserved"
        );
    }
    // Also check against the source package's original manifest so an
    // earlier pass cannot silently drop an unrelated Default before
    // conversion runs (PR #558 review).
    if let Some(src_ct) = source_ct {
        let src_lossy = String::from_utf8_lossy(src_ct);
        if let Ok(src_maps) = crate::opc::parse_content_types(&src_lossy).map(|scan| scan.maps) {
            let dropped_default = src_maps.defaults.iter().any(|(ext, group)| {
                group.iter().any(|(_, ct)| {
                    if ct.is_empty() {
                        !new_maps.defaults.contains_key(ext)
                    } else {
                        !new_maps
                            .defaults
                            .get(ext)
                            .is_some_and(|kept| kept.iter().any(|(_, c)| c == ct))
                    }
                })
            });
            if dropped_default {
                anyhow::bail!(
                    "cannot convert package content type to {kind}: original Default declarations in [Content_Types].xml were not preserved"
                );
            }
        }
    }
    insert_claiming(parts, "[Content_Types].xml", updated.into_bytes());
    Ok(())
}

/// Surgically update `[Content_Types].xml` so `doc_part_norm` resolves to
/// `kind` without reserializing any unrelated declarations.
fn rewrite_main_content_type_surgically(
    text: &str,
    doc_part_norm: &str,
    kind: &str,
) -> Result<String> {
    use quick_xml::events::Event;

    // `quick_xml::Reader::from_str` strips a leading UTF-8 BOM before
    // counting `buffer_position()` offsets; strip it here so every byte
    // span and `types_root` offset aligns with `body`, then re-attach it.
    let (bom, body) = text
        .strip_prefix('\u{feff}')
        .map_or(("", text), |rest| ("\u{feff}", rest));

    let mut r = quick_xml::Reader::from_str(body);
    let mut scopes = crate::opc::NsScopes::new();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut depth = 0usize;
    loop {
        let ev = r.read_event().map_err(|e| {
            anyhow::anyhow!("cannot parse [Content_Types].xml for kind update: {e}")
        })?;
        let is_start = matches!(&ev, Event::Start(_));
        match ev {
            Event::Start(e) | Event::Empty(e) => {
                scopes.push(&e);
                let name = e.name();
                let qname: &str = name.as_ref();
                let (prefix, local) = qname.split_once(':').map_or(("", qname), |(p, l)| (p, l));
                let candidate = local == "Default" || local == "Override";
                let in_ct_ns = prefix.is_empty() || scopes.resolve(qname).as_deref() == Some(CT_NS);
                if candidate && in_ct_ns {
                    let mut ext = None;
                    let mut ct = None;
                    let mut pn = None;
                    let mut attrs: Vec<(String, String)> = Vec::new();
                    let mut bad_attr = false;
                    for a in e.attributes() {
                        let Ok(a) = a else {
                            bad_attr = true;
                            break;
                        };
                        let key = a.key.as_ref().to_string();
                        let Ok(val) = a.normalized_value(quick_xml::XmlVersion::Implicit1_0) else {
                            bad_attr = true;
                            break;
                        };
                        let val = val.into_owned();
                        match key.as_str() {
                            "Extension" => ext = Some(val.clone()),
                            "ContentType" => ct = Some(val.clone()),
                            "PartName" => pn = Some(val.clone()),
                            _ => {}
                        }
                        attrs.push((key, val));
                    }
                    if let Some(crate::opc::CtDeclaration::Override(ref part, _)) = (!bad_attr)
                        .then(|| crate::opc::ct_declaration(ext, ct, pn))
                        .flatten()
                    {
                        if part.eq_ignore_ascii_case(doc_part_norm) {
                            let tag_end = usize::try_from(r.buffer_position())
                                .map_err(|_| anyhow::anyhow!("manifest offset out of range"))?;
                            let inner: &str = e.as_ref();
                            let inner_len = inner.len();
                            let framing = if is_start { 2 } else { 3 };
                            let tag_start = tag_end
                                .checked_sub(inner_len + framing)
                                .ok_or_else(|| anyhow::anyhow!("manifest tag span underflow"))?;
                            let bytes = body.as_bytes();
                            let valid_span = tag_start < tag_end
                                && bytes.get(tag_start) == Some(&b'<')
                                && bytes.get(tag_end - 1) == Some(&b'>')
                                && (is_start || bytes.get(tag_end - 2) == Some(&b'/'))
                                && bytes.get(tag_start + 1..tag_start + 1 + inner_len)
                                    == Some(inner.as_bytes());
                            if !valid_span {
                                anyhow::bail!(
                                    "cannot locate exact Override tag span in [Content_Types].xml"
                                );
                            }
                            let mut rebuilt = String::from("<");
                            rebuilt.push_str(qname);
                            for (k, v) in attrs {
                                let out_v = if k == "ContentType" { kind } else { v.as_str() };
                                rebuilt.push(' ');
                                rebuilt.push_str(&k);
                                rebuilt.push_str("=\"");
                                rebuilt.push_str(&esc_attr(out_v));
                                rebuilt.push('"');
                            }
                            rebuilt.push_str(if is_start { ">" } else { "/>" });
                            edits.push((tag_start, tag_end, rebuilt));
                        }
                    } else if bad_attr {
                        // A candidate element whose attributes failed to decode might
                        // still bind `doc_part_norm` under the opener's lenient reader,
                        // so refuse to guess.
                        let mut l_ext = None;
                        let mut l_ct = None;
                        let mut l_pn = None;
                        for a in e.attributes().flatten() {
                            match a.key.as_ref() {
                                "Extension" => {
                                    l_ext = Some(
                                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                            .unwrap_or_default()
                                            .into_owned(),
                                    );
                                }
                                "ContentType" => {
                                    l_ct = Some(
                                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                            .unwrap_or_default()
                                            .into_owned(),
                                    );
                                }
                                "PartName" => {
                                    l_pn = Some(
                                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                            .unwrap_or_default()
                                            .into_owned(),
                                    );
                                }
                                _ => {}
                            }
                        }
                        if let Some(crate::opc::CtDeclaration::Override(part, _)) =
                            crate::opc::ct_declaration(l_ext, l_ct, l_pn)
                        {
                            if part.eq_ignore_ascii_case(doc_part_norm) {
                                anyhow::bail!(
                                    "cannot rewrite malformed Override for /{doc_part_norm} in [Content_Types].xml"
                                );
                            }
                        }
                    }
                }
                if is_start {
                    depth += 1;
                } else {
                    scopes.pop();
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                scopes.pop();
            }
            Event::Eof => {
                if depth != 0 {
                    anyhow::bail!("truncated [Content_Types].xml cannot be updated");
                }
                break;
            }
            _ => {}
        }
    }

    if !edits.is_empty() {
        let mut out = body.to_string();
        for (start, end, replacement) in edits.into_iter().rev() {
            out.replace_range(start..end, &replacement);
        }
        return Ok(format!("{bom}{out}"));
    }

    // No existing Override for `doc_part_norm` (e.g. covered only by an
    // extension `<Default>`): splice one new direct Override right before
    // the `<Types>` root's closing tag, leaving every existing Default and
    // unrelated declaration untouched.
    let (prefix, root_end) = types_root(body).ok_or_else(|| {
        anyhow::anyhow!(
            "cannot add Override for /{doc_part_norm} to [Content_Types].xml: unrecognized Types root"
        )
    })?;
    let qname = if prefix.is_empty() {
        "Override".to_string()
    } else {
        format!("{prefix}:Override")
    };
    let added = format!(
        r#"<{qname} PartName="/{}" ContentType="{}"/>"#,
        esc_attr(doc_part_norm),
        esc_attr(kind),
    );
    let mut out = String::with_capacity(text.len() + added.len());
    out.push_str(bom);
    out.push_str(&body[..root_end]);
    out.push_str(&added);
    out.push_str(&body[root_end..]);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Data-linking embed (#32 W2.2)
// ---------------------------------------------------------------------------

/// The data-linking part names and content types, pinned from the
/// corpus fixture by the W0 evidence note.
const DATA_RECORDSETS_PART: &str = "visio/data/recordsets.xml";
/// The data-connections part — unmodeled until W3.3, but stored data
/// parts all the same: a package carrying it already has a data
/// linking half (CodeRabbit round on PR #614).
const DATA_CONNECTIONS_PART: &str = "visio/data/connections.xml";
const DATA_CACHE_PART: &str = "visio/data/recordset1.xml";
const DATA_CACHE_RELS_PART: &str = "visio/data/_rels/recordsets.xml.rels";
const CT_RECORDSETS: &str = "application/vnd.ms-visio.recordsets+xml";
const CT_RECORDSET: &str = "application/vnd.ms-visio.recordset+xml";

/// Embed the session-authored data parts (#32 W2.2): store the two
/// payloads under `visio/data/`, wire the TWO-LEVEL relationships
/// the witness pinned — the document's rels → the container, and the
/// container's OWN rels → the cache part — and declare both parts in
/// `[Content_Types].xml`. A package that already carries any of the
/// data parts (or the container's relationship) is REFUSED: merging
/// a second recordset into an existing set is later work, and a
/// silent overwrite would strand the source's bindings and cache.
///
/// The parts stay unmodeled — a document re-parsed from a saved file
/// carries them as verbatim package bytes until W2.3 upgrades the
/// round-trip stance consciously.
fn embed_authored_data(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc_part: &str,
    authored: Option<&AuthoredDataParts>,
) -> Result<()> {
    let Some(authored) = authored else {
        return Ok(());
    };
    if data_parts_present(parts, doc_part) {
        anyhow::bail!(
            "the package already carries data-linking parts; merging a second \
             recordset is later work (#32)"
        );
    }
    embed_data_parts_bytes(
        parts,
        doc_part,
        &authored.recordsets_xml,
        DATA_CACHE_PART,
        &authored.cache_xml,
        "rId1",
    )
}

/// The refusal contract both embed paths share, under OPC name
/// equivalence in both directions: any stored data part, or a
/// document relationship of the recordsets type (a package whose
/// container part sits under a name this pass does not spell).
fn data_parts_present(parts: &BTreeMap<String, Vec<u8>>, doc_part: &str) -> bool {
    let doc_rels = rels_part_of(doc_part);
    let stored_rels = get_folded(parts, &doc_rels).cloned();
    let rel_entries: Vec<RelEntry> = stored_rels.as_deref().map(parse_rels).unwrap_or_default();
    rel_entries
        .iter()
        .any(|e| !e.external && e.type_ == rel_type("recordsets"))
        || [
            DATA_RECORDSETS_PART,
            DATA_CACHE_PART,
            DATA_CACHE_RELS_PART,
            DATA_CONNECTIONS_PART,
        ]
        .iter()
        .any(|p| get_folded(parts, p).is_some())
}

/// The wiring half of an embed, shared by the W2.2 authored-bytes
/// channel and #604's model-driven graft: store the container and
/// cache parts, the container's own rels sidecar (one relationship,
/// `rel_id` → the cache part's basename — matching the `Rel r:id` the
/// container carries), the document's relationship to the container,
/// and the manifest declarations.
fn embed_data_parts_bytes(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc_part: &str,
    container_xml: &str,
    cache_part: &str,
    cache_xml: &str,
    rel_id: &str,
) -> Result<()> {
    // The parts themselves.
    parts.insert(
        DATA_RECORDSETS_PART.to_string(),
        container_xml.as_bytes().to_vec(),
    );
    parts.insert(cache_part.to_string(), cache_xml.as_bytes().to_vec());
    // The wiring's second level: the container's own rels part, one
    // relationship — `rel_id` → the cache — matching the `Rel r:id`
    // the container carries. The target is relative to the
    // CONTAINER's directory: a staged cache that lives elsewhere
    // round-trips through its ../-form (a bare basename resolved to
    // the container's own directory and the reopened package modeled
    // no cache — CodeRabbit architecture round on PR #614).
    let target = relative_target(&dir_of(DATA_RECORDSETS_PART), cache_part);
    let mut sidecar = String::from(decl());
    sidecar.push_str(&format!("<Relationships xmlns=\"{REL_NS}\">"));
    sidecar.push_str(&format!(
        "<Relationship Id=\"{rel_id}\" Type=\"{}\" Target=\"{target}\"/>",
        rel_type("recordset")
    ));
    sidecar.push_str("</Relationships>");
    parts.insert(DATA_CACHE_RELS_PART.to_string(), sidecar.into_bytes());

    // The wiring's first level: the document's relationship to the
    // container — appended surgically past every stored entry (the
    // sidecar may be one this same save generated; the path is
    // identical), under the next free id.
    let doc_rels = rels_part_of(doc_part);
    let stored_rels = get_folded(parts, &doc_rels).cloned();
    let rel_entries: Vec<RelEntry> = stored_rels.as_deref().map(parse_rels).unwrap_or_default();
    let ids: Vec<String> = rel_entries.iter().map(|e| e.id.clone()).collect();
    let entry = RelEntry {
        id: next_free_rid(&ids),
        type_: rel_type("recordsets"),
        target: relative_target(&dir_of(doc_part), DATA_RECORDSETS_PART),
        external: false,
        read: true,
    };
    let new_rels = stored_rels
        .as_deref()
        .and_then(|bytes| append_rel_surgically(bytes, &entry))
        .unwrap_or_else(|| {
            let mut entries = rel_entries.clone();
            entries.push(entry);
            build_rels(&entries)
        });
    insert_claiming(parts, &doc_rels, new_rels);

    // The manifest: the three new parts declared as the witnessed
    // types (the sidecar included — a manifest that Overrides its
    // `.rels` parts one by one carries no rels Default for ours to
    // ride). Additions land SURGICALLY, spliced before the root's
    // closing tag so every other byte — comments, unknown
    // attributes, declaration order — survives the embed; the
    // canonical rebuild is the FALLBACK, for a manifest with no
    // splicable root or one that declares a data part at the wrong
    // type (a spliced duplicate would leave two declarations for one
    // part). An unreadable manifest is an ERROR here, not a skip —
    // the parts are going in regardless, and a part without its
    // declaration is a corrupt package. The exact-name read is the
    // opener's own contract: Package::open resolves the manifest by
    // exactly this spelling (a case-variant twin never parses as a
    // base), and the fresh path stores the same spelling one call
    // above.
    const MANIFEST: &str = "[Content_Types].xml";
    let ct_bytes = parts.get(MANIFEST).cloned().ok_or_else(|| {
        anyhow::anyhow!("cannot declare the data parts: [Content_Types].xml is missing")
    })?;
    let wanted = [
        (DATA_RECORDSETS_PART, CT_RECORDSETS),
        (cache_part, CT_RECORDSET),
        (DATA_CACHE_RELS_PART, CT_RELS),
    ];
    let (defaults, overrides) = match parse_content_types(&ct_bytes) {
        Some(parsed) => parsed,
        None => {
            // A manifest that cannot be REBUILT is still one the save
            // may declare into (CodeRabbit on PR #602): the have-check
            // reads through the OPENER's maps — every wanted
            // declaration already present and correct is the no-edit
            // return; a conflict still refuses; a MISSING declaration
            // takes the byte-preserving SPLICE (the same surgery the
            // rebuildable path spares its additions for — it needs
            // only a recognized root with a closing tag, never a
            // rebuild), and only a root without one refuses.
            let maps = opener_manifest(&ct_bytes).ok_or_else(|| {
                anyhow::anyhow!(
                    "cannot declare the data parts: [Content_Types].xml is not recognized"
                )
            })?;
            let missing: Vec<(&str, &str)> = wanted
                .iter()
                .filter(|(part, ct)| override_declared(&maps, part, ct).is_none())
                .copied()
                .collect();
            // A data part declared at a FOREIGN type is refused, not
            // rewritten — the same rule the rebuildable path applies.
            for (part, ct) in wanted {
                if override_declared(&maps, part, ct) == Some(false) {
                    anyhow::bail!(
                        "the manifest already declares a data part at a foreign content \
                         type; refusing to embed over it (#32)"
                    );
                }
            }
            if missing.is_empty() {
                return Ok(()); // every declaration already present — untouched
            }
            let text = std::str::from_utf8(&ct_bytes).map_err(|_| {
                anyhow::anyhow!(
                    "cannot declare the data parts: [Content_Types].xml is not valid UTF-8"
                )
            })?;
            return match splice_overrides(text, &missing) {
                Some(bytes) => {
                    parts.insert(MANIFEST.to_string(), bytes);
                    Ok(())
                }
                None => anyhow::bail!(
                    "cannot declare the data parts: [Content_Types].xml carries \
                     declarations this writer cannot splice into (#32)"
                ),
            };
        }
    };
    let declared = |part: &str, ct: &str| {
        overrides.iter().any(|(p, c)| {
            p.trim_start_matches('/').eq_ignore_ascii_case(part) && c.eq_ignore_ascii_case(ct)
        })
    };
    let misdeclared = |part: &str, ct: &str| {
        overrides.iter().any(|(p, c)| {
            p.trim_start_matches('/').eq_ignore_ascii_case(part) && !c.eq_ignore_ascii_case(ct)
        })
    };
    // A declaration is "already present" only when EVERY override
    // folding to the part agrees on the right type — a case-variant
    // twin at a foreign type keeps the exact-name binding the opener
    // resolves first, and must not ride the early return through.
    if wanted
        .iter()
        .all(|(p, c)| declared(p, c) && !misdeclared(p, c))
    {
        return Ok(()); // every declaration already present — untouched
    }
    // A data part declared at a FOREIGN type is refused, not
    // rewritten: the base pre-declared parts it does not carry, and
    // correcting such a manifest in place is exactly the surgery
    // the folded-duplicate case cannot do safely.
    if wanted.iter().any(|(p, c)| misdeclared(p, c)) {
        anyhow::bail!(
            "the manifest already declares a data part at a foreign content \
             type; refusing to embed over it (#32)"
        );
    }
    let missing: Vec<(&str, &str)> = wanted
        .iter()
        .filter(|(p, c)| !declared(p, c))
        .copied()
        .collect();
    let spliced_manifest = std::str::from_utf8(&ct_bytes)
        .ok()
        .and_then(|text| splice_overrides(text, &missing));
    let new_manifest = match spliced_manifest {
        Some(bytes) => bytes,
        None => {
            // The canonical rebuild drops what its parser folds away
            // — case-variant duplicate declarations included — so it
            // runs only when there is nothing to lose: a manifest
            // that parses yet offers no splicable root is an EMPTY
            // one (a self-closing `Types` carries no children).
            // Anything with declarations gets the refusal, not the
            // rebuild.
            if !overrides.is_empty() || !defaults.is_empty() {
                anyhow::bail!(
                    "cannot add the data declarations: [Content_Types].xml \
                     carries declarations this writer cannot splice into (#32)"
                );
            }
            let mut fixed = overrides.clone();
            ensure_override(&mut fixed, DATA_RECORDSETS_PART, CT_RECORDSETS);
            ensure_override(&mut fixed, cache_part, CT_RECORDSET);
            ensure_override(&mut fixed, DATA_CACHE_RELS_PART, CT_RELS);
            build_content_types(&defaults, &fixed)
        }
    };
    parts.insert(MANIFEST.to_string(), new_manifest);
    Ok(())
}

/// What [`graft_data_parts`] changed, for [`ungraft_data_parts`] to
/// restore exactly: the parts it ADDED, the parts it REWROTE with
/// their before-bytes (the document rels and the manifest), and the
/// `data_parts` the document carried before (None on the only path
/// that reaches a graft).
#[derive(Debug, Clone)]
pub struct DataGraftUndo {
    inserted: Vec<String>,
    rewritten: Vec<(String, Vec<u8>)>,
    prev: Option<DataParts>,
}

/// Graft one authored recordset's parsed model into an OPEN
/// document (#604 W2.9a): the container and cache parts land in the
/// package — serialized from the model, the same canonical text a
/// save writes — with the document relationship and manifest
/// declarations spliced in, and the model lands on the document so
/// the recordset is live in-session and every later save
/// re-serializes it from the model (W2.3's canonical path). The
/// refusal contract is the W2.2 embed's own: a package that already
/// carries data parts gets no merge — that is the exchange layer's
/// (#605). The container is grafted under its canonical part
/// (`visio/data/recordsets.xml`), the snapshot cache under its staged
/// name — an occupied destination is refused, never replaced, and the
/// container's relationship target stays relative to the container so
/// any location round-trips — and the installed model's `part` is
/// normalized to the container's so later re-serializations find it.
pub fn graft_data_parts(doc: &mut Document, mut staged: DataParts) -> Result<DataGraftUndo> {
    let pkg = doc
        .package
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("the document carries no package to graft into"))?;
    let mut work: BTreeMap<String, Vec<u8>> = pkg
        .parts_map()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if data_parts_present(&work, &doc.doc_part) {
        anyhow::bail!(
            "the package already carries data-linking parts; merging a second \
             recordset is the exchange layer's (#605)"
        );
    }
    if staged.recordsets.len() != 1 {
        anyhow::bail!(
            "the staged parts carry {} recordsets; the graft wires one",
            staged.recordsets.len()
        );
    }
    let cache_part = staged.recordsets[0]
        .cache_part
        .clone()
        .ok_or_else(|| anyhow::anyhow!("the staged recordset names no cache part"))?;
    let cache = staged
        .caches
        .iter()
        .find(|c| c.part == cache_part)
        .ok_or_else(|| anyhow::anyhow!("no staged cache for part {cache_part}"))?;
    // The staged cache lands at its own part name — an occupied
    // destination would be REPLACED, losing whatever the target
    // carried there (the undo receipt is live-state only; a reopen
    // could not recover it). The graft only writes into empty space
    // (CodeRabbit architecture round on PR #614).
    if get_folded(&work, &cache_part).is_some() {
        anyhow::bail!(
            "the package already carries a part at {cache_part}; the graft \
             would replace it — stage the cache under an unoccupied name"
        );
    }
    // A staged recordset without a `Rel` would serialize disconnected
    // from the cache the graft wires — the sidecar would name a part
    // its own container never references. Give it the authored
    // spelling (rId1) before serializing, preserving any explicit id
    // a caller's model carries.
    let rel_id = match staged.recordsets[0]
        .rel
        .as_ref()
        .and_then(|r| r.r_id.clone())
    {
        Some(id) => id,
        None => {
            staged.recordsets[0].rel = Some(RecordsetRel {
                r_id: Some("rId1".to_string()),
                attrs: vec![("r:id".to_string(), "rId1".to_string())],
            });
            "rId1".to_string()
        }
    };
    let container = data_recordsets_xml(&staged);
    let cache_xml = ado_cache_xml(cache);
    embed_data_parts_bytes(
        &mut work,
        &doc.doc_part,
        &container,
        &cache_part,
        &cache_xml,
        &rel_id,
    )?;
    // The undo record, read off the diff: parts the graft added, and
    // parts it rewrote with their before-bytes.
    let mut inserted = Vec::new();
    let mut rewritten = Vec::new();
    for (name, bytes) in &work {
        match pkg.parts_map().get(name) {
            None => inserted.push(name.clone()),
            Some(before) if before != bytes => rewritten.push((name.clone(), before.clone())),
            _ => {}
        }
    }
    let undo = DataGraftUndo {
        inserted,
        rewritten,
        prev: doc.data_parts.take(),
    };
    let replaced: std::collections::HashMap<String, Vec<u8>> = work.into_iter().collect();
    doc.package
        .as_mut()
        .expect("the package was there when the work map was built")
        .replace_parts(replaced)?;
    // The installed model's container names the part the graft wrote —
    // `build_parts` re-serializes the container only when `part` names
    // an existing package part, so a staged model built in code
    // (`part == ""`) or under another name would keep the graft-time
    // bytes after later edits (CodeRabbit round on PR #614).
    staged.part = DATA_RECORDSETS_PART.to_string();
    doc.data_parts = Some(staged);
    Ok(undo)
}

/// Revert a [`graft_data_parts`]: the added parts leave the package,
/// the rewritten ones (the document rels, the manifest) get their
/// before-bytes back, and the document's `data_parts` returns to
/// what it carried. Returns the model the graft had landed, for the
/// caller's redo.
pub fn ungraft_data_parts(doc: &mut Document, undo: DataGraftUndo) -> Result<DataParts> {
    let pkg = doc
        .package
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("the document carries no package to ungraft from"))?;
    let mut work: std::collections::HashMap<String, Vec<u8>> = pkg.parts_map().clone();
    for name in &undo.inserted {
        work.remove(name);
    }
    for (name, bytes) in &undo.rewritten {
        work.insert(name.clone(), bytes.clone());
    }
    pkg.replace_parts(work)?;
    let removed = doc.data_parts.take().unwrap_or_default();
    doc.data_parts = undo.prev;
    Ok(removed)
}

/// Make a written package one Visio 2021 opens (#345):
/// - every page part is typed `page+xml`. A page declared with the
///   pages-index type `pages+xml` (Tarahi's blank template and earlier
///   saves) opens with its page silently emptied;
/// - the package has a windows part. Without one, Visio refuses the
///   whole file ("Visio cannot open the file or a component in the file
///   because parts are missing or invalid"). An empty `<Windows/>` is
///   enough; a package that has one keeps it untouched. Only drawings
///   (a document with pages) get one: stencils were not measured.
///
/// Packages Visio wrote already satisfy both, so their round-trip is
/// unchanged.
fn ensure_visio_parts(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc_part: &str,
    pages_part: &str,
    drawing: bool,
) {
    let Some(ct_bytes) = parts.get("[Content_Types].xml").cloned() else {
        return;
    };
    // A manifest this reader cannot recognize is left as stored: the
    // pass has no declarations to build on, and a rebuild would write
    // one carrying only what the pass adds. Nothing half-done either —
    // no windows part goes in without the declaration it cannot add.
    let Some((defaults, mut overrides)) = parse_content_types(&ct_bytes) else {
        return;
    };
    let mut changed = false;
    // The page parts the pages index points at.
    let index_dir = dir_of(pages_part);
    let page_parts: Vec<String> = get_folded(parts, &rels_part_of(pages_part))
        .map(|b| parse_rels(b))
        .unwrap_or_default()
        .into_iter()
        // INTERNAL entries alone are page links (#488, the reconciles'
        // rule — CodeRabbit on #481): an external page-typed entry's
        // target is not a package part, and resolving it onto a path
        // retyped a case-variant Override for that path as page XML.
        .filter(|e| !e.external && e.type_ == rel_type("page"))
        .map(|e| format!("/{}", resolve_target(&index_dir, &e.target)))
        .collect();
    for (part, ct) in overrides.iter_mut() {
        // Fold-insensitive (OPC name equivalence, #481): a case-variant
        // spelling of a page part's name is that page's declaration
        // too, and a group of colliding declarations for one page is
        // retyped together.
        if page_parts.iter().any(|p| p.eq_ignore_ascii_case(part)) && ct != CT_PAGE {
            *ct = CT_PAGE.to_string();
            changed = true;
        }
    }
    // The windows part this drawing gets — the stored spelling claims
    // the slot (round 9: a stored `Windows.xml` IS the windows part;
    // an exact-name miss used to drop a PLACEHOLDER beside it, and the
    // twin sweep then moved the placeholder into the stored slot,
    // discarding the original bytes).
    let dir = dir_of(doc_part);
    let windows = if dir.is_empty() {
        "windows.xml".to_string()
    } else {
        format!("{dir}/windows.xml")
    };
    let windows = parts
        .keys()
        .find(|k| k.eq_ignore_ascii_case(&windows))
        .cloned()
        .unwrap_or(windows);
    // The guard asks whether the WINDOWS PART carries its type (its
    // own Override, fold-aware) — a windows-typed Override of some
    // OTHER part says nothing about this one — and the declaration is
    // ensured through the fold-aware helper so a part already declared
    // at a foreign type is RETYPED, not declared twice as a colliding
    // pair the manifest did not have (CodeRabbit on #481).
    if drawing
        && !overrides.iter().any(|(p, ct)| {
            p.trim_start_matches('/').eq_ignore_ascii_case(&windows) && ct == CT_WINDOWS
        })
    {
        if get_folded(parts, &windows).is_none() {
            parts.insert(
                windows.clone(),
                format!("{}{EMPTY_WINDOWS}", decl()).into_bytes(),
            );
        }
        ensure_override(&mut overrides, &windows, CT_WINDOWS);
        let doc_rels = rels_part_of(doc_part);
        // Same fold-aware read as the masters append (round 8): a
        // case-variant stored sidecar must contribute its entries to
        // the windows rebuild, or the rebuilt part keeps the windows
        // relationship alone.
        let stored = get_folded(parts, &doc_rels);
        let mut entries = stored.map(|b| parse_rels(b)).unwrap_or_default();
        // An INTERNAL relationship alone links the part (#488): an
        // external entry of the type stands in for no link — the
        // opener ignores it — so the link is appended beside it.
        if !entries
            .iter()
            .any(|e| !e.external && e.type_ == rel_type("windows"))
        {
            // Past EVERY stored entry, an incomplete one too: the
            // splice keeps them all under their own ids.
            let ids: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
            let entry = RelEntry {
                id: next_free_rid(&ids),
                type_: rel_type("windows"),
                target: relative_target(&dir, &windows),
                external: false,
                read: true,
            };
            // SURGICAL first (round 9) — see the masters append.
            let new_bytes = stored
                .and_then(|bytes| append_rel_surgically(bytes, &entry))
                .unwrap_or_else(|| {
                    entries.push(entry);
                    build_rels(&entries)
                });
            insert_claiming(parts, &doc_rels, new_bytes);
        }
        changed = true;
    }
    if changed {
        parts.insert(
            "[Content_Types].xml".to_string(),
            build_content_types(&defaults, &overrides),
        );
    }
}

/// Materialize runtime-added media (#113, picture insertion): the
/// parts themselves, the owning page parts' relationship entries —
/// spliced into the stored sidecars where they can be (#533) — and
/// the `[Content_Types].xml` default for each used extension. No-op
/// for documents without `extra_media`, so pure round-trips never
/// touch these parts.
fn reconcile_media(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc: &Document,
    pkg: &crate::opc::Package,
) {
    if doc.extra_media.is_empty() {
        return;
    }
    // Group by owning page part.
    let mut by_page: std::collections::BTreeMap<String, Vec<&crate::model::MediaRef>> =
        std::collections::BTreeMap::new();
    for m in &doc.extra_media {
        let Some(page) = doc.pages.iter().find(|p| p.id == m.page) else {
            continue;
        };
        if page.part.is_empty() {
            continue;
        }
        by_page.entry(page.part.clone()).or_default().push(m);
    }
    for (page_part, media) in &by_page {
        // Insert the parts.
        for m in media {
            parts.insert(m.part.clone(), m.bytes.clone());
        }
        // The page part's rels: SURGICAL first (#533) — splice each
        // picture's entry in front of the root's closing tag, as the
        // document rels appends do, so a comment, a prefix spelling, an
        // attribute or a child element the writer does not model keeps
        // its bytes. A picture a stored entry the OPENER READS already
        // binds needs nothing; the rebuild serves the rest — a stored
        // entry the opener does not read can be holding a picture's id
        // (dropping it is what frees the id; the GUI allocates past the
        // entries the opener reads), and a sidecar with no closing tag
        // to splice in front of (none at all, a self-closing root, or a
        // root in a namespace this reader does not recognize) is
        // rebuilt the same way.
        let rels = rels_part_of(page_part);
        let stored: Option<Vec<u8>> = parts
            .get(&rels)
            .cloned()
            .or_else(|| pkg.part(&rels).map(<[u8]>::to_vec));
        let entries = stored.as_deref().map(parse_rels).unwrap_or_default();
        // Whether the OPENER reads this sidecar at all: only a
        // `Relationships` root in the OPC relationships namespace, the
        // root the splice appends in front of. A FOREIGN root hides
        // even the entries this reader collects from children that
        // carry their own binding to the namespace — an entry under it
        // must not pass for already binding the picture, or the no-op
        // leaves the sidecar exactly as unresolvable as it was, and
        // only the rebuild makes the picture resolvable again.
        let recognized = stored
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(rels_root)
            .is_some();
        let entry_for = |m: &crate::model::MediaRef| RelEntry {
            id: m.rid.clone(),
            type_: rel_type("image"),
            target: relative_target(&dir_of(page_part), &m.part),
            external: false,
            read: true,
        };
        // Each picture without a READ entry under its id — one per id,
        // as the rebuild's have-check keeps it.
        let mut unbound: Vec<&crate::model::MediaRef> = Vec::new();
        for m in media.iter().copied() {
            if recognized && entries.iter().any(|e| e.read && e.id == m.rid) {
                continue; // already bound where the opener reads it
            }
            if unbound.iter().any(|u| u.rid == m.rid) {
                continue; // one entry per id
            }
            unbound.push(m);
        }
        if unbound.is_empty() {
            continue; // nothing to append, so nothing is rewritten
        }
        let collides = media
            .iter()
            .any(|m| entries.iter().any(|e| !e.read && e.id == m.rid));
        // ONE root-finding and ONE splice for every picture on the page
        // (CodeRabbit round on #533): appending each entry through
        // `append_rel_surgically` re-scanned and re-copied the whole
        // sidecar per picture. Lossless text or rebuild, as there — a
        // splice whose promise is that every other byte keeps its place
        // must not ship replacement characters in them.
        let spliced = (!collides)
            .then(|| {
                let text = std::str::from_utf8(stored.as_deref()?).ok()?;
                let (prefix, root_end) = rels_root(text)?;
                let mut added = String::new();
                for m in &unbound {
                    added.push_str(&rel_markup(&prefix, &entry_for(m)));
                }
                Some(spliced(text, root_end, &added))
            })
            .flatten();
        let new_bytes = spliced.unwrap_or_else(|| {
            // The rebuild: only what the opener reads — an incomplete
            // entry must not pass for already holding a picture's id,
            // and is never rebuilt — plus the pictures.
            let mut entries = entries;
            entries.retain(|e| e.read);
            for m in media {
                if entries.iter().any(|e| e.id == m.rid) {
                    continue;
                }
                entries.push(entry_for(m));
            }
            build_rels(&entries)
        });
        parts.insert(rels, new_bytes);
    }
    ensure_media_defaults(parts, doc, pkg);
}

/// The content type the writer declares a picture's extension with:
/// `None` for an extension it has no type for, which then stays
/// undeclared — for `dc validate` to report.
fn media_content_type(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpeg" | "jpg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Whether the manifest declares a Default for `ext` the way the
/// VALIDATOR counts declarations (CodeRabbit round on #533): a DIRECT
/// child of a recognized `Types` root, in the OPC content-types
/// namespace, kinded by the shared attribute rule, its `Extension`
/// normalized and compared case-insensitively — and carrying a
/// NON-EMPTY `ContentType`, without which the declaration types the
/// picture `""` for the opener and is not usable cover (the review
/// round after `ba443a0`). The LAST such binding decides, as the
/// opener's last-wins map takes it: a usable `Extension="png"`
/// followed by an empty `Extension="PNG"` leaves the extension typed
/// `""`, whatever the first match said. The writer's own
/// `parse_content_types` collects declarations at ANY depth, as the
/// opener reads them — a Default nested inside a wrapper element
/// thereby suppressed this pass's addition while the saved picture
/// stayed uncovered for `dc validate`, which counts direct children
/// only.
fn manifest_declares_default(text: &str, ext: &str) -> (bool, Vec<String>) {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(text);
    let mut buf = Vec::new();
    let mut bindings: Vec<(String, String)> = Vec::new();
    let mut depth = 0usize;
    // The LAST direct binding for the extension decides, as the
    // opener's map takes it; the WORDS it carries along the way decide
    // whether a new Default would dispute (CodeRabbit on #481).
    let mut last_binding_usable = false;
    let mut words: Vec<String> = Vec::new();
    loop {
        buf.clear();
        let event = r.read_event_into(&mut buf);
        let is_start = matches!(&event, Ok(Event::Start(_)));
        match event {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let mut in_scope = bindings.clone();
                for (prefix, uri) in crate::opc::ns_bindings(&e) {
                    match in_scope.iter_mut().find(|(p, _)| *p == prefix) {
                        Some(slot) => slot.1 = uri,
                        None => in_scope.push((prefix, uri)),
                    }
                }
                let name = e.name();
                let qname: &str = name.as_ref();
                let (prefix, local) = qname.split_once(':').map_or(("", qname), |(p, l)| (p, l));
                if depth == 0 {
                    // The first element is the root; nothing else at
                    // this depth can carry direct declarations.
                    if local != "Types"
                        || crate::opc::resolve_ns(qname, &in_scope).as_deref() != Some(CT_NS)
                    {
                        return (false, words);
                    }
                    bindings = in_scope;
                } else if depth == 1
                    && matches!(local, "Default" | "Override")
                    // The OPENER's candidacy (CodeRabbit round on
                    // de74a12): an UNPREFIXED declaration binds by its
                    // bare name whatever its default namespace — the
                    // reader this file's next open goes through — so a
                    // direct `<Default xmlns="urn:other"
                    // Extension="png" ContentType=…/>` types every png
                    // part for the opener. Counting it undeclared added
                    // `image/png` beside it and RETYPED the parts the
                    // open before the save typed differently; the
                    // opener's binding is what the pass preserves.
                    && (prefix.is_empty()
                        || crate::opc::resolve_ns(qname, &in_scope).as_deref() == Some(CT_NS))
                {
                    let mut d_ext = None;
                    let mut d_ct = None;
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == "Extension" {
                            d_ext = a
                                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .ok()
                                .map(|v| v.into_owned());
                        } else if a.key.as_ref() == "ContentType" {
                            d_ct = a
                                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .ok()
                                .map(|v| v.into_owned());
                        }
                    }
                    // The shared kinding: an `Extension` makes it a
                    // Default whatever the element is named — the
                    // mis-kinded `<Override Extension= …/>` binds as
                    // one for the validator too (#484). A Default
                    // whose ContentType value is EMPTY is not usable
                    // cover — it types the picture `""` for the opener
                    // and left the save shipping that, so the pass
                    // adds a real Default beside it (both readers take
                    // the last of the pair; the next manifest rebuild
                    // keeps one, the direct one that binds). And the
                    // LAST matching binding is the one that decides
                    // (CodeRabbit round on 4e95bfa): the opener's map
                    // is last-wins, so `Extension="png"` usable
                    // followed by `Extension="PNG"` EMPTY leaves the
                    // extension typed `""` — stopping at the first
                    // match suppressed the addition and shipped that.
                    if let Some(crate::opc::CtDeclaration::Default(declared, ct)) =
                        crate::opc::ct_declaration(d_ext, d_ct, None)
                    {
                        if declared.eq_ignore_ascii_case(ext) {
                            last_binding_usable = !ct.is_empty();
                            if !ct.is_empty() && !words.iter().any(|w| w.eq_ignore_ascii_case(&ct))
                            {
                                words.push(ct);
                            }
                        }
                    }
                }
                if is_start {
                    depth += 1;
                }
            }
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => break,
            Err(_) => return (false, words),
            _ => {}
        }
    }
    (last_binding_usable, words)
}

/// See to it the manifest declares a Default for every extension the
/// inserted pictures use and the writer has a type for (#483) — on the
/// footing of the other manifest passes, the reader they share.
///
/// The pass used to keep its own string surgery, which lost three
/// ways. The position was the last literal `</Types>`: a prefixed root
/// closes as `</ct:Types>`, so no position was found and the Default
/// was silently not added — the manifest of a Python/ElementTree round
/// of the package, the #434 class. With the tag spelled again in a
/// comment or processing instruction after the root, the Default went
/// in there, where no reader sees it. And the have-check was the
/// substring `Extension="png"`: a declaration XML spells with other
/// whitespace, other quotes, or the extension in another case (they
/// compare case-insensitively, in the opener and the validator both)
/// read as absent and won a SECOND Default. The Default is now spliced
/// by the rule of the rels appends ([`append_defaults_surgically`]) —
/// where the XML reader finds the root's closing tag, in the root's
/// own prefix — and the have-check is the reader's.
///
/// A manifest the writer cannot read — absent, undecodable, or one
/// whose root none of the readers recognize — is left as stored, as
/// every other pass leaves it: the picture's part and relationship
/// are the model's to write, the manifest is not the writer's to
/// rewrite from nothing. A root the splice recognizes but whose
/// declarations do not all bind still takes the Default: the splice
/// rewrites nothing of what is there, so the refusal the REBUILD
/// needs (#532) does not apply to it — a nested or incomplete
/// declaration blocking the splice took a Default away from a picture
/// the pass never needed to touch the offending declaration for.
fn ensure_media_defaults(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc: &Document,
    pkg: &crate::opc::Package,
) {
    const MANIFEST: &str = "[Content_Types].xml";
    let Some(stored) = parts
        .get(MANIFEST)
        .cloned()
        .or_else(|| pkg.part(MANIFEST).map(<[u8]>::to_vec))
    else {
        return; // no manifest to declare the pictures in
    };
    // A lossy read would rewrite the bytes it cannot decode.
    let Ok(text) = std::str::from_utf8(&stored) else {
        return;
    };
    // The validator-rule have-check, once per DISTINCT extension — a
    // picture a page does not own aside, every media item of one
    // extension asks the same question of the same manifest. The
    // DIRECT declarations' non-empty words come along: a Default
    // added beside a DIFFERENT non-empty direct word (an
    // `application/octet-stream` the manifest deliberately declares,
    // an empty twin making the have-check add) would leave the
    // extension contested — the picture's own Override covers it
    // without taking a side over the other parts (CodeRabbit on #481).
    // A NESTED word counts for nothing here: nested declarations are
    // lenience the rebuild normalizes (#490), not the manifest's own
    // word to preserve.
    let mut declared: BTreeMap<&str, (bool, Vec<String>)> = BTreeMap::new();
    for m in &doc.extra_media {
        if !declared.contains_key(m.ext.as_str()) {
            declared.insert(m.ext.as_str(), manifest_declares_default(text, &m.ext));
        }
    }
    // The extensions that still want a Default, in a deterministic
    // order, each with the type the writer declares it with — and the
    // PICTURES that want an Override instead.
    let mut missing: BTreeMap<&str, &str> = BTreeMap::new();
    let mut as_overrides: Vec<(&str, &str)> = Vec::new();
    for m in &doc.extra_media {
        let Some(ct) = media_content_type(&m.ext) else {
            continue;
        };
        let Some((usable, words)) = declared.get(m.ext.as_str()) else {
            continue;
        };
        if !*usable {
            let foreign = words.iter().any(|w| !w.eq_ignore_ascii_case(ct));
            if foreign {
                as_overrides.push((m.part.as_str(), ct));
            } else {
                missing.insert(m.ext.as_str(), ct);
            }
        }
    }
    if missing.is_empty() && as_overrides.is_empty() {
        return;
    }
    let added: Vec<(&str, &str)> = missing.into_iter().collect();
    // SPLICE first — it needs only a recognized root with a closing
    // tag. The REBUILD (a root with no closing tag: self-closing, or a
    // stream that ends first) demands the whole manifest parse, every
    // declaration binding, or the manifest is left as stored and the
    // picture's part is reported uncovered.
    let rewritten = match append_ct_children_surgically(text, &added, &as_overrides) {
        Some(bytes) => bytes,
        None => {
            let Some((mut defaults, mut overrides)) = parse_content_types(&stored) else {
                return;
            };
            for (part, ct) in &as_overrides {
                ensure_override(&mut overrides, part, ct);
            }
            // REPLACE what collected entries already hold for the
            // extension — the not-usable case this pass repairs (an
            // empty ContentType) collects an entry, and extending
            // beside it would rebuild them as siblings. Every fold
            // match retypes (#481): a colliding pair re-emitted with
            // one twin left at its old type would still disagree.
            for (ext, ct) in &added {
                let mut hit = false;
                for entry in defaults.iter_mut() {
                    if entry.0.eq_ignore_ascii_case(ext) {
                        *entry = ((*ext).to_string(), (*ct).to_string());
                        hit = true;
                    }
                }
                if !hit {
                    defaults.push(((*ext).to_string(), (*ct).to_string()));
                }
            }
            build_content_types(&defaults, &overrides)
        }
    };
    parts.insert(MANIFEST.to_string(), rewritten);
}

fn reconcile_page_parts(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc: &Document,
    pkg: &crate::opc::Package,
) -> Result<Vec<(usize, String)>> {
    let index_dir = dir_of(&doc.pages_part);
    let rels_part = rels_part_of(&doc.pages_part);

    // Only what the opener reads: an entry with an attribute absent is
    // neither a part link nor a binding, and is never rebuilt.
    let src_entries: Vec<RelEntry> = match pkg.part(&rels_part) {
        Some(bytes) => parse_rels(bytes).into_iter().filter(|e| e.read).collect(),
        None => Vec::new(),
    };
    // Internal entries alone are bindings (#488): an external entry
    // whose target text names a page part is not that page's link, so
    // it must not make a page added at that path look already bound.
    let src_targets: Vec<String> = src_entries
        .iter()
        .filter(|e| !e.external)
        .map(|e| resolve_target(&index_dir, &e.target))
        .collect();

    let model_pages: Vec<(usize, &Page)> = doc
        .pages
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.part.is_empty())
        .collect();
    let model_parts: Vec<String> = model_pages.iter().map(|(_, p)| p.part.clone()).collect();

    // Targets compare under OPC name equivalence in BOTH directions
    // (round 10): a rel naming `PAGE1.xml` resolves to the stored
    // `page1.xml` in the MODEL, and a literal comparison used to
    // report one addition AND one removal for an unchanged page —
    // rebuilding the sidecar for nothing and losing its markup.
    let folds_contains =
        |haystack: &[String], needle: &str| haystack.iter().any(|t| t.eq_ignore_ascii_case(needle));
    let added: Vec<(usize, &Page)> = model_pages
        .iter()
        .copied()
        // A page whose REL exists but whose ZIP part does not (round
        // 8 on #361: the model keeps the rel's own path) is ADDED —
        // its part is materialized here; only a page with neither rel
        // nor part grows the relationship list.
        .filter(|(_, p)| !folds_contains(&src_targets, &p.part) || pkg.part(&p.part).is_none())
        .collect();
    // A removal candidate is an INTERNAL page link alone — the one kind
    // of relationship whose target is a page part. An external
    // relationship is not a part link: its target is a URL or a
    // reference OUTSIDE the package, and resolving it as a path used to
    // delete the real part its text happened to name (with its
    // Override) and to prune the entry itself. A relationship of
    // another type owns no page content either.
    let page_link = rel_type("page");
    let removed: Vec<String> = src_entries
        .iter()
        .filter(|e| !e.external && e.type_ == page_link)
        .map(|e| resolve_target(&index_dir, &e.target))
        .filter(|t| !folds_contains(&model_parts, t))
        .collect();

    if added.is_empty() && removed.is_empty() {
        return Ok(Vec::new());
    }

    // Parts: add new, drop removed. The insert CLAIMS the stored
    // spelling (round 9): two absent rel targets differing only by
    // case used to materialize as two fold-equivalent zip entries
    // the reader rejects.
    for (_, page) in &added {
        insert_claiming(parts, &page.part, page_xml(page).into_bytes());
    }
    for part in &removed {
        // Fold-aware removal (round 10): the stored spelling may
        // differ from the rel-path spelling.
        if let Some(stored) = parts.keys().find(|k| k.eq_ignore_ascii_case(part)).cloned() {
            parts.remove(&stored);
        }
    }

    // Pages-index rels: drop removed targets, append new pages' rIds —
    // each page's own `<Rel r:id>` child when it has one, else the same
    // synthesized rId the index was serialized with. Both writers derive
    // the rIds from [`page_index_rids`] over ONE used set: the sidecar's
    // entries, once taken over a narrower list of its own, bound a page
    // the index had named rId10 as rId2.
    let mut rids = page_index_rids(doc, &index_used_rids(pkg, &doc.pages_part));
    let mut entries: Vec<RelEntry> = src_entries
        .iter()
        // External relationships stay whatever their target says: one
        // whose text shares a removed page's path is another
        // relationship, not that page's link.
        .filter(|e| {
            e.external || {
                let t = resolve_target(&index_dir, &e.target);
                !removed.iter().any(|r| r.eq_ignore_ascii_case(&t))
            }
        })
        .cloned()
        .collect();
    // The sidecar is rewritten ONLY when a relationship actually
    // changes (round 9): materializing a missing part alone must not
    // re-serialize a healthy sidecar and drop what `RelEntry` cannot
    // represent (comments, prefix spellings, extension attributes).
    let mut rels_changed = !removed.is_empty();
    // Selections to FLIP (#489): a page whose rebind is refused because
    // its index id stays held records (true ordinal, the id of the
    // entry already naming its part) here; the caller hands the flips
    // to the index serializer, which runs after this reconcile and
    // writes the new selection.
    let mut flips: Vec<(usize, String)> = Vec::new();
    for (i, page) in &added {
        let rid = own_rid(&page.attrs, &page.children).unwrap_or_else(|| rids[*i].clone());
        // The binding this page needs may already exist (round 10):
        // an INTERNAL entry with the SELECTED id already targeting the
        // part (case-fold) needs no change at all — an external entry
        // is no binding however well its id and target match (#488).
        if entries.iter().any(|e| {
            !e.external
                && e.id == rid
                && resolve_target(&index_dir, &e.target).eq_ignore_ascii_case(&page.part)
        }) {
            continue;
        }
        // The source rel may already name this target (round 8: the
        // part was missing, not the relationship) — no duplicate
        // relationship. When the id the INDEX names differs from the
        // sidecar's, the existing entry is REBOUND (round 9) — unless
        // another index entry still selects that id (round 10): the
        // page keeps its honest unresolved warning instead of
        // orphaning the other entry's binding. Names compare under
        // OPC equivalence, and INTERNAL entries alone are rebinding
        // candidates (#488): an external one whose target text names
        // the part stays untouched — Id and TargetMode unchanged —
        // and the page takes the append path below under a free id
        // (the synthesis floor counts every entry the opener reads,
        // externals included).
        match entries.iter().position(|e| {
            !e.external && resolve_target(&index_dir, &e.target).eq_ignore_ascii_case(&page.part)
        }) {
            Some(pos) => {
                let held = entries[pos].id.clone();
                if rids.iter().any(|r| r != &rid && r == &held) {
                    continue;
                }
                // Nor onto an id another SURVIVING entry already holds
                // for a different target: the sidecar would carry two
                // relationships under one id, and the opener resolves
                // the first. The rebind is refused — and the INDEX
                // flips instead (#489): the entry found above already
                // names this page's part, and the first guard just
                // proved no other selection points at its id, so the
                // page's own selection moves to that id and the page
                // reopens from the part written for it instead of
                // silently showing the old part's contents. The
                // sidecar keeps its bytes — the id stays where the
                // source package held it. `rids` is updated too, so a
                // later page's first guard sees the new selection; the
                // flip cannot move a synthesized id (one sits past
                // every stored entry's), and it cannot disturb the
                // synthesis floor — both the old and the new own id
                // are stored entry ids, at or below the floor.
                if entries
                    .iter()
                    .enumerate()
                    .any(|(j, e)| j != pos && e.id == rid)
                {
                    rids[*i] = held.clone();
                    flips.push((*i, held));
                    continue;
                }
                if entries[pos].id != rid {
                    entries[pos].id = rid;
                    rels_changed = true;
                }
            }
            None => {
                // The append carries the same id rule as the rebind
                // above (#488 review): an own rid a SURVIVING entry
                // already holds — an external one, or an internal one
                // bound elsewhere — cannot be honored without two
                // relationships under one id, and the page keeps its
                // honest unresolved warning instead. (dc's own
                // commands allocate past every stored Id, externals
                // included, so they never name one.)
                if entries.iter().any(|e| e.id == rid) {
                    continue;
                }
                entries.push(RelEntry {
                    id: rid,
                    type_: rel_type("page"),
                    target: relative_target(&index_dir, &page.part),
                    external: false,
                    read: true,
                });
                rels_changed = true;
            }
        }
    }
    if rels_changed {
        insert_claiming(parts, &rels_part, build_rels(&entries));
    }

    // Content types: drop overrides of removed parts, add for new
    // pages. A manifest the reader cannot recognize is an ERROR here,
    // not a silent skip (CodeRabbit round 3 on #490): the page parts
    // and relationships above are the model's to write, and a save
    // that left the manifest as stored would report success over a
    // package whose new pages carry no content type. Unless the save
    // needs NOTHING from it (CodeRabbit on PR #602): every addition
    // already declared right, nothing to strip — the manifest keeps
    // its bytes and the save succeeds.
    let ct_bytes = parts.get("[Content_Types].xml").cloned().ok_or_else(|| {
        anyhow::anyhow!("cannot declare the added pages: [Content_Types].xml is missing")
    })?;
    let (defaults, mut overrides) = match parse_content_types(&ct_bytes) {
        Some(parsed) => parsed,
        None => {
            let maps = opener_manifest(&ct_bytes).ok_or_else(|| {
                anyhow::anyhow!(
                    "cannot declare the added pages: [Content_Types].xml is not recognized — \
                     the stored manifest carries markup a rebuild would drop"
                )
            })?;
            // A removal owes the manifest nothing when it names no
            // Override to prune (CodeRabbit on PR #602): a part
            // covered only by a Default — or by nothing — leaves the
            // manifest correct as stored, and the deletion must not
            // fail on markup it never needed to touch.
            let removal_prunes = removed.iter().any(|r| {
                maps.overrides
                    .contains_key(&r.trim_start_matches('/').to_ascii_lowercase())
            });
            if !removal_prunes
                && added
                    .iter()
                    .all(|(_, page)| override_declared(&maps, &page.part, CT_PAGE) == Some(true))
            {
                return Ok(flips); // nothing the manifest still owes this save
            }
            anyhow::bail!(
                "cannot declare the added pages: [Content_Types].xml is not recognized — \
                 the stored manifest carries markup a rebuild would drop"
            )
        }
    };
    overrides.retain(|(part, _)| {
        let name = part.trim_start_matches('/');
        !removed.iter().any(|r| r.eq_ignore_ascii_case(name))
    });
    for (_, page) in &added {
        ensure_override(&mut overrides, &page.part, CT_PAGE);
    }
    let built = build_content_types(&defaults, &overrides);
    parts.insert("[Content_Types].xml".to_string(), built);
    Ok(flips)
}

const CT_MASTER: &str = "application/vnd.ms-visio.master+xml";
const CT_MASTERS: &str = "application/vnd.ms-visio.masters+xml";

/// Materialize/drop master parts for masters added or removed
/// relative to the source package (ImportMaster, #84) — the
/// masters-index analog of `reconcile_page_parts`. An imported master
/// arrives with a document-unique part name and no borrowed `<Rel>`
/// child; its rId is assigned here. Master *removal* (a future command
/// would need it) works the same way as page removal.
fn reconcile_master_parts(
    parts: &mut BTreeMap<String, Vec<u8>>,
    doc: &Document,
    pkg: &crate::opc::Package,
) -> Result<Vec<(usize, String)>> {
    let Some(mp) = effective_masters_part(doc) else {
        return Ok(Vec::new());
    };
    let mp = &mp;
    let index_dir = dir_of(mp);
    let rels_part = rels_part_of(mp);

    // Only what the opener reads, as in the pages loop.
    let src_entries: Vec<RelEntry> = match pkg.part(&rels_part) {
        Some(bytes) => parse_rels(bytes).into_iter().filter(|e| e.read).collect(),
        None => Vec::new(),
    };
    // Internal entries alone are bindings, as in the pages loop
    // (#488): an external entry naming an imported master's part is
    // not that master's link.
    let src_targets: Vec<String> = src_entries
        .iter()
        .filter(|e| !e.external)
        .map(|e| resolve_target(&index_dir, &e.target))
        .collect();

    let model_masters: Vec<(usize, &Master)> = doc
        .masters
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.part.is_empty())
        .collect();
    let model_parts: Vec<String> = model_masters.iter().map(|(_, m)| m.part.clone()).collect();

    // Same folded target comparison as pages (round 10 — see that
    // loop): a rel spelling the target case-variant from the stored
    // part must not count as one addition AND one removal.
    let folds_contains =
        |haystack: &[String], needle: &str| haystack.iter().any(|t| t.eq_ignore_ascii_case(needle));
    let added: Vec<(usize, &Master)> = model_masters
        .iter()
        .copied()
        // Same as pages (round 8): a master whose rel exists but whose
        // ZIP part does not is materialized, not skipped.
        .filter(|(_, m)| !folds_contains(&src_targets, &m.part) || pkg.part(&m.part).is_none())
        .collect();
    // Same as pages: a removal candidate is an INTERNAL master link
    // alone; an external relationship, or one of another type, owns no
    // master part however much its target resembles a package path.
    let master_link = rel_type("master");
    let removed: Vec<String> = src_entries
        .iter()
        .filter(|e| !e.external && e.type_ == master_link)
        .map(|e| resolve_target(&index_dir, &e.target))
        .filter(|t| !folds_contains(&model_parts, t))
        .collect();

    if added.is_empty() && removed.is_empty() {
        return Ok(Vec::new());
    }

    // Same fold-claiming materialization as the pages loop (round 9).
    for (_, m) in &added {
        insert_claiming(parts, &m.part, master_xml(m).into_bytes());
    }
    for part in &removed {
        if let Some(stored) = parts.keys().find(|k| k.eq_ignore_ascii_case(part)).cloned() {
            parts.remove(&stored);
        }
    }

    // Same agreement as the pages rels: rIds without their own `<Rel>`
    // child are the ones the index was serialized with, both writers
    // drawing the used set from one function.
    let mut rids = master_index_rids(doc, &index_used_rids(pkg, mp));
    let mut entries: Vec<RelEntry> = src_entries
        .iter()
        // External relationships stay, as in the pages loop.
        .filter(|e| {
            e.external || {
                let t = resolve_target(&index_dir, &e.target);
                !removed.iter().any(|r| r.eq_ignore_ascii_case(&t))
            }
        })
        .cloned()
        .collect();
    // Rewrite only on an actual relationship change (round 9 — see
    // the pages loop); a target-matching entry with a different id is
    // REBOUND to the id the index names (guarded as in pages,
    // round 10).
    let mut rels_changed = !removed.is_empty();
    // Flips recorded for the index serializer, as in the pages loop
    // (#489).
    let mut flips: Vec<(usize, String)> = Vec::new();
    for (i, m) in &added {
        let rid = own_rid(&m.attrs, &m.children).unwrap_or_else(|| rids[*i].clone());
        // Internal entries alone, as in the pages loop (#488): the
        // skip and the rebind search both ignore an external entry
        // however well its id or target matches, so it keeps its Id
        // and TargetMode and the master takes the append path under a
        // free id.
        if entries.iter().any(|e| {
            !e.external
                && e.id == rid
                && resolve_target(&index_dir, &e.target).eq_ignore_ascii_case(&m.part)
        }) {
            continue;
        }
        match entries.iter().position(|e| {
            !e.external && resolve_target(&index_dir, &e.target).eq_ignore_ascii_case(&m.part)
        }) {
            Some(pos) => {
                let held = entries[pos].id.clone();
                if rids.iter().any(|r| r != &rid && r == &held) {
                    continue;
                }
                // Nor onto an id another surviving entry already holds
                // (see the pages loop) — and the INDEX flips instead,
                // exactly as there (#489): the entry found above names
                // this master's part and no other selection points at
                // its id, so the master's own selection moves to that
                // id and it reopens from its own part.
                if entries
                    .iter()
                    .enumerate()
                    .any(|(j, e)| j != pos && e.id == rid)
                {
                    rids[*i] = held.clone();
                    flips.push((*i, held));
                    continue;
                }
                if entries[pos].id != rid {
                    entries[pos].id = rid;
                    rels_changed = true;
                }
            }
            None => {
                // Same id rule as the pages append (#488 review): an
                // own rid a surviving entry already holds is not
                // honored — no two relationships under one id — and
                // the master keeps its honest unresolved warning.
                if entries.iter().any(|e| e.id == rid) {
                    continue;
                }
                entries.push(RelEntry {
                    id: rid,
                    type_: rel_type("master"),
                    target: relative_target(&index_dir, &m.part),
                    external: false,
                    read: true,
                });
                rels_changed = true;
            }
        }
    }
    if rels_changed {
        insert_claiming(parts, &rels_part, build_rels(&entries));
    }

    // Same rule as the pages reconcile (CodeRabbit round 3 on #490):
    // a manifest the reader cannot recognize is an ERROR, not a
    // silent skip — the save would report success over a package
    // whose new masters carry no content type. And the same
    // have-check out (CodeRabbit on PR #602): every addition and the
    // index already declared right, nothing to strip — the manifest
    // keeps its bytes and the save succeeds.
    let ct_bytes = parts.get("[Content_Types].xml").cloned().ok_or_else(|| {
        anyhow::anyhow!("cannot declare the added masters: [Content_Types].xml is missing")
    })?;
    let (defaults, mut overrides) = match parse_content_types(&ct_bytes) {
        Some(parsed) => parsed,
        None => {
            let maps = opener_manifest(&ct_bytes).ok_or_else(|| {
                anyhow::anyhow!(
                    "cannot declare the added masters: [Content_Types].xml is not recognized — \
                     the stored manifest carries markup a rebuild would drop"
                )
            })?;
            // The same removal rule as the pages reconcile (CodeRabbit
            // on PR #602): a removal naming no Override to prune owes
            // the manifest nothing.
            let removal_prunes = removed.iter().any(|r| {
                maps.overrides
                    .contains_key(&r.trim_start_matches('/').to_ascii_lowercase())
            });
            if !removal_prunes
                && added
                    .iter()
                    .all(|(_, m)| override_declared(&maps, &m.part, CT_MASTER) == Some(true))
                && override_declared(&maps, mp, CT_MASTERS) == Some(true)
            {
                return Ok(flips); // nothing the manifest still owes this save
            }
            anyhow::bail!(
                "cannot declare the added masters: [Content_Types].xml is not recognized — \
                 the stored manifest carries markup a rebuild would drop"
            )
        }
    };
    overrides.retain(|(part, _)| {
        let name = part.trim_start_matches('/');
        !removed.iter().any(|r| r.eq_ignore_ascii_case(name))
    });
    for (_, m) in &added {
        ensure_override(&mut overrides, &m.part, CT_MASTER);
    }
    // The index part's own override: the fresh path's
    // content_types_xml writes it; a synthesized index (the
    // package shipped without one) reaches the retained path only
    // through here.
    ensure_override(&mut overrides, mp, CT_MASTERS);
    let built = build_content_types(&defaults, &overrides);
    parts.insert("[Content_Types].xml".to_string(), built);
    Ok(flips)
}

// ---------------------------------------------------------------------------
// Canonical form (round-trip verification)
// ---------------------------------------------------------------------------

/// Deterministic canonical form of an XML part for equality checks:
/// - XML declaration, comments, PIs dropped; whitespace-only text
///   dropped only when ADJACENT TO MARKUP (indentation) and kept
///   between character data (#522);
/// - attributes sorted by name, values unescaped then uniformly re-escaped;
/// - empty elements normalized to the expanded `<n></n>` form;
/// - CDATA and escaped text normalized to the same escaped form.
pub fn canonical_form(bytes: &[u8]) -> String {
    use quick_xml::events::Event;

    let owned = String::from_utf8_lossy(bytes).into_owned();
    let s = owned.trim_start_matches('\u{feff}');
    let mut r = quick_xml::Reader::from_str(s);
    let mut out = String::new();
    let mut buf = Vec::new();
    // #522: an XML-whitespace-only text node is indentation only when
    // it is adjacent to element markup — the previous event was
    // Start/Empty/End (or the document start) or the next one is (or
    // it is the end of input). Between two character-data events —
    // text, a general reference, CDATA — it is character data itself
    // and must survive: dropping it made `a&amp; &amp;b` canonically
    // EQUAL to `a&amp;&amp;b` (a false PASS) and a re-spelled
    // CDATA/escaped pair canonically UNEQUAL (a false FAIL). The left
    // neighbor is the running `prev_chardata` over the CANONICAL
    // stream (a dropped node leaves it untouched — it is not in the
    // stream); the right needs one event of lookahead, so a
    // whitespace-only node with a character-data left neighbor is
    // held back for the next event to
    // settle. Comments, declarations and PIs are TRANSPARENT: dropped
    // from the output, but a document that differs only in them must
    // canonicalize identically, so they neither settle a held node
    // nor reset the left-neighbor flag.
    let mut prev_chardata = false;
    let mut held: Option<String> = None;
    // A comment or PI has split the held whitespace run since it was
    // held — comments are not in the canonical stream, so the split
    // isn't either: the runs accumulate (`held` grows) until a real
    // event settles the whole.
    let mut comment_between = false;
    loop {
        buf.clear();
        match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                settle_held(&mut out, &mut held, false);
                canon_tag(&mut out, &e, false);
                prev_chardata = false;
            }
            Ok(Event::Empty(e)) => {
                settle_held(&mut out, &mut held, false);
                canon_tag(&mut out, &e, true);
                prev_chardata = false;
            }
            Ok(Event::End(e)) => {
                settle_held(&mut out, &mut held, false);
                out.push_str("</");
                out.push_str(e.name().as_ref());
                out.push('>');
                prev_chardata = false;
            }
            Ok(Event::Text(t)) => {
                push_chardata(
                    &mut out,
                    &mut held,
                    &mut prev_chardata,
                    &mut comment_between,
                    t.as_ref().to_string(),
                );
            }
            Ok(Event::GeneralRef(r)) => {
                // Decoded completely — the crate's `unescape` stops a
                // long reference after eleven bytes and mis-reads it. A
                // reference XML does not define stays as written.
                let txt = match crate::parse::decode_reference(r.as_ref()) {
                    Ok(c) => c.to_string(),
                    Err(_) => format!("&{};", r.as_ref()),
                };
                push_chardata(
                    &mut out,
                    &mut held,
                    &mut prev_chardata,
                    &mut comment_between,
                    txt,
                );
            }
            Ok(Event::CData(t)) => {
                push_chardata(
                    &mut out,
                    &mut held,
                    &mut prev_chardata,
                    &mut comment_between,
                    t.as_ref().to_string(),
                );
            }
            Ok(Event::Eof) | Err(_) => {
                settle_held(&mut out, &mut held, false);
                break;
            }
            // Comments, declarations and PIs (the DocType included):
            // transparent — dropped from the output, and a held
            // whitespace run stays pending across them.
            _ => {
                if held.is_some() {
                    comment_between = true;
                }
            }
        }
    }
    out
}

/// Emit the held whitespace-only node when the arriving event is
/// character data, drop it when it is markup — the #522 right-hand
/// half of the adjacency rule.
fn settle_held(out: &mut String, held: &mut Option<String>, next_chardata: bool) {
    if let Some(ws) = held.take() {
        if next_chardata {
            out.push_str(&ws);
        }
    }
}

/// One character-data run (text, a decoded reference, CDATA content)
/// under the #522 adjacency rule, judged against the CANONICAL stream
/// — the left neighbor is the last EMITTED or HELD run, so a blank
/// node dropped as indentation is not in the stream and never flanks
/// what follows it, and comments are not in the stream either, so a
/// run they split ACCUMULATES into the held one and the OUTER
/// neighbors judge the whole (`a&amp; <!--c--> ` drops both spaces
/// like `a&amp;  `; without the accumulate, the second run flushed
/// the first and the pair rejected a valid round trip). XML-
/// whitespace-only content — the four characters XML calls
/// whitespace, never Rust's Unicode `trim` (U+00A0 and friends are
/// character data to XML) — with a character-data left neighbor is
/// held for the next event to settle; with a markup left neighbor it
/// is indentation and drops outright. Any other content settles a
/// held predecessor the same way and is emitted.
fn push_chardata(
    out: &mut String,
    held: &mut Option<String>,
    prev_chardata: &mut bool,
    comment_between: &mut bool,
    txt: String,
) {
    if crate::parse::is_xml_whitespace(txt.as_bytes()) {
        if *prev_chardata {
            if *comment_between && held.is_some() {
                if let Some(ws) = held.as_mut() {
                    ws.push_str(&esc_text(&txt));
                }
            } else {
                settle_held(out, held, true);
                *held = Some(esc_text(&txt));
                *comment_between = false;
            }
        }
        // A markup-left blank node drops as indentation and leaves the
        // flags alone — it is not in the canonical stream.
    } else {
        settle_held(out, held, true);
        out.push_str(&esc_text(&txt));
        *prev_chardata = true;
    }
}

fn canon_tag(out: &mut String, e: &quick_xml::events::BytesStart<'_>, empty: bool) {
    out.push('<');
    out.push_str(e.name().as_ref());
    let mut attrs: Vec<(String, String)> = e
        .attributes()
        .flatten()
        .map(|a| {
            (
                a.key.as_ref().to_string(),
                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .unwrap_or_default()
                    .into_owned(),
            )
        })
        .collect();
    attrs.sort();
    for (k, v) in attrs {
        out.push(' ');
        out.push_str(&k);
        out.push_str("=\"");
        out.push_str(&esc_attr(&v));
        out.push('"');
    }
    out.push('>');
    if empty {
        out.push_str("</");
        out.push_str(e.name().as_ref());
        out.push('>');
    }
}
