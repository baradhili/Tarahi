//! Justified paragraph layout and emission (`Para.HorzAlign = 3`, #701).
//!
//! Wrapped non-last lines of a justified paragraph stretch their inter-word
//! spaces (and, for CJK text, inter-character break opportunities from
//! `textmetrics::wrap`'s kinsoku-aware break classes) so each line spans its
//! full text band (`TxtWidth - LeftMargin - RightMargin`, respecting indents
//! and bullet tab stops). Single-word lines and the last line of each
//! paragraph are never stretched.
//!
//! Positioned `<tspan x="..." y="...">` chunks are emitted rather than SVG
//! `word-spacing` / `letter-spacing` so that:
//! - raster (`usvg` / `resvg`), PDF export (`pdf::walk`), and SVG viewers all
//!   agree on every piece's exact coordinate;
//! - NBSP (`U+00A0`) glue is never stretched (unlike `usvg`'s `word-spacing`);
//! - CJK kinsoku closers, Japanese small kana / prolonged marks, combining
//!   marks, and embedded Latin words stay glued together (unlike
//!   `letter-spacing`).
//!
//! For lines carrying mixed LTR/RTL runs (e.g., an Arabic phrase inside an LTR
//! paragraph or an English phrase inside an RTL paragraph), full-line UAX #9
//! embedding levels and Rule L2 visual ordering run over the whole line BEFORE
//! positioning pieces so multi-word embedded phrases retain their reading
//! order across separate `<tspan>` chunks.

mod bidi;
mod layout;

use bidi::DirOverride;
pub(crate) use layout::{
    layout_plain_ltr, layout_rtl, layout_runs_ltr, LtrRunCtx, PlainLtrCtx, RtlCtx,
};

use super::text::RunStyle;
use super::{escape_attr, floored_stroke};
use std::fmt::Write as _;

/// Minimum positive slack (inches) required before stretching a line —
/// guards against dividing floating-point noise when a line already fills
/// or overflows its band.
pub(super) const JUSTIFY_EPS: f64 = 1e-6;

/// One justified piece of a wrapped line: byte ranges within the line.
/// Piece `0` carries any leading stretchable spaces and bidi format controls
/// (preserved verbatim at `start = 0`). Interior gaps live in `end..gap_end`
/// (`""` at a CJK break, or the exact `' '` / `'\u{3000}'` run between words);
/// the final piece has `gap_end == end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JustifyPiece {
    pub start: usize,
    pub end: usize,
    pub gap_end: usize,
}

