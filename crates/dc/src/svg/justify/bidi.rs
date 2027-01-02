//! Full-line UAX #9 embedding-level resolution and Rule L2 visual ordering for
//! justified lines (#701).

use super::JustifyPiece;

/// Effective directional override state per UAX #9 Rules X2–X8 (`LRO`
/// `U+202D`, `RLO` `U+202E`, scoped by `PDF` `U+202C` and isolate boundaries
/// `U+2066..=U+2069`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DirOverride {
    None,
    Ltr,
    Rtl,
}

/// One item in visual left-to-right order after full-line UAX #9 resolution
/// and Rule L2 reordering.
pub(super) enum VisualItem<'a> {
    Piece {
        text: &'a str,
        char_start: usize,
        is_rtl: bool,
        dir_override: DirOverride,
    },
    Gap {
        text: &'a str,
        char_start: usize,
        is_rtl: bool,
        dir_override: DirOverride,
        /// True on the single visual segment representing a logical separator
        /// gap that receives the gap's justification slack `extra` (prevents
        /// double-allocating slack when a separator splits across e.g. a PDI).
        add_extra: bool,
    },
}

/// Direction stack frame for UAX #9 Rules X2–X8.
#[derive(Clone, Copy)]
enum BidiFrame {
    /// Explicit embedding (`LRE`/`RLE`) or override (`LRO`/`RLO`).
    Explicit(u8, DirOverride),
    /// Isolate boundary (`LRI`/`RLI`/`FSI`) carrying its own base level and
    /// suspending any outer directional override until matching `PDI`.
    Isolate(u8),
}

/// Precompute the inner base direction of every `FSI` (`U+2068`) in `trimmed`
/// in a single O(n) pass per UAX #9 Rule X5c: track all isolate types
/// (`LRI`/`RLI`/`FSI`/`PDI`) on one ordered stack, resolve only the innermost
/// open isolate when it is an unresolved FSI (strictly excluding characters
/// inside nested isolates from outer FSIs), and default to LTR (`false`) when
/// no strong character appears directly inside that FSI.
/// Returns `None` when `trimmed` contains no `FSI` (zero allocation fast path).
fn fsi_inner_rtl_map(trimmed: &str) -> Option<Vec<Option<bool>>> {
    if !trimmed.contains('\u{2068}') {
        return None;
    }
    let mut map: Vec<Option<bool>> = vec![None; trimmed.len()];
    enum Iso {
        Fsi(usize, Option<bool>),
        Other,
    }
    let mut stack: Vec<Iso> = Vec::new();

    for (rel, c) in trimmed.char_indices() {
        match c {
            '\u{2068}' => stack.push(Iso::Fsi(rel, None)),
            '\u{2066}' | '\u{2067}' => stack.push(Iso::Other),
            '\u{2069}' => {
                if let Some(Iso::Fsi(start, rtl)) = stack.pop() {
                    map[start] = Some(rtl.unwrap_or(false));
                }
            }
            _ => {
                if let Some(Iso::Fsi(_, rtl @ None)) = stack.last_mut() {
                    *rtl = match unicode_bidi::bidi_class(c) {
                        unicode_bidi::BidiClass::L => Some(false),
                        unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL => Some(true),
                        _ => None,
                    };
                }
            }
        }
    }
    // Unclosed FSIs resolve with whatever strong char was directly seen, else LTR.
    for entry in stack {
        if let Iso::Fsi(start, rtl) = entry {
            map[start] = Some(rtl.unwrap_or(false));
        }
    }
    Some(map)
}

