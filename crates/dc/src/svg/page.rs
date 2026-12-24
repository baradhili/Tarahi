//! Page rendering: the public page render entry points and the full
//! page assembly (chrome, background pages, the shape walk).
use super::*;
use std::fmt::Write as _;
pub fn render_page(doc: &Document, page: &vsdx::Page) -> anyhow::Result<String> {
    render_page_with(doc, page, &[])
}

/// The export render of one page (#35): page chrome dropped (no gray
/// sheet border — Visio's own exports carry none), white background
/// per `transparent`. The ink is identical to [`render_page`] — only
/// the chrome differs.
pub fn render_page_export(
    doc: &Document,
    page: &vsdx::Page,
    transparent: bool,
) -> anyhow::Result<String> {
    render_page_full(doc, page, &[], &[], None, false, !transparent)
}

/// [`render_page`] with hidden layer members: shapes whose
/// `LayerMember` names one of `hidden` (Visio layer row indexes, the
/// LayerMember cell convention) are skipped entirely — the annotation
/// toggle (#29) and friends.
pub fn render_page_with(
    doc: &Document,
    page: &vsdx::Page,
    hidden: &[i64],
) -> anyhow::Result<String> {
    render_page_opts(doc, page, hidden, &[], None)
}

/// [`render_page`] with one shape's TEXT suppressed (GitHub #22): the
/// in-place canvas editor covers the text block, so the page raster
/// underneath must not also show the shape's old text (ghost text
/// under the caret). The shape itself — geometry, fill, borders —
/// keeps rendering; only its own `emit_text` pass is skipped.
pub fn render_page_no_text(
    doc: &Document,
    page: &vsdx::Page,
    hidden: &[i64],
    skip_text_shape: i64,
) -> anyhow::Result<String> {
    render_page_opts(doc, page, hidden, &[], Some(skip_text_shape))
}

/// [`render_page_with`] restricted to one top-level shape's subtree —
/// the GUI's group-edit mode (GitHub #78): every other top-level shape
/// is skipped; the group renders with its members at their page
/// positions through the normal group transforms.
pub fn render_page_scoped(
    doc: &Document,
    page: &vsdx::Page,
    hidden: &[i64],
    only: i64,
) -> anyhow::Result<String> {
    render_page_opts(doc, page, hidden, &[only], None)
}

/// [`render_page`] restricted to a SELECTION's subtrees — the GUI's
/// Copy-as-Picture capture (#466 round 2): the picture is the
/// selected shapes' own ink, so neither the page's background chain
/// nor any non-selected top-level shape may leak into the crop
/// (a full-page render cropped to the selection bounds used to pick
/// up background ink under the selection). Page chrome drops like an
/// export; the white page fill stays so the raster flavors keep
/// their paper. An EMPTY selection is no picture and is refused
/// (CodeRabbit round 4): `render_page_full` reads an empty slice as
/// its whole-page sentinel, so the check lives here, at the public
/// entry point — a direct caller used to get the background chain
/// and every shape back.
pub fn render_page_selection(
    doc: &Document,
    page: &vsdx::Page,
    sel: &[i64],
) -> anyhow::Result<String> {
    if sel.is_empty() {
        anyhow::bail!("render_page_selection: an empty selection captures nothing");
    }
    render_page_full(doc, page, &[], sel, None, false, true)
}

fn render_page_opts(
    doc: &Document,
    page: &vsdx::Page,
    hidden: &[i64],
    sel: &[i64],
    skip_text: Option<i64>,
) -> anyhow::Result<String> {
    render_page_full(doc, page, hidden, sel, skip_text, true, true)
}