/// True for invisible Unicode bidirectional format controls (LRM/RLM/ALM,
/// explicit embeddings/overrides, and isolates) that carry no visible glyphs
/// and must not form standalone justification edge pieces.
pub(super) fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Split one wrapped line into stretchable pieces using the same whitespace
/// separators (`' '`, `'\u{3000}'`) and CJK kinsoku/glue/combining break
/// classes as the greedy wrapper.
///
/// Leading and trailing invisible bidi format controls (`is_bidi_control`)
/// together with adjacent ASCII/ideographic spaces are excluded from gap
/// creation so a control-only edge (e.g. `"\u{200E} alpha beta"` or
/// `"\u{202A}alpha beta \u{202C}"`) never receives justification slack; any
/// leading controls and spaces stay folded into piece `0` (preserving exact
/// byte/char offsets and authored spacing), trailing spaces/controls are
/// ignored, NBSP/WJ glue stays intact, and single-word or blank/bidi-only
/// lines yield fewer than two pieces (signalling "do not justify").
pub(crate) fn justify_pieces(line: &str) -> Vec<JustifyPiece> {
    let is_edge_skippable = |c: char| c == ' ' || c == '\u{3000}' || is_bidi_control(c);
    let Some(first_visible) = line
        .char_indices()
        .find(|&(_, c)| !is_edge_skippable(c))
        .map(|(i, _)| i)
    else {
        return Vec::new();
    };
    let trimmed_end = line
        .char_indices()
        .rev()
        .find(|&(_, c)| !is_edge_skippable(c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    if first_visible >= trimmed_end {
        return Vec::new();
    }

    let mut pieces: Vec<JustifyPiece> = Vec::new();
    let mut piece_start = 0usize;
    let mut in_piece = false;
    let mut pending_space_start: Option<usize> = None;
    let mut prev: Option<char> = None;
    let mut base: Option<char> = None;

    for (rel, c) in line[first_visible..trimmed_end].char_indices() {
        let i = first_visible + rel;
        if c == ' ' || c == '\u{3000}' {
            if in_piece && pending_space_start.is_none() {
                pending_space_start = Some(i);
            }
            prev = Some(c);
            base = Some(c);
            continue;
        }
        if is_bidi_control(c) && pending_space_start.is_some() {
            // Keep interior bidi format controls and their surrounding spaces
            // in one separator rather than creating a standalone control-only
            // piece that would double-allocate justification slack.
            prev = Some(c);
            base = Some(c);
            continue;
        }

        if let Some(sp_start) = pending_space_start.take() {
            pieces.push(JustifyPiece {
                start: piece_start,
                end: sp_start,
                gap_end: i,
            });
            piece_start = i;
        } else if in_piece && crate::textmetrics::cjk_break_after(prev, base, c) {
            pieces.push(JustifyPiece {
                start: piece_start,
                end: i,
                gap_end: i,
            });
            piece_start = i;
        }

        in_piece = true;
        prev = Some(c);
        if !crate::textmetrics::is_combining_pub(c) {
            base = Some(c);
        }
    }

    if in_piece && piece_start < trimmed_end {
        pieces.push(JustifyPiece {
            start: piece_start,
            end: trimmed_end,
            gap_end: trimmed_end,
        });
    }

    pieces
}

/// True when a wrapped line has at least two pieces (at least one stretchable
/// gap) — shared with `textfunc::painted_extent` so ink bounds match the
/// renderer's decision without duplicating break rules.
pub(crate) fn line_justifiable(line: &str) -> bool {
    justify_pieces(line).len() >= 2
}

/// True when a piece/gap string contains only whitespace or invisible bidi
/// format controls (takes no underline or strikethrough).
pub(super) fn is_blank_or_bidi(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || is_bidi_control(c))
}

/// Wrap an RTL chunk in RLI..PDI (`U+2067`..`U+2069`) so `usvg` shapes it with
/// an RTL base inside a left-to-right anchored `<tspan>`, appending an RLM
/// (`U+200F`) when trailing whitespace would otherwise flip to the LTR side.
pub(super) fn isolate_rtl(text: &str, hold_trailing_ws: bool) -> String {
    let hold = if hold_trailing_ws && text.ends_with(char::is_whitespace) {
        "\u{200F}"
    } else {
        ""
    };
    format!("\u{2067}{text}{hold}\u{2069}")
}

/// Strip a single terminal hanging NBSP (`U+00A0`, #235) from a line-end
/// string so justification fit width matches `wrap_block_text_scaled`'s
/// `hang_trim` rule.
pub(super) fn strip_terminal_nbsp(text: &str) -> (&str, bool) {
    match text.strip_suffix('\u{00A0}') {
        Some(prefix) => (prefix, true),
        None => (text, false),
    }
}

/// Wrap a justified chunk in Unicode isolates while preserving any active
/// explicit directional override (`RLO` `U+202E` or `LRO` `U+202D`), so split
/// pieces inside an override (e.g. `def` in `A \u{202E}abc def\u{202C} Z`)
/// retain their override direction when shaped independently.
fn isolate_chunk(text: &str, is_rtl: bool, dir_override: DirOverride) -> String {
    let hold = if is_rtl && text.ends_with(char::is_whitespace) {
        "\u{200F}"
    } else {
        ""
    };
    match dir_override {
        DirOverride::Rtl => {
            let open = if text.starts_with('\u{202E}') {
                ""
            } else {
                "\u{202E}"
            };
            let close = if text.ends_with('\u{202C}') {
                ""
            } else {
                "\u{202C}"
            };
            format!("\u{2067}{open}{text}{hold}{close}\u{2069}")
        }
        DirOverride::Ltr => {
            let open = if text.starts_with('\u{202D}') {
                ""
            } else {
                "\u{202D}"
            };
            let close = if text.ends_with('\u{202C}') {
                ""
            } else {
                "\u{202C}"
            };
            format!("\u{2066}{open}{text}{close}\u{2069}")
        }
        DirOverride::None => {
            if is_rtl {
                isolate_rtl(text, true)
            } else {
                text.to_string()
            }
        }
    }
}

/// Effective decoration properties used to decide underline / strikethrough
/// continuity across a separator gap (ignoring bold/italic-only style changes
/// that do not alter the drawn rule).
#[derive(Clone)]
pub(super) struct DecoProps {
    ink: String,
    fs: f64,
    pub(super) underline: bool,
    pub(super) strike: bool,
}

impl DecoProps {
    pub(super) fn from_style(rs: &RunStyle, fs: f64, default_color: &str) -> Self {
        Self {
            ink: rs.color.as_deref().unwrap_or(default_color).to_string(),
            fs,
            underline: rs.underline,
            strike: rs.strike,
        }
    }

    pub(super) fn bridge_underline(&self, gap: &DecoProps) -> bool {
        self.underline && gap.underline && self.ink == gap.ink && (self.fs - gap.fs).abs() <= 1e-9
    }

    pub(super) fn bridge_strike(&self, gap: &DecoProps) -> bool {
        self.strike && gap.strike && self.ink == gap.ink && (self.fs - gap.fs).abs() <= 1e-9
    }
}

/// Active underline / strikethrough line segment accumulator so adjacent
/// pieces sharing an underlined/struck decoration emit one continuous `<line>`
/// across inter-word or CJK gaps instead of fragmented dashes.
pub(super) struct DecoBuilder {
    underline: Option<DecoSeg>,
    strike: Option<DecoSeg>,
    out: String,
}

struct DecoSeg {
    x1: f64,
    x2: f64,
    y: f64,
    fs: f64,
    ink: String,
}

pub(super) struct DecoStep<'a> {
    pub(super) x1: f64,
    pub(super) x2: f64,
    pub(super) y: f64,
    pub(super) fs: f64,
    pub(super) ink: &'a str,
    pub(super) underline: bool,
    pub(super) strike: bool,
    pub(super) bridge_underline: bool,
    pub(super) bridge_strike: bool,
}

