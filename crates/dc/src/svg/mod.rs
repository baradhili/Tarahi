//! SVG rendering backend (the first `Canvas` implementation).
//!
//! Coordinate mapping (Analysis doc 06): VSDX stores inches with origin
//! bottom-left and Y up; SVG is Y down. Each shape becomes a `<g>` with the
//! XForm transform
//!   translate(PinX, PageH-PinY) rotate(-Angle) scale(FlipX,FlipY)
//!   translate(-LocPinX, +LocPinY)
//! applied to geometry whose local Y is negated at path-build time.

use vsdx::model::Sheet;
use vsdx::{Cell, Document, Row, Shape};

const PX_PER_IN: f64 = 96.0;

mod affine;
mod ink;
mod jumps;
mod justify;
mod master;
mod page;
mod shape_layer;
#[cfg(test)]
mod tests;
mod text;

// Stable re-exports: every path under `svg::` keeps resolving exactly as
// before the split — the named `pub use`s are the public API, and the
// crate-level globs carry the crate-internal helpers to the sibling
// modules (a `pub` glob cannot re-export less-visible items).
// (ink, master, and page carry no crate-only items — their `pub`
// items are re-exported by name below.)
pub(crate) use affine::*;
pub(crate) use jumps::*;
pub(crate) use justify::line_justifiable;
pub(crate) use shape_layer::*;
pub(crate) use text::*;

pub use affine::{page_point_to_parent_local, parent_local_point_to_page, shape_page_rect, Affine};
pub use ink::{shape_ink_bounds, shape_ink_bounds_focused, subtree_ink_boxes};
pub use jumps::{backdrop_color_at, jump_normal, BackdropIndex};
pub use master::{render_master, render_masters};
pub use page::{
    render_page, render_page_export, render_page_no_text, render_page_scoped,
    render_page_selection, render_page_with,
};
pub use shape_layer::{
    arrow_sample, dasharray_geometry, layer_render_floored_a_stroke, layer_render_min_stroke_in,
    render_shape_layer, render_shape_layer_opts, render_shape_layer_opts_culled, sample_stroke_in,
    stroke_floor_in, HeadPart, ARROW_MAX_REACH_UNITS,
};
pub use text::{
    family_renders_named, greeked_count, paragraph_base_rtl, text_block, text_block_page_rect,
    text_first_baseline, toggle_rtl_marks, BulletGlyph, BulletSpec, TextBlock, TEXT_GREEK_PX,
};

// Shared leaf helpers used across the submodules.
/// Resolve a color-ish cell to `#rrggbb`.
/// Resolve a color cell for rendering: literal hex / document palette,
/// or — when the cell's formula is a THEMEVAL("VariantColorN") — the
/// theme's variant color (Visio evaluates the formula, not the cached
/// palette-index V, for themed shapes).
/// One color cell's stored value as `#rrggbb` — the shared mapping
/// behind the fill, line, and TEXT color paths (#73): a `#…` hex
/// string verbatim, a palette/document-table index, or a THEMEVAL
/// variant formula. Unresolvable values fall to black.
fn color_value(doc: &Document, v: &str, f: Option<&str>) -> String {
    if let Some(f) = f {
        if f.contains("THEMEVAL") {
            for n in 1..=8 {
                if f.contains(&format!("VariantColor{n}")) {
                    let variants = doc.theme_variant_colors();
                    if let Some(col) = variants.get(n - 1) {
                        return col.clone();
                    }
                }
            }
            // THEMEVAL with no variant we model: fall through to V
        }
    }
    let v = v.trim();
    if v.starts_with('#') {
        v.to_string()
    } else {
        match v.parse::<i64>() {
            Ok(idx) => doc.color(idx).cloned().unwrap_or_else(|| palette(idx)),
            Err(_) => "#000000".into(),
        }
    }
}

