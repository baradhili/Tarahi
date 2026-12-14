//! The page canvas: the rendered page as a texture (via the SVG
//! backend), Visio-style rulers with metric ticks, grid overlay,
//! selection frame with handles, drag-to-move, wheel zoom and pan.
//!
//! Gesture arming is PRESS-based (GitHub #59): egui only reports
//! `drag_started` once the pointer is "decidedly dragging" (moved >6 px
//! or held >0.8 s), and its click-vs-drag disambiguation means a
//! natural press-drag-release never produces a `clicked()` — so drags
//! armed on click/drag_started were unreliable no-ops. The canvas arms
//! handle drags, shape moves (via the app), and the marquee on the
//! press frame itself and commits on the release frame.

use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};

use crate::theme::{self, ShellTokens};
use crate::units::{tick_step, tick_tiers, TickTier, Unit};

/// View state for the active page.
#[derive(Debug, Clone)]
pub struct View {
    pub zoom: f32, // 1.0 = 96 px/in
    pub pan: Vec2, // screen offset of the page's top-left corner
    pub show_grid: bool,
    pub show_rulers: bool,
    pub unit: Unit,
    pub fit_pending: bool,
    /// Following the content area: while true, a layout whose content
    /// size changed re-fits (window resize, stencil/ShapeSheet pane
    /// toggles). Manual zoom/pan clears it (Visio-like: resizing must
    /// not clobber the user's view); Fit Page / open / page-switch
    /// re-arm it via `fit_pending`.
    pub fit_mode: bool,
    /// Content size the last fit was computed against.
    pub last_content: Vec2,
    /// Content ORIGIN the last fit was computed against — the LTR/RTL
    /// chrome moves the ruler band between the canvas's edges without
    /// changing the content SIZE, and a fit-mode view must re-center
    /// or the page hides behind the new ruler (PR #269 review).
    pub last_origin: Vec2,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: 1.0,
            pan: Vec2::ZERO,
            show_grid: true,
            show_rulers: true,
            unit: Unit::Mm,
            fit_pending: true,
            fit_mode: false,
            last_content: Vec2::ZERO,
            last_origin: Vec2::ZERO,
        }
    }
}

impl View {
    pub fn px_per_in(&self) -> f32 {
        96.0 * self.zoom
    }

    /// The RASTER density for texture requests (#414): the view's
    /// logical density scaled by the device pixel ratio. Placement,
    /// hit-testing, and every other screen conversion keep
    /// [`Self::px_per_in`] — egui lays out in logical points — so only
    /// the texture-request seams (the layer store's `composite`, the
    /// background-page underlays) rasterize at device density and a
    /// HiDPI compositor upscales nothing. `pixels_per_point` is read
    /// from the egui context each frame (`Context::pixels_per_point`
    /// — the effective value, monitor DPI times any user zoom; the
    /// native value is `native_pixels_per_point` when a future need
    /// wants the un-zoomed monitor scale). The 96-dpi DOCUMENT
    /// convention is untouched: intrinsic sizes, SVG export geometry,
    /// and file-export DPI never see this value.
    pub fn raster_px_per_in(&self, pixels_per_point: f32) -> f32 {
        self.px_per_in() * pixels_per_point
    }

    /// Fit zoom + centered pan for a content area (origin = top-left of
    /// the area below/right of any rulers), and enter fit mode.
    pub fn apply_fit(&mut self, content: Vec2, origin: Vec2, page: &PageGeom) {
        let zx = content.x / (page.w_in as f32 * 96.0);
        let zy = content.y / (page.h_in as f32 * 96.0);
        // Snap DOWN onto the raster ppi-bucket grid (the layer store
        // quantizes to ±0.25 ppi = 1/384 zoom steps): the fit's
        // scrollbar-hysteresis relaxation nudges the zoom for a few
        // frames before settling, and every bucket crossing
        // re-rasterized EVERY shape layer. A floored fit keeps the
        // bucket pinned across the nudges — the step itself is
        // imperceptible, and flooring never overflows the content.
        self.zoom = ((zx.min(zy) * 384.0).floor() / 384.0).clamp(0.1, 8.0);
        let pw = page.w_in as f32 * self.px_per_in();
        let ph = page.h_in as f32 * self.px_per_in();
        self.pan = origin
            + Vec2::new((content.x - pw) / 2.0, (content.y - ph) / 2.0).max(Vec2::new(12.0, 12.0));
        self.fit_mode = true;
        self.last_content = content;
        self.last_origin = origin;
    }

    /// Zoom so the page's WIDTH fills the content area (Visio's
    /// Page Width, #209 step 3): the width-derived zoom bucket-floors
    /// like [`Self::apply_fit`], the page centers horizontally, and the
    /// vertical position centers with the same margin clamp. Not fit
    /// mode — the command is a zoom, not a mode, so a later manual
    /// zoom or a window resize never re-fits.
    pub fn apply_fit_width(&mut self, content: Vec2, origin: Vec2, page: &PageGeom) {
        let zx = content.x / (page.w_in as f32 * 96.0);
        self.zoom = ((zx * 384.0).floor() / 384.0).clamp(0.1, 8.0);
        let pw = page.w_in as f32 * self.px_per_in();
        let ph = page.h_in as f32 * self.px_per_in();
        self.pan = origin
            + Vec2::new((content.x - pw) / 2.0, (content.y - ph) / 2.0).max(Vec2::new(12.0, 12.0));
        self.fit_mode = false;
        self.fit_pending = false;
    }

    /// Whether a newly laid-out content area should trigger a re-fit:
    /// only in fit mode, and only beyond sub-pixel layout jitter — a
    /// change in either the content SIZE or its ORIGIN (the RTL ruler
    /// band moves between canvas edges at the same size) re-centers.
    pub fn wants_refit(&self, origin: Vec2, content: Vec2) -> bool {
        self.fit_mode
            && ((self.last_content - content).length() > 0.5
                || (self.last_origin - origin).length() > 0.5)
    }

    /// Zoom into a page rect and center it in the content area
    /// (GitHub #22 — entering in-place text edit focuses the shape's
    /// text block like Visio's F2). `rect` is page inches, y-up
    /// `(x, y, w, h)`. The block is sized to fill roughly half the
    /// content area, clamped to comfortable bounds (≥ 100 % so text
    /// stays legible, ≤ 400 %), and never zooms OUT below the current
    /// zoom. Leaves fit mode (the caller restores the pre-edit view
    /// explicitly when editing ends); a manual zoom during the edit
    /// is respected — this runs once, on entry.
    pub fn zoom_to_rect(
        &mut self,
        rect: (f64, f64, f64, f64),
        content: Vec2,
        origin: Vec2,
        page: &PageGeom,
    ) {
        let (x, y, w, h) = rect;
        // Degenerate blocks (a hairline block on an empty shape) must
        // not produce absurd zooms: floor each side at 0.25 in.
        let w = (w as f32).max(0.25);
        let h = (h as f32).max(0.25);
        let zx = content.x * 0.5 / (w * 96.0);
        let zy = content.y * 0.5 / (h * 96.0);
        let target = zx.min(zy).clamp(1.0, 4.0);
        self.zoom = target.max(self.zoom).clamp(0.1, 8.0);
        // Center the block's page center (x, page_h − y) at the
        // content area's center: pan = center − block_center_screen.
        let cx = x as f32 + w / 2.0;
        let cy = page.h_in as f32 - (y as f32 + h / 2.0);
        let ppi = self.px_per_in();
        self.pan = origin + content / 2.0 - Vec2::new(cx * ppi, cy * ppi);
        self.fit_mode = false;
        self.fit_pending = false;
    }

    /// Zoom so the selection fills the view (GitHub #237 — Visio's
    /// Zoom ▸ Selected): the rect is scaled to FILL the content area
    /// and its center lands at the content center. Unlike the #22
    /// text-edit zoom the clamps are general — a selection larger
    /// than the view zooms OUT to center it, and the result is
    /// bucket-floored like [`View::apply_fit`] so the layer store's
    /// ppi quantization never re-rasters across nudges. Leaves fit
    /// mode; a later manual zoom is respected as always. `rect` is
    /// page inches, y-up `(x, y, w, h)`.
    pub fn zoom_to_selection(
        &mut self,
        rect: (f64, f64, f64, f64),
        content: Vec2,
        origin: Vec2,
        page: &PageGeom,
    ) {
        let (x, y, w, h) = rect;
        // The zoom floors each side at 0.25 in (a hairline selection
        // must not produce an absurd zoom); the CENTER uses the RAW
        // dimensions — a 1D connector's h=0 selection would land
        // 0.125 in off-center otherwise (#218 review).
        let (wf, hf) = ((w as f32).max(0.25), (h as f32).max(0.25));
        let zx = content.x / (wf * 96.0);
        let zy = content.y / (hf * 96.0);
        self.zoom = ((zx.min(zy) * 384.0).floor() / 384.0).clamp(0.1, 8.0);
        let cx = x as f32 + w as f32 / 2.0;
        let cy = page.h_in as f32 - (y as f32 + h as f32 / 2.0);
        let ppi = self.px_per_in();
        self.pan = origin + content / 2.0 - Vec2::new(cx * ppi, cy * ppi);
        self.fit_mode = false;
        self.fit_pending = false;
    }
}

/// Page geometry in inches (y-down on screen after the flip).
pub struct PageGeom {
    pub w_in: f64,
    pub h_in: f64,
}

pub const RULER: f32 = 22.0;

/// The scrollbar band width (#283) — the horizontal bar sits on the
/// canvas's bottom edge, the vertical bar on the right edge (LEFT
/// under the #257 RTL mirror). The drawable content area shrinks by
/// these bands before the ruler inset (`content_area`), so fit math,
/// wheel anchors and hit tests all see the same area the bars leave.
pub const SCROLLBAR: f32 = 14.0;
const THUMB_MIN: f32 = 24.0;
/// How much of the drawing must stay visible at every pan endpoint
/// (#286): the bound allows panning until at least this much of the
/// drawing EXTENT intersects the content area — Visio's growing
/// drawing area. At least half the visible axis of the extent can
/// still leave (the band keeps a full direction of scroll beyond the
/// drawing edge), so the extent can always grow the range.
pub const EXTENT_KEEP_IN: f32 = 0.5;
/// One scrollbar thumb's geometry inside its track (track-local px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThumbGeom {
    /// Thumb start along the track.
    pub pos: f32,
    pub len: f32,
}

/// The drawing extent (#286): the paper unioned with every passed
/// ink bound (page inches, y-DOWN viewBox coords — off-page ink grows
/// the extent on any side). With no off-page content this is exactly
/// the paper.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtentInches {
    pub corner: (f64, f64),
    pub size: (f64, f64),
    /// The rects that actually carry drawing (page inches, y-down):
    /// the paper, the ink bounds, every background page. The extent
    /// itself is their BOUNDING rect — off-diagonal ink makes the
    /// content non-convex, and [`clamp_pan`]'s 2D visibility
    /// correction needs the real rects to keep part of the DRAWING
    /// (not just the bounding box) visible at every pan (PR #562
    /// CodeRabbit: per-axis keep bands can both land in an empty
    /// quadrant).
    pub content: Vec<(f64, f64, f64, f64)>,
}

impl ExtentInches {
    /// The extent's corner in screen px at `ppi` (#286): the offset
    /// from the page's top-left (where `pan`/`origin` live) to the
    /// EXTENT's top-left. Added to every page-relative pan to get the
    /// extent-relative coordinate the bounded range lives in — left/
    /// up off-page ink shifts the range's zero, it does not merely
    /// widen it (CodeRabbit F1: without this, a negative-corner
    /// extent grows the wrong side's limit and the ink stays
    /// unreachable).
    pub fn corner_px(&self, ppi: f32) -> Vec2 {
        Vec2::new(self.corner.0 as f32 * ppi, self.corner.1 as f32 * ppi)
    }

    /// Union another page-inch rect (y-down) into the extent (PR
    /// #562 review, Greptile P1 + CodeRabbit): background pages
    /// paint from the page's origin at their OWN size, clipped only
    /// by the canvas — a background wider than the paper puts
    /// reachable ink beyond the paper, and the scroll bound must
    /// reach it. A rect contained by the extent never expands it;
    /// non-finite rects are ignored, like [`content_extent`]. The
    /// rect also joins `content` (it carries drawing — see
    /// [`clamp_pan`]'s 2D visibility correction).
    pub fn union_rect(mut self, r: (f64, f64, f64, f64)) -> Self {
        let (x, y, w, h) = r;
        if x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() {
            // The far edge reads OLD corner + size — mutating the
            // corner first would shrink the rect by the same shift
            // it grows by (caught by the offset test below).
            let corner = (self.corner.0.min(x), self.corner.1.min(y));
            self.size.0 = (self.corner.0 + self.size.0).max(x + w) - corner.0;
            self.size.1 = (self.corner.1 + self.size.1).max(y + h) - corner.1;
            self.corner = corner;
            self.content.push((x, y, w, h));
        }
        self
    }
}

/// Union the paper with every passed bound (#286's extent source: the
/// layer store's ink bounds, [`crate::layers::ShapeLayers::content_bounds`]
/// — texture-readiness independent and rotation/group/ink-overflow
/// exact, which is what the removed #283 clamp's static `shape_rect`
/// bounds missed).
pub fn content_extent(page: &PageGeom, bounds: Option<(f64, f64, f64, f64)>) -> ExtentInches {
    let mut min_x = 0.0f64;
    let mut min_y = 0.0f64;
    let mut max_x = page.w_in;
    let mut max_y = page.h_in;
    let mut content = vec![(0.0, 0.0, page.w_in, page.h_in)];
    if let Some((x, y, w, h)) = bounds {
        if x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + w);
            max_y = max_y.max(y + h);
            content.push((x, y, w, h));
        }
    }
    ExtentInches {
        corner: (min_x, min_y),
        size: (max_x - min_x, max_y - min_y),
        content,
    }
}

/// The manual-pan range for one axis, in EXTENT-RELATIVE
/// coordinates: `pan_rel = view.pan - origin + extent.corner·ppi`
/// along the axis — the content-area origin's offset from the
/// extent's start (#286). `extent_px` is the full drawing extent on
/// the axis, `view_px` the content-area size. The bound keeps at
/// least [`EXTENT_KEEP_IN`] inches of the extent visible at each end
/// (Visio's growing drawing area: the range widens as ink moves
/// off-page, so such content is always reachable by scrolling — the
/// #283-review P1 that killed the old clamp).
///
/// Continuous in every argument: the bound moves as the extent does,
/// so a growing extent mid-gesture never snaps the view, and the
/// fitted range (extent + 2·keep ≤ view) is a plain interval around
/// the centered position, not a pin — both #284-review findings stay
/// fixed by construction. `keep_px` is the visible band, already
/// capped by the caller (at most half the viewport axis, the #284
/// round-3 rule).
pub fn pan_range_axis(view_px: f32, extent_px: f32, keep_px: f32) -> (f32, f32) {
    // The band can never exceed half the visible extent or half the
    // viewport — otherwise a scroll bound would park the drawing
    // fully off-screen even at its own edge.
    let keep = keep_px.clamp(0.0, (view_px / 2.0).min(extent_px * 0.5));
    (keep - extent_px, view_px - keep)
}

/// Clamp one axis's EXTENT-RELATIVE pan (see [`pan_range_axis`])
/// into the bounded range (#286).
pub fn clamp_pan_axis(pan_rel: f32, view_px: f32, extent_px: f32, keep_px: f32) -> f32 {
    let (min, max) = pan_range_axis(view_px, extent_px, keep_px);
    pan_rel.clamp(min, max)
}

/// The #286 pan clamp: `origin`/`content` describe the content area
/// (page-relative pan coordinates), `extent` the paper∪ink drawing
/// extent whose corner shifts the range's zero. Applied once per
/// frame AFTER the frame's wheel/zoom/pan/thumb writes and BEFORE
/// gesture arming, hit tests and painting, so the painted frame and
/// the stored `View` agree (the #284 round-2 placement) — and by the
/// Pan & Zoom window's own pan write, so its viewport rectangle and
/// the canvas never disagree.
pub fn clamp_pan(pan: Vec2, origin: Pos2, content: Vec2, extent: &ExtentInches, ppi: f32) -> Vec2 {
    let extent_px = Vec2::new(
        (extent.size.0 as f32 * ppi).max(1.0),
        (extent.size.1 as f32 * ppi).max(1.0),
    );
    let keep = Vec2::splat(EXTENT_KEEP_IN * ppi);
    let c = extent.corner_px(ppi);
    let mut rel = Vec2::new(
        clamp_pan_axis(pan.x - origin.x + c.x, content.x, extent_px.x, keep.x),
        clamp_pan_axis(pan.y - origin.y + c.y, content.y, extent_px.y, keep.y),
    );
    // #286's 2D visibility rule (PR #562 CodeRabbit): the extent is
    // the BOUNDING rect of the content rects, and off-diagonal ink
    // makes the content non-convex — a per-axis-clamped CORNER can
    // park the viewport where each axis's keep band touches a
    // DIFFERENT rect's strip and neither rect is actually visible.
    // While the viewport touches no content rect, nudge toward the
    // L1-nearest one (both axes, re-clamped into the per-axis range —
    // the correction never leaves the range, so the 1D thumb mapping
    // and the next frame's clamp stay consistent). Centering on any
    // content rect is always inside the range, so the loop
    // terminates; ≤4 passes bound it regardless.
    let rects: Vec<[f32; 4]> = extent
        .content
        .iter()
        .map(|&(x, y, w, h)| {
            let x0 = x as f32 * ppi - c.x;
            let y0 = y as f32 * ppi - c.y;
            [x0, y0, x0 + w as f32 * ppi, y0 + h as f32 * ppi]
        })
        .collect();
    for _ in 0..4 {
        let (vmin_x, vmin_y) = (-rel.x, -rel.y);
        let (vmax_x, vmax_y) = (-rel.x + content.x, -rel.y + content.y);
        let mut best: Option<(f32, f32, f32)> = None; // (L1 cost, dx, dy)
        let mut touching = false;
        for r in &rects {
            if vmin_x < r[2] && vmax_x > r[0] && vmin_y < r[3] && vmax_y > r[1] {
                touching = true;
                break;
            }
            // Signed shifts (extent-relative px) that bring the
            // viewport to overlap this rect on each axis — 1 px PAST
            // the gap: an exact-gap move lands the viewport's edge on
            // the rect's edge (zero-width contact, no strict overlap)
            // and the loop would stall there.
            let dx = if vmax_x <= r[0] {
                -(r[0] - vmax_x + 1.0)
            } else if vmin_x >= r[2] {
                vmin_x - r[2] + 1.0
            } else {
                0.0
            };
            let dy = if vmax_y <= r[1] {
                -(r[1] - vmax_y + 1.0)
            } else if vmin_y >= r[3] {
                vmin_y - r[3] + 1.0
            } else {
                0.0
            };
            let cost = dx.abs() + dy.abs();
            if cost > 0.0 && best.is_none_or(|(b, _, _)| cost < b) {
                best = Some((cost, dx, dy));
            }
        }
        if touching {
            break;
        }
        let Some((_, dx, dy)) = best else { break };
        let next = Vec2::new(
            clamp_pan_axis(rel.x + dx, content.x, extent_px.x, keep.x),
            clamp_pan_axis(rel.y + dy, content.y, extent_px.y, keep.y),
        );
        if (next - rel).length() < 1e-3 {
            break; // range-capped: no further progress this pass
        }
        rel = next;
    }
    Vec2::new(origin.x - c.x + rel.x, origin.y - c.y + rel.y)
}