/// [`render_page_opts`] with the page chrome gated: `border` drops the
/// gray sheet frame, `background` drops the white page fill — the
/// file exports (#35) produce the ink only (Visio's own SVG/PDF/PNG
/// exports carry no sheet chrome), while the canvas and `dc render`
/// keep the full picture. `sel` scopes the shape walk to those
/// top-level shapes' subtrees (empty = the whole page — and only a
/// whole-page render composes the background chain).
fn render_page_full(
    doc: &Document,
    page: &vsdx::Page,
    hidden: &[i64],
    sel: &[i64],
    skip_text: Option<i64>,
    border: bool,
    background: bool,
) -> anyhow::Result<String> {
    let w = num(page.sheet().and_then(|s| s.cell("PageWidth"))).unwrap_or(8.5);
    let h = num(page.sheet().and_then(|s| s.cell("PageHeight"))).unwrap_or(11.0);

    let mut svg = String::new();
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{pw:.0}" height="{ph:.0}">"#,
        pw = w * PX_PER_IN,
        ph = h * PX_PER_IN,
    );
    let _ = writeln!(
        svg,
        r#"<!-- Tarahi (cleanroom VSDX renderer); page '{}' -->"#,
        escape_attr(&page.name)
    );
    if border {
        let _ = writeln!(
            svg,
            r##"<rect x="0" y="0" width="{w}" height="{h}" fill="none" stroke="#c8c8c8" stroke-width="0.01"/>"##
        );
    }
    // White background under the sheet (Visio page is white); an
    // export with `--transparent` omits it so the alpha channel shows.
    if background {
        let _ = writeln!(
            svg,
            r##"<rect x="0" y="0" width="{w}" height="{h}" fill="#ffffff"/>"##,
        );
    }
    // The page's background chain paints under its own ink (#435) —
    // scoped renders (a selection, a group-edit subtree) draw those
    // subtrees, not the page, and never compose the chain.
    if sel.is_empty() {
        paint_backgrounds(doc, page, h, &mut svg);
    }
    paint_page_shapes(doc, page, hidden, sel, skip_text, None, &mut svg);
    let _ = writeln!(svg, "</svg>");
    Ok(svg)
}