/// [`color_value`] with the page theme armed (GitHub #392): a cell the
/// page-aware walk resolved as `V='Themed'`, or any THEMEVAL-bearing
/// formula, evaluates against the page's scheme — Visio evaluates the
/// formula, the cached V is the THEME-LESS fallback the file carried.
/// `None` (master contact sheets carry no page) means theme-less, as
/// does an unresolving page theme or a formula that cannot be
/// substituted/evaluated: the output is exactly [`color_value`]'s then.
/// `shape` is the cell's owner and `chain` its ancestors — together
/// they decide `ISTHEMED()` (#657).
pub(crate) fn color_value_themed(
    doc: &Document,
    page: Option<&vsdx::Page>,
    shape: &vsdx::model::Shape,
    chain: &[&vsdx::model::Shape],
    cell: &str,
    v: &str,
    f: Option<&str>,
) -> String {
    themed_color_opt(doc, page, shape, chain, cell, v, f).unwrap_or_else(|| color_value(doc, v, f))
}

/// Resolve ONE colour cell to `#rrggbb` — the exact color the renderer
/// would paint for the stored (`v`, `f`) pair on `cell` (#454 C2, the
/// public single-cell resolver over the private themed walk). `v` is
/// the cell's cached value (hex literal, palette/document-table index,
/// or the `Themed` marker), `f` its formula when it carries one. The
/// cell NAME decides the slot for a `Themed` cell (`FillForegnd`/
/// `LineColor` draw accent1, `Color` lt1) and only THEMEVAL-bearing
/// formulas re-evaluate against the page's scheme — everything else
/// keeps the cached `V`, byte-for-byte the render walk's law.
/// `shape` is the cell's owner and `chain` its ancestors (the same
/// arguments [`Document::resolve_cell`] takes).
pub fn resolve_color_cell(
    doc: &Document,
    page: Option<&vsdx::Page>,
    shape: &vsdx::model::Shape,
    chain: &[&vsdx::model::Shape],
    cell: &str,
    v: &str,
    f: Option<&str>,
) -> String {
    color_value_themed(doc, page, shape, chain, cell, v, f)
}

/// [`resolve_color_cell`] for a colour cell found BY NAME through the
/// page-aware walk (the sheet-level Fill/Line/Text cells): resolves
/// the cell where the themed render resolves it — instance, master,
/// style cascade — and falls to the no-color palette entry when
/// nothing answers. Section row cells (`Character`'s `Color`) are not
/// sheet cells; read the row and call [`resolve_color_cell`] with the
/// row cell's `v`/`f`.
pub fn resolve_color_cell_named(
    doc: &Document,
    page: Option<&vsdx::Page>,
    shape: &vsdx::model::Shape,
    chain: &[&vsdx::model::Shape],
    cell: &str,
) -> String {
    themed_color_string(doc, page, shape, chain, cell)
}