/// Compute the effective UAX #9 explicit directional override at every byte
/// offset of `line_text` (`0..lead_bytes + trimmed.len()`), honoring nested
/// LRO/RLO/LRE/RLE stacks, isolate suspension (LRI/RLI/FSI..PDI), and UAX #9
/// overflow embedding/isolate counters (`max_explicit_depth` = 125).
fn byte_overrides(trimmed: &str, lead_bytes: usize, base_num: u8) -> Vec<DirOverride> {
    let mut out = vec![DirOverride::None; lead_bytes + trimmed.len()];
    let mut stack: Vec<BidiFrame> = vec![BidiFrame::Explicit(base_num, DirOverride::None)];
    let max_depth = unicode_bidi::Level::max_explicit_depth();
    let mut overflow_isolate = 0u32;
    let mut overflow_embed = 0u32;
    let mut valid_isolate = 0u32;
    let fsi_map = fsi_inner_rtl_map(trimmed);

    for (rel, c) in trimmed.char_indices() {
        let (cur_lvl, cur_ovr) = match stack.last().copied().unwrap() {
            BidiFrame::Explicit(l, o) => (l, o),
            BidiFrame::Isolate(l) => (l, DirOverride::None),
        };
        let next_even = (cur_lvl + 2) & !1;
        let next_odd = if cur_lvl % 2 == 0 {
            cur_lvl + 1
        } else {
            cur_lvl + 2
        };
        let ovr = match c {
            '\u{202D}' => {
                if overflow_isolate == 0 && overflow_embed == 0 && next_even <= max_depth {
                    stack.push(BidiFrame::Explicit(next_even, DirOverride::Ltr));
                    DirOverride::Ltr
                } else {
                    if overflow_isolate == 0 {
                        overflow_embed += 1;
                    }
                    cur_ovr
                }
            }
            '\u{202E}' => {
                if overflow_isolate == 0 && overflow_embed == 0 && next_odd <= max_depth {
                    stack.push(BidiFrame::Explicit(next_odd, DirOverride::Rtl));
                    DirOverride::Rtl
                } else {
                    if overflow_isolate == 0 {
                        overflow_embed += 1;
                    }
                    cur_ovr
                }
            }
            '\u{202A}' => {
                if overflow_isolate == 0 && overflow_embed == 0 && next_even <= max_depth {
                    stack.push(BidiFrame::Explicit(next_even, DirOverride::None));
                } else if overflow_isolate == 0 {
                    overflow_embed += 1;
                }
                DirOverride::None
            }
            '\u{202B}' => {
                if overflow_isolate == 0 && overflow_embed == 0 && next_odd <= max_depth {
                    stack.push(BidiFrame::Explicit(next_odd, DirOverride::None));
                } else if overflow_isolate == 0 {
                    overflow_embed += 1;
                }
                DirOverride::None
            }
            '\u{202C}' => {
                // Rule X7/X8: PDF consumes pending overflow embeddings first
                // and belongs to the embedding level it closes (or current).
                if overflow_isolate == 0 {
                    if overflow_embed > 0 {
                        overflow_embed -= 1;
                    } else if stack.len() > 1
                        && matches!(stack.last(), Some(BidiFrame::Explicit(_, _)))
                    {
                        stack.pop();
                    }
                }
                cur_ovr
            }
            '\u{2066}' | '\u{2067}' | '\u{2068}' => {
                let inner_rtl = match c {
                    '\u{2066}' => false,
                    '\u{2067}' => true,
                    _ => fsi_map
                        .as_ref()
                        .and_then(|m| m.get(rel).copied().flatten())
                        .unwrap_or(false),
                };
                let next = match (inner_rtl, cur_lvl % 2 == 0) {
                    (false, true) => cur_lvl + 2,
                    (false, false) => cur_lvl + 1,
                    (true, true) => cur_lvl + 1,
                    (true, false) => cur_lvl + 2,
                };
                if overflow_isolate == 0 && overflow_embed == 0 && next <= max_depth {
                    valid_isolate += 1;
                    stack.push(BidiFrame::Isolate(next));
                } else {
                    overflow_isolate += 1;
                }
                DirOverride::None
            }
            '\u{2069}' => {
                if overflow_isolate > 0 {
                    overflow_isolate -= 1;
                } else if valid_isolate > 0 {
                    overflow_embed = 0;
                    while !matches!(stack.last(), Some(BidiFrame::Isolate(_))) {
                        stack.pop();
                    }
                    stack.pop();
                    valid_isolate -= 1;
                }
                DirOverride::None
            }
            _ => cur_ovr,
        };
        let b = lead_bytes + rel;
        if b < out.len() {
            out[b] = ovr;
        }
    }
    out
}