impl DecoBuilder {
    pub(super) fn new() -> Self {
        Self {
            underline: None,
            strike: None,
            out: String::new(),
        }
    }

    pub(super) fn push(&mut self, step: DecoStep<'_>) {
        let mut update = |slot: &mut Option<DecoSeg>, on: bool, dy: f64, bridge_left: bool| {
            if !on {
                if let Some(seg) = slot.take() {
                    flush_deco(&mut self.out, &seg);
                }
                return;
            }
            let yy = step.y + dy * step.fs;
            let can_merge = slot.as_ref().is_some_and(|s| {
                s.ink == step.ink
                    && (s.fs - step.fs).abs() <= 1e-9
                    && (s.y - yy).abs() <= 1e-9
                    && bridge_left
                    && s.x2 <= step.x1 + 1e-5
            });
            if can_merge {
                let seg = slot.as_mut().unwrap();
                seg.x1 = seg.x1.min(step.x1);
                seg.x2 = seg.x2.max(step.x2);
            } else {
                if let Some(seg) = slot.take() {
                    flush_deco(&mut self.out, &seg);
                }
                *slot = Some(DecoSeg {
                    x1: step.x1,
                    x2: step.x2,
                    y: yy,
                    fs: step.fs,
                    ink: step.ink.to_string(),
                });
            }
        };
        update(
            &mut self.underline,
            step.underline,
            0.11,
            step.bridge_underline,
        );
        update(&mut self.strike, step.strike, -0.27, step.bridge_strike);
    }

    pub(super) fn flush_selective(&mut self, keep_underline: bool, keep_strike: bool) {
        if !keep_underline {
            if let Some(seg) = self.underline.take() {
                flush_deco(&mut self.out, &seg);
            }
        }
        if !keep_strike {
            if let Some(seg) = self.strike.take() {
                flush_deco(&mut self.out, &seg);
            }
        }
    }

    pub(super) fn flush(&mut self) {
        self.flush_selective(false, false);
    }

    pub(super) fn finish(mut self) -> String {
        self.flush();
        self.out
    }
}

fn flush_deco(out: &mut String, seg: &DecoSeg) {
    let _ = write!(
        out,
        r#"<line x1="{x1:.4}" y1="{y:.4}" x2="{x2:.4}" y2="{y:.4}" stroke="{c}" stroke-width="{w:.5}"/>"#,
        x1 = seg.x1,
        x2 = seg.x2,
        y = seg.y,
        c = escape_attr(&seg.ink),
        w = floored_stroke(seg.fs * 0.06),
    );
}