/// The theme evaluation behind [`color_value_themed`], as an Option:
/// `Some` when the page theme answers this cell's color, `None` when
/// the caller keeps the cached V — or drops the cell outright (the
/// gradient stop walk drops a themed stop the theme cannot resolve,
/// never painting a black stand-in). A `V='Themed'` cell the page-aware
/// walk returned, or any THEMEVAL-bearing formula, evaluates against
/// the page's scheme; everything else is `None`.
pub(crate) fn themed_color_opt(
    doc: &Document,
    page: Option<&vsdx::Page>,
    shape: &vsdx::model::Shape,
    chain: &[&vsdx::model::Shape],
    cell: &str,
    v: &str,
    f: Option<&str>,
) -> Option<String> {
    if !page.is_some_and(|p| doc.page_theme_resolves(p)) {
        return None;
    }
    // #657 (PR #659 round): `ISTHEMED()` resolves from the SHAPE's
    // effective theme state, not the page's bare "a theme exists" —
    // and the index rides the SAME chain-aware resolver the color
    // cell did. A shape CAN carry its own Theme Properties row (the
    // timeline corpus sample's shape carries the full set at 33); an
    // instance's own `F='Inh'` row is a CACHE, not a value — the
    // resolver skips it in favor of the master's row, so a stale `0`
    // snapshot cached from a different master state no longer opts
    // the shape out of its theme. An explicit local 0 still does; a
    // shape with no row of its own falls to the page's, which the
    // gate above already proved themed.
    let themed = match ["ColorSchemeIndex", "ThemeIndex"]
        .into_iter()
        .find_map(|n| doc.resolve_cell(shape, chain, n).and_then(|c| c.numeric()))
    {
        Some(v) => v > 0.0,
        None => true,
    };
    let themed_v = v.trim().eq_ignore_ascii_case("Themed");
    let has_themeval = f.is_some_and(|f| f.contains("THEMEVAL"));
    if themed_v && !has_themeval {
        // `F='Inh'` Themed rows carry no formula of their own —
        // the cell NAME is what maps to the theme property (the
        // #392 witnessed chain: `FillForegnd`/`LineColor` inherit
        // `F='Inh'` through the in-between styles onto the Theme
        // style's cells).
        return cell_theme_prop(cell).and_then(|p| theme_slot_color(doc, p));
    }
    if has_themeval {
        // No cell environment: the witnessed theme formulas
        // (`GUARD(IF(ISTHEMED(),TINT(THEMEVAL("FillColor"),20)),…)`)
        // reference no shape cells, and anything else fails the
        // evaluation into the caller's V fallback.
        let env = vsdx::formula::Env::new();
        return theme_formula_color(doc, cell, f.unwrap_or(""), &env, themed);
    }
    None
}

/// The theme property a cell NAME resolves to for the no-arg form
/// (`V='Themed' F='THEMEVAL()'` — the Theme style's cells; #392
/// witness: `FillForegnd`/`LineColor` draw accent1, the Character
/// row's `Color` draws TextColor → lt1 `FEFFFF`, the Theme-style
/// gradient stop draws the fill's first stop). Pattern-class cells are
/// deliberately absent: they are numeric, and their reads keep landing
/// on the No Style solid value (1) through the plain walk.
fn cell_theme_prop(cell: &str) -> Option<&'static str> {
    match cell {
        "FillForegnd" | "LineColor" | "GradientStopColor" => Some("accentcolor"),
        "Color" => Some("textcolor"),
        _ => None,
    }
}

/// One THEMEVAL property name → the scheme slot's `#rrggbb` (#392).
/// The MS-VSDX direct-name table (numbers 1–8, dark/light,
/// accentcolor/N, backgroundcolor) plus the plain-default selector
/// properties the witnessed cells map through (`FillColor`/`LineColor`
/// → accent1 — the fill and line oracles; `TextColor` → lt1 — the
/// white-label witness). Quick-style MATRICES that modulate these
/// defaults are a separate layer (#167) and are not faked here. Names
/// arrive lower-cased and trimmed; numeric selectors select by VALUE
/// (`03` matches `3` — integer literals carry leading zeros legally).
fn theme_slot_color(doc: &Document, prop: &str) -> Option<String> {
    // `#` + exactly six ASCII hex digits. The theme parsers validate
    // slot/variant values by BYTE length only (6 bytes), so a
    // multibyte `srgbClr val` in malformed theme XML can masquerade as
    // one — and every consumer of this result slices `hex[1..3]` bytes,
    // which a non-boundary cut panics on. Unvalidated → the fallback.
    let hex = |s: &Option<String>| {
        s.clone()
            .filter(|c| {
                c.starts_with('#') && c.len() == 7 && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
            })
            .map(|c| c.to_ascii_uppercase())
    };
    let canonical;
    let prop = if !prop.is_empty() && prop.chars().all(|c| c.is_ascii_digit()) {
        canonical = prop.parse::<u32>().ok()?.to_string();
        &canonical
    } else {
        prop
    };
    let scheme = doc.theme_scheme_colors();
    match prop {
        "1" | "dark" => hex(&scheme.dk1),
        "2" | "light" => hex(&scheme.lt1),
        "3" | "accentcolor" | "fillcolor" | "linecolor" => hex(&scheme.accent1),
        "4" | "accentcolor2" => hex(&scheme.accent2),
        "5" | "accentcolor3" => hex(&scheme.accent3),
        "6" | "accentcolor4" => hex(&scheme.accent4),
        "7" | "accentcolor5" => hex(&scheme.accent5),
        "8" | "accentcolor6" => hex(&scheme.accent6),
        "backgroundcolor" => hex(&scheme.bkgnd),
        "textcolor" => hex(&scheme.lt1),
        // The palette grid's Text 2 / Background 2 columns (#454): the
        // OOXML dk2/lt2 slots the scheme parser already carries, under
        // the Dark/Light naming the first two columns use. No Visio
        // pick formula witnesses these selectors (the legacy record
        // set has no text-2/background-2 fields) — chosen, unwitnessed,
        // recorded in the C0 note.
        "dark2" => hex(&scheme.dk2),
        "light2" => hex(&scheme.lt2),
        p if p.starts_with("variantcolor") => p
            .strip_prefix("variantcolor")
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| (1..=8).contains(n))
            .and_then(|n| doc.theme_variant_colors().get(n - 1).cloned())
            .and_then(|c| hex(&Some(c))),
        _ => None,
    }
}