/// Thumb geometry for one axis (#283, re-based on #286's bounded
/// range): the thumb's length is the viewport's share of the full
/// scrollable span (travel + viewport, the #284 round-4 rule) and its
/// position follows the EXTENT-RELATIVE `pan_rel` (see
/// [`pan_range_axis`]) across the travel — thumb at the track start =
/// the extent's start (top/left) at the viewport's start.
pub fn thumb_geom(
    track_len: f32,
    view_px: f32,
    extent_px: f32,
    keep_px: f32,
    pan_rel: f32,
) -> ThumbGeom {
    let (min, max) = pan_range_axis(view_px, extent_px, keep_px);
    let travel = (max - min).max(0.0);
    let frac = if travel > 0.0 {
        (view_px / (travel + view_px)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let len = (track_len * frac).clamp(THUMB_MIN.min(track_len), track_len);
    let span = (track_len - len).max(0.0);
    let t = if travel > 0.0 {
        ((max - pan_rel) / travel).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ThumbGeom { pos: t * span, len }
}

/// The pan a thumb position (track-local px) maps back to, one axis —
/// the inverse of [`thumb_geom`] (#284 round 4; the bounded-range
/// form, #286).
pub fn pan_from_thumb(
    thumb_pos: f32,
    track_len: f32,
    view_px: f32,
    extent_px: f32,
    keep_px: f32,
) -> f32 {
    let (min, max) = pan_range_axis(view_px, extent_px, keep_px);
    let travel = (max - min).max(0.0);
    let frac = if travel > 0.0 {
        (view_px / (travel + view_px)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let len = (track_len * frac).clamp(THUMB_MIN.min(track_len), track_len);
    let span = (track_len - len).max(1.0);
    let t = (thumb_pos / span).clamp(0.0, 1.0);
    // Inverted direction (PR #284 review): thumb at the track's start
    // → pan_rel at its maximum (the drawing's start at the viewport's
    // start); at the end → the minimum.
    max - t * travel
}

/// The canvas's scrollbar bands (#283): (horizontal, vertical). The
/// horizontal bar spans the bottom edge; the vertical bar hugs the
/// right edge — the LEFT edge under the #257 RTL mirror — and stops
/// above the horizontal bar (the corner stays canvas).
fn scrollbar_rects(canvas_rect: Rect) -> (Rect, Rect) {
    let rtl = crate::i18n::rtl();
    let h = Rect::from_min_max(
        Pos2::new(canvas_rect.left(), canvas_rect.bottom() - SCROLLBAR),
        Pos2::new(canvas_rect.right(), canvas_rect.bottom()),
    );
    let v = Rect::from_min_max(
        if rtl {
            Pos2::new(canvas_rect.left(), canvas_rect.top())
        } else {
            Pos2::new(canvas_rect.right() - SCROLLBAR, canvas_rect.top())
        },
        if rtl {
            Pos2::new(
                canvas_rect.left() + SCROLLBAR,
                canvas_rect.bottom() - SCROLLBAR,
            )
        } else {
            Pos2::new(canvas_rect.right(), canvas_rect.bottom() - SCROLLBAR)
        },
    );
    (h, v)
}

/// The drawable canvas inside the scrollbar bands (`content_area`
/// insets the rulers on top of this).
fn inner_canvas_rect(canvas_rect: Rect) -> Rect {
    let rtl = crate::i18n::rtl();
    Rect::from_min_max(
        Pos2::new(
            canvas_rect.left() + if rtl { SCROLLBAR } else { 0.0 },
            canvas_rect.top(),
        ),
        Pos2::new(
            canvas_rect.right() - if rtl { 0.0 } else { SCROLLBAR },
            canvas_rect.bottom() - SCROLLBAR,
        ),
    )
}

/// The drawable content area of a canvas rect: (origin, size), the
/// origin shifted past the rulers when they are showing, minus the
/// page margin `show`/`apply_fit`/`zoom_to_rect` all keep. Shared so
/// the fit math and the text-edit zoom (#22) target the same pixels.
pub fn content_area(canvas_rect: Rect, show_rulers: bool) -> (Pos2, Vec2) {
    // #283: the scrollbar bands shrink the drawable area first — the
    // bars overlay the canvas's bottom and side edges exactly like
    // Visio's, and every consumer of the content area (fit math,
    // wheel anchors, the GUI overlay) must see the same region.
    let canvas_rect = inner_canvas_rect(canvas_rect);
    // #257 item 3: an RTL chrome carries the vertical ruler band on
    // the canvas's RIGHT edge (the mirrored-corner reading of the
    // Office RTL ruler pair). The origin stays AT the canvas's left
    // edge — only the LTR case shifts past a left-edge ruler — and
    // the RTL width below subtracts the right band, so the content
    // rect never starts outside the canvas (PR #269 review: a
    // -RULER origin pushed the fit region 22 px past the left edge
    // while the width cancellation made it 22 px too wide).
    let rtl = crate::i18n::rtl();
    let v_offset = if rtl { 0.0 } else { RULER };
    let content_origin = if show_rulers {
        canvas_rect.left_top() + Vec2::new(v_offset, RULER)
    } else if rtl {
        // keep the drawable width honest without a band
        canvas_rect.left_top()
    } else {
        canvas_rect.left_top()
    };
    let content = if show_rulers && rtl {
        Vec2::new(
            (canvas_rect.right() - RULER - content_origin.x - 12.0).max(50.0),
            (canvas_rect.bottom() - content_origin.y - 12.0).max(50.0),
        )
    } else {
        Vec2::new(
            (canvas_rect.right() - content_origin.x - 12.0).max(50.0),
            (canvas_rect.bottom() - content_origin.y - 12.0).max(50.0),
        )
    };
    (content_origin, content)
}

/// Ruler subdivision depth (#62): 4 = half + quarter ticks (the Visio
/// default); the Ruler & Grid Fine/Normal/Coarse setting can lower it.
const RULER_SUBDIV: u32 = 4;
/// Minor ruler tiers drop out below this pixel spacing (#62) so ticks
/// never smear together when zooming out.
const RULER_MIN_TICK_PX: f64 = 6.0;

/// The displayed grid's line spacing (page inches) — one definition
/// shared by the grid painting and the snap engine's grid target
/// (#109).
pub fn grid_step_in(view: &View) -> f64 {
    view.unit.to_in(5.0)
}

/// The finest ruler subdivision interval currently drawn (page
/// inches), shared by the rulers and the snap engine's
/// ruler-subdivision target (#109): the tiered-tick logic of #62,
/// which drops the finer halves/quarters as the zoom shrinks.
pub fn ruler_interval_in(view: &View) -> f64 {
    let ppi = view.px_per_in();
    let dupx = view.unit.from_in(1.0) as f32 / ppi; // display units per px
    let step = tick_step(dupx as f64, 45.0);
    let px_per_major = step / dupx as f64;
    let tiers = tick_tiers(step, px_per_major, RULER_SUBDIV, RULER_MIN_TICK_PX);
    let finest = tiers.last().map_or(1, |t: &TickTier| t.div as i64);
    view.unit.to_in(step / finest as f64)
}

/// Outcome of interacting with the canvas this frame.
pub struct CanvasOut {
    pub page_rect: Rect,
    /// Full allocated canvas area (drop target checks).
    pub canvas_rect: Rect,
    /// Click landed on empty page area.
    pub clicked_empty: bool,
    /// Selected shape id from a click (hit test done by the app).
    pub click_page_pos: Option<(f64, f64)>,
    /// Double-click position in page inches (y-up); the app hit-tests
    /// and opens the shape's text editor per `EventDblClick`. Fires on
    /// the second click of the pair, which then does not also report a
    /// plain click.
    pub dbl_click_page_pos: Option<(f64, f64)>,
    /// Right-click position in page inches (y-up); the app hit-tests and
    /// opens the shape context menu.
    pub right_click_page_pos: Option<(f64, f64)>,
    /// A stencil drop happened at this pin position (inches, y-up).
    pub drop_pos: Option<(f64, f64)>,
    /// An AutoConnect arrow was clicked (#108): the unit direction
    /// (page-space, y-up) the new shape goes — right/left/up/down.
    pub autoclick: Option<(f64, f64)>,
    /// The arrow under the pointer, if any (#186): (unit direction,
    /// screen position of the tag's center) — the app opens the Quick
    /// Shapes popup beside it (AutoAdd) after a dwell.
    pub arrow_hover: Option<((f64, f64), egui::Pos2)>,
    /// A selection-handle drag finished: (handle, press position,
    /// release position), both in page inches y-up. The app applies the
    /// resize / endpoint move / line move.
    pub handle_drag_done: Option<HandleDragDone>,
    /// Primary press (this frame) on a shape, NOT consumed by a handle:
    /// page inches y-up. The app arms its move-drag from this (the
    /// press, not the click — see the module note).
    pub press_page_pos: Option<(f64, f64)>,
    /// Marquee (empty-area drag) finished: rect in page inches, y-up,
    /// (x0, y0, x1, y1) with y0 <= y1.
    pub marquee_done: Option<(f64, f64, f64, f64)>,
    /// Lasso drag finished (#110, Visio's Lasso Select): the freehand
    /// trail in page inches, y-up. The app selects every shape the
    /// trail touches or encloses.
    pub lasso_done: Option<Vec<(f64, f64)>>,
    /// Freeform drag finished (#132, URS-1225): the sampled pen
    /// stroke in page inches, y-up. The app builds the geometry shape.
    pub freeform_done: Option<Vec<(f64, f64)>>,
    /// A ruler drag released over the page (#113 guides slice): the
    /// guide kind and its page position (inches, y-up).
    pub guide_drop: Option<(GuideSource, (f64, f64))>,
    /// The Connector Tool's gesture finished (#108): (press point,
    /// release point), page inches y-up. Valid only when the release
    /// landed on the page.
    pub connector_drop: Option<((f64, f64), (f64, f64))>,
    /// Marquee rect this frame while dragging (page inches, y-down).
    pub marquee_live: Option<Rect>,
    /// Lasso trail this frame while dragging (screen px).
    pub lasso_live: Option<Vec<Pos2>>,
    /// The Freeform tool's live pen trail (screen px, #132).
    pub freeform_live: Option<Vec<Pos2>>,
    /// Shift held at click time (multi-select toggle).
    pub shift_click: bool,
    /// Ctrl/Cmd+click: follow the hit shape's first hyperlink (#28).
    pub ctrl_click: bool,
    pub zoom_changed: bool,
    /// #283 review: the live move-drag ghost quads in SCREEN px (the
    /// exact `quad_to_screen` mapping) — the #96 "lands where the
    /// ghost showed" contract asserts against these, snap included.
    pub drag_ghost_rects: Vec<Rect>,
}

/// A selection-frame corner, in screen orientation (y-down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Which ruler a guide is dragged out of (#113 guides slice).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideSource {
    /// The left (vertical) ruler → a vertical guide.
    Vertical,
    /// The top (horizontal) ruler → a horizontal guide.
    Horizontal,
    /// The ruler corner square → a guide point.
    Point,
}

/// A guide to paint on the canvas overlay (page inches, y-up) —
/// guides never raster as page ink (Visio: no print, no export).
#[derive(Debug, Clone, Copy)]
pub struct GuideFx {
    pub id: i64,
    pub vertical: Option<bool>, // None = guide point
    pub x: f64,
    pub y: f64,
    pub selected: bool,
}

/// One line-jump hop to paint above the ink (#108): page inches
/// y-up, the jumping line's direction, both strokes and colors (the
/// under line is redrawn through the gap so only the JUMPER breaks —
/// the gap paints in the BACKDROP color, what sits behind the
/// connector at the hop: the canvas composites cached per-shape
/// rasters and cannot cut the jumper's ink the way the export does,
/// so the gap mimics the cut in the color that would show through
/// (#324 phase 3; paper white dashed every hop over a panel, #322)).
/// A MERGED hop's second under run, repainted at ITS crossing through
/// the wider gap like the first (#421) — the canvas-side twin of
/// [`dc::geom::UnderHop`] (an egui color, f32 width).
#[derive(Debug, Clone, Copy)]
pub struct Under2Fx {
    /// Where the second under line crosses the jumper (page, y-up).
    pub at: (f64, f64),
    /// Its direction, unit.
    pub dir: (f32, f32),
    /// Its stroke weight, INCHES — the draw converts with the ppi.
    pub weight: f32,
    pub color: Color32,
}

#[derive(Debug, Clone, Copy)]
pub struct JumpFx {
    pub at: (f64, f64),
    /// The hop's resolved style (#324 phase 4 — Gap paints nothing).
    pub style: dc::geom::JumpStyle,
    /// The color behind the jumper at the hop (the gap's paint).
    pub gap_color: Color32,
    pub dir: (f64, f64),
    pub under: (f64, f64),
    /// Where the under line crosses the JUMPER — its OWN crossing,
    /// never the merged midpoint (#421): the gap bites the under ink
    /// at the real crossings and each repaints there.
    pub under_at: (f64, f64),
    pub weight: f64,
    pub under_weight: f64,
    pub color: Color32,
    pub under_color: Color32,
    /// A MERGED hop's second under run, repainted at ITS crossing
    /// through the wider gap like the first (#421): position (page,
    /// y-up), direction (y-flipped at draw), weight in INCHES — the
    /// draw converts with the view's ppi — and color.
    pub under2: Option<Under2Fx>,
    /// The hop's own half-chord, inches — the axis radius the engine
    /// picked (#294 — LineToLineX × LineJumpFactorX / 2,
    /// style-resolved), widened to `r + span/2` on a MERGED hop
    /// (#421).
    pub radius_in: f32,
}

/// The guide color: Visio's teal guide lines.
const GUIDE: Color32 = Color32::from_rgb(0x00, 0x8F, 0xA3);

/// One grabbable selection handle (GitHub #59). 2D shapes expose the
/// four resize corners; 1D shapes (lines/connectors, resolved
/// Begin/End cells) expose their two endpoints plus the midpoint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandleId {
    Corner(Corner),
    LineBegin,
    LineEnd,
    LineMid,
    /// A geometry row's defining point (#137): the row's X/Y pair,
    /// addressed by Geometry section index and row index on the
    /// SELECTED shape's own sheet.
    /// #157: a row can expose more than its X/Y — curve controls.
    GeoPoint {
        section_ix: i64,
        row_ix: i64,
        cell: GeoCell,
    },
}

/// Which defining value of a geometry row a GeoPoint handle drags
/// (#157): the X/Y end point (a square vertex, #137), an ArcTo's
/// sagitta (a circle control at the arc's apex — the drag recomputes
/// the bulge from the pointer), or an EllipticalArcTo's on-curve
/// control point (a circle control at A/B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoCell {
    X,
    Y,
    Apex,
    OnCurve,
    /// A CubicBezTo row's first control (A,B) — #202 curve handles.
    Ctrl,
    /// A CubicBezTo row's second control (C,D) — #202 curve handles.
    Ctrl2,
    /// A NURBSTo row's E-formula interior control point by group
    /// index — #188 handles; the drag re-emits the formula.
    NurbsPt(usize),
}

/// The ArcTo sagitta implied by a pointer position (#157): |A| is the
/// arc's height over the chord, positive bulging RIGHT of travel
/// (the renderer's own convention). Pure page/local-agnostic math.
pub fn arc_sagitta_from_pointer(cur: (f64, f64), end: (f64, f64), p: (f64, f64)) -> f64 {
    let d = (end.0 - cur.0, end.1 - cur.1);
    let len = d.0.hypot(d.1).max(1e-9);
    let right = (d.1 / len, -d.0 / len); // rot90 CW: right of travel
    let mid = ((cur.0 + end.0) / 2.0, (cur.1 + end.1) / 2.0);
    (p.0 - mid.0) * right.0 + (p.1 - mid.1) * right.1
}

/// The ArcTo apex point (where the sagitta handle sits): mid-chord
/// offset by A along the right-of-travel normal.
pub fn arc_apex(cur: (f64, f64), end: (f64, f64), a: f64) -> (f64, f64) {
    let d = (end.0 - cur.0, end.1 - cur.1);
    let len = d.0.hypot(d.1).max(1e-9);
    let right = (d.1 / len, -d.0 / len);
    let mid = ((cur.0 + end.0) / 2.0, (cur.1 + end.1) / 2.0);
    (mid.0 + a * right.0, mid.1 + a * right.1)
}

/// A finished handle drag (GitHub #59): (handle, press position,
/// release position), both in page inches y-up.
pub type HandleDragDone = (HandleId, (f64, f64), (f64, f64));

/// A handle and its position on the page (inches, y-up).
#[derive(Debug, Clone, Copy)]
pub struct Handle {
    pub id: HandleId,
    pub pos: (f64, f64),
}

/// Grab radius around a handle's center, in points. Generous on
/// purpose: the drawn square is ~7 px, but Visio's handles are easy to
/// grab and a tight radius was part of the #59 no-op feel.
pub const HANDLE_GRAB: f32 = 12.0;

/// Screen position → page inches (y-up), regardless of the pointer's
/// position relative to the page.
pub fn screen_to_page(p: Pos2, view: &View, page: &PageGeom) -> (f64, f64) {
    let x = (p.x - view.pan.x) as f64 / view.px_per_in() as f64;
    let y = page.h_in - (p.y - view.pan.y) as f64 / view.px_per_in() as f64;
    (x, y)
}

/// Page inches (y-up) → screen position.
pub fn page_to_screen(x: f64, y: f64, view: &View, page: &PageGeom) -> Pos2 {
    Pos2::new(
        view.pan.x + x as f32 * view.px_per_in(),
        view.pan.y + (page.h_in - y) as f32 * view.px_per_in(),
    )
}

/// Does a lasso trail (page inches, y-up) touch or enclose an
/// axis-aligned rect (#110, Visio's Lasso Select)? True when any
/// segment crosses the rect, any sample lies inside it, or the trail
/// loops around it (the rect's center inside the trail's polygon) —
/// the trail needs only to TOUCH a shape, unlike the marquee's
/// contained/intersect band.
///
/// `closure_tol` (page inches) decides when the trail's ends count as
/// meeting for the enclosure test. The CALLER derives it from the view
/// scale — a hand-drawn loop ends within a few screen pixels of its
/// start, which is a meaningful inch distance only at the current
/// zoom; a fixed inch epsilon would read every human-drawn lasso as
/// open and never enclose.
pub fn lasso_hits_rect(
    trail: &[(f64, f64)],
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    closure_tol: f64,
) -> bool {
    let inside = |p: (f64, f64)| p.0 >= x && p.0 <= x + w && p.1 >= y && p.1 <= y + h;
    let mut prev: Option<(f64, f64)> = None;
    for &p in trail {
        if inside(p) {
            return true;
        }
        if let Some(a) = prev {
            if seg_crosses(a, p, x, y, w, h) {
                return true;
            }
        }
        prev = Some(p);
    }
    // Enclosed: the rect's center inside the trail polygon (ray cast).
    // ENCLOSURE NEEDS A CLOSED LOOP — the trail's ends meeting. An
    // OPEN wavy trail crosses a center's y-level an odd number of
    // times with every crossing to one side, which the winding sums
    // to ±1 and would misread as "surrounded" (found by the MDI
    // re-run of the lasso kittest; the trail's touch points were
    // always right, the loop test was run on a non-loop).
    let closed = trail
        .first()
        .zip(trail.last())
        .is_some_and(|(f, l)| (f.0 - l.0).hypot(f.1 - l.1) <= closure_tol);
    if !closed {
        return false;
    }
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let mut winding = 0i32;
    // Consecutive segments plus the closing last-to-first edge: with a
    // tolerance closure the ends differ, so the edge that completes the
    // loop can itself cross the center's y-level. For an exactly closed
    // trail that edge is degenerate (equal points never cross).
    for i in 0..trail.len() {
        let (a, b) = (trail[i], trail[(i + 1) % trail.len()]);
        if (a.1 <= cy) != (b.1 <= cy) {
            let t = (cy - a.1) / (b.1 - a.1);
            if a.0 + t * (b.0 - a.0) > cx {
                winding += if b.1 > a.1 { 1 } else { -1 };
            }
        }
    }
    winding != 0
}

/// Liang-Barsky: does segment a→b cross or touch the rect?
fn seg_crosses(a: (f64, f64), b: (f64, f64), x: f64, y: f64, w: f64, h: f64) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, a.0 - x),
        (dx, x + w - a.0),
        (-dy, a.1 - y),
        (dy, y + h - a.1),
    ] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return false; // parallel and outside this boundary
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    true
}