/// The background chain under a page (#435): Visio paints a page's
/// `BackPage` beneath it — and that page's own background, deepest
/// first — so a foreground page exports (and renders) over its
/// background instead of beside it. The background paints in its OWN
/// page units aligned at the page origin — Visio does not refit a
/// background's border to a smaller/larger foreground page ([MS-Learn]
/// "Add a page border or title": the shared background keeps its
/// size), so a size mismatch shows exactly as it does in Visio. Each
/// page renders with its own paper, shape tree and jump settings; a
/// background's page-identity text fields read the foreground it
/// paints under ([`paint_page_shapes`]). The chain is cycle-guarded
/// (by page ID); a `BackPage` naming no page stops the walk.
///
/// Layer visibility does NOT cross the chain (round 2 review): the
/// foreground's hidden layer row indexes are indexes into ITS layer
/// section — filtering background shapes by them would hide a
/// background shape whose own `LayerMember` happens to match a hidden
/// foreground index. Backgrounds paint whole, every layer.
fn paint_backgrounds(doc: &Document, page: &vsdx::Page, h: f64, svg: &mut String) {
    let mut chain: Vec<&vsdx::Page> = Vec::new();
    let mut visited = std::collections::HashSet::new();
    visited.insert(page.id);
    let mut cur = page;
    while let Some(id) = cur.back_page_id() {
        let Some(next) = doc.page_by_id(id) else {
            break;
        };
        if !visited.insert(next.id) {
            break; // a corrupt BackPage cycle ends the chain
        }
        chain.push(next);
        cur = next;
    }
    // Deepest background first: it is the farthest paper.
    for bg in chain.iter().rev() {
        // The SAME height default `paint_page_shapes` resolves the
        // background with (11") — a background omitting PageHeight
        // used to fall back to the FOREGROUND's height here, and the
        // two disagreed: the translate said one origin, the ink
        // flipped around another (round 2 review).
        let bh = num(bg.sheet().and_then(|s| s.cell("PageHeight"))).unwrap_or(11.0);
        // Both pages render y-down off the TOP-left while Visio
        // measures y-up off the BOTTOM-left, each flipped around its
        // own height — the translate realigns the background's
        // bottom-left (its page origin) with the foreground's. Equal
        // sizes (the usual case) reduce to no offset at all.
        let dy = h - bh;
        if dy != 0.0 {
            let _ = writeln!(svg, r#"<g transform="translate(0, {dy})">"#);
        }
        // The displayed foreground rides along: the background's
        // page-identity fields read it.
        paint_page_shapes(doc, bg, &[], &[], None, Some(page), svg);
        if dy != 0.0 {
            let _ = writeln!(svg, "</g>");
        }
    }
}

/// One page's ink (fields context, jump computation, shape walk) —
/// the shared body of every page render, foreground or background
/// (#435 factored it out of [`render_page_full`]). `shown` is the
/// foreground this page paints UNDER (`None`: the page is the one
/// displayed) — a background keeps its own paper, shape tree and jump
/// settings, but its page-identity text fields read `shown`.
fn paint_page_shapes(
    doc: &Document,
    page: &vsdx::Page,
    hidden: &[i64],
    sel: &[i64],
    skip_text: Option<i64>,
    shown: Option<&vsdx::Page>,
    svg: &mut String,
) {
    let w = num(page.sheet().and_then(|s| s.cell("PageWidth"))).unwrap_or(8.5);
    let h = num(page.sheet().and_then(|s| s.cell("PageHeight"))).unwrap_or(11.0);
    let hidden_member = |s: &Shape| -> bool {
        s.sheet
            .cell("LayerMember")
            .and_then(|c| c.numeric())
            .is_some_and(|m| hidden.contains(&(m as i64)))
    };
    // ONE field context for the whole walk (CodeRabbit agent
    // review): the shared `Sheet.N!` layer caches per CONTEXT, so a
    // per-shape context rebuilt it for every root — the quadratic
    // cost the shared layer exists to remove.
    //
    // A background's context keeps the background's paper and shape
    // tree but takes the DISPLAYED foreground's page identity
    // (CodeRabbit round 4): Visio resolves `PAGENUMBER()`/`PAGENAME()`
    // placed on a background for each foreground it paints under
    // ([MS-Learn] "Visio background secrets"), so two foregrounds
    // sharing one background each show their own number and name.
    let fields = match shown {
        Some(fg) => crate::fields::FieldsCtx::for_background(doc, page, fg),
        None => crate::fields::FieldsCtx::for_page(doc, page),
    };
    // #187: line jumps — Visio prints hops. They are computed BEFORE
    // the ink so each jumping connector can be cut where it hops: the
    // line is clipped open around every hop and the arc alone bridges
    // the gap, exactly like Visio's own jump geometry (I3: the hop is
    // part of the line — the background shows through beneath it, no
    // paper-white gap painted, no under-line redraw; the old overlay's
    // white dash sat on every non-white background, #322). Scoped
    // renders (`sel`) draw those subtrees — page-wide jumps would
    // drag in crossings from connectors outside the scope. The
    // page's Show-Line-Jumps switch gates them (#251), and a resolved
    // radius of 0 (an explicit LineJumpFactorX=0, #294 review)
    // computes no hops at all.
    let radius = crate::geom::jump_radius_in(doc, page);
    let radius_y = crate::geom::jump_radius_y_in(doc, page);
    // The page's route-extension default (#346) — the crossing set
    // applies the curved-route exclusion PER CONNECTOR (a straight
    // override hops even on a curved page), and the per-shape strip
    // radii below reuse it.
    let page_ext = crate::geom::page_route_ext(doc, page);
    let jumps = if sel.is_empty() && page.line_jumps_shown() && (radius > 0.0 || radius_y > 0.0) {
        crate::geom::page_jumps(doc, page, hidden)
    } else {
        Vec::new()
    };
    // Composed pages share ONE SVG document: the jump-clip ids must
    // not collide between the foreground and a background carrying a
    // jumping connector of the same shape ID, so a background
    // qualifies its clip ids with its page ID (#435 CodeRabbit round;
    // the direct page render keeps the historical unqualified ids).
    let clip_qualifier = match shown {
        Some(_) => format!("p{}-", page.id),
        None => String::new(),
    };
    for shape in &page.shapes {
        if hidden_member(shape) {
            continue;
        }
        // Guides are page furniture, never ink (#113): Visio excludes
        // them from print and export, and the canvas draws them as its
        // own overlay.
        if shape.type_.as_deref() == Some("Guide") {
            continue;
        }
        if !sel.is_empty() && !sel.contains(&shape.id) {
            // A selection may name NESTED members (group-edit mode):
            // their subtrees render through the ancestor chain — at
            // their page positions, without the group's own ink or
            // unselected siblings (#466 round 3).
            render_selected_members(
                doc,
                Some(page),
                h,
                &page.part,
                shape,
                sel,
                Some(&fields),
                svg,
            );
            continue;
        }
        // A jumping connector renders inside page-space clips that cut
        // it open around its hops (#324 phase 3). One clip PER HOP,
        // nested: clip groups INTERSECT, so two hops closer than their
        // radii still open the shaft along both — a single even-odd
        // path with overlapping slots would RE-KEEP the overlap
        // (odd parity) and the shaft would reappear between the arcs
        // (CodeRabbit round on #324 phase 3). The slot coordinates are
        // page-space, so the groups wrap the shape OUTSIDE its
        // transform.
        let cuts: Vec<&crate::geom::Jump> = jumps.iter().filter(|j| j.jumper == shape.id).collect();
        for (k, j) in cuts.iter().enumerate() {
            let id = if k == 0 {
                format!("dc-jumpcut{clip_qualifier}{}", shape.id)
            } else {
                format!("dc-jumpcut{clip_qualifier}{}-{k}", shape.id)
            };
            // The slot sizes with the hop's own half-chord (the axis
            // radius the ENGINE picked — the more-horizontal line may
            // hop on a vertical leg, PR #299 review — widened on a
            // merged hop, #421). A zero-radius hop never reaches here:
            // the engine drops zero-axis hops before they can cluster
            // (#324 phase 2).
            let _ = writeln!(
                svg,
                r#"<clipPath id="{id}"><path clip-rule="evenodd" d="{}"/></clipPath><g clip-path="url(#{id})">"#,
                jump_cut_clip_d(j, h, w)
            );
        }
        render_shape(
            doc,
            Some(page),
            shape,
            h,
            &[],
            &page.part,
            // A jumper renders WITHOUT its text inside the clips — the
            // label re-renders below in a twin group outside every
            // clip: the hop cuts the SHAFT, never the label's
            // background or glyphs (CodeRabbit round on #324 phase 3).
            // Track the two text suppressions INDEPENDENTLY: a
            // jumper's label never paints inside the clips (the twin
            // group below owns it), while the caller's own skip — the
            // in-place editor's shape — still applies to non-jumpers
            // and keeps the twin from painting over the editor's copy
            // (CodeRabbit round on #324 phase 3: an editor-selected
            // shape 2 used to let jumper 1's label paint twice).
            if cuts.is_empty() {
                skip_text
            } else {
                Some(shape.id)
            },
            None,
            None,
            Some(&fields),
            // The overlay covers a full-page render only; scoped
            // (`sel`) renders draw no jump group (#251, #294 review) —
            // but the ink strips with the page's radius either way: a
            // stored arc is stale decoration even in a scoped view.
            // The exception is PER CONNECTOR (#346): a shape whose
            // EFFECTIVE route extension is curved (its own
            // `ConLineRouteExt = 2`, or a curved page without a
            // straight override) is out of the crossing set — nothing
            // redraws a stripped arc, so its stored arcs are authored
            // ink to preserve, like a scoped render's. Selecting by
            // each connector's effective extension — not the page
            // blanket — keeps the straight overrides on a curved page
            // hopping AND stripping (CodeRabbit on the WS-C/B6 round).
            if sel.is_empty() {
                let mut chain = vec![shape];
                if let Some(root) = shape
                    .master
                    .and_then(|mid| doc.master(mid))
                    .and_then(|m| m.shapes.first())
                {
                    chain.push(root);
                }
                if crate::geom::connector_route_ext(doc, &chain, shape, page_ext) == 2 {
                    (0.0, 0.0)
                } else {
                    crate::geom::jump_radii_in(doc, page)
                }
            } else {
                (0.0, 0.0)
            },
            svg,
        );
        for _ in &cuts {
            let _ = writeln!(svg, "</g>");
        }
        // The hop arcs bridge the cuts, painted WITH the connector —
        // BEFORE later shapes, so an opaque shape above covers shaft
        // and hop alike, exactly as it covers the connector's own ink
        // (Visio's paint order; the old post-ink group floated arcs on
        // top of everything — CodeRabbit round on #324 phase 3). Each
        // arc sizes with its own half-chord: the page's axis radius
        // (LineToLineX/Y × LineJumpFactorX/Y / 2, resolved through the
        // style chain — never the old 0.12 constant, #294), widened on
        // a MERGED hop (#421).
        if !cuts.is_empty() {
            let _ = writeln!(svg, r#"<g data-dc="line-jumps">"#);
            for j in &cuts {
                append_jump_scaled(svg, h, j);
            }
            let _ = writeln!(svg, "</g>");
        }
        // The jumper's label, in an IDENTICAL transform group outside
        // every clip — `emit_text` is coordinate-compatible with the
        // shape's own transform (the same reads render_shape's head
        // makes, factored into `shape_xform`).
        if !cuts.is_empty() && skip_text != Some(shape.id) {
            let xf = shape_xform(doc, shape, &[], h);
            let _ = writeln!(
                svg,
                r#"<g transform="{t}">"#,
                t = escape_attr(&xf.transform)
            );
            emit_text(
                doc,
                Some(page),
                shape,
                &[shape],
                xf.width,
                xf.height,
                xf.sx,
                xf.sy,
                false,
                None,
                Some(&fields),
                svg,
            );
            let _ = writeln!(svg, "</g>");
        }
    }
}