/// Evaluate a THEMEVAL-bearing cell formula against the page theme
/// (#392): every `THEMEVAL("Prop"[, fallback])` in the text is
/// replaced with the resolved slot color as an RGB literal (an
/// unresolvable property substitutes its fallback expression; with no
/// fallback the whole evaluation gives up), `ISTHEMED()` becomes the
/// SHAPE's effective theme state (`themed` — #657: a shape carrying
/// its own `ColorSchemeIndex` 0 on a themed page is NOT themed), and
/// `SETATREFEXPR(…)` wrappers unwrap to their expression — the
/// formula engine already evaluates the rest (`GUARD`, `IF`,
/// `TINT`/`SHADE`, `RGB`), which is what the shipped masters'
/// theme-conditional stop and fill formulas need. `None` when anything
/// fails to substitute or evaluate — the caller keeps the cached V.
fn theme_formula_color(
    doc: &Document,
    cell: &str,
    f: &str,
    env: &vsdx::formula::Env,
    themed: bool,
) -> Option<String> {
    let substituted = substitute_theme_formula(doc, f, cell, env, themed)?;
    let n = vsdx::formula::eval(&substituted, env).ok()?.as_f64()?;
    // A packed color fills exactly 24 bits: anything NaN, negative, or
    // past 0xFFFFFF is not a color — `None` keeps the cached V (and a
    // themed gradient stop DROPS) rather than painting a bit-wrapped
    // or zeroed black stand-in.
    if !n.is_finite() || !(0.0..=16_777_215.0).contains(&n) {
        return None;
    }
    // #657: within the ceiling, the EVALUATOR's own color convention
    // decodes the number — 0–23 are palette INDICES (index 1 is white;
    // packing them as `(r<<16)|(g<<8)|b` painted `IF(1,1,…)` results
    // like index 1 as the near-black `#000001`), ≥24 the packed
    // literal. One decoder for the engine and the renderer, never two
    // conventions drifting.
    let [r, g, b] = vsdx::formula::color_channels(n)?;
    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

/// The text rewrite behind [`theme_formula_color`]. Keywords are
/// matched as written (Visio formulas are upper-case) — OUTSIDE quoted
/// string literals, at identifier boundaries, and followed by the
/// call's `(` (#657: `find_theme_keyword`); string literals are data,
/// never a place to rewrite.
fn substitute_theme_formula(
    doc: &Document,
    f: &str,
    cell: &str,
    env: &vsdx::formula::Env,
    themed: bool,
) -> Option<String> {
    let mut out = String::with_capacity(f.len());
    let mut rest = f;
    loop {
        let Some((p, kw)) = find_theme_keyword(rest) else {
            out.push_str(rest);
            return Some(out);
        };
        out.push_str(&rest[..p]);
        let mut after = rest[p + kw.len()..].trim_start();
        match kw {
            "THEMEVAL" => {
                after = after.strip_prefix('(')?;
                let (sel, fallback, len) = parse_themeval_args(after)?;
                let lowered;
                let slot = match sel {
                    // No argument at all: the no-arg form — the cell
                    // name carries the property (the Theme style's
                    // cells). Unresolvable, the whole rewrite gives up
                    // (the caller keeps its V, the gradient walk drops
                    // the cell).
                    Selector::None => cell_theme_prop(cell).and_then(|p| theme_slot_color(doc, p)),
                    Selector::Name(n) => {
                        lowered = n.to_lowercase();
                        theme_slot_color(doc, &lowered)
                    }
                    // A value expression (THEMEVAL(2+3)): rewritten like
                    // any formula first (a nested THEMEVAL inside the
                    // selector resolves; plain arithmetic passes
                    // through unchanged), then the engine evaluates it;
                    // the INTEGRAL 1–8 result selects the slot (#657:
                    // the documented numeric domain — 8.4 is the
                    // invalid-selector FALLBACK, never 8 rounded up).
                    Selector::Expr(e) => substitute_theme_formula(doc, e, cell, env, themed)
                        .and_then(|e| vsdx::formula::eval(&e, env).ok())
                        .and_then(|v| v.as_f64())
                        .filter(|n| n.is_finite() && n.fract() == 0.0 && (1.0..=8.0).contains(n))
                        .and_then(|n| theme_slot_color(doc, &format!("{n:.0}"))),
                };
                let replacement = match slot {
                    // `#RRGGBB` → `RGB(r,g,b)` — the engine evaluates
                    // the surrounding arithmetic (`TINT`, `SHADE`, …).
                    Some(hex) => {
                        let r = u8::from_str_radix(&hex[1..3], 16).ok()?;
                        let g = u8::from_str_radix(&hex[3..5], 16).ok()?;
                        let b = u8::from_str_radix(&hex[5..7], 16).ok()?;
                        format!("RGB({r},{g},{b})")
                    }
                    // Unresolvable property: the fallback expression
                    // stands in (it may itself carry THEMEVAL calls).
                    // Parenthesized: a compound fallback (`1+2`) must
                    // keep its grouping inside the host expression.
                    None => {
                        let fb = substitute_theme_formula(doc, fallback.trim(), cell, env, themed)?;
                        format!("({fb})")
                    }
                };
                out.push_str(&replacement);
                rest = &after[len..];
            }
            "ISTHEMED" => {
                after = after.strip_prefix('(')?.trim_start();
                after = after.strip_prefix(')')?;
                // The SHAPE's effective theme state (#657) — a
                // member of a themed page without an opt-out, a
                // page-theming member with one (its own index 0).
                out.push(if themed { '1' } else { '0' });
                rest = after;
            }
            "SETATREFEXPR" => {
                after = after.strip_prefix('(')?;
                let close = matching_paren(after)?;
                // The wrapper is transparent (SETATREFEXPR(x) evaluates
                // x) but NOT removable: the parentheses are the
                // expression's grouping inside the host (`*2` binds the
                // whole argument, not its last term).
                let inner = substitute_theme_formula(doc, &after[..close], cell, env, themed)?;
                out.push('(');
                out.push_str(&inner);
                out.push(')');
                rest = &after[close + 1..];
            }
            _ => unreachable!("keyword comes from the fixed list above"),
        }
    }
}

/// The earliest theme-function keyword in `f` OUTSIDE quoted string
/// literals, at identifier boundaries, and followed by the call's `(`
/// (#657). The raw substring search this replaces matched inside
/// string data — `IF("ISTHEMED()"="1",THEMEVAL(…),RGB(0,255,0))` had
/// its condition rewritten to `"1"="1"`, flipping the branch the
/// author pinned — and matched identifiers embedding the name
/// (`MYTHEMEVAL(`). Quoted strings skip whole, the way the
/// evaluator's lexer reads them: to the next `"`, no escape form.
fn find_theme_keyword(f: &str) -> Option<(usize, &'static str)> {
    const KEYWORDS: [&str; 3] = ["THEMEVAL", "ISTHEMED", "SETATREFEXPR"];
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let bytes = f.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                i += 1; // past the close (or the end)
            }
            _ => {
                let mut hit = None;
                for k in KEYWORDS {
                    if f[i..].starts_with(k) {
                        hit = Some(k);
                        break;
                    }
                }
                let Some(k) = hit else {
                    // Advance a whole character: `f[i..]` slicing below
                    // needs `i` on a boundary, and multibyte text is
                    // data the keywords never straddle.
                    i += f[i..].chars().next().map_or(1, char::len_utf8);
                    continue;
                };
                let after = i + k.len();
                let boundary_before = i == 0 || !is_id(bytes[i - 1]);
                let boundary_after = after >= bytes.len() || !is_id(bytes[after]);
                if boundary_before && boundary_after && f[after..].trim_start().starts_with('(') {
                    return Some((i, k));
                }
                // A keyword-shaped identifier (`MYTHEMEVAL(`) or a
                // non-call occurrence: data, not a function — scan on.
                i = after;
            }
        }
    }
    None
}