/// Live drag feedback (#96) — drawn above the layers, under nothing:
/// ghost layer quads (moved/stretched textures; a move preview is a
/// quad translation, never a re-raster), dashed screen-space outline
/// fallbacks (also used for the moved selection frame), live 1D line
/// previews, and the dynamic-grid hints of #109. Default/empty = no
/// drag in progress.
#[derive(Default)]
pub struct DragFx {
    /// Layer textures at their live positions (page bbox space).
    pub ghosts: Vec<crate::layers::ShapeQuad>,
    /// Dashed outlines (screen px) — texture-missing fallbacks and the
    /// selection frame following the gesture.
    pub outlines: Vec<Rect>,
    /// Live 1D endpoint previews (screen px segment).
    pub lines: Vec<(Pos2, Pos2)>,
    /// Dynamic-grid alignment/spacing hints (#109, URS-1088), in page
    /// inches y-up — painted as dashed full-canvas alignment lines and
    /// labeled gap segments while a drag is live.
    pub hints: Vec<crate::snap::Hint>,
    /// #226: a styled endpoint-drag ghost is live — the bare
    /// begin→end live line stands down (the ghost IS the styled ink).
    pub endpoint_ghost: bool,
}

/// The currently armed selection handle — the app reads the same
/// egui temp slot the canvas arms on press (#226: the live
/// endpoint-drag preview keys off a `LineBegin`/`LineEnd` gesture).
pub fn armed_handle(ctx: &egui::Context) -> Option<HandleId> {
    ctx.memory(|m| {
        m.data
            .get_temp::<HandleId>(egui::Id::unique("dc-handle-drag"))
    })
}

/// The dynamic-grid hint color: Visio's blue dashed alignment aid.
const HINT: Color32 = Color32::from_rgb(0x2E, 0x75, 0xB6);

/// Visio's glue green (#177): the live glue-target square and the
/// selected connector's glued-site circles.
const GLUE: Color32 = Color32::from_rgb(0x00, 0xB0, 0x50);
/// The reveal symbol's gray (#177): the connection-point
/// square-with-× on approached shapes.
const CONN_PT: Color32 = Color32::from_rgb(0x59, 0x59, 0x59);

/// Connection-point affordances to paint above the ink (#177). The
/// app computes them (pure logic in `connectors.rs`); the argument is
/// the LIVE endpoint position when a connector-endpoint gesture is in
/// progress (Connector Tool draw or a LineBegin/LineEnd handle drag),
/// None otherwise — `None` still carries the selected connector's
/// glued sites.
pub type ConnFxFn<'a> = &'a dyn Fn(Option<(f64, f64)>) -> crate::connectors::ConnPointFx;

/// Live endpoint snapping (#179): page inches in, the snapped position
/// out. The bool is "an endpoint handle of the SELECTED connector is
/// the dragged thing" (the app then excludes that shape from the snap
/// targets); the Connector Tool's fresh draw excludes nothing. Visio
/// snaps the dragged connector end onto connection points and the
/// other glue/snap targets while dragging.
pub type SnapEndpointFn<'a> = &'a dyn Fn(bool, (f64, f64)) -> (f64, f64);

/// Corner-resize snapping (#160): page inches in, the per-axis snapped
/// position out (None = no target on either axis, keep the raw
/// pointer). The app builds this against the page minus the selected
/// shape — its own edges must not attract its own corner. Feeds the
/// live corner preview; the release commits through the same function
/// on the app side, so the two agree by construction.
pub type SnapResizeFn<'a> = &'a dyn Fn((f64, f64)) -> Option<(f64, f64)>;

/// A dashed segment (`on`/`off` in px), the dynamic-grid line style.
fn dashed(p: &egui::Painter, a: Pos2, b: Pos2, color: Color32) {
    let len = (b - a).length();
    if len < 1.0 {
        return;
    }
    let dir = (b - a) / len;
    let (on, off) = (6.0, 4.0);
    let mut t = 0.0;
    while t < len {
        let t2 = (t + on).min(len);
        p.line_segment([a + dir * t, a + dir * t2], Stroke::new(1.0, color));
        t += on + off;
    }
}

