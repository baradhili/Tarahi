//! Justified line layout emitters (plain LTR, run-styled LTR, and plain/run RTL).

use super::super::escape_text;
use super::super::text::{joined_stretch, rtl_visual_stretches, TextBlock, TextRuns};
use super::bidi::{visual_items, DirOverride, VisualItem};
use super::{
    is_blank_or_bidi, isolate_chunk, isolate_rtl, strip_terminal_nbsp, DecoBuilder, DecoProps,
    DecoStep, JustifyPiece, JUSTIFY_EPS,
};
use crate::textmetrics::ResolvedFace;
use std::fmt::Write as _;

/// Result of laying out one justified line: positioned `<tspan>` chunks for
/// `<text>` and any merged underline/strikethrough `<line>` elements for
/// `deco`, plus the painted width (`target_w` plus any hanging NBSP) for
/// `TextBkgnd` extents.
pub(crate) struct JustifiedLine {
    pub tspans: String,
    pub deco: String,
    pub painted_w: f64,
}

/// Context for laying out one plain (uniform-style) justified LTR line.
pub(crate) struct PlainLtrCtx<'a> {
    pub line_text: &'a str,
    pub pieces: &'a [JustifyPiece],
    pub face: &'a ResolvedFace,
    pub fb_chain: &'a [&'a ResolvedFace],
    pub paint_size: f64,
    pub lx: f64,
    pub target_w: f64,
    pub y: f64,
    pub line_attrs: &'a str,
}

/// Context for laying out one justified LTR line that carries character runs
/// (`<cp>` styles, small caps, or whole-shape underline/strikethrough).
pub(crate) struct LtrRunCtx<'a> {
    pub line_text: &'a str,
    pub pieces: &'a [JustifyPiece],
    pub runs: &'a TextRuns,
    pub lo: usize,
    pub tb: &'a TextBlock,
    pub fb_chain: &'a [&'a ResolvedFace],
    pub paint_size: f64,
    pub reduce: f64,
    pub default_color: &'a str,
    pub lx: f64,
    pub target_w: f64,
    pub y: f64,
}

/// Context for laying out one justified RTL line (plain or run-styled).
pub(crate) struct RtlCtx<'a> {
    pub line_text: &'a str,
    pub pieces: &'a [JustifyPiece],
    pub runs: Option<(&'a TextRuns, usize)>,
    pub tb: &'a TextBlock,
    pub cs_face: &'a ResolvedFace,
    pub fb_chain: &'a [&'a ResolvedFace],
    pub cs_paint_size: f64,
    pub paint_size: f64,
    pub script_cs: Option<(f64, f64)>,
    pub cs_family: &'a str,
    pub attrs: &'a str,
    pub default_color: &'a str,
    pub left_x: f64,
    pub right_x: f64,
    pub y: f64,
}

/// One emitted chunk of a justified LTR run-styled line, ordered strictly
/// left-to-right in visual coordinates.
struct LtrRunChunk {
    text: String,
    style: usize,
    size: f64,
    ink_w: f64,
    advance_w: f64,
    blank: bool,
    /// True for blank sub-chunks emitted inside a `VisualItem::Piece` (rather
    /// than separator gaps), so the post-pass can bridge matching decorations
    /// across interior blank sub-chunks in both LTR and RTL pieces.
    in_piece_blank: bool,
    add_extra_after: bool,
    /// True for sub-chunks after the first inside one piece (split by
    /// `rtl_visual_stretches` or `<cp>` cuts within an unbreakable word), so
    /// decoration rules bridge internal piece seams without bypassing the
    /// gap-level `DecoProps` check across piece boundaries.
    bridge_within_piece: bool,
    /// Effective-property bridging flags across the following gap into the
    /// next visual piece (bold/italic-only style differences preserve the
    /// bridge; un-decorated or color/size-mismatched separators break it).
    bridge_underline_after: bool,
    bridge_strike_after: bool,
}