/// THEMEVAL's selector argument: a quoted property NAME, an unquoted
/// integer literal (`THEMEVAL(4)` selects accent2 like `"4"` per the
/// THEMEVAL function doc; the slot lookup canonicalizes the VALUE, so
/// `03` matches `3`), a genuinely empty list, or any other unquoted
/// VALUE EXPRESSION — `THEMEVAL(2+3)` is selector 3, and eating only
/// its numeric prefix would change the meaning.
enum Selector<'a> {
    None,
    Name(&'a str),
    Expr(&'a str),
}

/// THEMEVAL's argument list: the [`Selector`], the optional fallback
/// expression after the comma, and how many bytes of `after` the whole
/// call spans (up to and including its closing paren).
fn parse_themeval_args(after: &str) -> Option<(Selector<'_>, &str, usize)> {
    let mut rest = after.trim_start();
    let sel = if let Some(r) = rest.strip_prefix('"') {
        let end = r.find('"')?;
        let name = &r[..end];
        rest = r[end + 1..].trim_start();
        Selector::Name(name)
    } else {
        // An integer literal selects by VALUE — accepted only when the
        // digits are the whole argument (a trailing `+2` makes the
        // argument an expression, never a truncated literal).
        let int_len = rest
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_digit())
            .last()
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        let after_digits = rest[int_len..].trim_start();
        let start = after.len() - rest.len();
        if int_len > 0 && (after_digits.starts_with(',') || after_digits.starts_with(')')) {
            rest = after_digits;
            Selector::Name(&after[start..start + int_len])
        } else if rest.starts_with(')') {
            Selector::None
        } else {
            // A value expression: the engine evaluates it whole. A
            // fallback after the EXPRESSION's own first top-level
            // comma stays the fallback — `THEMEVAL(2+3,RGB(1,2,3))`
            // selects with `2+3`, it is not one combined argument. The
            // walk stops AT the comma so the generic fallback branch
            // below still parses the second argument.
            let close = matching_paren(rest)?;
            let whole = &after[start..start + close];
            let (expr, consumed) = match top_level_comma(whole) {
                Some(i) => (&whole[..i], i),
                None => (whole, close),
            };
            rest = &rest[consumed..];
            Selector::Expr(expr)
        }
    };
    let (fallback, len) = if let Some(r) = rest.strip_prefix(',') {
        let close = matching_paren(r)?;
        (&r[..close], after.len() - r.len() + close + 1)
    } else {
        let close = matching_paren(rest)?;
        ("", after.len() - rest.len() + close + 1)
    };
    Some((sel, fallback, len))
}