/// Draw the whole canvas area (fills `ui`).
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    view: &mut View,
    page: &PageGeom,
    layers: &[crate::layers::ShapeQuad],
    // #286: the drawing extent (paper ∪ visible ink bounds, from the
    // layer store) — the bounded-pan clamp and the scrollbars derive
    // from it.
    extent: &ExtentInches,
    sel_rect: Option<Rect>,   // primary selection (page-inches, y-down)
    extra_sel_rects: &[Rect], // other multi-selection members
    member_hl: &[Rect],       // #156: selected container's members (page-inches, y-down)
    handles: &[Handle],       // grab points for the primary selection
    drag: &DragFx,            // live gesture feedback (#96)
    guides: &[GuideFx],       // #113: guide overlay, above ink
    jumps: &[JumpFx],         // #108: line-jump hops, above ink
    underlays: &[crate::layers::ShapeQuad], // #113: background pages, beneath ink
    connector_tool: bool,     // #108: the Connector Tool is active
    // #209 step 2: the document's AutoConnect toggle — off hides the
    // selection's AutoConnect arrows entirely (Visio hides the tags).
    autoconnect: bool,
    lasso_tool: bool,    // #110: the Lasso Select tool is active
    freeform_tool: bool, // #132: the Freeform tool is active
    pan_tool: bool,      // #283: the Pan tool is active (hand cursor, drag pans)
    stencil_hover: bool,
    // #202: the selected 1D shape's geometry carries a curve row —
    // the selection layer then skips its begin→end chord stroke (the
    // ink is the line; a straight chord over it reads as flattened).
    sel_line_curved: bool,
    // #177: connection-point reveal / glue highlight / glued sites,
    // computed by the app for the live endpoint position (None when
    // no endpoint gesture is live).
    conn_fx: ConnFxFn<'_>,
    // #179: snap the live connector endpoint (preview + drops).
    snap_endpoint: SnapEndpointFn<'_>,
    // #160: snap the live corner-resize preview (per-axis, snap side).
    snap_resize: SnapResizeFn<'_>,
    hit_shape: &dyn Fn((f64, f64)) -> bool, // page inches y-up, for marquee gating
    mouse_page: &mut Option<(f64, f64)>,    // y-up inches, for the status bar
    interaction_lock: bool, // in-place text edit (#22): clicks end it, nothing else arms
) -> CanvasOut {
    let mut out = CanvasOut {
        page_rect: Rect::NOTHING,
        canvas_rect: Rect::NOTHING,
        clicked_empty: false,
        click_page_pos: None,
        dbl_click_page_pos: None,
        right_click_page_pos: None,
        drop_pos: None,
        autoclick: None,
        arrow_hover: None,
        handle_drag_done: None,
        press_page_pos: None,
        marquee_done: None,
        lasso_done: None,
        freeform_done: None,
        guide_drop: None,
        connector_drop: None,
        marquee_live: None,
        lasso_live: None,
        freeform_live: None,
        shift_click: false,
        ctrl_click: false,
        zoom_changed: false,
        drag_ghost_rects: Vec::new(),
    };
    let avail = ui.available_size();
    let (canvas_r, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
    out.canvas_rect = canvas_r;

    // Content area origin (below/right of rulers).
    let (content_origin, content) = content_area(canvas_r, view.show_rulers);

    // Wheel semantics (Visio 2016 parity, #283): Ctrl/Cmd+wheel
    // ZOOMS — anchored at the hover point, or at the selection's
    // center when a selection is active (#237) — and plain wheel
    // scrolls the view (the reporter's exact ask). egui 0.37 does the
    // modifier routing itself and hands the two signals over
    // SEPARATELY: under its `zoom_modifier` (COMMAND — Ctrl on
    // Windows/Linux, Cmd on macOS) the scroll delta is zeroed and the
    // step arrives as `zoom_factor_delta`, so the branches are
    // mutually exclusive by construction and Ctrl never both zooms
    // and scrolls. Shift+wheel and trackpad horizontal scrolls arrive
    // as `smooth_scroll_delta.x` (`horizontal_scroll_modifier` =
    // SHIFT). The zoom keeps the canvas's fixed 1.1 steps keyed off
    // the delta's direction (egui's own factor is a continuous
    // exp() — the discrete step preserves the established wheel feel
    // and the selection-anchor behavior #237/#218 tested). Scroll and
    // zoom are manual: both leave fit mode. The same command modifier
    // gates the drag pan below — a press gesture, untouched here.
    if let Some(hp) = resp.hover_pos() {
        let (delta, zoom_step) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        if zoom_step != 1.0 {
            // The factor IS egui's smoothed step (`zoom_factor_delta`
            // = exp(scroll_zoom_speed × delta)): it already decays
            // across frames as the wheel delta smooths out, so
            // applying it directly keeps one wheel notch one step —
            // quantizing a fixed 1.1 per frame would turn every
            // decaying residual into another full step.
            // The anchor's screen position uses the PRE-zoom ppi — the
            // selection's on-screen center before this step.
            let old_ppi = view.px_per_in();
            let anchor = sel_rect
                .into_iter()
                .chain(extra_sel_rects.iter().copied())
                .reduce(|a, b| a.union(b))
                .map(|r| {
                    Pos2::new(
                        view.pan.x + r.center().x * old_ppi,
                        view.pan.y + r.center().y * old_ppi,
                    )
                })
                // An off-screen selection center must not anchor the
                // zoom (#218 review): after a pan away from the
                // selection, holding it fixed drags the visible area
                // off the cursor — the hovered point anchors instead.
                .filter(|a| canvas_r.contains(*a))
                .unwrap_or(hp);
            let old = view.zoom;
            view.zoom = (view.zoom * zoom_step).clamp(0.1, 8.0);
            let k = view.zoom / old;
            // Keep the anchor point stationary — the hovered pixel, or
            // the selection's center when a selection is active.
            view.pan = anchor.to_vec2() - (anchor.to_vec2() - view.pan) * k;
            view.fit_mode = false;
            out.zoom_changed = true;
        } else if delta.x != 0.0 || delta.y != 0.0 {
            // Scroll (#283): the page's screen offset follows the
            // delta exactly like an egui ScrollArea's content —
            // positive y (wheel up) moves the page down the screen.
            // Clamped to the scrollable extent at this frame's end.
            view.pan += delta;
            view.fit_mode = false;
        }
    }

    // Fit on first layout, and — while in fit mode — again whenever the
    // content area itself changes size (window resize, side panes
    // toggling), so the page stays centered and fully visible.
    if view.fit_pending || view.wants_refit(content_origin.to_vec2(), content) {
        view.apply_fit(content, content_origin.to_vec2(), page);
        view.fit_pending = false;
        out.zoom_changed = true;
    }

    // Pan gestures — manual: leaves fit mode. Middle-drag, the
    // Ctrl/Cmd+drag fallback (a press gesture: the arming block below
    // keeps it from starting a marquee or a move), and — while the
    // Pan tool is active — a plain left drag (#283). The old comment
    // called this "space-drag"; the gesture has been the command
    // modifier since it landed.
    let pan_drag = resp.dragged_by(egui::PointerButton::Middle)
        || (ui.input(|i| i.modifiers.command) && resp.dragged())
        || (pan_tool && resp.dragged());
    if pan_drag {
        view.pan += resp.drag_delta();
        view.fit_mode = false;
    }
    // Cursor feedback (#283): the Pan tool reads as a hand, and any
    // live pan gesture grabs.
    if pan_drag {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
    } else if pan_tool && resp.hovered() {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grab);
    }
    // #287 (PR #562 CodeRabbit L10): the bars' KEYBOARD/AT input runs
    // HERE — before the clamp below and every page-space computation
    // after it — so the painted frame, the thumb geometry and the
    // published a11y value all describe the same pan (the repaint this
    // owes delivers the very next frame). The bars' POINTER input
    // (focus-on-click, thumb drags, track jumps) stays with their
    // painting in `draw_scrollbars`.
    let h_id = egui::Id::unique("dc-scrollbar-h");
    let v_id = egui::Id::unique("dc-scrollbar-v");
    // BOTH bars run — never `||` between the calls (PR #562 greptile
    // P1 + CodeRabbit): short-circuiting would drop the vertical bar's
    // keyboard/AT input for the whole frame whenever the horizontal
    // one moved the view (a horizontal wheel clamping at its bound
    // while the vertical bar is focused, or AccessKit SetValue aimed
    // at both bars in one pass).
    let repaint_h = scrollbar_keys(
        ui,
        h_id,
        view,
        content_origin,
        content,
        extent,
        Axis::Horizontal,
    );
    let repaint_v = scrollbar_keys(
        ui,
        v_id,
        view,
        content_origin,
        content,
        extent,
        Axis::Vertical,
    );
    let repaint_keys = repaint_h || repaint_v;
    // The #286 pan clamp runs HERE (the #284 round-2 placement): after
    // the frame's wheel/zoom/pan/fit/scrollbar-key writes and BEFORE
    // gesture arming, hit tests and painting — the painted frame,
    // every page-space conversion, and the View the app stores must
    // all agree. The bound keeps at least EXTENT_KEEP_IN inches of the
    // drawing extent visible (Visio's growing drawing area); the
    // scrollbars below write within it by construction.
    view.pan = clamp_pan(view.pan, content_origin, content, extent, view.px_per_in());
    if repaint_keys {
        ui.ctx().request_repaint();
    }
    // ---- gesture arming, on the PRESS frame (see module note) ----
    // Handles in screen coords; a press inside HANDLE_GRAB of one wins
    // over everything (resize takes precedence over move, #59).
    let handles_screen: Vec<(HandleId, Pos2)> = handles
        .iter()
        .map(|h| (h.id, page_to_screen(h.pos.0, h.pos.1, view, page)))
        .collect();
    let handle_at = |pos: Pos2| -> Option<HandleId> {
        handles_screen
            .iter()
            .find(|(_, p)| pos.distance(*p) <= HANDLE_GRAB)
            .map(|(id, _)| *id)
    };
    // #108 AutoConnect arrows: one triangle at each mid-edge of the
    // primary selection while the pointer hovers the shape (Visio's
    // blue AutoConnect tags). Returns (screen rect, page-space unit
    // direction) per edge; the app draws the duplicate+connector on a
    // click.
    // sel_rect is page-inches (y-down viewBox); the arrows live in
    // screen px — map the box the way `to_screen` (below) does.
    let sel_screen = sel_rect.map(|sr| {
        let tl = Pos2::new(
            view.pan.x + sr.left() * view.px_per_in(),
            view.pan.y + sr.top() * view.px_per_in(),
        );
        Rect::from_min_size(
            tl,
            Vec2::new(
                sr.width() * view.px_per_in(),
                sr.height() * view.px_per_in(),
            ),
        )
    });
    let autoc_arrows: Option<Vec<(Rect, (f64, f64))>> = if autoconnect {
        sel_screen.map(|sr| {
            let c = sr.center();
            [
                (Pos2::new(sr.right() + 9.0, c.y), (1.0, 0.0)),
                (Pos2::new(sr.left() - 9.0, c.y), (-1.0, 0.0)),
                (Pos2::new(c.x, sr.top() - 9.0), (0.0, 1.0)),
                (Pos2::new(c.x, sr.bottom() + 9.0), (0.0, -1.0)),
            ]
            .into_iter()
            .map(|(pos, dir)| (Rect::from_center_size(pos, Vec2::splat(18.0)), dir))
            .collect()
        })
    } else {
        None
    };
    let arrow_at = |pos: Pos2| -> Option<(f64, f64)> {
        autoc_arrows
            .as_ref()?
            .iter()
            .find(|(r, _)| r.contains(pos))
            .map(|(_, d)| *d)
    };
    let arrow_hover = ui.input(|i| i.pointer.hover_pos()).and_then(|p| {
        arrow_at(p).map(|dir| {
            let center = autoc_arrows
                .as_ref()
                .and_then(|tags| {
                    tags.iter()
                        .find(|(r, _)| r.contains(p))
                        .map(|(r, _)| r.center())
                })
                .unwrap_or(p);
            (dir, center)
        })
    });
    out.arrow_hover = arrow_hover;
    let hover_in_sel = resp
        .hover_pos()
        .is_some_and(|p| sel_screen.is_some_and(|sr| sr.contains(p)) || arrow_at(p).is_some());

    // Stable literal ids are intended for the drag-state memory keys.
    let mem_handle = egui::Id::unique("dc-handle-drag");
    let mem_start = egui::Id::unique("dc-drag-start");
    let mem_marquee = egui::Id::unique("dc-marquee");
    let mem_lasso = egui::Id::unique("dc-lasso");
    let mem_freeform = egui::Id::unique("dc-freeform");
    let mem_guide = egui::Id::unique("dc-guide-drag");
    let mem_connector = egui::Id::unique("dc-connector-drag");
    let mem_autoc = egui::Id::unique("dc-autoclick");
    let primary_pressed = ui.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary));
    let primary_released = ui.input(|i| i.pointer.button_released(egui::PointerButton::Primary));
    // The scrollbar bands own their presses (#283, local CodeRabbit
    // round 3): egui's `contains_pointer` ignores occlusion — the
    // canvas AND the later-allocated bar responses all contain a band
    // press — so without this guard a thumb drag over a shape also
    // arms that shape's move-drag and drags it with the view.
    let scrollbar_press = ui.input(|i| i.pointer.press_origin()).is_some_and(|p| {
        let (hband, vband) = scrollbar_rects(canvas_r);
        hband.contains(p) || vband.contains(p)
    });

    if primary_pressed
        && resp.contains_pointer()
        && !scrollbar_press
        && !interaction_lock
        // The Pan tool (#283) owns the gesture: a press never arms a
        // marquee, a move-drag, a connector, a guide or an arrow
        // click — dragging pans, clicking does nothing.
        && !pan_tool
    {
        // `press_origin` is where this press began (set by the press
        // event itself), so it is always Some on this frame.
        let p = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| ui.input(|i| i.pointer.interact_pos()));
        if let Some(p) = p {
            ui.ctx().memory_mut(|m| m.data.insert_temp(mem_start, p));
            let rtl = crate::i18n::rtl();
            // A Ctrl/Cmd press starts a pan gesture (see pan_drag
            // above): it must not arm a marquee or a move-drag, or the
            // release commits a selection clobbering pan. A press on a
            // selection handle still wins (#59) — handles keep
            // priority over the pan.
            if let Some(id) = handle_at(p) {
                ui.ctx().memory_mut(|m| m.data.insert_temp(mem_handle, id));
            } else if let Some(dir) = arrow_at(p) {
                ui.ctx().memory_mut(|m| m.data.insert_temp(mem_autoc, dir));
            } else if connector_tool {
                // The Connector Tool (#108) owns the gesture: press
                // anywhere (on a shape = glue start), release on the
                // page to draw the connector.
                let page_pos = screen_to_page(p, view, page);
                ui.ctx()
                    .memory_mut(|m| m.data.insert_temp(mem_connector, page_pos));
            } else if freeform_tool && !ui.input(|i| i.modifiers.command) {
                // The Freeform Tool (#132) owns the gesture the same
                // way (#218 review): a press OVER an existing shape
                // starts the pen stroke, not a shape move — the empty-
                // page-only branch below never saw those presses. The
                // command modifier keeps its old pass-through.
                ui.ctx()
                    .memory_mut(|m| m.data.insert_temp(mem_freeform, vec![p]));
            } else if view.show_rulers
                && ((rtl && p.x > canvas_r.right() - RULER)
                    || (!rtl && p.x < canvas_r.left() + RULER)
                    || p.y < canvas_r.top() + RULER)
            {
                // A ruler drag pulls a guide out (#113): the corner
                // square yields a guide point, the vertical band (LEFT
                // edge LTR, RIGHT edge under the #257 RTL mirror) a
                // vertical guide, the top band a horizontal one. Only
                // the ACTIVE band is a ruler (PR #269 review): the
                // opposite edge is drawable canvas, and accepting both
                // armed guide drags on presses that should select or
                // move shapes in that strip.
                let in_vband = if rtl {
                    p.x > canvas_r.right() - RULER
                } else {
                    p.x < canvas_r.left() + RULER
                };
                let src = if in_vband && p.y < canvas_r.top() + RULER {
                    GuideSource::Point
                } else if in_vband {
                    GuideSource::Vertical
                } else {
                    GuideSource::Horizontal
                };
                ui.ctx().memory_mut(|m| m.data.insert_temp(mem_guide, src));
            } else if !ui.input(|i| i.modifiers.command) {
                let page_pos = screen_to_page(p, view, page);
                if hit_shape(page_pos) {
                    // The app arms its move-drag from the press.
                    out.press_page_pos = Some(page_pos);
                } else if lasso_tool {
                    // Empty page with the Lasso Select tool (#110):
                    // the press starts a freehand trail.
                    ui.ctx()
                        .memory_mut(|m| m.data.insert_temp(mem_lasso, vec![p]));
                } else {
                    // Empty page: marquee select.
                    ui.ctx()
                        .memory_mut(|m| m.data.insert_temp(mem_marquee, true));
                }
            }
        }
    }

    // Commit an armed handle drag on the release frame. egui's own
    // drag_stopped() needs the drag to have "officially" started (>6 px
    // of travel or >0.8 s hold), which tiny precise drags never reach —
    // so the arm/commit pair is tracked here instead (#59).
    // AutoConnect arrow click (#108): the arm commits when the
    // release stays inside the arrow.
    let armed_autoc = ui
        .ctx()
        .memory(|m| m.data.get_temp::<(f64, f64)>(mem_autoc));
    if primary_released || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.ctx()
            .memory_mut(|m| m.data.remove::<(f64, f64)>(mem_autoc));
        if let (Some(dir), true) = (armed_autoc, primary_released) {
            if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                if arrow_at(p) == Some(dir) {
                    out.autoclick = Some(dir);
                }
            }
        }
    }
    let armed_handle = ui.ctx().memory(|m| m.data.get_temp::<HandleId>(mem_handle));
    if primary_released || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.ctx()
            .memory_mut(|m| m.data.remove::<HandleId>(mem_handle));
        if let (Some(id), true) = (armed_handle, primary_released) {
            let start = ui.ctx().memory(|m| m.data.get_temp::<Pos2>(mem_start));
            let end = ui.input(|i| i.pointer.interact_pos());
            if let (Some(s), Some(e)) = (start, end) {
                out.handle_drag_done = Some((
                    id,
                    screen_to_page(s, view, page),
                    screen_to_page(e, view, page),
                ));
            }
        }
    }

    // Guide drag (#113): armed on a ruler press above; a dashed
    // preview line/point follows the pointer while the button is
    // held; releasing over the page drops the guide, releasing
    // anywhere else cancels (Visio drops only onto the page).
    let guide_armed = ui
        .ctx()
        .memory(|m| m.data.get_temp::<GuideSource>(mem_guide));
    let mut guide_live: Option<(GuideSource, (f64, f64))> = None;
    if let Some(src) = guide_armed {
        if primary_released || !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx()
                .memory_mut(|m| m.data.remove::<GuideSource>(mem_guide));
            if primary_released {
                if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                    let page_pos = screen_to_page(p, view, page);
                    if page_pos.0 >= 0.0
                        && page_pos.0 <= page.w_in
                        && page_pos.1 >= 0.0
                        && page_pos.1 <= page.h_in
                    {
                        out.guide_drop = Some((src, page_pos));
                    }
                }
            }
        } else if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            guide_live = Some((src, screen_to_page(p, view, page)));
        }
    }

    // Connector Tool gesture (#108): rubber line from the press point
    // to the pointer; release on the page draws the connector (the
    // app decides glue from both endpoints), release off the page
    // cancels.
    let connector_armed = ui
        .ctx()
        .memory(|m| m.data.get_temp::<(f64, f64)>(mem_connector));
    let mut connector_live: Option<((f64, f64), (f64, f64))> = None;
    if let Some(from) = connector_armed {
        if primary_released || !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx()
                .memory_mut(|m| m.data.remove::<(f64, f64)>(mem_connector));
            if primary_released {
                if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
                    let to = snap_endpoint(false, screen_to_page(p, view, page));
                    if to.0 >= 0.0 && to.0 <= page.w_in && to.1 >= 0.0 && to.1 <= page.h_in {
                        out.connector_drop = Some((from, to));
                    }
                }
            }
        } else if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            // #179: the rubber end snaps like the drop will — Visio
            // magnetizes the live endpoint to glue targets.
            let to = snap_endpoint(false, screen_to_page(p, view, page));
            connector_live = Some((from, to));
        }
    }

    // Lasso (#110, Visio's Lasso Select): armed on an empty-page press
    // while the tool is active; the freehand trail follows the pointer;
    // release selects every shape the trail touches or encloses. A
    // near-zero-length trail is just a click on empty page — the click
    // path handles selection.
    let lasso_armed = ui.ctx().memory(|m| m.data.get_temp::<Vec<Pos2>>(mem_lasso));
    if let Some(mut trail) = lasso_armed {
        if primary_released || !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx()
                .memory_mut(|m| m.data.remove::<Vec<Pos2>>(mem_lasso));
            if primary_released {
                let len_px: f32 = trail.windows(2).map(|w| w[0].distance(w[1])).sum();
                if len_px > 2.0 && trail.len() >= 2 {
                    out.lasso_done = Some(
                        trail
                            .iter()
                            .map(|p| screen_to_page(*p, view, page))
                            .collect(),
                    );
                }
            }
        } else if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            // Extend the trail; near-duplicate samples only bloat it.
            if trail.last().is_none_or(|l| l.distance(p) > 0.75) {
                trail.push(p);
                ui.ctx()
                    .memory_mut(|m| m.data.insert_temp(mem_lasso, trail.clone()));
            }
            out.lasso_live = Some(trail);
        }
    }

    // Freeform (#132, URS-1225): armed on an empty-page press while
    // the tool is active; the pen trail samples the pointer; release
    // hands the stroke to the app, which builds the geometry shape.
    let freeform_armed = ui
        .ctx()
        .memory(|m| m.data.get_temp::<Vec<Pos2>>(mem_freeform));
    if let Some(mut trail) = freeform_armed {
        if primary_released || !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx()
                .memory_mut(|m| m.data.remove::<Vec<Pos2>>(mem_freeform));
            if primary_released {
                let len_px: f32 = trail.windows(2).map(|w| w[0].distance(w[1])).sum();
                if len_px > 2.0 && trail.len() >= 2 {
                    out.freeform_done = Some(
                        trail
                            .iter()
                            .map(|p| screen_to_page(*p, view, page))
                            .collect(),
                    );
                }
            }
        } else if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            if trail.last().is_none_or(|l| l.distance(p) > 0.75) {
                trail.push(p);
                ui.ctx()
                    .memory_mut(|m| m.data.insert_temp(mem_freeform, trail.clone()));
            }
            out.freeform_live = Some(trail);
        }
    }

    // Marquee: armed on an empty-page press above; live band while the
    // button is held, committed on release. A degenerate (zero-area)
    // band is just a click on empty page — the click path already
    // handles selection, and running an intersection on a point can
    // MISS zero-height 1D bboxes whose cells were rounded to 6 decimals
    // (#59), clobbering a fresh placement's selection.
    let marqueeing = ui
        .ctx()
        .memory(|m| m.data.get_temp::<bool>(mem_marquee))
        .unwrap_or(false);
    if marqueeing {
        if primary_released || !ui.input(|i| i.pointer.primary_down()) {
            ui.ctx().memory_mut(|m| m.data.remove::<bool>(mem_marquee));
            let start = ui.ctx().memory(|m| m.data.get_temp::<Pos2>(mem_start));
            let end = ui.input(|i| i.pointer.interact_pos());
            if let (Some(start), Some(end)) = (start, end) {
                let (sx, sy) = screen_to_page(start, view, page);
                let (ex, ey) = screen_to_page(end, view, page);
                if (ex - sx).abs() > 1e-6 || (ey - sy).abs() > 1e-6 {
                    let (y0, y1) = if sy < ey { (sy, ey) } else { (ey, sy) };
                    out.marquee_done = Some((sx.min(ex), y0, sx.max(ex), y1));
                }
            }
        } else if let Some(start) = ui.ctx().memory(|m| m.data.get_temp::<Pos2>(mem_start)) {
            if let Some(cur) = ui.input(|i| i.pointer.interact_pos()) {
                out.marquee_live = Some(Rect::from_two_pos(start, cur));
            }
        }
    }

    // The Connector Tool draws with a crosshair (Visio); the Lasso
    // trails freehand and the Freeform pen lays down a stroke — all
    // crosshairs (#218 review round 3).
    if connector_tool || lasso_tool || freeform_tool {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Crosshair);
    }
    // AutoConnect arrow cursor.
    if let Some(hp) = resp.hover_pos() {
        if arrow_at(hp).is_some() {
            ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::PointingHand);
        }
    }
    // Handle cursors.
    if let Some(hp) = resp.hover_pos() {
        if let Some(c) = handle_at(hp) {
            ui.output_mut(|o| {
                o.cursor_icon = match c {
                    HandleId::Corner(Corner::TopLeft | Corner::BottomRight) => {
                        egui::CursorIcon::ResizeNwSe
                    }
                    HandleId::Corner(Corner::TopRight | Corner::BottomLeft) => {
                        egui::CursorIcon::ResizeNeSw
                    }
                    HandleId::LineBegin | HandleId::LineEnd => egui::CursorIcon::Crosshair,
                    HandleId::LineMid => egui::CursorIcon::AllScroll,
                    HandleId::GeoPoint { .. } => egui::CursorIcon::Crosshair,
                }
            });
        }
    }

    let page_px = Vec2::new(
        page.w_in as f32 * view.px_per_in(),
        page.h_in as f32 * view.px_per_in(),
    );
    let page_tl = view.pan.to_pos2();
    out.page_rect = Rect::from_min_size(page_tl, page_px);

    // Paint order: desk, page shadow+paper, grid, texture, selection.
    // The desk and rulers follow the visual mode; the page paper stays
    // white — it is the document, not the shell (GitHub #52).
    let t = theme::shell_tokens(ui.visuals());
    let p = ui.painter().with_clip_rect(canvas_r);
    p.rect_filled(canvas_r, 0.0, t.desk);
    // shadow
    p.rect_filled(
        Rect::from_min_size(page_tl + Vec2::splat(3.0), page_px),
        0.0,
        Color32::from_black_alpha(28),
    );
    p.rect_filled(out.page_rect, 0.0, Color32::WHITE);
    p.rect_stroke(
        out.page_rect,
        0.0,
        Stroke::new(1.0, t.page_edge),
        egui::StrokeKind::Middle,
    );
    // Grid (5 mm spacing in display units): on the paper, beneath every
    // shape and background page, as in Visio — drawn after the layers
    // it showed through filled shapes (#306).
    if view.show_grid {
        let step_px = grid_step_in(view) as f32 * view.px_per_in();
        if step_px >= 5.0 {
            let mut x = out.page_rect.left() + step_px;
            while x < out.page_rect.right() {
                p.line_segment(
                    [
                        Pos2::new(x, out.page_rect.top()),
                        Pos2::new(x, out.page_rect.bottom()),
                    ],
                    Stroke::new(0.5, Color32::from_gray(216)),
                );
                x += step_px;
            }
            let mut y = out.page_rect.top() + step_px;
            while y < out.page_rect.bottom() {
                p.line_segment(
                    [
                        Pos2::new(out.page_rect.left(), y),
                        Pos2::new(out.page_rect.right(), y),
                    ],
                    Stroke::new(0.5, Color32::from_gray(216)),
                );
                y += step_px;
            }
        }
    }

    // Background pages (#113, URS-1158): stacked beneath everything
    // drawn on this page — deepest background first.
    for q in underlays {
        let tl = page_to_screen(q.bbox.0, page.h_in - q.bbox.1, view, page);
        let br = page_to_screen(
            q.bbox.0 + q.bbox.2,
            page.h_in - (q.bbox.1 + q.bbox.3),
            view,
            page,
        );
        p.image(
            q.tex,
            Rect::from_two_pos(tl, br),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    // Per-shape layers (#93), z-order = model order: each quad is the
    // layer texture at its bounds (y-down viewBox inches —
    // page_to_screen flips to its y-up convention).
    for q in layers {
        let tl = page_to_screen(q.bbox.0, page.h_in - q.bbox.1, view, page);
        let br = page_to_screen(
            q.bbox.0 + q.bbox.2,
            page.h_in - (q.bbox.1 + q.bbox.3),
            view,
            page,
        );
        p.image(
            q.tex,
            Rect::from_two_pos(tl, br),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // Guides (#113): dashed teal lines / point crosshairs above the
    // ink, below the selection chrome. A selected guide draws solid;
    // a live ruler-drag preview follows the pointer.
    let draw_guide = |g: GuideFx, live: bool| {
        let color = if g.selected {
            Color32::from_rgb(0x00, 0x6D, 0x7D)
        } else {
            GUIDE
        };
        match g.vertical {
            Some(true) => {
                let x = page_to_screen(g.x, 0.0, view, page).x;
                let (a, b) = (
                    Pos2::new(x, out.page_rect.top()),
                    Pos2::new(x, out.page_rect.bottom()),
                );
                if g.selected || live {
                    p.line_segment([a, b], Stroke::new(1.2, color));
                } else {
                    dashed(&p, a, b, color);
                }
            }
            Some(false) => {
                let y = page_to_screen(0.0, g.y, view, page).y;
                let (a, b) = (
                    Pos2::new(out.page_rect.left(), y),
                    Pos2::new(out.page_rect.right(), y),
                );
                if g.selected || live {
                    p.line_segment([a, b], Stroke::new(1.2, color));
                } else {
                    dashed(&p, a, b, color);
                }
            }
            None => {
                // Guide point: a small crosshair.
                let c = page_to_screen(g.x, g.y, view, page);
                let r = if g.selected || live { 7.0 } else { 5.0 };
                p.line_segment(
                    [c + Vec2::new(-r, 0.0), c + Vec2::new(r, 0.0)],
                    Stroke::new(1.2, color),
                );
                p.line_segment(
                    [c + Vec2::new(0.0, -r), c + Vec2::new(0.0, r)],
                    Stroke::new(1.2, color),
                );
            }
        }
    };
    for g in guides {
        draw_guide(*g, false);
    }
    if let Some((src, pos)) = guide_live {
        let g = match src {
            GuideSource::Vertical => GuideFx {
                id: -1,
                vertical: Some(true),
                x: pos.0,
                y: 0.0,
                selected: false,
            },
            GuideSource::Horizontal => GuideFx {
                id: -1,
                vertical: Some(false),
                x: 0.0,
                y: pos.1,
                selected: false,
            },
            GuideSource::Point => GuideFx {
                id: -1,
                vertical: None,
                x: pos.0,
                y: pos.1,
                selected: false,
            },
        };
        draw_guide(g, true);
    }

    // Selection frame (page-inch rect → screen).
    let to_screen = |r: Rect| {
        let tl = Pos2::new(
            view.pan.x + r.left() * view.px_per_in(),
            view.pan.y + r.top() * view.px_per_in(),
        );
        Rect::from_min_size(
            tl,
            Vec2::new(r.width() * view.px_per_in(), r.height() * view.px_per_in()),
        )
    };
    for er in extra_sel_rects.iter().map(|r| to_screen(*r)) {
        p.rect_stroke(
            er,
            0.0,
            Stroke::new(1.0, t.selection),
            egui::StrokeKind::Middle,
        );
    }
    // 1D selection: Visio shows the segment itself plus endpoint
    // handles, not a bounding box. The handle set tells them apart.
    let line_handles: Option<(Pos2, Pos2)> = {
        let beg = handles_screen
            .iter()
            .find(|(id, _)| *id == HandleId::LineBegin)
            .map(|(_, p)| *p);
        let end = handles_screen
            .iter()
            .find(|(id, _)| *id == HandleId::LineEnd)
            .map(|(_, p)| *p);
        beg.zip(end)
    };
    if let Some((beg, end)) = line_handles {
        // #202: a curved connector's ink IS the line — stroking the
        // straight begin→end chord over it reads as "the drag
        // flattened the curve". Only all-straight rows keep the chord.
        if !sel_line_curved {
            p.line_segment([beg, end], Stroke::new(1.2, t.selection));
        }
    } else if let Some(sr) = sel_rect.map(to_screen) {
        p.rect_stroke(
            sr,
            0.0,
            Stroke::new(1.2, t.selection),
            egui::StrokeKind::Middle,
        );
    }
    // Handles: resize corners are squares; 1D endpoints are Visio's
    // larger filled squares and the midpoint an open circle.
    for (id, pos) in &handles_screen {
        match id {
            // Geometry vertex handles (#137): Visio's small filled
            // vertex squares; #157's curve CONTROLS are circles (Visio
            // draws control handles round).
            HandleId::GeoPoint { cell, .. } => match cell {
                GeoCell::X | GeoCell::Y => {
                    p.rect_filled(
                        Rect::from_center_size(*pos, Vec2::splat(5.0)),
                        1.0,
                        t.selection,
                    );
                }
                GeoCell::Apex
                | GeoCell::OnCurve
                | GeoCell::Ctrl
                | GeoCell::Ctrl2
                | GeoCell::NurbsPt(_) => {
                    p.circle_filled(*pos, 4.0, t.selection);
                    p.circle_stroke(*pos, 5.0, Stroke::new(1.0, Color32::WHITE));
                }
            },
            HandleId::Corner(_) => {
                p.rect_filled(
                    Rect::from_center_size(*pos, Vec2::splat(7.0)),
                    1.0,
                    Color32::WHITE,
                );
                p.rect_stroke(
                    Rect::from_center_size(*pos, Vec2::splat(7.0)),
                    1.0,
                    Stroke::new(1.2, t.selection),
                    egui::StrokeKind::Middle,
                );
            }
            HandleId::LineBegin | HandleId::LineEnd => {
                p.rect_filled(
                    Rect::from_center_size(*pos, Vec2::splat(8.0)),
                    1.5,
                    Color32::WHITE,
                );
                p.rect_stroke(
                    Rect::from_center_size(*pos, Vec2::splat(8.0)),
                    1.5,
                    Stroke::new(1.2, t.selection),
                    egui::StrokeKind::Middle,
                );
            }
            HandleId::LineMid => {
                let r = 4.0;
                p.circle_filled(*pos, r, Color32::WHITE);
                p.circle_stroke(*pos, r, Stroke::new(1.2, t.selection));
            }
        }
    }

    // Drag preview.
    // Live drag feedback (#96): ghost layer quads at their live
    // positions (same mapping as the static layers), dashed outline
    // fallbacks, and live 1D endpoint previews. Visio moves the shape
    // under the cursor for the whole gesture; the old dashed-only
    // preview also drew at INCH coordinates as pixels — invisible.
    let quad_to_screen = |q: &crate::layers::ShapeQuad| {
        let tl = page_to_screen(q.bbox.0, page.h_in - q.bbox.1, view, page);
        let br = page_to_screen(
            q.bbox.0 + q.bbox.2,
            page.h_in - (q.bbox.1 + q.bbox.3),
            view,
            page,
        );
        Rect::from_two_pos(tl, br)
    };
    let draw_ghost = |q: &crate::layers::ShapeQuad| {
        p.image(
            q.tex,
            quad_to_screen(q),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    };
    // Handle-drag previews are computed here (the gesture state —
    // armed handle, pointer, handles — lives in this scope); the app
    // supplies the move-drag ghosts through `drag`.
    let mut outlines: Vec<Rect> = drag.outlines.clone();
    let mut lines: Vec<(Pos2, Pos2)> = drag.lines.clone();
    let mut handle_ghosts: Vec<crate::layers::ShapeQuad> = Vec::new();
    if let (Some(hid), Some(ptr)) = (armed_handle, ui.input(|i| i.pointer.interact_pos())) {
        let ptr_page = screen_to_page(ptr, view, page); // y-up inches
                                                        // The primary's landed layer quad (matched by bbox center —
                                                        // the ink bbox and the selection rect share it).
        let primary_quad = sel_rect.and_then(|sr| {
            let (cx, cy) = (sr.center().x as f64, sr.center().y as f64);
            layers.iter().find(|q| {
                (q.bbox.0 + q.bbox.2 / 2.0 - cx).abs() < 0.1
                    && (q.bbox.1 + q.bbox.3 / 2.0 - cy).abs() < 0.1
            })
        });
        match hid {
            HandleId::Corner(c) => {
                if let Some(sr) = sel_rect {
                    // #160: the preview follows the SNAPPED corner —
                    // the release commits through the app's identical
                    // per-axis snap, so the drop lands where the
                    // preview drew it. The snap runs on the CORNER
                    // position (handle origin + drag delta), not the
                    // raw pointer — a grab up to HANDLE_GRAB off the
                    // corner must not leave the edge at grid + offset
                    // (CodeRabbit; matches the commit's math).
                    let corner_page = handles
                        .iter()
                        .find(|h| h.id == hid)
                        .map(|h| h.pos)
                        .and_then(|o| {
                            ui.ctx()
                                .memory(|m| m.data.get_temp::<Pos2>(mem_start))
                                .map(|st| screen_to_page(st, view, page))
                                .map(|st| (o.0 + ptr_page.0 - st.0, o.1 + ptr_page.1 - st.1))
                        })
                        .unwrap_or(ptr_page);
                    let ptr_page = snap_resize(corner_page).unwrap_or(ptr_page);
                    let ptr_y_down = page.h_in - ptr_page.1;
                    let (mut x0, mut y0, mut x1, mut y1) = (
                        sr.left() as f64,
                        sr.top() as f64,
                        sr.right() as f64,
                        sr.bottom() as f64,
                    );
                    match c {
                        Corner::TopLeft => {
                            x0 = ptr_page.0;
                            y0 = ptr_y_down;
                        }
                        Corner::TopRight => {
                            x1 = ptr_page.0;
                            y0 = ptr_y_down;
                        }
                        Corner::BottomLeft => {
                            x0 = ptr_page.0;
                            y1 = ptr_y_down;
                        }
                        Corner::BottomRight => {
                            x1 = ptr_page.0;
                            y1 = ptr_y_down;
                        }
                    }
                    // Keep a sane minimum size, anchored at the still
                    // corner.
                    if x1 - x0 < 0.05 {
                        if matches!(c, Corner::TopLeft | Corner::BottomLeft) {
                            x0 = x1 - 0.05;
                        } else {
                            x1 = x0 + 0.05;
                        }
                    }
                    if y1 - y0 < 0.05 {
                        if matches!(c, Corner::TopLeft | Corner::TopRight) {
                            y0 = y1 - 0.05;
                        } else {
                            y1 = y0 + 0.05;
                        }
                    }
                    let target = Rect::from_min_max(
                        Pos2::new(x0 as f32, y0 as f32),
                        Pos2::new(x1 as f32, y1 as f32),
                    );
                    outlines.push(to_screen(target));
                    if let Some(q) = primary_quad {
                        handle_ghosts.push(crate::layers::ShapeQuad {
                            id: q.id,
                            tex: q.tex,
                            bbox: (x0, y0, x1 - x0, y1 - y0),
                        });
                    }
                }
            }
            HandleId::LineBegin | HandleId::LineEnd => {
                // Live line: the OTHER endpoint stays put, this one
                // follows the cursor (Visio stretches the segment) —
                // SNAPPED (#179): the live end magnetizes to
                // connection points and the other snap targets, the
                // same point the release will commit.
                let other = if matches!(hid, HandleId::LineBegin) {
                    HandleId::LineEnd
                } else {
                    HandleId::LineBegin
                };
                let snapped = snap_endpoint(true, ptr_page);
                let sn_screen = page_to_screen(snapped.0, snapped.1, view, page);
                if let Some((_, o)) = handles_screen.iter().find(|(id, _)| *id == other) {
                    // #226: when the styled endpoint ghost paints the
                    // whole styled ink, the bare chord stands down —
                    // it only serves as the raster-missing fallback.
                    if !drag.endpoint_ghost {
                        lines.push((*o, sn_screen));
                    }
                }
            }
            HandleId::GeoPoint { .. } => {
                // Live vertex feedback (#137): a guide line from the
                // handle's rest position to the pointer.
                if let Some((_, o)) = handles_screen
                    .iter()
                    .find(|(id, _)| matches!(id, HandleId::GeoPoint { .. } if *id == hid))
                {
                    lines.push((*o, ptr));
                }
            }
            HandleId::LineMid => {
                // Translate the shape by the gesture delta, like a move.
                let start = ui.ctx().memory(|m| m.data.get_temp::<Pos2>(mem_start));
                if let Some(st) = start {
                    let st_page = screen_to_page(st, view, page);
                    let (dx, dy) = (
                        (ptr_page.0 - st_page.0) as f32,
                        -(ptr_page.1 - st_page.1) as f32,
                    );
                    if let Some(q) = primary_quad {
                        handle_ghosts.push(crate::layers::ShapeQuad {
                            id: q.id,
                            tex: q.tex,
                            bbox: (
                                q.bbox.0 + dx as f64,
                                q.bbox.1 + dy as f64,
                                q.bbox.2,
                                q.bbox.3,
                            ),
                        });
                    }
                    if let Some(sr) = sel_rect {
                        outlines.push(to_screen(sr.translate(Vec2::new(dx, dy))));
                    }
                }
            }
        }
    }
    for q in drag.ghosts.iter().chain(handle_ghosts.iter()) {
        draw_ghost(q);
    }
    out.drag_ghost_rects = drag.ghosts.iter().map(quad_to_screen).collect();
    {
        let dashed = Stroke::new(1.2, t.selection);
        for r in &outlines {
            p.rect_stroke(*r, 0.0, dashed, egui::StrokeKind::Middle);
        }
        for (a, b) in &lines {
            p.line_segment([*a, *b], Stroke::new(1.4, t.selection));
        }
    }

    // Connector Tool rubber line (#108): press point → pointer, with a
    // hollow end marker where the connector's arrowhead will land.
    if let Some((from, to)) = connector_live {
        let a = page_to_screen(from.0, from.1, view, page);
        let b = page_to_screen(to.0, to.1, view, page);
        dashed(&p, a, b, HINT);
        p.circle_stroke(b, 4.0, Stroke::new(1.2, HINT));
    }

    // Connection-point affordances (#177): reveal symbols while a
    // connector endpoint gesture is live, the live glue target's
    // green square, and the selected connector's glued sites as green
    // circles. The live endpoint is the Connector Tool's pointer end
    // or a LineBegin/LineEnd handle-drag position.
    let live_end = connector_live.map(|(_, to)| to).or_else(|| {
        if matches!(
            armed_handle,
            Some(HandleId::LineBegin) | Some(HandleId::LineEnd)
        ) {
            ui.input(|i| i.pointer.interact_pos())
                .map(|p| snap_endpoint(true, screen_to_page(p, view, page)))
        } else {
            None
        }
    });
    let fx = conn_fx(live_end);
    for q in &fx.reveal {
        let c = page_to_screen(q.0, q.1, view, page);
        // The connection-point glyph: a small square with an × inside
        // (Visio's reveal symbol).
        let r = Rect::from_center_size(c, Vec2::splat(7.0));
        p.rect_stroke(r, 0.0, Stroke::new(1.0, CONN_PT), egui::StrokeKind::Middle);
        let d = 2.0;
        for (a, b) in [
            (c - Vec2::new(d, d), c + Vec2::new(d, d)),
            (c - Vec2::new(d, -d), c + Vec2::new(d, -d)),
        ] {
            p.line_segment([a, b], Stroke::new(1.0, CONN_PT));
        }
    }
    if let Some(q) = fx.glue_target {
        // The live glue target: Visio's filled green square.
        let c = page_to_screen(q.0, q.1, view, page);
        p.rect_filled(Rect::from_center_size(c, Vec2::splat(9.0)), 1.5, GLUE);
        p.rect_stroke(
            Rect::from_center_size(c, Vec2::splat(9.0)),
            1.5,
            Stroke::new(1.2, Color32::from_rgb(0x00, 0x7C, 0x38)),
            egui::StrokeKind::Middle,
        );
    }
    for q in &fx.glued {
        // A glued attachment site of the selected connector: green
        // circle (Visio's glue-site indicator).
        let c = page_to_screen(q.0, q.1, view, page);
        p.circle_stroke(c, 5.0, Stroke::new(2.0, GLUE));
    }
    if let Some(q) = fx.tool_selected {
        // The Connection Point tool's selection (#108): the point's
        // square ring in the selection color — Delete removes it.
        let c = page_to_screen(q.0, q.1, view, page);
        let r = Rect::from_center_size(c, Vec2::splat(10.0));
        p.rect_stroke(
            r,
            0.0,
            Stroke::new(2.0, t.selection),
            egui::StrokeKind::Middle,
        );
        let d = 2.5;
        for (a, b) in [
            (c - Vec2::new(d, d), c + Vec2::new(d, d)),
            (c - Vec2::new(d, -d), c + Vec2::new(d, -d)),
        ] {
            p.line_segment([a, b], Stroke::new(1.6, t.selection));
        }
    }

    // Dynamic-grid hints (#109): dashed full-canvas alignment lines
    // and labeled equal-spacing gaps, Visio's drag-time feedback.
    for hint in &drag.hints {
        match *hint {
            crate::snap::Hint::Align { vertical, at } => {
                let (a, b) = if vertical {
                    let x = page_to_screen(at, 0.0, view, page).x;
                    (
                        Pos2::new(x, canvas_r.top()),
                        Pos2::new(x, canvas_r.bottom()),
                    )
                } else {
                    let y = page_to_screen(0.0, at, view, page).y;
                    (
                        Pos2::new(canvas_r.left(), y),
                        Pos2::new(canvas_r.right(), y),
                    )
                };
                dashed(&p, a, b, HINT);
            }
            crate::snap::Hint::Spacing { a, b, len_in } => {
                let a0 = page_to_screen(a.0, a.1, view, page);
                let a1 = page_to_screen(a.2, a.3, view, page);
                let b0 = page_to_screen(b.0, b.1, view, page);
                let b1 = page_to_screen(b.2, b.3, view, page);
                dashed(&p, a0, a1, HINT);
                dashed(&p, b0, b1, HINT);
                let mid = Pos2::new((a0.x + a1.x) / 2.0, (a0.y + a1.y) / 2.0);
                p.text(
                    mid + Vec2::new(3.0, -3.0),
                    egui::Align2::LEFT_BOTTOM,
                    view.unit.fmt(len_in),
                    egui::FontId::proportional(10.0),
                    HINT,
                );
            }
        }
    }

    // Marquee (live rubber band while selecting on empty page).
    if let Some(mr) = out.marquee_live {
        p.rect_stroke(
            mr,
            0.0,
            Stroke::new(1.0, t.selection),
            egui::StrokeKind::Middle,
        );
        p.rect_filled(mr, 0.0, Color32::from_rgba_premultiplied(30, 120, 200, 24));
    }

    // Lasso trail (live freehand line, #110) — dashed to read as a
    // selection aid, never page ink.
    if let Some(trail) = &out.lasso_live {
        if trail.len() >= 2 {
            p.add(egui::Shape::dashed_line(
                trail,
                Stroke::new(1.0, t.selection),
                6.0,
                4.0,
            ));
        }
    }

    // Freeform pen trail (#132) — SOLID: it previews the shape's
    // future ink, not a selection aid.
    if let Some(trail) = &out.freeform_live {
        if trail.len() >= 2 {
            p.add(egui::Shape::line(
                trail.clone(),
                Stroke::new(1.5, t.selection),
            ));
        }
    }

    // Container member highlight (#156): Visio tints the selected
    // container's members — a translucent accent fill + thin stroke
    // above the ink, never exported.
    for r in member_hl {
        let sr = to_screen(*r);
        p.rect_filled(sr, 1.0, Color32::from_rgba_premultiplied(46, 117, 182, 36));
        p.rect_stroke(
            sr,
            1.0,
            Stroke::new(1.0, Color32::from_rgba_premultiplied(46, 117, 182, 130)),
            egui::StrokeKind::Middle,
        );
    }

    // AutoConnect arrows (#108): Visio's blue tags at the selection's
    // mid-edges while hovering; the hovered arrow fills.
    if let Some(arrows) = &autoc_arrows {
        if hover_in_sel && !interaction_lock {
            let hovered = resp.hover_pos();
            for (r, dir) in arrows {
                let h = hovered.is_some_and(|h| r.contains(h));
                let c = r.center();
                // The triangle points AWAY from the shape, along dir
                // (screen: y-down, so page-up flips).
                let (ax, ay) = (dir.0 as f32, -dir.1 as f32);
                let tip = c + Vec2::new(ax, ay) * 7.0;
                let b1 = c + Vec2::new(-ay, ax) * 5.0;
                let b2 = c - Vec2::new(-ay, ax) * 5.0;
                let (fill, stroke) = if h {
                    (
                        Color32::from_rgb(0x2e, 0x75, 0xb6),
                        Stroke::new(1.0, Color32::from_rgb(0x1f, 0x4e, 0x79)),
                    )
                } else {
                    (
                        Color32::from_rgba_premultiplied(50, 117, 182, 110),
                        Stroke::new(1.0, Color32::from_rgb(0x2e, 0x75, 0xb6)),
                    )
                };
                p.add(egui::Shape::convex_polygon(vec![tip, b1, b2], fill, stroke));
            }
        }
    }

    // Line jumps (#108): each hop breaks the JUMPING line with a
    // paper-colored gap, redraws the under line through it, and arcs
    // the jumper over the crossing (Visio's default arc style).
    for j in jumps {
        let ppi = view.px_per_in();
        let r = j.radius_in * ppi;
        let at = page_to_screen(j.at.0, j.at.1, view, page);
        let dir = Vec2::new(j.dir.0 as f32, -(j.dir.1 as f32)); // y flip
        let under = Vec2::new(j.under.0 as f32, -(j.under.1 as f32));
        let w = (j.weight * ppi as f64) as f32;
        let uw = (j.under_weight * ppi as f64) as f32;
        // 1. the gap — the BACKDROP color, slightly wider than the
        // jumper (the cached rasters cannot be cut, so the gap paints
        // what would show through, #324 phase 3).
        let g1 = at - dir * r;
        let g2 = at + dir * r;
        p.line_segment([g1, g2], Stroke::new(w + 2.0, j.gap_color));
        // 2. the under lines pass straight through the gap — EACH at
        // its OWN crossing, never the merged midpoint (#421; the gap
        // stroke erased their ink at the real crossings): the first
        // under, and a MERGED hop's second.
        let at_u = page_to_screen(j.under_at.0, j.under_at.1, view, page);
        let ext = r + uw + 1.0;
        p.line_segment(
            [at_u - under * ext, at_u + under * ext],
            Stroke::new(uw, j.under_color),
        );
        if let Some(u2) = j.under2 {
            let u2at = page_to_screen(u2.at.0, u2.at.1, view, page);
            let u2d = Vec2::new(u2.dir.0, -u2.dir.1); // y flip
                                                      // The weight arrives in INCHES — convert like the first
                                                      // under's (a raw 0.01 drew 0.01 px; CodeRabbit on the
                                                      // WS-C/B6 round).
            let uw2 = (u2.weight as f64 * ppi as f64) as f32;
            let e2 = r + uw2 + 1.0;
            p.line_segment(
                [u2at - u2d * e2, u2at + u2d * e2],
                Stroke::new(uw2, u2.color),
            );
        }
        // 3. the hop arc — the export's own direction rule (a
        // horizontal-class jumper bulges up on screen, a
        // vertical-class one left — the b01 witness, #322); page y-up
        // → screen y-down. Gap paints nothing after the gap stroke —
        // the feet-only path would redraw the shaft the gap erased
        // (CodeRabbit round on #324 phase 5).
        if let dc::geom::JumpStyle::Gap = j.style {
            continue;
        }
        let np = dc::svg::jump_normal(j.dir);
        let n = Vec2::new(np.0 as f32, -(np.1 as f32));
        // The bump's vertices between the slot feet, per style — the
        // export painter's dispatch (#324 phase 4).
        let bump = |ang: f32| at - dir * r * ang.cos() + n * r * ang.sin();
        let lead = |s: f32| at + dir * s * (r + w * 0.5);
        let mids: Vec<egui::Pos2> = match j.style {
            dc::geom::JumpStyle::Arc => (1..=11)
                .map(|k| bump(std::f32::consts::PI * k as f32 / 12.0))
                .collect(),
            dc::geom::JumpStyle::Square => {
                let apex = bump(std::f32::consts::FRAC_PI_2);
                vec![apex - dir * r, apex + dir * r]
            }
            dc::geom::JumpStyle::Sides(ns) => (1..ns)
                .map(|k| bump(std::f32::consts::PI * k as f32 / ns as f32))
                .collect(),
            dc::geom::JumpStyle::Gap => Vec::new(),
        };
        let mut pts = Vec::with_capacity(mids.len() + 4);
        pts.push(lead(-1.0));
        pts.push(bump(0.0));
        pts.extend(mids);
        pts.push(bump(std::f32::consts::PI));
        pts.push(lead(1.0));
        p.add(egui::Shape::line(pts, Stroke::new(w, j.color)));
    }

    // Rulers — on the bars-shrunk rect: the bands stop at the
    // scrollbars exactly like Visio's layout (#283).
    if view.show_rulers {
        draw_rulers(
            &p,
            inner_canvas_rect(canvas_r),
            view,
            page,
            out.page_rect,
            &t,
        );
    }

    // Mouse position in page coords (y-up) for the status bar.
    if let Some(mp) = resp.hover_pos() {
        let x_in = (mp.x - view.pan.x) as f64 / view.px_per_in() as f64;
        let y_up = page.h_in - (mp.y - view.pan.y) as f64 / view.px_per_in() as f64;
        if x_in >= 0.0 && y_up >= 0.0 && x_in <= page.w_in && y_up <= page.h_in {
            *mouse_page = Some((x_in, y_up));
        } else {
            *mouse_page = None;
        }
    }

    // While the in-place text editor holds the canvas (#22), a plain
    // click anywhere on the page ends the edit (Visio: click outside
    // the text) — and NOTHING else reports: no double-click, no
    // right-click, no stencil drop, so the ending click cannot also
    // select, open a menu, or re-enter the editor.
    // Clicks / drops: report page position; the app hit-tests.
    if resp.clicked() {
        out.shift_click = ui.input(|i| i.modifiers.shift);
        out.ctrl_click = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        if let Some(mp) = resp.interact_pointer_pos() {
            let x_in = (mp.x - view.pan.x) as f64 / view.px_per_in() as f64;
            let y_up = page.h_in - (mp.y - view.pan.y) as f64 / view.px_per_in() as f64;
            out.click_page_pos = Some((x_in, y_up));
        }
    }
    if resp.secondary_clicked() && !interaction_lock {
        if let Some(mp) = resp.interact_pointer_pos() {
            let x_in = (mp.x - view.pan.x) as f64 / view.px_per_in() as f64;
            let y_up = page.h_in - (mp.y - view.pan.y) as f64 / view.px_per_in() as f64;
            out.right_click_page_pos = Some((x_in, y_up));
        }
    }
    if resp.double_clicked() && !interaction_lock {
        if let Some(mp) = resp.interact_pointer_pos() {
            out.dbl_click_page_pos = Some(screen_to_page(mp, view, page));
        }
    }
    if stencil_hover && !interaction_lock {
        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Crosshair);
        if resp.clicked() {
            if let Some(mp) = resp.interact_pointer_pos() {
                let x_in = (mp.x - view.pan.x) as f64 / view.px_per_in() as f64;
                let y_up = page.h_in - (mp.y - view.pan.y) as f64 / view.px_per_in() as f64;
                out.drop_pos = Some((x_in, y_up));
            }
        }
    }

    // ---- scrollbars (#283) -----------------------------------------
    // Drawn last (topmost), allocated after the canvas so their rects
    // own the clicks and drags that land in the bands. Thumb drags
    // and track page-jumps write `pan` like any other gesture.
    // #286: panning is bounded — at least EXTENT_KEEP_IN inches of
    // the paper∪ink extent stays visible (Visio's growing drawing
    // area; the extent widens the range as ink moves off-page).
    // #287: the bars are focusable, keyboard-operable widgets with
    // localized accessibility names and scroll values.
    draw_scrollbars(
        ui,
        canvas_r,
        h_id,
        v_id,
        view,
        content_origin,
        content,
        extent,
        &t,
    );

    out
}

/// The scrollbars themselves (#283): track + thumb per axis, thumb
/// drag, and track click (a Visio-style page jump — the thumb centers
/// on the clicked point). Colors follow the egui visuals so the bars
/// sit right in both shell themes; the thumb geometry speaks viewport
/// SIZE and pan RELATIVE to the content origin (`thumb_geom`'s
/// contract — see the call-site note below).
///
/// #287: each bar is also a KEYBOARD widget — focusable (click or
/// arrow-key navigation into the band), Arrow keys scrolling by one
/// ruler subdivision, PageUp/PageDown by a viewport, Home/End jumping
/// to the drawing's ends — all inside the #286 bound — and an
/// AccessKit `ScrollBar` node with a localized name, orientation and
/// a 0–100 scroll value (screen readers can increment/decrement/set
/// it directly). The KEYBOARD/AT half runs EARLY in `show`
/// (`scrollbar_keys`, before the page-space work); this pass paints
/// the bars and takes their POINTER input. The bars' focus scope
/// consumes its keys BEFORE the app's selection nudging (the #287
/// requirement: keyboard scrolling stays out of the document-edit
/// shortcut space) via `focus_lock_filter` + the `kb_owned` gate in
/// `handle_shortcuts`.
#[allow(clippy::too_many_arguments)] // the bars' painting carries its full geometry + ids
fn draw_scrollbars(
    ui: &mut Ui,
    canvas_r: Rect,
    h_id: egui::Id,
    v_id: egui::Id,
    view: &mut View,
    content_origin: Pos2,
    content: Vec2,
    extent: &ExtentInches,
    t: &ShellTokens,
) {
    let (hbar_r, vbar_r) = scrollbar_rects(canvas_r);
    // All thumb/pan math below is EXTENT-relative (CodeRabbit F1):
    // `pan − origin + corner·ppi`. Left/up off-page ink shifts the
    // range's zero via the corner — reading `pan − origin` alone
    // would pin the thumb wrong and grow only the far side's limit,
    // leaving that ink unreachable by scroll.
    let ppi = view.px_per_in();
    let corner = extent.corner_px(ppi);
    // The painter is cloned (Arc-backed, cheap) — the responses below
    // claim their rects BEFORE the thumbs paint over them, so the
    // thumbs can read hover/drag state. The colors are SHELL tokens:
    // the track reads as the ruler band's chrome surface and the
    // thumb as the page-edge gray — both clearly visible over the
    // desk in the light and dark themes (the egui visuals' near-white
    // fills rendered the bars invisible, PR-review pass on #283).
    let p = ui.painter().clone();
    let track_fill = t.ruler_bg;
    let thumb_of = |r: &egui::Response| {
        let base = t.page_edge;
        if r.dragged() {
            base.gamma_multiply(0.75)
        } else if r.hovered() {
            base.gamma_multiply(0.88)
        } else {
            base
        }
    };

    // Horizontal.
    let track = Rect::from_min_max(
        Pos2::new(hbar_r.left() + 2.0, hbar_r.top() + 2.0),
        Pos2::new(hbar_r.right() - 2.0, hbar_r.bottom() - 2.0),
    );
    let hr = ui.interact(hbar_r, h_id, Sense::click_and_drag());
    p.rect_filled(hbar_r, 2.0, track_fill);
    // `thumb_geom` speaks viewport SIZE and EXTENT-relative pan (the
    // #286 corner shift on top of the Greptile PR #284 round-6 rule):
    // read `pan - origin + corner`, write `origin - corner + result`.
    let keep = EXTENT_KEEP_IN * ppi;
    let extent_x = (extent.size.0 as f32 * ppi).max(1.0);
    let hg = thumb_geom(
        track.width(),
        content.x,
        extent_x,
        keep,
        view.pan.x - content_origin.x + corner.x,
    );
    let hthumb = Rect::from_min_size(
        Pos2::new(track.left() + hg.pos, track.top()),
        Vec2::new(hg.len, track.height()),
    );
    p.rect_filled(hthumb, 3.0, thumb_of(&hr));
    // #287: a click or thumb grab takes focus (egui does not grant
    // it automatically — widgets request it), so the keyboard scope
    // below engages and the a11y focus ring shows.
    if hr.clicked() || hr.drag_started() {
        ui.memory_mut(|m| m.request_focus(h_id));
    }
    if hr.dragged() || hr.drag_stopped() {
        if let Some(pos) = hr.interact_pointer_pos() {
            // The drag state (grab offset + press-time pan/input) is
            // latched FROM THE PRESS POSITION (CodeRabbit local
            // review: egui reports drag_started only after the 6 px
            // threshold). The release frame applies its final
            // position with the latched state before cleanup, so
            // movement+release in one frame still lands.
            let (off, mut pan0, in0) = grab_state(
                ui,
                &hr,
                ui.input(|i| i.pointer.press_origin()).unwrap_or(pos).x - track.left(),
                hg.pos,
                view.pan.x - content_origin.x + corner.x,
            );
            // If another writer (a keyboard/AT scroll on the same bar)
            // moved the view between drag frames, resume from the
            // CURRENT pan (CodeRabbit L7): the latched baseline would
            // otherwise resurrect the pre-input position on the next
            // pointer twitch, even a stationary one.
            let cur = view.pan.x - content_origin.x + corner.x;
            if (cur - pan0).abs() > 1e-3 {
                pan0 = cur;
            }
            let input = pos.x - track.left() - off;
            // Clamp ONCE (CodeRabbit L1): the clamped result is both
            // this frame's pan AND the next frame's drag baseline —
            // storing the overshoot instead would make reversing
            // direction feel dead until the pointer travels back
            // through it. (The per-frame rebase stays: F3's geometry
            // changes only affect later deltas; F4's bound holds.)
            let new_rel = clamp_pan_axis(
                pan_from_drag(
                    input,
                    in0,
                    pan0,
                    track.width(),
                    hg.len,
                    content.x,
                    extent_x,
                    keep,
                ),
                content.x,
                extent_x,
                keep,
            );
            grab_step(ui, &hr, input, new_rel);
            view.pan.x = content_origin.x - corner.x + new_rel;
            view.fit_mode = false;
        }
    } else {
        grab_offset_clear(ui, &hr);
        if hr.clicked() {
            if let Some(pos) = hr.interact_pointer_pos() {
                // Page jump — TRACK clicks only (PR #284 review): a
                // press on the thumb is a drag start, never a jump.
                if !hthumb.contains(pos) {
                    let target = (pos.x - track.left() - hg.len / 2.0)
                        .clamp(0.0, (track.width() - hg.len).max(0.0));
                    view.pan.x = content_origin.x - corner.x
                        + pan_from_thumb(target, track.width(), content.x, extent_x, keep);
                    view.fit_mode = false;
                }
            }
        }
    }
    scrollbar_accessibility(
        ui,
        &hr,
        Axis::Horizontal,
        pan_range_axis(content.x, extent_x, keep),
        view.pan.x - content_origin.x + corner.x,
        t,
    );

    // Vertical — the mirror of the horizontal bar.
    let track = Rect::from_min_max(
        Pos2::new(vbar_r.left() + 2.0, vbar_r.top() + 2.0),
        Pos2::new(vbar_r.right() - 2.0, vbar_r.bottom() - 2.0),
    );
    let vr = ui.interact(vbar_r, v_id, Sense::click_and_drag());
    p.rect_filled(vbar_r, 2.0, track_fill);
    let extent_y = (extent.size.1 as f32 * ppi).max(1.0);
    let vg = thumb_geom(
        track.height(),
        content.y,
        extent_y,
        keep,
        view.pan.y - content_origin.y + corner.y,
    );
    let vthumb = Rect::from_min_size(
        Pos2::new(track.left(), track.top() + vg.pos),
        Vec2::new(track.width(), vg.len),
    );
    p.rect_filled(vthumb, 3.0, thumb_of(&vr));
    if vr.clicked() || vr.drag_started() {
        ui.memory_mut(|m| m.request_focus(v_id));
    }
    if vr.dragged() || vr.drag_stopped() {
        if let Some(pos) = vr.interact_pointer_pos() {
            let (off, mut pan0, in0) = grab_state(
                ui,
                &vr,
                ui.input(|i| i.pointer.press_origin()).unwrap_or(pos).y - track.top(),
                vg.pos,
                view.pan.y - content_origin.y + corner.y,
            );
            // Same current-pan rebase + clamp-once as the horizontal
            // bar above (CodeRabbit L1/L7).
            let cur = view.pan.y - content_origin.y + corner.y;
            if (cur - pan0).abs() > 1e-3 {
                pan0 = cur;
            }
            let input = pos.y - track.top() - off;
            let new_rel = clamp_pan_axis(
                pan_from_drag(
                    input,
                    in0,
                    pan0,
                    track.height(),
                    vg.len,
                    content.y,
                    extent_y,
                    keep,
                ),
                content.y,
                extent_y,
                keep,
            );
            grab_step(ui, &vr, input, new_rel);
            view.pan.y = content_origin.y - corner.y + new_rel;
            view.fit_mode = false;
        }
    } else {
        grab_offset_clear(ui, &vr);
        if vr.clicked() {
            if let Some(pos) = vr.interact_pointer_pos() {
                if !vthumb.contains(pos) {
                    let target = (pos.y - track.top() - vg.len / 2.0)
                        .clamp(0.0, (track.height() - vg.len).max(0.0));
                    view.pan.y = content_origin.y - corner.y
                        + pan_from_thumb(target, track.height(), content.y, extent_y, keep);
                    view.fit_mode = false;
                }
            }
        }
    }
    scrollbar_accessibility(
        ui,
        &vr,
        Axis::Vertical,
        pan_range_axis(content.y, extent_y, keep),
        view.pan.y - content_origin.y + corner.y,
        t,
    );
}

/// Whether one of the canvas scrollbars holds keyboard focus (#287,
/// PR #562 CodeRabbit): the bars own the PLAIN arrow/page/home keys,
/// while Ctrl/Cmd+Home/End stay the app's paper-edge jumps — the
/// shortcut handler routes those through even while a bar owns the
/// keyboard (the bars' own key reads skip them).
pub fn scrollbar_has_focus(ctx: &egui::Context) -> bool {
    let h = egui::Id::unique("dc-scrollbar-h");
    let v = egui::Id::unique("dc-scrollbar-v");
    ctx.memory(|m| m.has_focus(h) || m.has_focus(v))
}

/// One scrollbar axis (#287).
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    /// The localized accessibility name (#287): "Horizontal/Vertical
    /// scrollbar" from the Fluent catalogs.
    fn a11y_name(self) -> String {
        match self {
            Axis::Horizontal => crate::i18n::strs().msg_horizontal_scrollbar().to_owned(),
            Axis::Vertical => crate::i18n::strs().msg_vertical_scrollbar().to_owned(),
        }
    }

    /// The focused bar's scroll step in pan px (#287): one ruler
    /// subdivision — the same interval the rulers and the snap
    /// engine share (#62/#109), so the step matches the marks the
    /// user sees. PageUp/PageDown scroll a full viewport.
    fn step_px(self, view: &View) -> f32 {
        ruler_interval_in(view) as f32 * view.px_per_in()
    }
}

/// Whether `key` was PRESSED this pass as a PLAIN event — no
/// modifiers on the event itself (PR #562 CodeRabbit L2/L4):
/// `key_pressed` matches the key regardless of modifiers, so a
/// Shift/Alt-modified press would scroll the bar before the
/// `consume_key(M_NONE)` gate could refuse it, and a Ctrl+Home whose
/// Ctrl released the same frame would read as plain from the
/// frame-level modifier state. Event-level truth, matching what
/// consumption sees.
fn plain_key(i: &egui::InputState, key: egui::Key) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            egui::Event::Key {
                key: k,
                pressed: true,
                modifiers: m,
                ..
            } if *k == key && *m == egui::Modifiers::NONE
        )
    })
}