/// Lay out one plain (uniform-style) justified LTR line as positioned
/// `<tspan x="..." y="...">` chunks in visual left-to-right order. Pure-LTR
/// lines keep the compact one-tspan-per-word form with trailing spaces attached;
/// mixed-direction lines (e.g. embedded RTL phrases) resolve full-line visual
/// order and isolate RTL chunks so Arabic/Hebrew word order is preserved.
/// Returns `None` when the line already fills or overflows `target_w`.
pub(crate) fn layout_plain_ltr(ctx: &PlainLtrCtx<'_>) -> Option<JustifiedLine> {
    if ctx.pieces.len() < 2 {
        return None;
    }
    let items = visual_items(ctx.line_text, ctx.pieces, false)?;
    let piece_count = ctx.pieces.len();

    // Fast path: unidirectional LTR (every piece is a single LTR item, no
    // RTL runs anywhere on the line) — attach each non-empty gap onto its
    // preceding piece for compact SVG text.
    let pure_ltr = items.len() == piece_count * 2 - 1
        && items.iter().all(|it| match it {
            VisualItem::Piece {
                is_rtl,
                dir_override,
                ..
            } => !is_rtl && *dir_override == DirOverride::None,
            VisualItem::Gap {
                is_rtl,
                dir_override,
                add_extra,
                ..
            } => !is_rtl && *dir_override == DirOverride::None && *add_extra,
        });

    let has_hang = ctx.line_text.ends_with('\u{00A0}');
    if pure_ltr {
        let mut chunks: Vec<(String, f64)> = Vec::with_capacity(piece_count);
        let mut natural_w = 0.0;
        let mut hang_w = 0.0;
        let mut iter = items.into_iter();
        while let Some(VisualItem::Piece { text: ptext, .. }) = iter.next() {
            let gtext = match iter.next() {
                Some(VisualItem::Gap { text, .. }) => text,
                _ => "",
            };
            let mut text = String::with_capacity(ptext.len() + gtext.len());
            text.push_str(ptext);
            text.push_str(gtext);
            let w = ctx.face.width_in_runs(ctx.fb_chain, &text, ctx.paint_size);
            if has_hang && chunks.len() + 1 == piece_count {
                let (prefix, _) = strip_terminal_nbsp(&text);
                let fit_w = ctx.face.width_in_runs(ctx.fb_chain, prefix, ctx.paint_size);
                hang_w = (w - fit_w).max(0.0);
                natural_w += fit_w;
            } else {
                natural_w += w;
            }
            chunks.push((text, w));
        }
        let slack = ctx.target_w - natural_w;
        if slack <= JUSTIFY_EPS {
            return None;
        }
        let extra = slack / (piece_count - 1) as f64;
        let mut tspans = String::new();
        let mut cur_x = ctx.lx;
        for (i, (text, w)) in chunks.iter().enumerate() {
            let _ = write!(
                tspans,
                r#"<tspan x="{cur_x:.4}" y="{y:.4}"{attrs}>{}</tspan>"#,
                escape_text(text),
                y = ctx.y,
                attrs = ctx.line_attrs,
            );
            cur_x += *w;
            if i + 1 < chunks.len() {
                cur_x += extra;
            }
        }
        return Some(JustifiedLine {
            tspans,
            deco: String::new(),
            painted_w: ctx.target_w + hang_w,
        });
    }

    // Mixed-direction plain LTR: walk resolved visual items strictly left to
    // right so embedded RTL phrases preserve right-to-left word order across
    // chunks (e.g. `A سلام علیکم B` → `A` `علیکم` `سلام` `B`).
    let total_chars = ctx.line_text.chars().count();
    let mut prepared: Vec<(String, f64, bool, bool)> = Vec::with_capacity(items.len());
    let mut natural_w = 0.0;
    let mut hang_w = 0.0;
    let mut leading_hang_w = 0.0;
    for item in items {
        match item {
            VisualItem::Piece {
                text,
                char_start,
                is_rtl,
                dir_override,
            } => {
                let is_line_end = has_hang && char_start + text.chars().count() == total_chars;
                if is_line_end && is_rtl {
                    let (prefix, _) = strip_terminal_nbsp(text);
                    let fit_w = ctx.face.width_in_runs(ctx.fb_chain, prefix, ctx.paint_size);
                    let nbsp_w = ctx
                        .face
                        .width_in_runs(ctx.fb_chain, "\u{00A0}", ctx.paint_size);
                    hang_w += nbsp_w;
                    if prepared.is_empty() {
                        leading_hang_w = nbsp_w;
                    }
                    natural_w += fit_w;
                    prepared.push((isolate_rtl("\u{00A0}", true), nbsp_w, false, false));
                    prepared.push((
                        isolate_chunk(prefix, true, dir_override),
                        fit_w,
                        false,
                        false,
                    ));
                } else {
                    let w = ctx.face.width_in_runs(ctx.fb_chain, text, ctx.paint_size);
                    if is_line_end {
                        let (prefix, _) = strip_terminal_nbsp(text);
                        let fit_w = ctx.face.width_in_runs(ctx.fb_chain, prefix, ctx.paint_size);
                        hang_w += (w - fit_w).max(0.0);
                        natural_w += fit_w;
                    } else {
                        natural_w += w;
                    }
                    let display = isolate_chunk(text, is_rtl, dir_override);
                    prepared.push((display, w, false, false));
                }
            }
            VisualItem::Gap {
                text,
                is_rtl,
                dir_override,
                add_extra,
                ..
            } => {
                let gw = if text.is_empty() {
                    0.0
                } else {
                    ctx.face.width_in_runs(ctx.fb_chain, text, ctx.paint_size)
                };
                let display = if text.is_empty() {
                    String::new()
                } else {
                    isolate_chunk(text, is_rtl, dir_override)
                };
                natural_w += gw;
                prepared.push((display, gw, true, add_extra));
            }
        }
    }

    let slack = ctx.target_w - natural_w;
    if slack <= JUSTIFY_EPS {
        return None;
    }
    let extra = slack / (piece_count - 1) as f64;
    let mut tspans = String::new();
    let mut cur_x = ctx.lx - leading_hang_w;
    for (display, w, is_gap, add_extra) in &prepared {
        if !display.is_empty() {
            let attrs = if *is_gap && ctx.line_attrs.is_empty() {
                r#" text-anchor="start""#
            } else {
                ctx.line_attrs
            };
            let _ = write!(
                tspans,
                r#"<tspan x="{cur_x:.4}" y="{y:.4}"{attrs}>{}</tspan>"#,
                escape_text(display),
                y = ctx.y,
            );
        }
        cur_x += *w;
        if *add_extra {
            cur_x += extra;
        }
    }
    Some(JustifiedLine {
        tspans,
        deco: String::new(),
        painted_w: ctx.target_w + hang_w,
    })
}