/// Index of the first TOP-LEVEL comma in `s` — the split between an
/// expression selector and its fallback. Parens shift the depth and
/// string literals are skipped whole, so commas inside nested calls
/// (`RGB(1,2,3)`) never split.
fn top_level_comma(s: &str) -> Option<usize> {
    let mut depth = 0i32;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
            }
            b',' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Index of the `)` matching the `(` at position 0 of `s` (which does
/// not include the open paren). Parens inside a quoted string literal
/// are data: the literal is skipped whole.
fn matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1i32;
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            b'"' => {
                // A string literal's parens are data: skip it whole.
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Standard color table for indices 0–23, verbatim from [MS-VSDX]
/// "Color Table": any integer color value ≤ 23 resolves here; ≥ 24 resolves
/// through the document `Colors` table.
fn palette(idx: i64) -> String {
    match idx {
        0 => "#000000",
        1 => "#FFFFFF",
        2 => "#FF0000",
        3 => "#00FF00",
        4 => "#0000FF",
        5 => "#FFFF00",
        6 => "#FF00FF",
        7 => "#00FFFF",
        8 => "#800000",
        9 => "#008000",
        10 => "#000080",
        11 => "#808000",
        12 => "#800080",
        13 => "#008080",
        14 => "#C0C0C0",
        15 => "#E6E6E6",
        16 => "#CDCDCD",
        17 => "#B3B3B3",
        18 => "#9A9A9A",
        19 => "#808080",
        20 => "#666666",
        21 => "#4D4D4D",
        22 => "#333333",
        23 => "#1A1A1A",
        _ => "#000000",
    }
    .into()
}

fn num(cell: Option<&Cell>) -> Option<f64> {
    cell.and_then(|c| c.numeric())
}

fn cell_num(cell: &Cell, env: &vsdx::formula::Env) -> Option<f64> {
    if let Some(v) = cell.numeric() {
        return Some(v);
    }
    let f = cell.f.as_deref()?;
    if f == "Inh" || f == "No Formula" {
        return None;
    }
    vsdx::formula::eval(f, env).ok()?.as_f64()
}

/// Resolved (Width, Height) for geometry scaling.
pub(crate) fn shape_size(doc: &Document, s: &Shape, chain: &[&Shape]) -> (f64, f64) {
    let env = shape_env(doc, s, chain);
    let get = |n: &str| {
        doc.resolve_cell(s, chain, n)
            .and_then(|c| cell_num(&c, &env))
    };
    (get("Width").unwrap_or(1.0), get("Height").unwrap_or(1.0))
}

/// Environment for evaluating geometry-row formulas: the shape's resolved
/// named cells plus this geometry section's own row cells.
fn shape_env_for(doc: &Document, s: &Shape, chain: &[&Shape], rows: &[Row]) -> vsdx::formula::Env {
    let mut env = shape_env(doc, s, chain);
    for row in rows.iter().filter(|r| r.t.is_some()) {
        for (cname, cell) in &row.cells {
            if let Some(v) = cell.numeric() {
                env.insert(format!("{}.{}", cname, row.ix), v);
            }
        }
    }
    env
}

/// Build an evaluation environment for a shape: resolved cells by name,
/// two passes (values first, then formulas against those values).
pub fn shape_env(doc: &Document, s: &Shape, chain: &[&Shape]) -> vsdx::formula::Env {
    let names = [
        "PinX",
        "PinY",
        "Width",
        "Height",
        "LocPinX",
        "LocPinY",
        "Angle",
        "TxtPinX",
        "TxtPinY",
        "TxtWidth",
        "TxtHeight",
        "LineWeight",
        "Char.Size",
    ];
    let mut env = vsdx::formula::Env::new();
    for n in names {
        if let Some(c) = doc.resolve_cell(s, chain, n) {
            if let Some(v) = c.numeric() {
                env.insert(n.to_string(), v);
            }
        }
    }
    // User-defined cells (master geometry formulas reference
    // `User.Corner` and friends for rounded-corner rectangles).
    // Instance-local rows override the master's: inline copies keep
    // only sparse User caches (e.g. a heading's HTxtWidth) while the
    // rest — CStyle, hidden, … — inherit from the master source, so
    // style-gated section cells like NoShow re-evaluate per instance.
    let own = doc.effective_sheet(s, chain);
    let mut user_sheets: Vec<&Sheet> = Vec::new();
    if let Some(src) = doc.instance_source(s, chain) {
        if !std::ptr::eq(&src.sheet, own.as_ref()) {
            user_sheets.push(&src.sheet);
        }
    }
    user_sheets.push(own.as_ref());
    for sheet in user_sheets {
        for user in sheet.sections_named("User") {
            for row in user.rows.iter().filter(|r| r.n.is_some()) {
                let key = format!("User.{}", row.n.as_deref().unwrap_or(""));
                let inh = row
                    .cell("Value")
                    .and_then(|c| c.f.as_deref())
                    .is_some_and(|f| f == "Inh");
                match row.cell("Value").and_then(|c| c.numeric()) {
                    // The master sheet seeds first; an Inh-marked
                    // local row's numeric cache is the STALE snapshot
                    // and must not override it (CodeRabbit agent
                    // review — the string-side twin of the round-5
                    // render_field rule).
                    Some(v) => {
                        if inh && env.contains_key(&key) {
                            continue;
                        }
                        env.insert(key, v);
                    }
                    // A row whose Value cache is EXPLICITLY emptied
                    // (V='') clears the inherited number: the string
                    // env seeds the empty binding, but the numeric
                    // layer kept the master's 42 for the evaluator to
                    // read FIRST (CodeRabbit PR review). An Inh-marked
                    // EMPTY cache inherits instead of clearing. No
                    // cache at all (a sparse F-only row) still
                    // inherits.
                    None if row
                        .cell("Value")
                        .is_some_and(|c| c.v.is_some() && c.f.as_deref() != Some("Inh")) =>
                    {
                        env.remove(&key);
                    }
                    None => {}
                }
            }
        }
        // Scratch + Controls numeric cells (#249): the connector
        // stencil's band/knee masters derive their geometry rows
        // through them (`LineTo(F:Scratch.X2*Scratch.C1)`,
        // `Controls.Row_1.Y`) — without them every such row fell to
        // its authored cached pose and the ink never tracked the
        // endpoints. Scratch references are `Scratch.X1` (row 1's X
        // cell); Controls references carry the row's name
        // (`Controls.Row_1.Y`).
        for scratch in sheet.sections_named("Scratch") {
            for row in &scratch.rows {
                for (name, cell) in &row.cells {
                    if let Some(v) = cell.numeric() {
                        // Visio's Scratch references are 1-BASED
                        // (`Scratch.X1` is the first row's X).
                        env.insert(format!("Scratch.{}{}", name, row.ix + 1), v);
                    }
                }
            }
        }
        for controls in sheet.sections_named("Controls") {
            for row in &controls.rows {
                let rn = row.n.clone().unwrap_or_else(|| format!("Row_{}", row.ix));
                for (name, cell) in &row.cells {
                    if let Some(v) = cell.numeric() {
                        env.insert(format!("Controls.{}.{}", rn, name), v);
                    }
                }
            }
        }
    }
    // Geometry row coordinates (Geometry1.X1 style references).
    for (i, geo) in own.sections_named("Geometry").iter().enumerate() {
        let gname = format!("Geometry{}", i + 1);
        for row in geo.rows.iter().filter(|r| r.t.is_some()) {
            for (cname, cell) in &row.cells {
                if let Some(v) = cell.numeric() {
                    env.insert(format!("{}.{}{}", gname, cname, row.ix), v);
                }
            }
        }
    }
    // Second pass: formulas may reference the first-pass values.
    for n in names {
        if let Some(c) = doc.resolve_cell(s, chain, n) {
            if c.numeric().is_none() {
                if let Some(f) = c.f.as_deref() {
                    if let Some(v) = vsdx::formula::eval(f, &env).ok().and_then(|v| v.as_f64()) {
                        env.insert(n.to_string(), v);
                    }
                }
            }
        }
    }
    env
}

pub(crate) fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