/// The bar's keyboard and assistive-tech scrolling (#287): the
/// FOCUSED bar takes plain arrows (one ruler subdivision),
/// PageUp/PageDown (a viewport) and Home/End (the drawing's ends),
/// consumed HERE (the focus-lock filter) so they never reach the
/// app's selection nudging — the issue's "outside the
/// document-edit shortcut space" requirement. Screen-reader actions
/// (Increment/Decrement/SetValue) are processed REGARDLESS of focus
/// (CodeRabbit F2): the AccessKit node advertises them while the ends
/// are reachable, so an AT may invoke them with focus elsewhere —
/// gating them on widget focus would strand AT users who never
/// clicked the bar. Every write is clamped by the same #286 bound the
/// wheel path uses. Returns whether the view moved (a repaint is
/// owed).
fn scrollbar_keys(
    ui: &mut Ui,
    id: egui::Id,
    view: &mut View,
    content_origin: Pos2,
    content: Vec2,
    extent: &ExtentInches,
    axis: Axis,
) -> bool {
    // Runs from `show`'s input phase, before the bars' rects are
    // interacted (PR #562 CodeRabbit L10) — focus and AccessKit
    // requests are id-addressed, no Response needed.
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    if focused {
        // Lock the bar's own keys inside its focus scope: the arrows
        // along the bar's axis (plus PageUp/PageDown/Home/End) must
        // not wander focus to neighbors nor fall through to the
        // canvas shortcuts below. Tab still leaves (the filter's
        // default).
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: axis == Axis::Horizontal,
                    vertical_arrows: axis == Axis::Vertical,
                    tab: false,
                    escape: false,
                },
            );
        });
    }
    let ppi = view.px_per_in();
    let corner = extent.corner_px(ppi);
    // All pan math here is EXTENT-relative, like the thumb geometry's
    // contract (CodeRabbit F1).
    let (extent_px, view_px, pan_rel) = match axis {
        Axis::Horizontal => (
            (extent.size.0 as f32 * ppi).max(1.0),
            content.x,
            view.pan.x - content_origin.x + corner.x,
        ),
        Axis::Vertical => (
            (extent.size.1 as f32 * ppi).max(1.0),
            content.y,
            view.pan.y - content_origin.y + corner.y,
        ),
    };
    let keep = EXTENT_KEEP_IN * ppi;
    let (min, max) = pan_range_axis(view_px, extent_px, keep);
    let step = axis.step_px(view);
    let page = view_px;
    let mut delta = 0.0f32;
    let mut target: Option<f32> = None;
    // Whether a plain AXIS arrow was consumed (CodeRabbit L9): egui
    // queues a cardinal focus move from the same event in
    // `Focus::begin_pass` — before this widget's lock filter can be
    // stored on the focus-gaining pass (`set_focus_lock_filter` is a
    // no-op until the widget held focus last frame) — and consuming
    // the key does not cancel it. The first arrow would scroll once
    // and hand focus to a neighbor.
    let mut axis_arrow = false;
    ui.input(|i| {
        if focused {
            let (back_key, fwd_key) = match axis {
                // Standard scrollbar direction: the arrow toward the
                // track's start scrolls toward the drawing's start.
                Axis::Horizontal => (egui::Key::ArrowLeft, egui::Key::ArrowRight),
                Axis::Vertical => (egui::Key::ArrowUp, egui::Key::ArrowDown),
            };
            if plain_key(i, back_key) {
                delta += step;
                axis_arrow = true;
            }
            if plain_key(i, fwd_key) {
                delta -= step;
                axis_arrow = true;
            }
            if plain_key(i, egui::Key::PageUp) {
                delta += page;
            }
            if plain_key(i, egui::Key::PageDown) {
                delta -= page;
            }
            // Home/End come through `plain_key` too (PR #562
            // CodeRabbit): the bar owns only the PLAIN events, so
            // Ctrl/Cmd+Home/End — the app's paper-edge jumps (#283) —
            // fall through even while the bar is focused, including
            // the same-frame Ctrl-release race (the event keeps its
            // own modifiers).
            if plain_key(i, egui::Key::Home) {
                target = Some(max);
            }
            if plain_key(i, egui::Key::End) {
                target = Some(min);
            }
        }
        // Screen-reader Increment/Decrement buttons (#287): one step
        // each, the same unit as the arrows. The published value runs
        // 0→100 as pan_rel runs max→min, so Increment RAISES the
        // value by DECREASING the pan (CodeRabbit F7 — the old signs
        // moved the bar the wrong way).
        use egui::accesskit::Action;
        delta -= step * i.num_accesskit_action_requests(id, Action::Increment) as f32;
        delta += step * i.num_accesskit_action_requests(id, Action::Decrement) as f32;
        // A screen reader setting the scroll value directly (0–100).
        // A non-finite payload is ignored (CodeRabbit L8) — clamping
        // does not repair NaN, and it would poison View.pan.
        for request in i.accesskit_action_requests(id, Action::SetValue) {
            if let Some(egui::accesskit::ActionData::NumericValue(v)) = request.data {
                if v.is_finite() {
                    target = Some(max - ((v.clamp(0.0, 100.0) / 100.0) as f32) * (max - min));
                }
            }
        }
    });
    // Cancel the pending cardinal focus move the consumed axis arrow
    // queued (CodeRabbit L9 — see `axis_arrow` above). Direction
    // None is not cardinal, so `Focus::end_pass` moves nothing; Tab
    // (Next/Previous) is untouched.
    if axis_arrow {
        ui.ctx()
            .memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    // Consume the keys this scope owns (the lock filter keeps focus,
    // but the events would still reach the app shortcut handler).
    if focused {
        ui.input_mut(|i| {
            let owned = match axis {
                Axis::Horizontal => [
                    egui::Key::ArrowLeft,
                    egui::Key::ArrowRight,
                    egui::Key::PageUp,
                    egui::Key::PageDown,
                    egui::Key::Home,
                    egui::Key::End,
                ],
                Axis::Vertical => [
                    egui::Key::ArrowUp,
                    egui::Key::ArrowDown,
                    egui::Key::PageUp,
                    egui::Key::PageDown,
                    egui::Key::Home,
                    egui::Key::End,
                ],
            };
            for k in owned {
                i.consume_key(egui::Modifiers::NONE, k);
            }
        });
    }
    let new_rel = target.unwrap_or(pan_rel + delta);
    let clamped = clamp_pan_axis(new_rel, view_px, extent_px, keep);
    if (clamped - pan_rel).abs() < 1e-6 {
        return false;
    }
    match axis {
        Axis::Horizontal => view.pan.x = content_origin.x - corner.x + clamped,
        Axis::Vertical => view.pan.y = content_origin.y - corner.y + clamped,
    }
    view.fit_mode = false;
    true
}