/// Order same-style character stretches within a piece:
/// - Under an explicit directional override (`LRO`/`RLO`), every character
///   shares the override direction (`is_rtl`), so logical char ranges are
///   reversed directly for `RLO` and kept forward for `LRO` (never re-resolving
///   bare Latin text as LTR under `RLO`).
/// - Without an override, delegate to `rtl_visual_stretches` (preserving
///   embedded numbers/Latin runs inside RTL pieces); empty input yields an
///   empty stretch list rather than failing justification.
fn piece_visual_stretches(
    text: &str,
    is_rtl: bool,
    dir_override: DirOverride,
    style_at: impl Fn(usize) -> usize,
) -> Vec<(usize, usize, bool)> {
    let n = text.chars().count();
    if n == 0 {
        return Vec::new();
    }
    if dir_override == DirOverride::None {
        return rtl_visual_stretches(text, style_at).unwrap_or_default();
    }
    let mut runs = Vec::new();
    let mut a = 0usize;
    for b in 1..=n {
        if b == n || style_at(b) != style_at(a) {
            runs.push((a, b, is_rtl));
            a = b;
        }
    }
    if is_rtl {
        runs.reverse();
    }
    runs
}

/// Lay out one justified LTR line carrying character runs (`<cp>` styling,
/// small caps, or block-level underline/strikethrough) in visual left-to-right
/// order. Embedded RTL pieces split via `rtl_visual_stretches` (preserving
/// Arabic cursive joining across `<cp>` style cuts) and wrap in RLI..PDI.
/// Returns `None` when the line already fills or overflows `target_w`.
pub(crate) fn layout_runs_ltr(ctx: &LtrRunCtx<'_>) -> Option<JustifiedLine> {
    if ctx.pieces.len() < 2 {
        return None;
    }
    let items = visual_items(ctx.line_text, ctx.pieces, false)?;
    let piece_count = ctx.pieces.len();
    let r = ctx.runs;

    let mut chunks: Vec<LtrRunChunk> = Vec::new();
    let mut chunk_decos: Vec<DecoProps> = Vec::new();
    let mut natural_w = 0.0;
    let total_chars = ctx.line_text.chars().count();
    let has_hang = ctx.line_text.ends_with('\u{00A0}');
    let mut hang_w_total = 0.0;
    let mut leading_hang_w = 0.0;

    for item in items {
        match item {
            VisualItem::Piece {
                text,
                char_start,
                is_rtl,
                dir_override,
            } => {
                let is_line_end = has_hang && char_start + text.chars().count() == total_chars;
                let (vis_text, stripped) = if is_line_end && is_rtl {
                    let (p, s) = strip_terminal_nbsp(text);
                    (p, s)
                } else {
                    (text, false)
                };
                let pchars: Vec<char> = vis_text.chars().collect();
                let mut any_added = false;

                if is_rtl {
                    if stripped {
                        let full_chars = text.chars().count();
                        let hst = r.style_at(ctx.lo + char_start + full_chars - 1);
                        let hrs = &r.styles[hst];
                        let hfs = hrs.size.map_or(ctx.paint_size, |z| z * ctx.reduce);
                        let hface = crate::textmetrics::resolve(
                            ctx.tb.font.as_deref(),
                            hrs.bold.unwrap_or(ctx.tb.bold),
                            hrs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let hw = hface.width_in_runs(ctx.fb_chain, "\u{00A0}", hfs);
                        let hprops = DecoProps::from_style(hrs, hfs, ctx.default_color);
                        let first_props = pchars.first().map(|_| {
                            let fst = r.style_at(ctx.lo + char_start);
                            let frs = &r.styles[fst];
                            let ffs = frs.size.map_or(ctx.paint_size, |z| z * ctx.reduce);
                            DecoProps::from_style(frs, ffs, ctx.default_color)
                        });
                        let (bu, bs) = first_props.as_ref().map_or((false, false), |fp| {
                            (hprops.bridge_underline(fp), hprops.bridge_strike(fp))
                        });
                        if chunks.is_empty() {
                            leading_hang_w = hw;
                        }
                        hang_w_total += hw;
                        chunks.push(LtrRunChunk {
                            blank: true,
                            in_piece_blank: true,
                            text: isolate_rtl("\u{00A0}", true),
                            style: hst,
                            size: hfs,
                            ink_w: 0.0,
                            advance_w: hw,
                            add_extra_after: false,
                            bridge_within_piece: false,
                            bridge_underline_after: bu,
                            bridge_strike_after: bs,
                        });
                        chunk_decos.push(hprops);
                    }
                    let stretches = piece_visual_stretches(vis_text, is_rtl, dir_override, |i| {
                        r.style_at(ctx.lo + char_start + i)
                    });
                    for (a, b, sub_rtl) in stretches {
                        let st = r.style_at(ctx.lo + char_start + a);
                        let rs = &r.styles[st];
                        let fs = rs.size.map_or(ctx.paint_size, |z| z * ctx.reduce);
                        let seg_face = crate::textmetrics::resolve(
                            ctx.tb.font.as_deref(),
                            rs.bold.unwrap_or(ctx.tb.bold),
                            rs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let seg = joined_stretch(&pchars, a, b);
                        let w = seg_face.width_in_runs(ctx.fb_chain, &seg, fs);
                        let display = if dir_override != DirOverride::None {
                            isolate_chunk(&seg, is_rtl, dir_override)
                        } else if sub_rtl {
                            isolate_rtl(&seg, true)
                        } else {
                            seg
                        };
                        natural_w += w;
                        chunks.push(LtrRunChunk {
                            blank: is_blank_or_bidi(&pchars[a..b].iter().collect::<String>()),
                            in_piece_blank: is_blank_or_bidi(
                                &pchars[a..b].iter().collect::<String>(),
                            ),
                            text: display,
                            style: st,
                            size: fs,
                            ink_w: w,
                            advance_w: w,
                            add_extra_after: false,
                            bridge_within_piece: any_added,
                            bridge_underline_after: false,
                            bridge_strike_after: false,
                        });
                        chunk_decos.push(DecoProps::from_style(rs, fs, ctx.default_color));
                        any_added = true;
                    }
                } else {
                    let mut i = 0;
                    while i < pchars.len() {
                        let st = r.style_at(ctx.lo + char_start + i);
                        let mut j = i + 1;
                        while j < pchars.len() && r.style_at(ctx.lo + char_start + j) == st {
                            j += 1;
                        }
                        let seg: String = pchars[i..j].iter().collect();
                        let rs = &r.styles[st];
                        let fs = rs.size.map_or(ctx.paint_size, |z| z * ctx.reduce);
                        let seg_face = crate::textmetrics::resolve(
                            ctx.tb.font.as_deref(),
                            rs.bold.unwrap_or(ctx.tb.bold),
                            rs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let w = seg_face.width_in_runs(ctx.fb_chain, &seg, fs);
                        let is_hang_seg =
                            is_line_end && j == pchars.len() && seg.ends_with('\u{00A0}');
                        let (fit_w, adv_w) = if is_hang_seg {
                            let (prefix, _) = strip_terminal_nbsp(&seg);
                            let fw = seg_face.width_in_runs(ctx.fb_chain, prefix, fs);
                            hang_w_total += (w - fw).max(0.0);
                            (fw, w)
                        } else {
                            (w, w)
                        };
                        natural_w += fit_w;
                        let display = isolate_chunk(&seg, is_rtl, dir_override);
                        let blank = is_blank_or_bidi(&seg);
                        chunks.push(LtrRunChunk {
                            blank,
                            in_piece_blank: blank,
                            text: display,
                            style: st,
                            size: fs,
                            ink_w: fit_w,
                            advance_w: adv_w,
                            add_extra_after: false,
                            bridge_within_piece: any_added,
                            bridge_underline_after: false,
                            bridge_strike_after: false,
                        });
                        chunk_decos.push(DecoProps::from_style(rs, fs, ctx.default_color));
                        any_added = true;
                        i = j;
                    }
                }
            }
            VisualItem::Gap {
                text: gtext,
                char_start,
                is_rtl: gap_rtl,
                dir_override: gap_ovr,
                add_extra: gap_add_extra,
            } => {
                let (bridge_u, bridge_s) = if gtext.is_empty() {
                    let active = chunks
                        .last()
                        .is_some_and(|c| !c.blank)
                        .then(|| chunk_decos.last().cloned())
                        .flatten();
                    (
                        active.as_ref().is_some_and(|p| p.underline),
                        active.as_ref().is_some_and(|p| p.strike),
                    )
                } else {
                    let gchars: Vec<char> = gtext.chars().collect();
                    let mut g_runs: Vec<(usize, f64, String, f64, DecoProps)> = Vec::new();
                    let mut gi = 0;
                    let mut gw = 0.0;
                    while gi < gchars.len() {
                        let gst = r.style_at(ctx.lo + char_start + gi);
                        let mut gj = gi + 1;
                        while gj < gchars.len() && r.style_at(ctx.lo + char_start + gj) == gst {
                            gj += 1;
                        }
                        let gseg: String = gchars[gi..gj].iter().collect();
                        let grs = &r.styles[gst];
                        let gfs = grs.size.map_or(ctx.paint_size, |z| z * ctx.reduce);
                        let gface = crate::textmetrics::resolve(
                            ctx.tb.font.as_deref(),
                            grs.bold.unwrap_or(ctx.tb.bold),
                            grs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let w = gface.width_in_runs(ctx.fb_chain, &gseg, gfs);
                        gw += w;
                        g_runs.push((
                            gst,
                            gfs,
                            gseg,
                            w,
                            DecoProps::from_style(grs, gfs, ctx.default_color),
                        ));
                        gi = gj;
                    }
                    natural_w += gw;

                    let last_idx = chunks.len().saturating_sub(1);
                    let can_attach = !chunks.is_empty()
                        && !gap_rtl
                        && gap_ovr == DirOverride::None
                        && g_runs.len() == 1
                        && g_runs[0].0 == chunks[last_idx].style
                        && !chunks[last_idx].text.starts_with('\u{2067}')
                        && !chunks[last_idx].text.starts_with('\u{2066}');
                    let prev_deco = (!chunks.is_empty() && !chunks[last_idx].blank)
                        .then(|| &chunk_decos[last_idx]);
                    if can_attach {
                        chunks[last_idx].text.push_str(&g_runs[0].2);
                        chunks[last_idx].advance_w += gw;
                        let gap_p = &g_runs[0].4;
                        let (bu, bs) = prev_deco.map_or((false, false), |p| {
                            (p.bridge_underline(gap_p), p.bridge_strike(gap_p))
                        });
                        (bu, bs)
                    } else {
                        // Compare effective decoration properties (underline,
                        // strikethrough, ink, font size) instead of style index
                        // so bold/italic-only style transitions keep bridging.
                        let (bu, bs) = prev_deco.map_or((false, false), |p| {
                            (
                                !g_runs.is_empty()
                                    && g_runs.iter().all(|g| p.bridge_underline(&g.4)),
                                !g_runs.is_empty() && g_runs.iter().all(|g| p.bridge_strike(&g.4)),
                            )
                        });
                        for (gst, gfs, gseg, w, gprops) in g_runs {
                            let display = isolate_chunk(&gseg, gap_rtl, gap_ovr);
                            chunks.push(LtrRunChunk {
                                text: display,
                                style: gst,
                                size: gfs,
                                ink_w: 0.0,
                                advance_w: w,
                                blank: true,
                                in_piece_blank: false,
                                add_extra_after: false,
                                bridge_within_piece: false,
                                bridge_underline_after: bu,
                                bridge_strike_after: bs,
                            });
                            chunk_decos.push(gprops);
                        }
                        (bu, bs)
                    }
                };
                if let Some(last) = chunks.last_mut() {
                    last.add_extra_after = gap_add_extra;
                    last.bridge_underline_after = bridge_u;
                    last.bridge_strike_after = bridge_s;
                }
            }
        }
    }

    // Preserve decoration continuity across blank sub-chunks inside pieces
    // (both LTR pieces like `foo\u{00A0}bar` and RTL pieces / stripped hanging
    // NBSP chunks like `A אב\u{00A0}גד B`) when effective decoration
    // properties match on both sides, while breaking cleanly when undecorated.
    // Precompute nearest visible neighbors in O(n) (one forward + one reverse
    // pass) so runs of alternating-style zero-width controls stay linear.
    let mut prev_vis: Vec<Option<&DecoProps>> = Vec::with_capacity(chunks.len());
    let mut last_vis: Option<&DecoProps> = None;
    for k in 0..chunks.len() {
        prev_vis.push(last_vis);
        if !chunks[k].blank {
            last_vis = Some(&chunk_decos[k]);
        }
    }
    let mut next_vis: Option<&DecoProps> = None;
    for k in (0..chunks.len()).rev() {
        if chunks[k].in_piece_blank {
            if let (Some(prev), Some(next)) = (prev_vis[k], next_vis) {
                let mid = &chunk_decos[k];
                chunks[k].bridge_underline_after =
                    mid.underline && prev.bridge_underline(mid) && mid.bridge_underline(next);
                chunks[k].bridge_strike_after =
                    mid.strike && prev.bridge_strike(mid) && mid.bridge_strike(next);
            }
        } else if !chunks[k].blank {
            next_vis = Some(&chunk_decos[k]);
        }
    }

    let slack = ctx.target_w - natural_w;
    if slack <= JUSTIFY_EPS {
        return None;
    }
    let extra = slack / (piece_count - 1) as f64;
    let mut tspans = String::new();
    let mut deco = DecoBuilder::new();
    let mut cur_x = ctx.lx - leading_hang_w;
    let mut bridge_u_prev = false;
    let mut bridge_s_prev = false;

    for chunk in &chunks {
        let rs = &r.styles[chunk.style];
        let own_size = rs.size.map(|z| z * ctx.reduce);
        let _ = write!(
            tspans,
            r#"<tspan x="{cur_x:.4}" y="{y:.4}" text-anchor="start"{}>{}</tspan>"#,
            rs.attrs(own_size),
            escape_text(&chunk.text),
            y = ctx.y,
        );
        if chunk.blank {
            deco.flush_selective(chunk.bridge_underline_after, chunk.bridge_strike_after);
            bridge_u_prev = chunk.bridge_underline_after;
            bridge_s_prev = chunk.bridge_strike_after;
        } else {
            let ink = rs.color.as_deref().unwrap_or(ctx.default_color);
            deco.push(DecoStep {
                x1: cur_x,
                x2: cur_x + chunk.ink_w,
                y: ctx.y,
                fs: chunk.size,
                ink,
                underline: rs.underline,
                strike: rs.strike,
                bridge_underline: bridge_u_prev || chunk.bridge_within_piece,
                bridge_strike: bridge_s_prev || chunk.bridge_within_piece,
            });
            bridge_u_prev = chunk.bridge_underline_after;
            bridge_s_prev = chunk.bridge_strike_after;
        }
        cur_x += chunk.advance_w;
        if chunk.add_extra_after {
            cur_x += extra;
        }
    }

    Some(JustifiedLine {
        tspans,
        deco: deco.finish(),
        painted_w: ctx.target_w + hang_w_total,
    })
}

/// Prepared sub-chunk for run-styled RTL justification (ordered strictly
/// left-to-right in visual coordinates).
struct RtlSubChunk {
    text: String,
    style: usize,
    size: f64,
    width: f64,
    blank: bool,
}

struct RtlGapChunk {
    text: String,
    style: usize,
    size: f64,
    width: f64,
}

enum RtlPrepared {
    Piece(Vec<RtlSubChunk>),
    Gap {
        chunks: Vec<RtlGapChunk>,
        props: Vec<DecoProps>,
        add_extra: bool,
    },
}

/// Lay out one justified RTL line (plain or run-styled) strictly left-to-right
/// in visual coordinates across `[left_x, right_x]`:
/// - Full-line UAX #9 visual ordering keeps embedded LTR phrases (e.g.,
///   `سلام New York امروز`) in left-to-right word order (`New` left of `York`).
/// - The rightmost piece (`piece 0` in pure RTL) lands flush at `right_x`,
///   and each logical separator gap sits to the visual LEFT of the piece it
///   follows — never leaving a space-width inset at the right margin.
///
/// Returns `None` when the line already fills/overflows the band or cannot be
/// resolved as a single bidi paragraph.
pub(crate) fn layout_rtl(ctx: &RtlCtx<'_>) -> Option<JustifiedLine> {
    if ctx.pieces.len() < 2 {
        return None;
    }
    let target_w = (ctx.right_x - ctx.left_x).max(0.0);
    let items = visual_items(ctx.line_text, ctx.pieces, true)?;

    match ctx.runs {
        None => layout_plain_rtl_from_items(ctx, target_w, items),
        Some((r, lo)) => layout_runs_rtl_from_items(ctx, target_w, items, r, lo),
    }
}

fn layout_plain_rtl_from_items(
    ctx: &RtlCtx<'_>,
    target_w: f64,
    items: Vec<VisualItem<'_>>,
) -> Option<JustifiedLine> {
    let total_chars = ctx.line_text.chars().count();
    let has_hang = ctx.line_text.ends_with('\u{00A0}');
    let mut hang_w = 0.0;
    let mut prepared: Vec<(String, f64, bool)> = Vec::with_capacity(items.len());
    let mut natural_w = 0.0;
    for item in items {
        match item {
            VisualItem::Piece {
                text,
                char_start,
                is_rtl,
                dir_override,
            } => {
                let is_line_end = has_hang && char_start + text.chars().count() == total_chars;
                let vis = if is_line_end {
                    let (p, _) = strip_terminal_nbsp(text);
                    hang_w = ctx
                        .cs_face
                        .width_in_runs(ctx.fb_chain, "\u{00A0}", ctx.cs_paint_size);
                    p
                } else {
                    text
                };
                let pw = ctx
                    .cs_face
                    .width_in_runs(ctx.fb_chain, vis, ctx.cs_paint_size);
                let display = isolate_chunk(vis, is_rtl, dir_override);
                natural_w += pw;
                prepared.push((display, pw, false));
            }
            VisualItem::Gap {
                text,
                is_rtl,
                dir_override,
                add_extra,
                ..
            } => {
                let gw = if text.is_empty() {
                    0.0
                } else {
                    ctx.cs_face
                        .width_in_runs(ctx.fb_chain, text, ctx.cs_paint_size)
                };
                let display = if text.is_empty() {
                    String::new()
                } else {
                    isolate_chunk(text, is_rtl, dir_override)
                };
                natural_w += gw;
                prepared.push((display, gw, add_extra));
            }
        }
    }

    let slack = target_w - natural_w;
    if slack <= JUSTIFY_EPS {
        return None;
    }
    let extra = slack / (ctx.pieces.len() - 1) as f64;
    let mut tspans = String::new();
    if hang_w > 0.0 {
        let hang_x = ctx.left_x - hang_w;
        let _ = write!(
            tspans,
            r#"<tspan x="{hang_x:.4}" y="{y:.4}"{attrs}>{}</tspan>"#,
            escape_text(&isolate_rtl("\u{00A0}", true)),
            y = ctx.y,
            attrs = ctx.attrs,
        );
    }
    let mut cur_x = ctx.left_x;
    for (display, w, is_gap) in &prepared {
        if !display.is_empty() {
            let _ = write!(
                tspans,
                r#"<tspan x="{cur_x:.4}" y="{y:.4}"{attrs}>{}</tspan>"#,
                escape_text(display),
                y = ctx.y,
                attrs = ctx.attrs,
            );
        }
        cur_x += *w;
        if *is_gap {
            cur_x += extra;
        }
    }
    Some(JustifiedLine {
        tspans,
        deco: String::new(),
        painted_w: target_w + hang_w,
    })
}

fn layout_runs_rtl_from_items(
    ctx: &RtlCtx<'_>,
    target_w: f64,
    items: Vec<VisualItem<'_>>,
    r: &TextRuns,
    lo: usize,
) -> Option<JustifiedLine> {
    let cs_font = ctx.tb.cs_font.as_deref().or(ctx.tb.font.as_deref());
    let total_chars = ctx.line_text.chars().count();
    let has_hang = ctx.line_text.ends_with('\u{00A0}');
    let mut hang_chunk: Option<(String, usize, f64, f64)> = None;
    let mut prepared: Vec<(RtlPrepared, f64)> = Vec::with_capacity(items.len());
    let mut natural_w = 0.0;

    for item in items {
        match item {
            VisualItem::Piece {
                text,
                char_start,
                is_rtl,
                dir_override,
            } => {
                let is_line_end = has_hang && char_start + text.chars().count() == total_chars;
                let vis = if is_line_end {
                    let (p, _) = strip_terminal_nbsp(text);
                    let hchars = text.chars().count();
                    let hst = r.style_at(lo + char_start + hchars - 1);
                    let hrs = &r.styles[hst];
                    let hfs = hrs.cs_size.map_or(ctx.cs_paint_size, |z| {
                        z * ctx.script_cs.map_or(1.0, |(red, _)| red)
                    });
                    let hface = crate::textmetrics::resolve(
                        cs_font,
                        hrs.bold.unwrap_or(ctx.tb.bold),
                        hrs.italic.unwrap_or(ctx.tb.italic),
                    );
                    let hw = hface.width_in_runs(ctx.fb_chain, "\u{00A0}", hfs);
                    hang_chunk = Some((isolate_rtl("\u{00A0}", true), hst, hfs, hw));
                    p
                } else {
                    text
                };
                let pchars: Vec<char> = vis.chars().collect();
                let mut subs = Vec::new();
                let mut piece_w = 0.0;

                if !vis.is_empty() && is_rtl {
                    let stretches = piece_visual_stretches(vis, is_rtl, dir_override, |i| {
                        r.style_at(lo + char_start + i)
                    });
                    for (a, b, sub_rtl) in stretches {
                        let st = r.style_at(lo + char_start + a);
                        let rs = &r.styles[st];
                        let fs = rs.cs_size.map_or(ctx.cs_paint_size, |z| {
                            z * ctx.script_cs.map_or(1.0, |(red, _)| red)
                        });
                        let seg_face = crate::textmetrics::resolve(
                            cs_font,
                            rs.bold.unwrap_or(ctx.tb.bold),
                            rs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let seg = joined_stretch(&pchars, a, b);
                        let width = seg_face.width_in_runs(ctx.fb_chain, &seg, fs);
                        let display = if dir_override != DirOverride::None {
                            isolate_chunk(&seg, is_rtl, dir_override)
                        } else if sub_rtl {
                            isolate_rtl(&seg, true)
                        } else {
                            seg
                        };
                        piece_w += width;
                        subs.push(RtlSubChunk {
                            blank: is_blank_or_bidi(&pchars[a..b].iter().collect::<String>()),
                            text: display,
                            style: st,
                            size: fs,
                            width,
                        });
                    }
                } else if !vis.is_empty() {
                    let mut i = 0;
                    while i < pchars.len() {
                        let st = r.style_at(lo + char_start + i);
                        let mut j = i + 1;
                        while j < pchars.len() && r.style_at(lo + char_start + j) == st {
                            j += 1;
                        }
                        let seg: String = pchars[i..j].iter().collect();
                        let rs = &r.styles[st];
                        let fs = rs.cs_size.map_or(ctx.cs_paint_size, |z| {
                            z * ctx.script_cs.map_or(1.0, |(red, _)| red)
                        });
                        let seg_face = crate::textmetrics::resolve(
                            cs_font,
                            rs.bold.unwrap_or(ctx.tb.bold),
                            rs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let width = seg_face.width_in_runs(ctx.fb_chain, &seg, fs);
                        let display = isolate_chunk(&seg, is_rtl, dir_override);
                        piece_w += width;
                        subs.push(RtlSubChunk {
                            blank: is_blank_or_bidi(&seg),
                            text: display,
                            style: st,
                            size: fs,
                            width,
                        });
                        i = j;
                    }
                }

                natural_w += piece_w;
                prepared.push((RtlPrepared::Piece(subs), piece_w));
            }
            VisualItem::Gap {
                text: gtext,
                char_start,
                is_rtl: gap_rtl,
                dir_override: gap_ovr,
                add_extra: gap_add_extra,
            } => {
                let mut gap_chunks = Vec::new();
                let mut gap_props = Vec::new();
                let mut gap_w = 0.0;
                if !gtext.is_empty() {
                    let gchars: Vec<char> = gtext.chars().collect();
                    let mut gi = 0;
                    while gi < gchars.len() {
                        let gst = r.style_at(lo + char_start + gi);
                        let mut gj = gi + 1;
                        while gj < gchars.len() && r.style_at(lo + char_start + gj) == gst {
                            gj += 1;
                        }
                        let gseg: String = gchars[gi..gj].iter().collect();
                        let grs = &r.styles[gst];
                        let gfs = grs.cs_size.map_or(ctx.cs_paint_size, |z| {
                            z * ctx.script_cs.map_or(1.0, |(red, _)| red)
                        });
                        let gface = crate::textmetrics::resolve(
                            cs_font,
                            grs.bold.unwrap_or(ctx.tb.bold),
                            grs.italic.unwrap_or(ctx.tb.italic),
                        );
                        let width = gface.width_in_runs(ctx.fb_chain, &gseg, gfs);
                        let display = isolate_chunk(&gseg, gap_rtl, gap_ovr);
                        gap_w += width;
                        gap_chunks.push(RtlGapChunk {
                            text: display,
                            style: gst,
                            size: gfs,
                            width,
                        });
                        gap_props.push(DecoProps::from_style(grs, gfs, ctx.default_color));
                        gi = gj;
                    }
                }
                natural_w += gap_w;
                prepared.push((
                    RtlPrepared::Gap {
                        chunks: gap_chunks,
                        props: gap_props,
                        add_extra: gap_add_extra,
                    },
                    gap_w,
                ));
            }
        }
    }

    let hang_w = hang_chunk.as_ref().map_or(0.0, |h| h.3);
    let slack = target_w - natural_w;
    if slack <= JUSTIFY_EPS {
        return None;
    }
    let extra = slack / (ctx.pieces.len() - 1) as f64;
    let mut tspans = String::new();
    let mut deco = DecoBuilder::new();
    if let Some((hdisp, hst, hfs, hw)) = hang_chunk {
        let rs = &r.styles[hst];
        let own_size = ((hfs - ctx.paint_size).abs() > 1e-9).then_some(hfs);
        let hang_x = ctx.left_x - hw;
        let _ = write!(
            tspans,
            r#"<tspan x="{hang_x:.4}" y="{y:.4}" text-anchor="start"{cf}{}>{}</tspan>"#,
            rs.attrs(own_size),
            escape_text(&hdisp),
            y = ctx.y,
            cf = ctx.cs_family,
        );
    }
    let mut cur_x = ctx.left_x;
    let mut prev_deco: Option<DecoProps> = None;
    let mut bridge_u_prev = false;
    let mut bridge_s_prev = false;

    for (entry, _) in &prepared {
        match entry {
            RtlPrepared::Piece(subs) => {
                let mut next_vis_props: Vec<Option<DecoProps>> = vec![None; subs.len()];
                let mut next_vis: Option<DecoProps> = None;
                for si in (0..subs.len()).rev() {
                    next_vis_props[si] = next_vis.clone();
                    if !subs[si].blank {
                        let nrs = &r.styles[subs[si].style];
                        next_vis =
                            Some(DecoProps::from_style(nrs, subs[si].size, ctx.default_color));
                    }
                }
                for (si, sc) in subs.iter().enumerate() {
                    let rs = &r.styles[sc.style];
                    let own_size = ((sc.size - ctx.paint_size).abs() > 1e-9).then_some(sc.size);
                    let _ = write!(
                        tspans,
                        r#"<tspan x="{cur_x:.4}" y="{y:.4}" text-anchor="start"{cf}{}>{}</tspan>"#,
                        rs.attrs(own_size),
                        escape_text(&sc.text),
                        y = ctx.y,
                        cf = ctx.cs_family,
                    );
                    let dprops = DecoProps::from_style(rs, sc.size, ctx.default_color);
                    if sc.blank {
                        let (bu, bs) = match (&prev_deco, &next_vis_props[si]) {
                            (Some(p), Some(next_props)) => (
                                dprops.underline
                                    && p.bridge_underline(&dprops)
                                    && dprops.bridge_underline(next_props),
                                dprops.strike
                                    && p.bridge_strike(&dprops)
                                    && dprops.bridge_strike(next_props),
                            ),
                            _ => (false, false),
                        };
                        deco.flush_selective(bu, bs);
                        bridge_u_prev = bu;
                        bridge_s_prev = bs;
                        if !bu && !bs {
                            prev_deco = None;
                        }
                    } else {
                        deco.push(DecoStep {
                            x1: cur_x,
                            x2: cur_x + sc.width,
                            y: ctx.y,
                            fs: sc.size,
                            ink: &dprops.ink,
                            underline: rs.underline,
                            strike: rs.strike,
                            bridge_underline: (si == 0 && bridge_u_prev) || si > 0,
                            bridge_strike: (si == 0 && bridge_s_prev) || si > 0,
                        });
                        prev_deco = Some(dprops);
                        bridge_u_prev = true;
                        bridge_s_prev = true;
                    }
                    cur_x += sc.width;
                }
            }
            RtlPrepared::Gap {
                chunks: gap_chunks,
                props: gap_props,
                add_extra,
            } => {
                // Compare effective decoration properties (underline,
                // strikethrough, ink, font size) rather than style index so
                // bold/italic-only transitions keep bridging while undecorated
                // separators break cleanly.
                let (bu, bs) = match (&prev_deco, gap_props.is_empty()) {
                    (Some(p), true) => (p.underline, p.strike),
                    (Some(p), false) => (
                        gap_props.iter().all(|g| p.bridge_underline(g)),
                        gap_props.iter().all(|g| p.bridge_strike(g)),
                    ),
                    (None, _) => (false, false),
                };
                for gc in gap_chunks {
                    let rs = &r.styles[gc.style];
                    let own_size = ((gc.size - ctx.paint_size).abs() > 1e-9).then_some(gc.size);
                    let _ = write!(
                        tspans,
                        r#"<tspan x="{cur_x:.4}" y="{y:.4}" text-anchor="start"{cf}{}>{}</tspan>"#,
                        rs.attrs(own_size),
                        escape_text(&gc.text),
                        y = ctx.y,
                        cf = ctx.cs_family,
                    );
                    cur_x += gc.width;
                }
                deco.flush_selective(bu, bs);
                bridge_u_prev = bu;
                bridge_s_prev = bs;
                if *add_extra {
                    cur_x += extra;
                }
            }
        }
    }

    Some(JustifiedLine {
        tspans,
        deco: deco.finish(),
        painted_w: target_w + hang_w,
    })
}