/// Resolve full-line UAX #9 embedding levels and apply Rule L2 to reorder
/// piece sub-items and non-empty separator gaps into visual left-to-right
/// order, then map each empty CJK gap to the visual boundary between its two
/// adjacent pieces.
///
/// Keeping non-empty whitespace gaps in the Rule L2 sequence preserves their
/// resolved UAX #9 embedding levels as run boundaries (e.g., `א 12 34 ב` keeps
/// level-1 spaces between level-2 numbers so `12` and `34` reverse to `34 12`),
/// while keeping empty CJK gaps outside Rule L2 guarantees an empty CJK gap
/// can never drift to a line's outer edge when an opposite-direction run flips
/// across it (e.g. `\u{202B}中文אב ...`).
///
/// Returns `None` if `unicode_bidi` splits the line into multiple paragraphs.
pub(super) fn visual_items<'a>(
    line_text: &'a str,
    pieces: &[JustifyPiece],
    line_rtl: bool,
) -> Option<Vec<VisualItem<'a>>> {
    use unicode_bidi::{BidiInfo, Level};

    // Strip at most one leading paragraph-direction mark matching the
    // paragraph base (`toggle_rtl_marks` emits one unclosed LRE for LTR or
    // RLE for RTL); preserve any subsequent nested embeddings (e.g.
    // `\u{202A}\u{202B}אב cd\u{202C} ef` keeps its inner RLE).
    let para_mark = if line_rtl { '\u{202B}' } else { '\u{202A}' };
    let trimmed = line_text.strip_prefix(para_mark).unwrap_or(line_text);
    let lead_bytes = line_text.len() - trimmed.len();
    let base_num = if line_rtl { 1u8 } else { 0u8 };

    let mut info = BidiInfo::new(trimmed, None);
    if info.paragraphs.len() != 1 {
        return None;
    }
    if info.paragraphs[0].level.is_rtl() != line_rtl {
        let forced = if line_rtl { Level::rtl() } else { Level::ltr() };
        info = BidiInfo::new(trimmed, Some(forced));
        if info.paragraphs.len() != 1 {
            return None;
        }
    }
    let para = &info.paragraphs[0];
    let (levels, _runs) = info.visual_runs(para, para.range.clone());
    let overrides = byte_overrides(trimmed, lead_bytes, base_num);

    let level_at = |byte_idx: usize, fallback: u8| -> u8 {
        if byte_idx < lead_bytes {
            return base_num;
        }
        levels
            .get(byte_idx - lead_bytes)
            .map_or(fallback, |l| l.number())
    };
    let ovr_at = |byte_idx: usize| -> DirOverride {
        overrides
            .get(byte_idx)
            .copied()
            .unwrap_or(DirOverride::None)
    };

    #[derive(Clone, Copy)]
    enum RawKind {
        Piece(usize),
        Gap(usize),
    }

    struct RawItem<'a> {
        /// Piece index or logical separator-gap index.
        kind: RawKind,
        text: &'a str,
        char_start: usize,
        level: u8,
        dir_override: DirOverride,
    }

    struct EmptyGap<'a> {
        gap_idx: usize,
        text: &'a str,
        char_start: usize,
        is_rtl: bool,
        dir_override: DirOverride,
    }

    let mut raw_items: Vec<RawItem<'a>> = Vec::with_capacity(pieces.len() * 2);
    let mut empty_gaps: Vec<EmptyGap<'a>> = Vec::new();
    let mut byte_cur = 0usize;
    let mut char_cur = 0usize;

    for (pi, p) in pieces.iter().enumerate() {
        let p_start = if pi == 0 {
            p.start.max(lead_bytes)
        } else {
            p.start
        };
        if p_start < p.end {
            let mut sub_start = p_start;
            let mut cur_lvl = level_at(p_start, base_num);
            let mut cur_ovr = ovr_at(p_start);
            for (rel, _) in line_text[p_start..p.end].char_indices() {
                let b = p_start + rel;
                let l = level_at(b, cur_lvl);
                let ovr = ovr_at(b);
                if l != cur_lvl || ovr != cur_ovr {
                    if sub_start > byte_cur {
                        char_cur += line_text[byte_cur..sub_start].chars().count();
                        byte_cur = sub_start;
                    }
                    raw_items.push(RawItem {
                        kind: RawKind::Piece(pi),
                        text: &line_text[sub_start..b],
                        char_start: char_cur,
                        level: cur_lvl,
                        dir_override: cur_ovr,
                    });
                    sub_start = b;
                    cur_lvl = l;
                    cur_ovr = ovr;
                }
            }
            if sub_start > byte_cur {
                char_cur += line_text[byte_cur..sub_start].chars().count();
                byte_cur = sub_start;
            }
            raw_items.push(RawItem {
                kind: RawKind::Piece(pi),
                text: &line_text[sub_start..p.end],
                char_start: char_cur,
                level: cur_lvl,
                dir_override: cur_ovr,
            });
        }
        if pi + 1 < pieces.len() {
            let gtext = &line_text[p.end..p.gap_end];
            if p.end > byte_cur {
                char_cur += line_text[byte_cur..p.end].chars().count();
                byte_cur = p.end;
            }
            if !gtext.is_empty() {
                // Split non-empty separator text at resolved level or override
                // changes (e.g. `A \u{2067}אב \u{2069} B` splits `" \u{2069} "`
                // into an inner RTL space and an outer LTR space) so Rule L2
                // positions each segment on the proper side while keeping a
                // single `add_extra` allocation for the logical gap `pi`.
                let mut g_sub_start = p.end;
                let mut g_cur_lvl = level_at(p.end, base_num);
                let mut g_cur_ovr = ovr_at(p.end);
                for (rel, _) in gtext.char_indices() {
                    let b = p.end + rel;
                    let l = level_at(b, g_cur_lvl);
                    let ovr = ovr_at(b);
                    if l != g_cur_lvl || ovr != g_cur_ovr {
                        if g_sub_start > byte_cur {
                            char_cur += line_text[byte_cur..g_sub_start].chars().count();
                            byte_cur = g_sub_start;
                        }
                        raw_items.push(RawItem {
                            kind: RawKind::Gap(pi),
                            text: &line_text[g_sub_start..b],
                            char_start: char_cur,
                            level: g_cur_lvl,
                            dir_override: g_cur_ovr,
                        });
                        g_sub_start = b;
                        g_cur_lvl = l;
                        g_cur_ovr = ovr;
                    }
                }
                if g_sub_start > byte_cur {
                    char_cur += line_text[byte_cur..g_sub_start].chars().count();
                    byte_cur = g_sub_start;
                }
                raw_items.push(RawItem {
                    kind: RawKind::Gap(pi),
                    text: &line_text[g_sub_start..p.gap_end],
                    char_start: char_cur,
                    level: g_cur_lvl,
                    dir_override: g_cur_ovr,
                });
            } else {
                let (g_is_rtl, g_ovr) = if p_start < p.end {
                    let prev_char_byte = line_text[p_start..p.end]
                        .char_indices()
                        .next_back()
                        .map_or(p_start, |(rel, _)| p_start + rel);
                    (
                        level_at(prev_char_byte, base_num) % 2 == 1,
                        ovr_at(prev_char_byte),
                    )
                } else {
                    (line_rtl, DirOverride::None)
                };
                empty_gaps.push(EmptyGap {
                    gap_idx: pi,
                    text: gtext,
                    char_start: char_cur,
                    is_rtl: g_is_rtl,
                    dir_override: g_ovr,
                });
            }
        }
    }

    if raw_items.is_empty() {
        return None;
    }

    // UAX #9 Rule L2 over visible piece sub-items and non-empty separator
    // gap segments: from the highest embedding level down to the lowest odd
    // level, reverse every contiguous run at >= lvl.
    let max_level = raw_items
        .iter()
        .map(|it| it.level)
        .max()
        .unwrap_or(base_num);
    let min_odd = raw_items
        .iter()
        .map(|it| it.level)
        .filter(|&l| l % 2 == 1)
        .min();
    if let Some(min_odd) = min_odd {
        for lvl in (min_odd..=max_level).rev() {
            let mut i = 0;
            while i < raw_items.len() {
                if raw_items[i].level >= lvl {
                    let mut j = i + 1;
                    while j < raw_items.len() && raw_items[j].level >= lvl {
                        j += 1;
                    }
                    raw_items[i..j].reverse();
                    i = j;
                } else {
                    i += 1;
                }
            }
        }
    }

    let n_slots = raw_items.len();
    let mut first_pos = vec![usize::MAX; pieces.len()];
    let mut last_pos = vec![0usize; pieces.len()];
    let mut gap_first_pos = vec![usize::MAX; pieces.len()];
    let mut gap_last_pos = vec![0usize; pieces.len()];
    for (pos, it) in raw_items.iter().enumerate() {
        match it.kind {
            RawKind::Piece(pi) => {
                if first_pos[pi] == usize::MAX {
                    first_pos[pi] = pos;
                }
                last_pos[pi] = pos;
            }
            RawKind::Gap(gi) => {
                if gap_first_pos[gi] == usize::MAX {
                    gap_first_pos[gi] = pos;
                }
                gap_last_pos[gi] = pos;
            }
        }
    }

    // Assign each logical separator gap's single justification stretch (`extra`)
    // to one visual segment: the rightmost segment in LTR, or leftmost in RTL
    // (when a gap did not split, `first == last` so that sole segment owns it).
    let mut gap_owns_extra = vec![false; n_slots];
    for gi in 0..pieces.len().saturating_sub(1) {
        if gap_first_pos[gi] != usize::MAX {
            let owner = if line_rtl {
                gap_first_pos[gi]
            } else {
                gap_last_pos[gi]
            };
            gap_owns_extra[owner] = true;
        }
    }

    // Place each empty CJK gap directly at the visual boundary between its
    // two logical pieces (`a = gap_idx`, `b = gap_idx + 1`).
    let mut boundaries: Vec<Option<EmptyGap<'a>>> = (0..=n_slots).map(|_| None).collect();
    for g in empty_gaps {
        let a = g.gap_idx;
        let b = g.gap_idx + 1;
        if first_pos[a] == usize::MAX || first_pos[b] == usize::MAX {
            continue;
        }
        let a_conn = if line_rtl { first_pos[a] } else { last_pos[a] };
        let b_conn = if line_rtl { last_pos[b] } else { first_pos[b] };
        let mut boundary = if last_pos[a] + 1 == first_pos[b] {
            first_pos[b]
        } else if last_pos[b] + 1 == first_pos[a] {
            first_pos[a]
        } else {
            let is_base = |pos: usize| (raw_items[pos].level % 2 == 1) == line_rtl;
            let base_end = if is_base(a_conn) {
                Some((a_conn, b_conn))
            } else if is_base(b_conn) {
                Some((b_conn, a_conn))
            } else {
                None
            };
            if let Some((base_pos, other_pos)) = base_end {
                let step: isize = if other_pos > base_pos { 1 } else { -1 };
                let mut cur = base_pos;
                let mut found = None;
                while cur != other_pos {
                    let next = (cur as isize + step) as usize;
                    if !is_base(next) {
                        found = Some(if step > 0 { next } else { next + 1 });
                        break;
                    }
                    cur = next;
                }
                found
            } else {
                let lo = a_conn.min(b_conn);
                let hi = a_conn.max(b_conn);
                (lo..hi)
                    .find(|&p| is_base(p) != is_base(p + 1))
                    .map(|p| p + 1)
            }
            .unwrap_or_else(|| first_pos[a].max(first_pos[b]).min(n_slots))
        };
        if boundaries[boundary].is_some() {
            if let Some(alt) = (1..n_slots).find(|&i| boundaries[i].is_none()) {
                boundary = alt;
            }
        }
        boundaries[boundary] = Some(g);
    }

    let mut out = Vec::with_capacity(n_slots + pieces.len().saturating_sub(1));
    for (pos, it) in raw_items.into_iter().enumerate() {
        if let Some(g) = boundaries[pos].take() {
            out.push(VisualItem::Gap {
                text: g.text,
                char_start: g.char_start,
                is_rtl: g.is_rtl,
                dir_override: g.dir_override,
                add_extra: true,
            });
        }
        let is_rtl = it.level % 2 == 1;
        match it.kind {
            RawKind::Piece(_) => out.push(VisualItem::Piece {
                text: it.text,
                char_start: it.char_start,
                is_rtl,
                dir_override: it.dir_override,
            }),
            RawKind::Gap(_) => out.push(VisualItem::Gap {
                text: it.text,
                char_start: it.char_start,
                is_rtl,
                dir_override: it.dir_override,
                add_extra: gap_owns_extra[pos],
            }),
        }
    }
    if let Some(g) = boundaries[n_slots].take() {
        out.push(VisualItem::Gap {
            text: g.text,
            char_start: g.char_start,
            is_rtl: g.is_rtl,
            dir_override: g.dir_override,
            add_extra: true,
        });
    }
    Some(out)
}