/// The bar's AccessKit node (#287): a ScrollBar role with a localized
/// name, the axis orientation, a 0–100 scroll value (0 = the
/// drawing's start at the viewport's start), and Increment/Decrement
/// actions when the value's ends are reachable. The value is set
/// through `WidgetInfo` so egui's own node fill carries it. `pan_rel`
/// is the axis's EXTENT-relative pan (CodeRabbit F1 basis).
fn scrollbar_accessibility(
    ui: &Ui,
    r: &egui::Response,
    axis: Axis,
    range: (f32, f32), // the axis's pan_range_axis (min, max)
    pan_rel: f32,
    t: &ShellTokens,
) {
    let (min, max) = range;
    let pct = if max > min {
        (100.0 * (max - pan_rel) / (max - min)).clamp(0.0, 100.0)
    } else {
        0.0
    };
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, axis.a11y_name());
        info.value = Some(pct as f64);
        info
    });
    ui.ctx().accesskit_node_builder(r.id, |builder| {
        use egui::accesskit::{Action, Orientation};
        builder.set_orientation(match axis {
            Axis::Horizontal => Orientation::Horizontal,
            Axis::Vertical => Orientation::Vertical,
        });
        builder.set_min_numeric_value(0.0);
        builder.set_max_numeric_value(100.0);
        builder.set_numeric_value_step(1.0);
        builder.add_action(Action::SetValue);
        // The value runs 0→100 as pan_rel runs max→min, so
        // Increment (raise the value toward 100) is available while
        // pan_rel is above the range's min, Decrement while it is
        // below max (CodeRabbit F7: the value's ends, not the pan's).
        if pan_rel > min + 1e-3 {
            builder.add_action(Action::Increment);
        }
        if pan_rel < max - 1e-3 {
            builder.add_action(Action::Decrement);
        }
    });
    // The focused bar shows a hairline focus ring (#287 — the
    // keyboard affordance; the shell's highlight blue).
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect,
            2.0,
            egui::Stroke::new(1.5, t.accent),
            egui::StrokeKind::Middle,
        );
    }
}

/// The latched thumb-drag state for one bar: the grab offset
/// (pointer − thumb leading edge, track-local px), the press-time
/// EXTENT-relative pan, and the press-time thumb input — all latched
/// from the PRESS position (CodeRabbit local review: egui reports
/// drag_started only after the 6 px threshold, so measuring from the
/// current frame would swallow the movement before it). The pan/input
/// pair is advanced every drag frame by [`grab_step`].
fn grab_state(
    ui: &Ui,
    r: &egui::Response,
    press_track_pos: f32,
    thumb_pos: f32,
    pan_rel_press: f32,
) -> (f32, f32, f32) {
    let id = egui::Id::unique(("dc-scroll-grab", r.id));
    if r.drag_started()
        || ui
            .ctx()
            .memory(|m| m.data.get_temp::<(f32, f32, f32)>(id).is_none())
    {
        ui.ctx().memory_mut(|m| {
            m.data
                .insert_temp(id, (press_track_pos - thumb_pos, pan_rel_press, thumb_pos))
        });
    }
    ui.ctx().memory(|m| {
        m.data
            .get_temp::<(f32, f32, f32)>(id)
            .unwrap_or((0.0, 0.0, 0.0))
    })
}

/// Advance the latched drag state by one frame (CodeRabbit F3): the
/// latched pan/input pair takes the CURRENT frame's values so the
/// drag map is applied to per-frame deltas — a mid-drag geometry
/// change (extent growth, viewport resize) only affects later
/// deltas instead of re-projecting the whole press-time displacement
/// through a slope that no longer matches it. The grab offset stays
/// at its press value.
fn grab_step(ui: &Ui, r: &egui::Response, input: f32, pan_rel: f32) {
    let id = egui::Id::unique(("dc-scroll-grab", r.id));
    ui.ctx().memory_mut(|m| {
        if let Some((off, _, _)) = m.data.get_temp::<(f32, f32, f32)>(id) {
            m.data.insert_temp(id, (off, pan_rel, input));
        }
    });
}

/// Clear the latched drag state once the drag is over.
fn grab_offset_clear(ui: &Ui, r: &egui::Response) {
    let id = egui::Id::unique(("dc-scroll-grab", r.id));
    if !r.dragged() {
        ui.ctx()
            .memory_mut(|m| m.data.remove::<(f32, f32, f32)>(id));
    }
}

/// The EXTENT-relative pan for a thumb input position: the
/// press-time pan moved by the pointer's displacement scaled through
/// the track↔span map (`thumb_geom`'s own slope, negated — dragging
/// the thumb toward the track's end scrolls toward the content's
/// end). Callers advance the press-time pair per frame
/// ([`grab_step`], CodeRabbit F3) and clamp the result into the
/// #286 range (CodeRabbit F4); continuous at both ends.
#[allow(clippy::too_many_arguments)] // the latched-drag map carries its full geometry
fn pan_from_drag(
    input: f32,
    input_press: f32,
    pan_press: f32,
    track_len: f32,
    thumb_len: f32,
    view_px: f32,
    extent_px: f32,
    keep_px: f32,
) -> f32 {
    let (min, max) = pan_range_axis(view_px, extent_px, keep_px);
    let travel = (max - min).max(1.0);
    let span = (track_len - thumb_len).max(1.0);
    pan_press - (input - input_press) * (travel / span)
}

fn draw_rulers(
    p: &egui::Painter,
    canvas_r: Rect,
    view: &View,
    page: &PageGeom,
    page_rect: Rect,
    t: &ShellTokens,
) {
    // Corner square + bands. #257 item 3: an RTL chrome mirrors the
    // ruler pair — the corner lands top-right and the vertical band
    // hugs the canvas's right edge (the mirrored reading of the
    // Office RTL rulers); the DOCUMENT coordinates never move, the
    // vertical values keep their y-up origin at the page bottom.
    let rtl = crate::i18n::rtl();
    let corner = Rect::from_min_size(
        if rtl {
            canvas_r.right_top() - Vec2::new(RULER, 0.0)
        } else {
            canvas_r.left_top()
        },
        Vec2::splat(RULER),
    );
    p.rect_filled(corner, 0.0, t.ruler_bg);
    let top = Rect::from_min_size(
        if rtl {
            canvas_r.left_top()
        } else {
            canvas_r.left_top() + Vec2::new(RULER, 0.0)
        },
        Vec2::new(canvas_r.width() - RULER, RULER),
    );
    let left = Rect::from_min_size(
        if rtl {
            canvas_r.right_top() - Vec2::new(RULER, 0.0) + Vec2::new(0.0, RULER)
        } else {
            canvas_r.left_top() + Vec2::new(0.0, RULER)
        },
        Vec2::new(RULER, canvas_r.height() - RULER),
    );
    p.rect_filled(top, 0.0, t.ruler_bg);
    p.rect_filled(left, 0.0, t.ruler_bg);
    p.rect_stroke(
        top,
        0.0,
        Stroke::new(0.5, t.ribbon_group),
        egui::StrokeKind::Middle,
    );
    p.rect_stroke(
        left,
        0.0,
        Stroke::new(0.5, t.ribbon_group),
        egui::StrokeKind::Middle,
    );

    let font = egui::FontId::proportional(9.0);
    let ppi = view.px_per_in();
    let dupx = view.unit.from_in(1.0) as f32 / ppi; // display units per px

    // Tiered ticks (#62): labeled majors (the 1/2/5-decade step) plus
    // half and quarter subdivisions, each minor tier dropped when its
    // pixel spacing would smear. Ticks are placed on the finest kept
    // interval and classified by integer index, so no float-multiple
    // drift decides tiers. The interval computation lives in
    // `ruler_interval_in` so the snap engine (#109) targets exactly
    // the subdivisions the ruler shows.
    let step = tick_step(dupx as f64, 45.0);
    let px_per_major = step / dupx as f64;
    let tiers = tick_tiers(step, px_per_major, RULER_SUBDIV, RULER_MIN_TICK_PX);
    let finest = tiers.last().map_or(1, |t: &TickTier| t.div as i64);
    let interval = view.unit.from_in(ruler_interval_in(view));
    let tier_for = |k: i64| -> TickTier {
        *tiers
            .iter()
            .find(|t| k % (finest / t.div as i64).max(1) == 0)
            .unwrap_or(&tiers[0])
    };

    // Horizontal ruler: ticks over the page extent only.
    // #257 item 3: an RTL chrome flips the ruler's zero to the page's
    // right edge — tick positions mirror across the PAGE's center line
    // (not the band: a page off the window's center would mirror its
    // ticks off the paper), so values grow leftward while the document
    // coordinates never move.
    let rtl = crate::i18n::rtl();
    let page_cx = page_rect.center().x;
    let mirror = |sx: f32| {
        if rtl {
            2.0 * page_cx - sx
        } else {
            sx
        }
    };
    let x0_in = ((page_rect.left() - view.pan.x) / ppi).max(0.0) as f64;
    let x1_in = ((page_rect.right() - view.pan.x) / ppi).min(page.w_in as f32) as f64;
    let upx = view.unit.from_in(1.0);
    let k0 = (x0_in * upx / interval).ceil() as i64;
    let k1 = (x1_in * upx / interval).floor() as i64;
    for k in k0..=k1 {
        let v = k as f64 * interval;
        let sx = mirror(view.pan.x + (view.unit.to_in(v) as f32) * ppi);
        let tier = tier_for(k);
        p.line_segment(
            [
                Pos2::new(sx, top.bottom() - tier.len),
                Pos2::new(sx, top.bottom()),
            ],
            Stroke::new(0.8, t.ruler_tick),
        );
        if tier.labeled && v > 0.0 {
            let (anchor, dx) = if rtl {
                (egui::Align2::RIGHT_TOP, -2.0)
            } else {
                (egui::Align2::LEFT_TOP, 2.0)
            };
            p.text(
                Pos2::new(sx + dx, top.top() + 1.0),
                anchor,
                format_num(v),
                font.clone(),
                t.ruler_text,
            );
        }
    }

    // Vertical ruler: values count upward from the page bottom (Visio)
    // — the document convention, unchanged by the #257 chrome mirror;
    // only the band side, tick direction and label anchor flip.
    let y0_in = ((page_rect.top() - view.pan.y) / ppi).max(0.0) as f64;
    let y1_in = ((page_rect.bottom() - view.pan.y) / ppi).min(page.h_in as f32) as f64;
    let k0 = (y0_in * upx / interval).ceil() as i64;
    let k1 = (y1_in * upx / interval).floor() as i64;
    for k in k0..=k1 {
        let v = k as f64 * interval;
        let sy_top = view.pan.y + (view.unit.to_in(v) as f32) * ppi;
        let val_up = page.h_in - view.unit.to_in(v); // label in y-up units
        let disp = view.unit.from_in(val_up);
        let tier = tier_for(k);
        let (tick_x, label_x, anchor) = if rtl {
            // ticks grow inward from the band's left edge (the mirrored
            // reading edge), labels anchor to it
            (left.left(), left.left() + 2.0, egui::Align2::LEFT_TOP)
        } else {
            (left.right(), left.left() + 1.0, egui::Align2::LEFT_TOP)
        };
        let tick_inner = if rtl {
            tick_x + tier.len
        } else {
            tick_x - tier.len
        };
        p.line_segment(
            [Pos2::new(tick_inner, sy_top), Pos2::new(tick_x, sy_top)],
            Stroke::new(0.8, t.ruler_tick),
        );
        if tier.labeled && disp > 0.0 {
            p.text(
                Pos2::new(label_x, sy_top + 2.0),
                anchor,
                format_num(disp),
                font.clone(),
                t.ruler_text,
            );
        }
    }
}

fn format_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_sagitta_round_trips_through_the_apex() {
        let (cur, end) = ((0.0, 0.0), (2.0, 0.0));
        // A pointer 0.3 above the chord midpoint: positive A bulges
        // RIGHT of travel (travel is +x, so right is -y in y-up).
        let a = arc_sagitta_from_pointer(cur, end, (1.0, -0.3));
        assert!((a - 0.3).abs() < 1e-9, "bulge right of travel: {a}");
        // The apex handle sits mid-chord offset by A to the right.
        let apex = arc_apex(cur, end, a);
        assert!((apex.0 - 1.0).abs() < 1e-9 && (apex.1 + 0.3).abs() < 1e-9);
        // Below the chord inverts the sagitta.
        let a2 = arc_sagitta_from_pointer(cur, end, (1.0, 0.3));
        assert!((a2 + 0.3).abs() < 1e-9, "signed: {a2}");
        // Degenerate chord: safe.
        assert!(arc_sagitta_from_pointer(cur, cur, (0.0, 1.0)).abs() < 1e-6);
    }

    #[test]
    fn lasso_trail_selects_by_touch() {
        // Rect [1,3]×[1,2]; a trail passing THROUGH it (both samples
        // outside) selects — touch, not containment (#110).
        let trail = [(0.0, 1.5), (4.0, 1.5)];
        assert!(lasso_hits_rect(&trail, 1.0, 1.0, 2.0, 1.0, 1e-6));
        // A trail far away does not.
        assert!(!lasso_hits_rect(&trail, 1.0, 4.0, 2.0, 1.0, 1e-6));
        // A sample inside selects.
        assert!(lasso_hits_rect(
            &[(0.0, 5.0), (1.5, 1.5)],
            1.0,
            1.0,
            2.0,
            1.0,
            1e-6
        ));
    }

    #[test]
    fn lasso_loop_selects_the_enclosed() {
        // A loop around the rect without any sample inside or segment
        // crossing: the enclosed center (2, 1.5) selects.
        let loop_trail = [(0.0, 0.0), (5.0, 0.0), (5.0, 4.0), (0.0, 4.0), (0.0, 0.0)];
        assert!(lasso_hits_rect(&loop_trail, 1.0, 1.0, 2.0, 1.0, 1e-6));
        // The same loop does not select a shape outside it.
        assert!(!lasso_hits_rect(&loop_trail, 6.0, 1.0, 2.0, 1.0, 1e-6));
    }

    #[test]
    fn lasso_diagonal_cross_counts() {
        // The trail crosses only the rect's corner region diagonally.
        let trail = [(0.5, 0.5), (1.5, 1.5)];
        assert!(lasso_hits_rect(&trail, 1.0, 1.0, 2.0, 1.0, 1e-6));
    }

    #[test]
    fn lasso_closure_follows_the_caller_tolerance() {
        // A hand-drawn loop: the ends land near — not exactly on —
        // each other. Within the caller's (screen-derived) tolerance
        // the trail reads as closed and ENCLOSES the rect, whose
        // center the winding counts across the closing edge.
        let near_closed = [
            (0.0, 0.0),
            (5.0, 0.0),
            (5.0, 4.0),
            (0.0, 4.0),
            (0.02, -0.015), // ≈ 0.025 in from the start
        ];
        assert!(
            lasso_hits_rect(&near_closed, 1.0, 1.0, 2.0, 1.0, 0.05),
            "a near-closed loop encloses within tolerance"
        );
        // The same trail at a tight tolerance is OPEN: no enclosure —
        // only the touch/inside paths could still select, and this
        // trail neither touches nor enters the rect.
        assert!(
            !lasso_hits_rect(&near_closed, 1.0, 1.0, 2.0, 1.0, 1e-6),
            "an open trail does not enclose"
        );
        // The closing edge is decisive here: the loop's ends straddle
        // the rect center's y-level (1.5) and only the last-to-first
        // edge crosses it right of the center — without it the winding
        // sums to zero and the loop would not enclose.
        let straddle = [
            (6.0, 1.49),
            (6.0, -1.0),
            (-1.0, -1.0),
            (-1.0, 4.0),
            (6.0, 4.0),
            (6.02, 1.51),
        ];
        assert!(
            lasso_hits_rect(&straddle, 1.0, 1.0, 2.0, 1.0, 0.05),
            "the closing edge completes the winding"
        );
    }

    #[test]
    fn screen_to_page_flips_y() {
        let view = View {
            zoom: 1.0,
            pan: Vec2::new(100.0, 50.0),
            ..Default::default()
        };
        let page = PageGeom {
            w_in: 8.5,
            h_in: 11.0,
        };
        // 1 in from the page's left, 1 in from its top → y-up 10 in.
        let (x, y) = screen_to_page(Pos2::new(100.0 + 96.0, 50.0 + 96.0), &view, &page);
        assert!((x - 1.0).abs() < 1e-9);
        assert!((y - 10.0).abs() < 1e-9);
    }

    #[test]
    fn apply_fit_fits_and_centers_the_page() {
        let mut view = View::default();
        let page = PageGeom {
            w_in: 8.5,
            h_in: 11.0,
        };
        view.apply_fit(Vec2::new(800.0, 600.0), Vec2::new(22.0, 22.0), &page);
        assert!(view.fit_mode, "a fit enters fit mode");
        // Height-constrained: 600 px / (11 in × 96 px/in), floored
        // onto the raster bucket grid (#67: the fit snaps down to
        // 1/384 zoom steps so scrollbar-hysteresis nudges never cross
        // a raster bucket).
        let raw: f32 = 600.0 / (11.0 * 96.0);
        let expected = (raw * 384.0).floor() / 384.0;
        assert!((view.zoom - expected).abs() < 1e-6, "zoom {}", view.zoom);
        assert!(view.zoom <= raw, "the snap never overflows the content");
        // The 8.5 in page is centered horizontally: origin + margin at
        // least 12 px, page height fills the content area.
        let pw = 8.5 * 96.0 * view.zoom;
        assert!(
            (view.pan.x - (22.0 + (800.0 - pw) / 2.0)).abs() < 0.5,
            "pan.x {}",
            view.pan.x
        );
        let ph = 11.0 * 96.0 * view.zoom;
        assert!(
            (view.pan.y - (22.0 + ((600.0 - ph).max(0.0) / 2.0).max(12.0))).abs() < 0.5,
            "pan.y {}",
            view.pan.y
        );
    }

    /// #237: zoom-to-selection fills the content with the rect and
    /// centers it, leaves fit mode, and zooms OUT for a selection
    /// larger than the view (general clamps, unlike the #22 text-edit
    /// zoom that never zooms out).
    #[test]
    fn zoom_to_selection_fills_and_centers() {
        let page = PageGeom {
            w_in: 8.5,
            h_in: 11.0,
        };
        let mut view = View::default();
        view.apply_fit(Vec2::new(800.0, 600.0), Vec2::new(22.0, 22.0), &page);
        // A 1×1 in selection: the height axis governs — 600 px / 96 =
        // 6.25× fills exactly (the width axis would want 8.33×).
        view.zoom_to_selection(
            (1.0, 1.0, 1.0, 1.0),
            Vec2::new(800.0, 600.0),
            Vec2::ZERO,
            &page,
        );
        assert!(
            (view.zoom - 6.25).abs() < 1e-4,
            "fills at 6.25×: {}",
            view.zoom
        );
        assert!(!view.fit_mode, "leaves fit mode");
        assert!(!view.fit_pending, "no pending fit");
        // The selection's page center sits at the content center.
        let ppi = view.px_per_in();
        let cx = view.pan.x + (1.5 * ppi);
        let cy = view.pan.y + (11.0 - 1.5) * ppi;
        assert!((cx - 400.0).abs() < 0.5, "center x on-screen: {cx}");
        assert!((cy - 300.0).abs() < 0.5, "center y on-screen: {cy}");

        // A 2×1 in rect in a 400×400 area: zx = 400/192 = 2.083, zy =
        // 400/96 = 4.17 → fill zoom = 2.083 (the min axis fills).
        let mut view = View::default();
        view.apply_fit(Vec2::new(800.0, 600.0), Vec2::ZERO, &page);
        view.zoom_to_selection(
            (0.0, 0.0, 2.0, 1.0),
            Vec2::new(400.0, 400.0),
            Vec2::ZERO,
            &page,
        );
        let want = ((400.0f32 / (2.0 * 96.0)) * 384.0).floor() / 384.0;
        assert!((view.zoom - want).abs() < 1e-4, "fill zoom: {}", view.zoom);
        // The rect's center lands at the content center.
        let ppi = view.px_per_in();
        assert!((view.pan.x + 1.0 * ppi - 200.0).abs() < 0.5);
        assert!((view.pan.y + (11.0 - 0.5) * ppi - 200.0).abs() < 0.5);

        // A selection larger than the view zooms OUT to center it —
        // the general clamp, against the text-edit zoom's ≥100 % rule.
        let mut view = View {
            zoom: 2.0,
            fit_mode: false,
            ..View::default()
        };
        view.zoom_to_selection(
            (0.0, 0.0, 16.0, 20.0),
            Vec2::new(400.0, 400.0),
            Vec2::ZERO,
            &page,
        );
        assert!(
            (view.zoom - (400.0 / (20.0 * 96.0))).abs() < 0.01,
            "zoomed out to fit: {}",
            view.zoom
        );
        // Degenerate rects floor at 0.25 in instead of absurd zooms.
        let mut view = View::default();
        view.zoom_to_selection(
            (0.0, 0.0, 0.0, 0.0),
            Vec2::new(400.0, 400.0),
            Vec2::ZERO,
            &page,
        );
        assert!(
            (view.zoom - 8.0).abs() < 1e-4,
            "hairline caps at 8×: {}",
            view.zoom
        );
    }

    /// #237: the wheel zoom anchors on the selection's center — the
    /// point stays stationary across the zoom (a pure view-state
    /// assertion over the same pan math `show` runs).
    #[test]
    fn wheel_anchor_math_holds_the_selection_center() {
        let page = PageGeom {
            w_in: 8.5,
            h_in: 11.0,
        };
        let mut view = View::default();
        view.apply_fit(Vec2::new(800.0, 600.0), Vec2::new(22.0, 22.0), &page);
        // The selection's screen-space center (page y-down inches →
        // screen, the mapping `show`'s wheel handler uses).
        let sel = Rect::from_min_size(Pos2::new(4.0, 5.0), Vec2::new(1.0, 1.0));
        let center = |v: &View| {
            Pos2::new(
                v.pan.x + sel.center().x * v.px_per_in(),
                v.pan.y + sel.center().y * v.px_per_in(),
            )
        };
        let before = center(&view);
        // The handler's math: k = new/old, pan = anchor − (anchor −
        // pan)·k.
        let factor = 1.1;
        let old = view.zoom;
        view.zoom = (view.zoom * factor).clamp(0.1, 8.0);
        let k = view.zoom / old;
        view.pan = before.to_vec2() - (before.to_vec2() - view.pan) * k;
        let after = center(&view);
        assert!(
            before.distance(after) < 0.01,
            "the selection center is stationary: {before} vs {after}"
        );
    }

    #[test]
    fn refit_follows_content_changes_until_manual_intervention() {
        let mut view = View::default();
        let page = PageGeom {
            w_in: 8.5,
            h_in: 11.0,
        };
        view.apply_fit(Vec2::new(800.0, 600.0), Vec2::ZERO, &page);
        let z0 = view.zoom;
        // A resize re-fits (taller content → larger fit zoom).
        assert!(
            view.wants_refit(Vec2::ZERO, Vec2::new(800.0, 900.0)),
            "resize triggers refit"
        );
        view.apply_fit(Vec2::new(800.0, 900.0), Vec2::ZERO, &page);
        assert!(view.zoom > z0, "zoom grew: {z0} → {}", view.zoom);
        // Same size — and sub-pixel jitter — must not re-fit every frame.
        assert!(!view.wants_refit(Vec2::ZERO, Vec2::new(800.0, 900.0)));
        assert!(
            !view.wants_refit(Vec2::ZERO, Vec2::new(800.2, 900.3)),
            "jitter is ignored"
        );
        // An ORIGIN move alone (the RTL chrome moving the ruler band
        // across equally-sized content) re-fits too.
        assert!(
            view.wants_refit(Vec2::new(22.0, 22.0), Vec2::new(800.0, 900.0)),
            "origin move triggers refit"
        );
        view.apply_fit(Vec2::new(800.0, 900.0), Vec2::new(22.0, 22.0), &page);
        // Manual zoom/pan clears fit mode: resizes stop re-fitting.
        view.fit_mode = false;
        assert!(
            !view.wants_refit(Vec2::ZERO, Vec2::new(300.0, 200.0)),
            "manual view survives a resize"
        );
        // Fit Page re-arms: the pending fit re-enters fit mode.
        view.fit_pending = true;
        assert!(
            !view.wants_refit(Vec2::new(22.0, 22.0), Vec2::new(300.0, 200.0)),
            "pending alone doesn't refit"
        );
        view.apply_fit(Vec2::new(300.0, 200.0), Vec2::ZERO, &page);
        assert!(view.fit_mode, "apply_fit re-enters fit mode");
        assert!(
            view.wants_refit(Vec2::ZERO, Vec2::new(800.0, 900.0)),
            "and follows again"
        );
    }

    // ---- scrollbar math (#283, bounded #286) ----------------------

    /// The #286 pan range: at least EXTENT_KEEP_PX of the extent stays
    /// visible at each end (the keep band, capped at half the viewport
    /// and half the extent), a fitted extent still pans across a
    /// plain interval (no pin), and the range is continuous —
    /// `min <= max` always holds.
    #[test]
    fn pan_range_keeps_part_of_the_extent_visible() {
        let view = 500.0;
        let extent = 1200.0;
        let keep = 48.0; // ppi 96 × EXTENT_KEEP_IN
        let (min, max) = pan_range_axis(view, extent, keep);
        assert_eq!((min, max), (keep - extent, view - keep));
        // The extent's start aligned with the viewport's start
        // (pan_rel = max) keeps `keep` px visible at the viewport's
        // far end — inside the range, like every fully-visible
        // position.
        assert!(max < view && min > -extent);
        // A fitted extent (smaller than the viewport): a plain
        // interval around the centered position — never a pin.
        let (minf, maxf) = pan_range_axis(view, 300.0, keep);
        assert_eq!((minf, maxf), (keep - 300.0, view - keep));
        assert!(minf < maxf, "a fitted axis still pans");
        // The keep band caps at half the viewport AND half the extent:
        // an absurd keep can never push min above max.
        let (minc, maxc) = pan_range_axis(200.0, 200.0, 10_000.0);
        assert!(minc <= maxc, "the capped band keeps a valid range");
        assert_eq!(maxc - minc, 200.0, "half the extent is kept visible");
    }

    /// The thumb sizes from the viewport's share of the bounded span
    /// (#284 round 4's rule, on #286's range): travel + viewport.
    #[test]
    fn thumb_sizes_from_the_bounded_span() {
        let track = 600.0;
        let view = 500.0;
        let extent = 1200.0;
        let keep = 48.0;
        let g = thumb_geom(track, view, extent, keep, 300.0);
        assert!(g.len < track, "an extent wider than the view: {g:?}");
        assert!(
            g.pos <= track - g.len + 0.01,
            "the thumb stays on the track"
        );
        let (min, max) = pan_range_axis(view, extent, keep);
        let travel = max - min;
        let expected = (track * view / (travel + view)).clamp(24.0, track);
        assert!(
            (g.len - expected).abs() < 0.01,
            "the thumb share follows view/(travel+view): {g:?} vs {expected}"
        );
        // A fitted extent with travel that still exists (view > extent
        // + 2·keep): partial thumb, no full-track lie.
        let small = thumb_geom(track, 400.0, 300.0, keep, 0.0);
        let (minf, maxf) = pan_range_axis(400.0, 300.0, keep);
        let expected = (track * 400.0 / ((maxf - minf) + 400.0)).clamp(24.0, track);
        assert!(
            (small.len - expected).abs() < 0.01,
            "the fitted thumb follows the same share: {small:?} vs {expected}"
        );
    }

    /// #286: the thumb↔pan mapping is the inverse — for thumb
    /// positions within the travel span, pan_from_thumb undoes
    /// thumb_geom's position mapping (inverted direction: track start
    /// = the drawing's start at the viewport's start).
    #[test]
    fn pan_from_thumb_inverts_the_thumb_position() {
        let track = 600.0;
        let view = 500.0;
        let extent = 1200.0;
        let keep = 48.0;
        let (min, max) = pan_range_axis(view, extent, keep);
        let g = thumb_geom(track, view, extent, keep, 0.0);
        // Ends (inverted direction): leading edge 0 → pan_rel at max
        // (the drawing's start at the viewport's start); the far end →
        // min.
        assert_eq!(
            pan_from_thumb(0.0, track, view, extent, keep),
            max,
            "thumb at track start → the drawing start at the window start"
        );
        let end_pan = pan_from_thumb(track - g.len, track, view, extent, keep);
        assert!(
            (end_pan - min).abs() < 1e-4,
            "thumb at the far end → the drawing end at the window end"
        );
    }

    /// The thumb round-trips on the bounded mapping: pan → geometry →
    /// pan is exact for any pan inside the range.
    #[test]
    fn thumb_geom_round_trips() {
        let track = 600.0;
        let view = 500.0;
        let extent = 1200.0;
        let keep = 48.0;
        let (min, max) = pan_range_axis(view, extent, keep);
        // The range's start: the thumb at the track's start.
        let g = thumb_geom(track, view, extent, keep, max);
        assert!(
            g.pos.abs() < 1e-4,
            "pan at the range's start → the thumb at the track start: {g:?}"
        );
        let back = pan_from_thumb(g.pos, track, view, extent, keep);
        assert!((back - max).abs() < 1e-4, "round trip at the start: {back}");
        // Mid-range: the mid-pan thumb rides mid-track, round-trips.
        let mid_pan = (min + max) / 2.0;
        let g2 = thumb_geom(track, view, extent, keep, mid_pan);
        assert!(
            (g2.pos - (track - g2.len) / 2.0).abs() < 1e-4,
            "the mid-pan thumb rides mid-track: {g2:?}"
        );
        let back2 = pan_from_thumb(g2.pos, track, view, extent, keep);
        assert!(
            (back2 - mid_pan).abs() < 1e-4,
            "the thumb position round-trips: {back2} vs {mid_pan}"
        );
    }

    /// #286: `clamp_pan` bounds an absolute pan into the extent's
    /// range — an overshooting pan lands ON the bound (no
    /// overshoot-then-snap), an interior pan passes through, and a
    /// fully-visible position never clamps.
    #[test]
    fn clamp_pan_bounds_the_view_to_the_extent() {
        let origin = Pos2::new(22.0, 22.0);
        let content = Vec2::new(800.0, 600.0);
        let ppi = 96.0;
        // Paper-only extent (no ink beyond it): Letter at 1×.
        let extent = content_extent(
            &PageGeom {
                w_in: 8.5,
                h_in: 11.0,
            },
            None,
        );
        let keep = EXTENT_KEEP_IN * ppi;
        let (_, vmax) = pan_range_axis(content.y, 11.0 * ppi, keep);
        // An interior pan passes through untouched.
        let interior = Vec2::new(origin.x + 100.0, origin.y + 100.0);
        assert_eq!(clamp_pan(interior, origin, content, &extent, ppi), interior);
        // A y overshoot clamps onto the max bound exactly.
        let over = Vec2::new(origin.x + 100.0, origin.y + vmax + 5000.0);
        let clamped = clamp_pan(over, origin, content, &extent, ppi);
        assert!(
            (clamped.y - (origin.y + vmax)).abs() < 1e-3,
            "the overshoot lands on the bound"
        );
        // Off-page ink WIDENS the extent: a shape hanging off the
        // page's left edge (corner −4 in) grows the range and keeps a
        // pan toward that ink legal.
        let wide = content_extent(
            &PageGeom {
                w_in: 8.5,
                h_in: 11.0,
            },
            Some((-4.0, 1.0, 3.0, 3.0)),
        );
        let (wmin, wmax) = pan_range_axis(content.x, (wide.size.0 * ppi as f64) as f32, keep);
        assert!(wmin < -96.0, "the range itself widened past the paper");
        // A pan toward the left ink, past the paper-only max: clamped
        // by the paper extent, interior (untouched) on the widened one
        // — the ink side is the side that grew.
        let ink_hang = Vec2::new(origin.x + 900.0, origin.y + 100.0);
        let paper_clamped = clamp_pan(ink_hang, origin, content, &extent, ppi);
        assert_ne!(
            paper_clamped, ink_hang,
            "the paper-only extent clamps the toward-ink hang"
        );
        assert!(
            (clamp_pan(ink_hang, origin, content, &wide, ppi).x - ink_hang.x).abs() < 1e-3,
            "the widened extent keeps the toward-ink pan reachable"
        );
        // CodeRabbit F1: the extent's CORNER shifts the range's zero —
        // left ink extends ONLY the toward-ink (positive, page-relative)
        // limit; the paper-side limit stays the paper-only one. The
        // corner-less clamp extended the wrong side and over-scrolled
        // into empty desk instead.
        let (pmin, pmax) = pan_range_axis(content.x, 8.5 * ppi, keep);
        let cx = wide.corner.0 as f32 * ppi; // −4 in
        let far_left = clamp_pan(
            Vec2::new(origin.x + 100_000.0, origin.y + 100.0),
            origin,
            content,
            &wide,
            ppi,
        );
        let far_right = clamp_pan(
            Vec2::new(origin.x - 100_000.0, origin.y + 100.0),
            origin,
            content,
            &wide,
            ppi,
        );
        assert!(
            (far_left.x - (origin.x - cx + wmax)).abs() < 1e-3,
            "the toward-ink overshoot lands on the widened bound"
        );
        assert!(
            (far_right.x - (origin.x - cx + wmin)).abs() < 1e-3
                && ((origin.x - cx + wmin) - (origin.x + pmin)).abs() < 1e-3,
            "the paper-side bound is exactly the paper-only one ({:?})",
            far_right.x - origin.x
        );
        // Page-relative, the left ink extends ONLY the toward-ink
        // limit: the toward-ink bound moves past the paper-only max,
        // the paper-side bound is bit-identical to it.
        assert!(
            (origin.x - cx + wmax) > origin.x + pmax,
            "left ink extends the toward-ink limit ({} vs {})",
            origin.x - cx + wmax - origin.x,
            pmax
        );
        // PR #562 CodeRabbit: BOTH clamped endpoints keep the extent
        // intersecting the viewport — the visible window
        // [−pan_rel, −pan_rel + view) meets [0, extent_px] at each
        // bound — while the raw overshoot would show nothing at all.
        let extent_px_wide = (wide.size.0 * ppi as f64) as f32;
        let visible = |pan: f32| {
            let pan_rel = pan - origin.x + cx; // extent-relative
            let lo = (-pan_rel).max(0.0);
            let hi = (-pan_rel + content.x).min(extent_px_wide);
            (hi - lo).max(0.0)
        };
        assert!(
            visible(far_left.x) > 0.0 && visible(far_right.x) > 0.0,
            "both bounds keep part of the extent visible ({}, {})",
            visible(far_left.x),
            visible(far_right.x)
        );
        assert_eq!(
            visible(origin.x + 100_000.0),
            0.0,
            "the raw toward-ink overshoot shows nothing — the clamp is what saves it"
        );
    }

    /// PR #562 CodeRabbit: the extent is the BOUNDING rect of the
    /// content — off-diagonal ink leaves an empty quadrant, and a
    /// per-axis-clamped CORNER pan can park the viewport there (each
    /// axis's keep band touching a different rect's strip, no rect
    /// actually visible). The 2D visibility correction nudges such a
    /// pan to the nearest content rect, INSIDE the per-axis range.
    #[test]
    fn clamp_pan_keeps_content_visible_at_diagonal_corners() {
        let origin = Pos2::new(22.0, 22.0);
        let content = Vec2::new(800.0, 600.0);
        let ppi = 96.0;
        // Letter paper with one small shape far up-right: the extent's
        // top-left quadrant (between paper and shape) is empty desk.
        let extent = content_extent(
            &PageGeom {
                w_in: 8.5,
                h_in: 11.0,
            },
            Some((12.0, -4.0, 1.0, 1.0)),
        );
        let c = extent.corner_px(ppi);
        // The empty-corner pan: the viewport's x-band sits in the
        // paper's x strip, its y-band in the shape's y strip — neither
        // rect visible. x-band at the extent's left (paper side), y at
        // the extent's top (shape side): pan_rel = (0, max).
        let keep = EXTENT_KEEP_IN * ppi;
        let extent_y = (extent.size.1 as f32 * ppi).max(1.0);
        let (ymin, ymax) = pan_range_axis(content.y, extent_y, keep);
        let empty = Vec2::new(
            origin.x - c.x,        // extent-relative pan_rel.x = 0
            origin.y - c.y + ymax, // pan_rel.y at the top bound
        );
        // Sanity: the raw per-axis-clamped position really is empty.
        let rects: Vec<[f32; 4]> = extent
            .content
            .iter()
            .map(|&(x, y, w, h)| {
                let x0 = x as f32 * ppi - c.x;
                let y0 = y as f32 * ppi - c.y;
                [x0, y0, x0 + w as f32 * ppi, y0 + h as f32 * ppi]
            })
            .collect();
        let misses = |pan: Vec2| {
            let rel = Vec2::new(pan.x - origin.x + c.x, pan.y - origin.y + c.y);
            rects.iter().all(|r| {
                !(-rel.x < r[2]
                    && -rel.x + content.x > r[0]
                    && -rel.y < r[3]
                    && -rel.y + content.y > r[1])
            })
        };
        assert!(misses(empty), "fixture: the corner pan shows no content");
        // The clamp corrects it to a position that shows drawing,
        // still inside the per-axis range on both axes.
        let fixed = clamp_pan(empty, origin, content, &extent, ppi);
        assert!(
            !misses(fixed),
            "the corrected pan keeps part of the drawing visible"
        );
        let (xmin_a, xmax_a) = pan_range_axis(content.x, (extent.size.0 * ppi as f64) as f32, keep);
        let rel = Vec2::new(fixed.x - origin.x + c.x, fixed.y - origin.y + c.y);
        assert!(
            rel.x >= xmin_a - 1e-3 && rel.x <= xmax_a + 1e-3,
            "the correction stays inside the x range"
        );
        assert!(
            rel.y >= ymin - 1e-3 && rel.y <= (content.y - keep) + 1e-3,
            "the correction stays inside the y range"
        );
        // Stability: the corrected position is a fixed point.
        assert_eq!(
            clamp_pan(fixed, origin, content, &extent, ppi),
            fixed,
            "the correction is stable across frames"
        );
    }

    /// PR #562 (Greptile P1 + CodeRabbit): a background page wider
    /// than the paper expands the extent; one contained within it
    /// never does.
    #[test]
    fn union_rect_grows_only_beyond_the_extent() {
        let paper = content_extent(
            &PageGeom {
                w_in: 8.5,
                h_in: 11.0,
            },
            None,
        );
        // A wider background grows the extent to its own size.
        let wide = paper.clone().union_rect((0.0, 0.0, 30.0, 11.0));
        assert_eq!(wide.corner, (0.0, 0.0));
        assert_eq!(wide.size, (30.0, 11.0));
        // A contained background leaves the GEOMETRY untouched (it
        // still joins `content` — it carries drawing).
        let contained = paper.clone().union_rect((1.0, 1.0, 5.0, 5.0));
        assert_eq!(
            (contained.corner, contained.size),
            (paper.corner, paper.size)
        );
        // A background offset above/left shifts the corner.
        let shifted = paper.clone().union_rect((-3.0, -1.0, 8.5, 11.0));
        assert_eq!(shifted.corner, (-3.0, -1.0));
        assert_eq!(shifted.size, (11.5, 12.0));
        // Non-finite rects are ignored.
        assert_eq!(paper.clone().union_rect((f64::NAN, 0.0, 5.0, 5.0)), paper);
    }

    /// #286: the clamp never fights the keyboard jumps — the paper
    /// edges (Ctrl+Home/End targets) are always interior to the
    /// part-visible bound, fitted or overflowing.
    #[test]
    fn paper_edge_jumps_stay_inside_the_bound() {
        let origin = Pos2::new(22.0, 22.0);
        let ppi = 96.0;
        // A fitted page (extent < view): both paper-edge targets stay
        // valid — the round-5 finding stays fixed by construction.
        let fitted = content_extent(
            &PageGeom {
                w_in: 4.0,
                h_in: 3.0,
            },
            None,
        );
        let content = Vec2::new(800.0, 600.0);
        let top = Vec2::new(origin.x + 100.0, origin.y);
        let bottom = Vec2::new(origin.x + 100.0, origin.y + content.y - 3.0 * ppi);
        assert_eq!(clamp_pan(top, origin, content, &fitted, ppi), top);
        assert_eq!(clamp_pan(bottom, origin, content, &fitted, ppi), bottom);
    }

    /// #286: `content_extent` unions the paper with the ink bounds —
    /// off-page ink grows it on any side, on-page ink never shrinks
    /// it below the paper, and non-finite bounds are ignored.
    #[test]
    fn content_extent_unions_paper_and_ink() {
        let page = PageGeom {
            w_in: 8.5,
            h_in: 11.0,
        };
        let plain = content_extent(&page, None);
        assert_eq!(plain.corner, (0.0, 0.0));
        assert_eq!(plain.size, (8.5, 11.0));
        let grown = content_extent(&page, Some((-2.0, -1.0, 5.0, 4.0)));
        assert_eq!(grown.corner, (-2.0, -1.0));
        assert_eq!(grown.size, (10.5, 12.0));
        // On-page ink: exactly the paper (geometry; the ink rect still
        // joins `content` for the 2D visibility rule).
        let inside = content_extent(&page, Some((1.0, 1.0, 2.0, 2.0)));
        assert_eq!((inside.corner, inside.size), (plain.corner, plain.size));
        // Non-finite ink never corrupts the extent.
        let nan = content_extent(&page, Some((f64::NAN, 1.0, 2.0, 2.0)));
        assert_eq!(nan, plain);
    }

    /// #414: the raster density includes the device scale factor —
    /// `96 × zoom × pixels_per_point` — while the placement density
    /// stays logical (egui points) no matter the display.
    #[test]
    fn raster_ppi_includes_the_device_scale() {
        let mut v = View::default(); // zoom 1.0 → 96 logical px/in
        assert_eq!(v.raster_px_per_in(1.0), 96.0, "a 1× display keeps 96");
        assert_eq!(
            v.raster_px_per_in(2.0),
            192.0,
            "a 2× display doubles density"
        );
        v.zoom = 0.5;
        assert_eq!(
            v.raster_px_per_in(2.0),
            96.0,
            "zoom halves before the scale folds"
        );
        v.zoom = 2.0;
        assert_eq!(v.raster_px_per_in(1.5), 288.0, "96 × 2 × 1.5");
        // The DOCUMENT/placement density is untouched by the device.
        assert_eq!(v.px_per_in(), 192.0);
    }
}
