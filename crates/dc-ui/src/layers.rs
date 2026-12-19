//! Per-shape canvas layers (GitHub #93, #66 sub-issue 5).
//!
//! The canvas stops consuming one whole-page SVG texture and composites
//! one quad per TOP-LEVEL shape subtree instead, in z-order, over the
//! paper the canvas already paints. Each layer is produced by the SAME
//! SVG backend (`dc::svg::render_shape_layer_opts` — the identical
//! `render_shape` walk at absolute page coordinates), rasterized by the
//! #92 pool, and cached per (shape, content version, ppi bucket):
//!
//! - an **edit** dirties only the touched shape (`dc_core::Touch` from
//!   the command layer) — its layer re-renders, everything else is
//!   untouched: commits are O(shape), flat in page size. A LOCALIZED
//!   edit (a nested sub-shape's cell, #219) does less still: the
//!   command names the edited sub-shape, the store pairs its old∪new
//!   focused ink bounds into a damage rect, and the patch re-renders
//!   just that rect of the existing texture (serialized CULLED to the
//!   shapes whose ink reaches the rect — #236 — and rastered through
//!   `render_tree`'s own scale plus an integer-pixel translate;
//!   pixel-identical to the full render, pinned per-shape-set) and
//!   composites it with `TextureHandle::set_partial`.
//!   Damage past half the texture, a moved layer grid, or an unbounded
//!   edit falls back to the full re-render; stale completions can
//!   never overwrite a fresh patch (version/bucket identity);
//! - a **move** (PinX/PinY on a top-level shape) re-renders NOTHING —
//!   the ink is identical relative to its bounds, so the quad just
//!   places at the translated bounds;
//! - **zoom** (bucket change) re-renders on the pool off-thread while
//!   the old texture keeps showing (no blanking) — and since #124 it
//!   re-RENDERS the retained parse (item 6.3: the parsed tree is kept
//!   per content version, so a bucket crossing never re-serializes or
//!   re-parses) and a crossing mid-gesture waits for the bucket to
//!   settle for a few frames first (item 6.2: open's fit-settle
//!   hysteresis used to re-raster the visible set at every nudge);
//! - **greeking** (item 2): a layer serialized at a bucket whose ppi
//!   renders some text block under [`dc::svg::TEXT_GREEK_PX`] device
//!   pixels carries gray bars instead of glyphs for those blocks —
//!   skipping the font/glyph-outline work nobody can read at that
//!   zoom — and each entry remembers which blocks greeked so a bucket
//!   change knows whether it can reuse the retained parse or must
//!   re-serialize;
//! - **stroke floor** (#355): a layer serialized for the canvas
//!   paints every stroke at least one device pixel wide (like Visio
//!   on screen — tiny-skia fades sub-pixel strokes to gray ghosts),
//!   with the floor quantized to the ppi's half-octave; each entry
//!   remembers its floor and narrowest stroke so a bucket change
//!   within the same floor class still reuses the retained parse,
//!   and only a class crossing (a √2 zoom step) that would floor a
//!   stroke differently re-serializes;
//! - **culling**: only shapes whose bounds intersect the viewport are
//!   rasterized, so texture memory is bounded by what is on screen,
//!   not by page size (a 2000-shape page at 800% zoom keeps ~a screen
//!   of layers) — and since #124 item 4 also by a byte budget: once
//!   cached textures exceed it, the least-recently-shown ones release
//!   their GPU memory (SVG/tree retained) until it fits;
//! - **device density** (#414): `composite`'s `ppi` argument is the
//!   DEVICE raster density (`View::raster_px_per_in` — 96 × zoom ×
//!   pixels-per-point), so a HiDPI display's layers rasterize at
//!   double density and the compositor upscales nothing. A scale
//!   change (window dragged between mixed-DPI monitors, OS setting
//!   flipped) is just another bucket change: settle debounce, pool
//!   cap, and re-render-the-tree all handle it exactly as a zoom step
//!   always has. The byte budget answers the 4×-bytes-per-texture
//!   cost the same way — [`degrade_to_budget`] lowers the request
//!   density when a visible set would bust it (soft before clipped,
//!   never content loss).
//!
//! The whole-page `render_page_with` path stays as the export/print
//! consumer and the Info thumbnail; group-edit mode (#78) composites
//! only the open group's layer — its subtree at page positions through
//! the normal group transforms, exactly the #78 scoped render.

use crate::rasterpool::{Posted, RasterJob, RasterKey, RasterPool, Tree};
use egui::{Context, TextureHandle, TextureId, TextureOptions};
use std::collections::HashMap;
use std::sync::Arc;

/// One compositing unit for a frame: a layer texture at its bounds in
/// page coordinates (inches, y-down viewBox space — `canvas::show`
/// maps it to the screen).
pub struct ShapeQuad {
    /// The top-level shape id (drag feedback suppresses/ghosts by id).
    pub id: i64,
    pub tex: TextureId,
    pub bbox: (f64, f64, f64, f64),
}

/// Past this many inches outside the viewport an entry's GPU texture
/// is released. Draw culling keeps 0.5in of look-ahead; eviction lags
/// further out so scrolling along the boundary doesn't thrash
/// rasterize/evict.
const EVICT_MARGIN: f64 = 2.0;

/// A ppi-bucket crossing re-posts only after the bucket has been
/// unchanged for this many consecutive frames (#124 item 6.2, the
/// fit-settle debounce): open's scrollbar-hysteresis nudges the zoom
/// across buckets for a few frames, and each crossing used to
/// re-raster the whole visible set. First fills and content edits
/// never defer — only pure re-buckets of a shape whose texture is
/// already showing (scaled) do. Frame-count based so kittest stays
/// deterministic.
const SETTLE_FRAMES: u32 = 3;

/// Total RGBA bytes of cached layer textures the store keeps before
/// least-recently-used entries start releasing GPU memory (#124 item
/// 4, DesignCraft's 768 MB decoded-image budget analogue). Off-screen
/// eviction (EVICT_MARGIN) is spatial; this one is volumetric — a
/// huge page at high zoom keeps a screen's worth of layers, never a
/// page's worth. Since #414 it guards the REQUEST side too: a 2×
/// device scale pays 4× bytes per texture, and
/// [`degrade_to_budget`] lowers the effective ppi of a visible set
/// whose full-density textures would bust this — the budget, not the
/// texture-dimension ceiling, is the real memory guardrail. The
/// budget is JOINT with the other on-canvas texture path: the
/// background-page underlays reserve their live bytes against it
/// (PR #415 review), so neither path can spend it independently.
pub(crate) const TEXTURE_BUDGET_BYTES: u64 = 768 * 1024 * 1024;

/// The pixel rect a patch job will replace inside its entry's existing
/// texture (#219) — texture coordinates, computed when the job is
/// planned so the landing needs no geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PatchPlan {
    pos: [usize; 2],
    size: [usize; 2],
}

/// A raster job in flight. The (version, bucket) pair is the landing
/// identity — a completion whose pair differs is superseded and
/// discarded. `patch` marks a #219 damage-region job: its landing
/// composites into the EXISTING texture (`set_partial`) instead of
/// replacing it, at the plan's pixel rect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Inflight {
    version: u64,
    bucket: u32,
    patch: Option<PatchPlan>,
}

struct Entry {
    /// Content version + ppi bucket the current texture renders.
    version: u64,
    bucket: u32,
    tex: Option<TextureHandle>,
    /// The page rect (inches, y-down) the CURRENT texture rasterizes —
    /// its viewBox and its quad's placement. Equal to the model's
    /// bounds except across a #219 patch (the patch keeps the old
    /// texture, so its grid stays the old bounds until the next full
    /// re-render).
    tex_bounds: Option<Rect>,
    /// Retained SVG string and the version it serializes (bucket
    /// changes re-post the same string without re-serializing on the
    /// UI thread; `None` until first built). NOT updated by a patch —
    /// the patch's serialization matches its own version, but keeping
    /// the stale mark here forces the next full re-render to
    /// re-serialize at whatever bounds the model carries then.
    svg: Option<String>,
    svg_version: u64,
    /// Job in flight.
    inflight: Option<Inflight>,
    /// (version, message) of the last failure — retried when the next
    /// edit bumps the version, not every frame.
    failed: Option<(u64, String)>,
    /// Parsed tree from the entry's last Parse job, keyed by the
    /// content version it renders (#124 item 6.3): a ppi-bucket
    /// change re-RENDERS the held tree instead of re-parsing — the
    /// same parse-once/render-per-bucket reuse the page path has had
    /// since #91, now per layer. Dropped when the content version
    /// moves on; a texture release (eviction) keeps the tree, so a
    /// scroll-back re-renders without re-parsing.
    tree: Option<Tree>,
    tree_version: u64,
    /// Greek profile of the retained SVG/tree (#124 item 2): every
    /// text size (inches) the serialization met and how many of them
    /// greeked at the ppi it was built for. A bucket change re-uses
    /// the tree/SVG only while a bucket at the new ppi would greek
    /// the SAME blocks (greeked-ness is monotone in size, so equal
    /// counts mean equal sets).
    greek_sizes: Option<Arc<[f64]>>,
    greek_count: usize,
    /// The canvas stroke floor the retained SVG serialized with
    /// (`dc::svg::stroke_floor_in` of the effective bucket ppi), its
    /// narrowest stroke, and whether the serialization raised
    /// anything to that floor (#355): another bucket reuses the bytes
    /// only while no stroke would floor differently there — the same
    /// reuse discipline the greek profile applies, mirrored for the
    /// device-pixel hairline floor. `floored` is authoritative when
    /// set (the bytes embed the class); `min_stroke` covers the
    /// all-thick case, conservatively (a scanned width can read above
    /// its physical size in a scaled group).
    stroke_floor: f64,
    min_stroke: f64,
    floored: bool,
    /// RGBA bytes of the landed texture (LRU accounting, #124 item 4).
    bytes: u64,
    /// Monotonic visibility stamp — the store's LRU clock (item 4).
    last_used: u64,
}

/// The per-shape layer store for the CURRENT page (cleared on page or
/// document switch — refill is progressive and off-thread).
pub struct ShapeLayers {
    page: Option<i64>,
    entries: HashMap<i64, Entry>,
    /// Content version per shape id (a global counter; Ink bumps it).
    versions: HashMap<i64, u64>,
    next_version: u64,
    /// Default version for shapes with no touch history. Advances
    /// monotonically on every clear so entries created after the
    /// clear never share an identity (version, bucket) with a job
    /// posted before it — a stale completion landing in a re-created
    /// entry would otherwise be indistinguishable from the live job's.
    base_version: u64,
    /// Bounds (page inches, y-down) per shape id; recomputed when
    /// stale (first sight, Ink, Move).
    bboxes: HashMap<i64, (f64, f64, f64, f64)>,
    stale_bbox: std::collections::HashSet<i64>,
    /// Shapes RESOLVED to have no paintable ink (entirely beyond the
    /// ±2in viewBox window) — a negative cache so unchanged outside
    /// shapes don't re-resolve their geometry on every refresh (PR
    /// #562 CodeRabbit L5). Invalidated by the same `stale_bbox`
    /// path as bboxes.
    no_ink: std::collections::HashSet<i64>,
    gone: std::collections::HashSet<i64>,
    /// The shape whose TEXT is currently suppressed in layer renders
    /// (the in-place editor, #22). When it changes, only the two
    /// affected shapes' rasters change — the previously suppressed
    /// shape's texture must gain its text back, the newly suppressed
    /// one's must lose it — so their content versions bump and the
    /// rest of the store stays cached (#22 review).
    text_skip: Option<i64>,
    /// Bucket-settle state (#124 item 6.2): the last bucket seen and
    /// how many consecutive frames it has been unchanged.
    last_bucket: Option<u32>,
    settle: u32,
    /// LRU clock and cache-volume accounting (#124 item 4).
    stamp: u64,
    tex_bytes: u64,
    budget_bytes: u64,
    /// Canvas texture bytes held OUTSIDE this store (the background
    /// underlays, PR #415 review): subtracted from the budget before
    /// both the request-density degradation and the landed eviction,
    /// so the underlay path and the layer path share ONE budget and
    /// can never spend it independently. Written by
    /// [`ShapeLayers::reserve_budget`] at the end of each
    /// `build_bg_underlays` pass — the same frame sequence that runs
    /// `composite` — so it is always fresh whenever it is read.
    reserved_bytes: u64,
    /// Shapes drawn THIS frame — the budget never evicts a texture
    /// the current frame is about to show (the just-landed one
    /// included; they are re-bumped next frame anyway).
    drawn: std::collections::HashSet<i64>,
    /// Pending damage regions per top-level shape, in page inches
    /// (x, y, w, h) (#219): the old∪new ink bounds of the edited
    /// sub-shape, unioned across every edit since the last composite.
    /// Consumed when the shape's layer next renders (patch or full).
    pending_damage: HashMap<i64, Rect>,
    /// Tops whose pending edit CANNOT be bounded — a sub-less Ink
    /// touch, a missing pre-edit rect, a Move that staled a pending
    /// region. Their next render is a full re-render, never a patch.
    pending_full: std::collections::HashSet<i64>,
    /// Post-transition focused bounds of edited sub-shapes, per
    /// top-level shape (#219): the pre half of the NEXT transition's
    /// damage rect (an undo or redo reverts to exactly this state).
    /// Dropped for a top on any touch that can't pin its damage.
    sub_bounds: SubBounds,
    /// Test counters (#219): damage-region patch posts vs full
    /// re-render posts since the store was created, plus how many
    /// patch completions landed (sync or drained).
    patch_posts: u64,
    full_posts: u64,
    patch_landings: u64,
    /// #242: the composite ran since the last `clear()` (a fresh
    /// document/page must composite once before its render can count
    /// as drained), and the frame deferred posts on the budget cap.
    composited: bool,
    deferred: bool,
    /// #286: union of ink bounds (page inches, y-down) across every
    /// visible top-level shape on the active page, computed in
    /// `composite` pass 1 BEFORE viewport culling so the bounded-pan
    /// scroll extent covers off-screen and evicted shapes identically.
    content_bounds: Option<Rect>,
}

impl Default for ShapeLayers {
    fn default() -> Self {
        Self {
            page: None,
            entries: HashMap::new(),
            versions: HashMap::new(),
            next_version: 0,
            base_version: 0,
            bboxes: HashMap::new(),
            stale_bbox: Default::default(),
            no_ink: Default::default(),
            gone: Default::default(),
            text_skip: None,
            last_bucket: None,
            settle: 0,
            stamp: 0,
            tex_bytes: 0,
            budget_bytes: TEXTURE_BUDGET_BYTES,
            reserved_bytes: 0,
            drawn: Default::default(),
            pending_damage: HashMap::new(),
            pending_full: Default::default(),
            sub_bounds: HashMap::new(),
            patch_posts: 0,
            full_posts: 0,
            patch_landings: 0,
            composited: false,
            deferred: false,
            content_bounds: None,
        }
    }
}

/// A page rect in inches (x, y, w, h, y-down) — the shape of bboxes,
/// damage regions, and focused bounds throughout the store.
pub(crate) type Rect = (f64, f64, f64, f64);

/// The ink state of one edited sub-shape on ONE side of a transition
/// (#236): bounds while it paints, `Absent` when the transition
/// created or removed it (a creation pairs its post bounds alone, a
/// removal its pre bounds), `Unbounded` when it exists but its ink
/// cannot be pinned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SubBound {
    Bounded(Rect),
    Absent,
    Unbounded,
}

/// Per-transition ink state of a top's edited sub-shapes: the pre
/// half of the NEXT transition's damage rect (an undo or redo reverts
/// to exactly this state). A top's entries drop on any touch that
/// can't pin its damage.
type SubBounds = HashMap<i64, HashMap<i64, SubBound>>;

/// Resolve `sub`'s ink state under top-level `top` on `page_id` from
/// `doc`. Absent when the sub no longer hangs under this top —
/// created, removed, or re-parented by the transition (`top`'s layer
/// is the rendering unit, so a sub that left it is gone from it);
/// unbounded when it exists but the focused walk cannot pin ink.
fn sub_bound(doc: &vsdx::Document, page_id: i64, top: i64, sub: i64) -> SubBound {
    if dc_core::scope::top_level_ancestor(doc, page_id, sub) != Some(top) {
        return SubBound::Absent;
    }
    let Some(page) = doc.pages.iter().find(|p| p.id == page_id) else {
        return SubBound::Unbounded;
    };
    match dc::svg::shape_ink_bounds_focused(doc, page, top, Some(sub)) {
        Some(r) => SubBound::Bounded(r),
        None => SubBound::Unbounded,
    }
}

/// Union two (x, y, w, h) page rects.
fn union_rect(a: Rect, b: Rect) -> Rect {
    let x1 = (a.0 + a.2).max(b.0 + b.2);
    let y1 = (a.1 + a.3).max(b.1 + b.3);
    let nx = a.0.min(b.0);
    let ny = a.1.min(b.1);
    (nx, ny, x1 - nx, y1 - ny)
}

impl ShapeLayers {
    /// Capture the PRE-edit ink state of every nested Ink touch a
    /// command is about to produce (#219, tri-state since #236). Call
    /// with the command's own `touched()` on the PRE-apply document,
    /// just before applying. The returned `(page, top, sub, state)`
    /// list feeds [`ShapeLayers::touch_damage`]'s `pre` argument on
    /// the apply path; undo/redo pass an empty slice and pair against
    /// the per-transition cache instead. An `Absent` state is the
    /// creation case — the sub does not hang under this top yet.
    pub fn harvest_pre_damage(
        &self,
        doc: &vsdx::Document,
        pre_touched: &dc_core::TouchList,
    ) -> Vec<(i64, i64, i64, SubBound)> {
        let mut out = Vec::new();
        for t in &pre_touched.shapes {
            if t.touch != dc_core::Touch::Ink {
                continue;
            }
            let Some(sub) = t.sub else { continue };
            // A touch on a page that does not exist carries no state.
            if !doc.pages.iter().any(|p| p.id == t.page) {
                continue;
            }
            out.push((t.page, t.shape, sub, sub_bound(doc, t.page, t.shape, sub)));
        }
        out
    }

    /// Route a command's touch list WITH its damage regions (#219).
    /// For every nested Ink touch, the edited sub-shape's post-edit
    /// ink state pairs with its pre-edit state — from `pre` (the
    /// apply path's harvest) or the per-transition cache (undo/redo) —
    /// and the union becomes the shape's pending damage rect. The
    /// tri-state pairing (#236) covers creations (pre `Absent`: the
    /// post bounds are the whole damage) and removals (post `Absent`:
    /// the pre bounds are). The cache is written with the
    /// POST-transition state so the next transition pairs against
    /// exactly this state; any touch that cannot pin its damage (no
    /// sub, unresolvable bounds, missing pre record) marks the top
    /// unbounded AND drops its cached bounds.
    pub fn touch_damage(
        &mut self,
        doc: &vsdx::Document,
        touched: &dc_core::TouchList,
        pre: &[(i64, i64, i64, SubBound)],
        current_page: i64,
    ) {
        // A Move/Membership touch in the SAME batch restructures the
        // shape: its cached sub bounds were dropped and the texture's
        // grid moves with the root. A nested ink edit on such a shape
        // cannot pin its patch region — the pre half of its damage
        // union maps to a frame the texture no longer shows (#218
        // review) — so it takes the full render.
        let restructured: std::collections::HashSet<i64> = touched
            .shapes
            .iter()
            .filter(|t| {
                t.page == current_page
                    && matches!(t.touch, dc_core::Touch::Move | dc_core::Touch::Membership)
            })
            .map(|t| t.shape)
            .collect();
        let mut damages: HashMap<i64, Rect> = HashMap::new();
        // The subs this batch names per top (#218 review): siblings
        // under the same top can move with an edit without their own
        // touch row (a group resize scales every member), so their
        // cached bounds go stale — only named subs stay cached.
        let named_subs: HashMap<i64, std::collections::HashSet<i64>> = touched
            .shapes
            .iter()
            .filter(|t| t.page == current_page && t.touch == dc_core::Touch::Ink)
            .filter_map(|t| t.sub.map(|s| (t.shape, s)))
            .fold(HashMap::new(), |mut acc, (top, s)| {
                acc.entry(top).or_default().insert(s);
                acc
            });
        for t in &touched.shapes {
            if t.page != current_page || t.touch != dc_core::Touch::Ink {
                if t.page == current_page {
                    // Any non-ink touch of a top invalidates its
                    // cached sub bounds (a Move translates them, a
                    // Membership restructures them).
                    self.sub_bounds.remove(&t.shape);
                }
                continue;
            }
            let Some(sub) = t.sub else {
                self.pending_full.insert(t.shape);
                self.sub_bounds.remove(&t.shape);
                continue;
            };
            if restructured.contains(&t.shape) {
                self.pending_full.insert(t.shape);
                self.sub_bounds.remove(&t.shape);
                continue;
            }
            let post = sub_bound(doc, t.page, t.shape, sub);
            // The pre half: the apply path's harvest first, else the
            // per-transition cache (undo/redo revert to exactly the
            // state written by the previous transition). Read BEFORE
            // the cache is overwritten with `post`.
            let pre_state = pre
                .iter()
                .find(|(p, top, s, _)| *p == t.page && *top == t.shape && *s == sub)
                .map(|(_, _, _, b)| *b)
                .or_else(|| {
                    self.sub_bounds
                        .get(&t.shape)
                        .and_then(|m| m.get(&sub))
                        .copied()
                });
            self.sub_bounds
                .entry(t.shape)
                .or_default()
                .insert(sub, post);
            // Drop sibling subs the batch did not name — their cached
            // pre state may be stale; their next transition falls
            // back to pending_full (the same no-pre-record path).
            if let Some(named) = named_subs.get(&t.shape) {
                if let Some(m) = self.sub_bounds.get_mut(&t.shape) {
                    m.retain(|s, _| named.contains(s));
                }
            }
            match (pre_state, post) {
                (Some(SubBound::Bounded(p)), SubBound::Bounded(q)) => {
                    let d = damages.entry(t.shape).or_insert(q);
                    *d = union_rect(*d, union_rect(p, q));
                }
                // #236: the transition CREATED the sub (absent before)
                // — its new ink is the only damage; or REMOVED it —
                // the old ink is. The nested RemoveShape's removal and
                // its undo ride these arms; the cache write above
                // records the post state either way.
                (Some(SubBound::Absent), SubBound::Bounded(q)) => {
                    let d = damages.entry(t.shape).or_insert(q);
                    *d = union_rect(*d, q);
                }
                (Some(SubBound::Bounded(p)), SubBound::Absent) => {
                    let d = damages.entry(t.shape).or_insert(p);
                    *d = union_rect(*d, p);
                }
                // Unresolvable ink on either side, no pre record at
                // all (the cache was dropped, or the sub is new to
                // the store), or a touch naming a sub that hangs
                // under this top on NEITHER side: the old ink cannot
                // be pinned — full re-render.
                _ => {
                    self.pending_full.insert(t.shape);
                }
            }
        }
        self.touch_with_damage(touched, current_page, &damages);
    }

    /// The touch router (#93 invalidation), recording per-shape
    /// damage regions for the #219 patcher. `damages` carries the
    /// rects computed by [`ShapeLayers::touch_damage`]; an Ink touch
    /// without one is unbounded and never patches.
    fn touch_with_damage(
        &mut self,
        touched: &dc_core::TouchList,
        current_page: i64,
        damages: &HashMap<i64, Rect>,
    ) {
        for p in &touched.pages {
            if *p == current_page {
                self.clear();
                return;
            }
        }
        for t in &touched.shapes {
            if t.page != current_page {
                continue;
            }
            match t.touch {
                dc_core::Touch::Ink => {
                    self.next_version = self.next_version.max(self.base_version) + 1;
                    self.versions.insert(t.shape, self.next_version);
                    self.stale_bbox.insert(t.shape);
                    self.gone.remove(&t.shape);
                    if let Some(d) = damages.get(&t.shape) {
                        // Union across edits that land before the next
                        // composite: each damage covers its own
                        // transition, the texture only shows the first.
                        let e = self.pending_damage.entry(t.shape).or_insert(*d);
                        *e = union_rect(*e, *d);
                    } else {
                        self.pending_full.insert(t.shape);
                    }
                }
                // Pure translation: the texture stays valid; only the
                // placement (bounds) changes. A pending damage region
                // was mapped in the pre-move frame — stale now.
                dc_core::Touch::Move => {
                    if self.pending_damage.contains_key(&t.shape) {
                        self.pending_full.insert(t.shape);
                        self.pending_damage.remove(&t.shape);
                    }
                    self.sub_bounds.remove(&t.shape);
                    self.stale_bbox.insert(t.shape);
                }
                // Left the page (a fresh id needs nothing — created on
                // demand); drop any stale entry.
                dc_core::Touch::Membership => {
                    // Byte accounting before the drop (#124 item 4).
                    if let Some(e) = self.entries.remove(&t.shape) {
                        if e.tex.is_some() {
                            self.tex_bytes = self.tex_bytes.saturating_sub(e.bytes);
                        }
                    }
                    self.bboxes.remove(&t.shape);
                    self.stale_bbox.remove(&t.shape);
                    // The no-ink cache goes too (PR #562 CodeRabbit):
                    // a later paste can REUSE this id (the allocator
                    // hands out the highest deleted id), and a stale
                    // negative entry would keep the new shape hidden
                    // until some edit marks it stale.
                    self.no_ink.remove(&t.shape);
                    self.versions.remove(&t.shape);
                    self.gone.insert(t.shape);
                    self.pending_damage.remove(&t.shape);
                    self.pending_full.remove(&t.shape);
                    self.sub_bounds.remove(&t.shape);
                }
                // Paint order is read live; nothing cached depends on it.
                dc_core::Touch::Order => {}
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.versions.clear();
        self.bboxes.clear();
        self.stale_bbox.clear();
        self.no_ink.clear();
        self.gone.clear();
        self.tex_bytes = 0;
        self.drawn.clear();
        self.pending_damage.clear();
        self.pending_full.clear();
        self.sub_bounds.clear();
        self.composited = false;
        self.deferred = false;
        self.content_bounds = None;
        // The bucket re-settles for the new content: a fresh store's
        // first fills post immediately anyway, but the counter starts
        // from zero so the fit-settle debounce still guards the
        // re-buckets that follow open's zoom hysteresis.
        self.last_bucket = None;
        self.settle = 0;
        // Monotonic: past the old base AND every touched version, so
        // repeated clears with no edits in between still advance.
        self.base_version = self.base_version.max(self.next_version) + 1;
    }

    /// Page/doc switch: layers are per current page.
    /// Whether raster work is still outstanding — in-flight jobs on
    /// any entry. The #242 loading scrim runs until this drains on the
    /// newly opened document, so the reveal happens on the FINISHED
    /// render. Pending damage/full sets deliberately don't gate: a
    /// culled (off-viewport) shape's pending entries persist by design
    /// and would hold the scrim forever; their pixels render on
    /// scroll-in, after the reveal.
    /// Whether the page's first render has fully drained: the
    /// composite has run since the last `clear()`, nothing was
    /// budget-deferred this frame, and every landed-track entry has
    /// its texture (or a recorded failure). The #242 scrim gates on
    /// this — `inflight` alone missed the budget-deferral window
    /// (posts deferred before any entry exists), so the scrim used to
    /// close before the render STARTED.
    pub fn render_drained(&self) -> bool {
        self.composited
            && !self.deferred
            && self.entries.values().all(|e| {
                e.inflight.is_none()
                    // A landed entry whose texture was later EVICTED
                    // (#218 review) is not outstanding work — the
                    // version only ever takes a real landing value,
                    // fresh entries keep the u64::MAX sentinel.
                    && (e.tex.is_some()
                        || e.failed.is_some()
                        || e.version != u64::MAX)
            })
    }

    pub fn set_page(&mut self, page: i64) {
        if self.page != Some(page) {
            self.page = Some(page);
            self.clear();
        }
    }

    /// Union of ink bounds (page inches, y-down) across every visible
    /// top-level shape on the active page from the last `composite`
    /// pass, BEFORE viewport culling (#286). Texture-readiness and
    /// eviction independent; O(dirty) per frame via the cached
    /// `bboxes` map.
    pub fn content_bounds(&self) -> Option<Rect> {
        self.content_bounds
    }

    /// Pass 1a (#286, PR #562 greptile round 2 + CodeRabbit): the
    /// bounds refresh and content-extent fold for `page`'s
    /// compositable shapes — the same filter/refresh walk
    /// `composite`'s cull loop runs, factored out so the frame can
    /// clamp the view against SAME-FRAME bounds before culling. The
    /// pre-composite clamp used to read the previous composite's
    /// bounds: on a page-switch frame it crushed the incoming page's
    /// restored view into the outgoing page's range, and an edit
    /// that grows the extent clipped a pan the fresh bounds would
    /// have allowed. Idempotent within a frame (dirty-only refresh);
    /// `composite` runs it again as its pass-1 head.
    pub fn refresh_content_bounds(
        &mut self,
        doc: &vsdx::Document,
        page: &vsdx::Page,
        group_edit: Option<i64>,
        hidden: &[i64],
    ) {
        self.set_page(page.id);
        let hidden_member = |s: &vsdx::Shape| -> bool {
            s.sheet
                .cell("LayerMember")
                .and_then(|c| c.numeric())
                .is_some_and(|m| hidden.contains(&(m as i64)))
        };
        let mut content_bounds: Option<Rect> = None;
        for shape in &page.shapes {
            if hidden_member(shape) {
                continue;
            }
            // Guides are canvas-overlay furniture (#113), never ink:
            // no raster layer for them.
            if shape.type_.as_deref() == Some("Guide") {
                continue;
            }
            if let Some(g) = group_edit {
                if shape.id != g {
                    continue;
                }
            }
            if self.gone.contains(&shape.id) {
                self.gone.remove(&shape.id);
            }
            // Bounds: computed on first sight and after Ink/Move —
            // O(subtree) cell resolution, paid only for dirty shapes.
            // `no_ink` is the resolved-negative cache (PR #562
            // CodeRabbit L5): a shape wholly outside the ±2in window
            // stays skipped — no bbox, no entry, nothing to fold —
            // until its own edits mark it stale again.
            if !self.stale_bbox.contains(&shape.id)
                && !self.bboxes.contains_key(&shape.id)
                && self.no_ink.contains(&shape.id)
            {
                continue;
            }
            if self.stale_bbox.contains(&shape.id) || !self.bboxes.contains_key(&shape.id) {
                match dc::svg::shape_ink_bounds(doc, page, shape.id) {
                    Some(b) => {
                        self.no_ink.remove(&shape.id);
                        // A pure translation (the Move touch's same-size
                        // box) carries the texture's model grid with it —
                        // the cached texture is content-identical, only
                        // its placement moved; leaving the old grid drew
                        // the ink at the PRE-move position (#218 review).
                        // A size change drops the grid: the full render
                        // the version bump schedules re-anchors it.
                        if let Some(e) = self.entries.get_mut(&shape.id) {
                            if let (Some(tb), Some(old)) =
                                (e.tex_bounds, self.bboxes.get(&shape.id))
                            {
                                const EPS: f64 = 1e-9;
                                // Compare the NEW model bounds to the
                                // OLD ones (#218 review): after a full
                                // landing or a patch the texture grid
                                // EQUALS the old bounds, so comparing
                                // against `tb` never saw a resize —
                                // the stale-size texture kept drawing
                                // at a translated rect.
                                let same_size =
                                    (b.2 - old.2).abs() < EPS && (b.3 - old.3).abs() < EPS;
                                if same_size {
                                    e.tex_bounds = Some((
                                        tb.0 + (b.0 - old.0),
                                        tb.1 + (b.1 - old.1),
                                        tb.2,
                                        tb.3,
                                    ));
                                } else {
                                    e.tex_bounds = None;
                                }
                            }
                        }
                        self.bboxes.insert(shape.id, b);
                        self.stale_bbox.remove(&shape.id);
                    }
                    // Unresolvable geometry — or ink entirely beyond the
                    // ±2in viewBox clamp window, which cannot paint
                    // anywhere: nothing to draw or raster. The whole
                    // ENTRY goes, not just the texture's placement (PR
                    // #562 greptile round 2 + CodeRabbit L3/L11): the
                    // retained SVG/tree describe the OLD (possibly
                    // clipped) viewBox and a returning shape would
                    // re-raster from them — showing clipped pixels at
                    // the new bounds; a never-posted (budget-deferred)
                    // entry would hold `render_drained` false forever.
                    // Removing the entry releases its bytes, its raster
                    // sources and any queued-job identity; the return
                    // re-rasters fresh exactly like an evicted layer
                    // scrolling back.
                    None => {
                        self.bboxes.remove(&shape.id);
                        self.stale_bbox.remove(&shape.id);
                        self.no_ink.insert(shape.id);
                        if let Some(e) = self.entries.remove(&shape.id) {
                            if e.tex.is_some() {
                                self.tex_bytes = self.tex_bytes.saturating_sub(e.bytes);
                            }
                            // Advance the content version (PR #562
                            // CodeRabbit): a raster job queued before
                            // the exit may still be in flight, and if
                            // the ink re-enters before it lands, the
                            // old job would match the re-created
                            // entry's unchanged version and install
                            // its clipped pixels at the current
                            // bounds — the fresh job's own landing
                            // would then read as superseded. The bump
                            // makes any pre-exit job permanently
                            // stale, exactly like the Ink path.
                            self.next_version = self.next_version.max(self.base_version) + 1;
                            self.versions.insert(shape.id, self.next_version);
                        }
                        continue;
                    }
                }
            }
            let bbox = self.bboxes[&shape.id];
            // #286: fold every visible shape's ink bounds BEFORE
            // viewport culling so the bounded-pan scroll extent stays
            // independent of culling, texture readiness, and eviction.
            if bbox.0.is_finite() && bbox.1.is_finite() && bbox.2.is_finite() && bbox.3.is_finite()
            {
                content_bounds = Some(match content_bounds {
                    Some(acc) => union_rect(acc, bbox),
                    None => bbox,
                });
            }
        }
        self.content_bounds = content_bounds;
    }

    /// Land a worker completion for a shape layer (#92 drain).
    /// Returns a failure message to surface once, if any. A
    /// completion whose (version, bucket) does not match the entry's
    /// inflight job is superseded — a newer job was posted while this
    /// one was in flight — and is discarded WITHOUT touching the
    /// inflight mark (taking it would orphan the live job: its own
    /// landing would find nothing and the stale image would stay
    /// cached as current forever). A #219 patch completion composites
    /// into the existing texture at its planned rect instead of
    /// replacing it — a stale background render can therefore never
    /// overwrite a fresh patch (its version/bucket identity differs),
    /// and a patch whose texture was evicted mid-flight is dropped
    /// (the next frame re-fills).
    #[allow(clippy::too_many_arguments)] // the landing carries its full identity (page/id/version/bucket) + tree
    pub(crate) fn on_shape_done(
        &mut self,
        ctx: &Context,
        page: i64,
        id: i64,
        version: u64,
        bucket: u32,
        image: anyhow::Result<egui::ColorImage>,
        tree: Option<Tree>,
    ) -> Option<String> {
        // A completion for a different page than the one being
        // composited is stale across a page switch (ids collide across
        // pages; the store was cleared on the switch).
        if self.page != Some(page) {
            return None;
        }
        // Entry mutations scoped so the store-level LRU accounting
        // below can take `self` again.
        let (old_bytes, new_bytes, status, landed_patch) = {
            let entry = self.entries.get_mut(&id)?;
            if entry.inflight.as_ref().map(|i| (i.version, i.bucket)) != Some((version, bucket)) {
                return None; // superseded: the live job's landing is still owed
            }
            let patch = entry.inflight.take().and_then(|i| i.patch);
            let v = version;
            match image {
                Ok(image) => {
                    if let Some(plan) = patch {
                        match entry.tex.as_mut() {
                            Some(tex) => {
                                let _s = crate::perf::span(crate::perf::Stage::Upload(
                                    crate::perf::Kind::Page,
                                ));
                                tex.set_partial(plan.pos, image, TextureOptions::LINEAR);
                                entry.version = v;
                                entry.bucket = bucket;
                                // The texture's size (and byte count) is
                                // unchanged; svg/tree stay keyed to their
                                // own serialization.
                                (0, 0, None, true)
                            }
                            // The texture was evicted while the patch
                            // flew: nothing to composite into; the next
                            // frame sees a texture-less entry and
                            // re-fills.
                            None => (0, 0, None, true),
                        }
                    } else {
                        let [iw, ih] = image.resolution();
                        let bytes = (iw as u64) * (ih as u64) * 4;
                        let tex = {
                            let _s = crate::perf::span(crate::perf::Stage::Upload(
                                crate::perf::Kind::Page,
                            ));
                            ctx.load_texture(
                                format!("layer-{page}-{id}"),
                                image,
                                TextureOptions::LINEAR,
                            )
                        };
                        // Cache the parsed tree beside the texture (#124
                        // item 6.3): bucket changes re-render it instead
                        // of re-parsing, until the content version moves on.
                        if let Some(tree) = tree {
                            entry.tree = Some(tree);
                            entry.tree_version = v;
                        }
                        let old = entry.bytes;
                        entry.tex = None; // release a replaced texture handle
                        entry.bytes = bytes;
                        entry.tex = Some(tex);
                        entry.version = v;
                        entry.bucket = bucket;
                        let b = self.bboxes.get(&id).copied();
                        if let Some(b) = b {
                            // The grid the texture really renders
                            // through: the model bounds widened by the
                            // floor bleed at THIS job's density — the
                            // same derivation the posting frame used
                            // (`floor_padded_bounds`), so a queued full
                            // lands on the grid its serialization
                            // carried (#355 PR review).
                            let cap = (crate::svgimg::max_texture_dimension() as f32)
                                / (b.2.max(b.3).max(1e-6) as f32);
                            entry.tex_bounds =
                                Some(floor_padded_bounds(b, (bucket as f32 / 4.0).min(cap)));
                        }
                        (old, entry.bytes, None, false)
                    }
                }
                Err(e) => {
                    entry.failed = Some((v, format!("{e:#}")));
                    (
                        0,
                        0,
                        Some(crate::i18n::strs().msg_layer_composite_failed(id, format!("{e:#}"))),
                        patch.is_some(),
                    )
                }
            }
        };
        self.tex_bytes = self.tex_bytes + new_bytes - old_bytes;
        if new_bytes > 0 {
            self.stamp += 1;
            if let Some(entry) = self.entries.get_mut(&id) {
                entry.last_used = self.stamp;
            }
            self.enforce_budget(id);
        }
        if landed_patch {
            self.patch_landings += 1;
            self.stamp += 1;
            if let Some(entry) = self.entries.get_mut(&id) {
                entry.last_used = self.stamp;
            }
        }
        status
    }

    /// Enforce the texture byte budget (item 4): release
    /// least-recently-shown textures — never the freshly landed one,
    /// never a texture this frame draws — until under budget. The
    /// released entries keep their SVG/tree, so re-showing them is a
    /// re-render, not a re-raster from scratch.
    fn enforce_budget(&mut self, just_landed: i64) {
        if self.tex_bytes <= self.effective_budget() {
            return;
        }
        let drawn = &self.drawn;
        let mut order: Vec<(u64, i64)> = self
            .entries
            .iter()
            .filter(|(id, e)| e.tex.is_some() && **id != just_landed && !drawn.contains(*id))
            .map(|(id, e)| (e.last_used, *id))
            .collect();
        order.sort_unstable();
        for (_, id) in order {
            if self.tex_bytes <= self.effective_budget() {
                break;
            }
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let Some(tex) = entry.tex.take() else {
                continue;
            };
            drop(tex);
            self.tex_bytes = self.tex_bytes.saturating_sub(entry.bytes);
            entry.bytes = 0;
        }
    }

    /// The landed quad for a shape — the drag feedback ghosts these
    /// (#96): a move preview is the texture translated, no re-raster.
    pub fn quad_for(&self, id: i64) -> Option<ShapeQuad> {
        let e = self.entries.get(&id)?;
        let tex = e.tex.as_ref()?;
        Some(ShapeQuad {
            id,
            tex: tex.id(),
            bbox: e.tex_bounds.or_else(|| self.bboxes.get(&id).copied())?,
        })
    }

    /// kittest (#93): the layer texture id for a shape, if landed.
    #[doc(hidden)]
    pub fn tex_id_for_test(&self, id: i64) -> Option<TextureId> {
        self.entries
            .get(&id)
            .and_then(|e| e.tex.as_ref().map(|t| t.id()))
    }

    /// kittest (#414): a landed layer texture's pixel dimensions —
    /// the device-density probe (a 2× scale factor must double them).
    #[doc(hidden)]
    pub fn tex_size_for_test(&self, id: i64) -> Option<[usize; 2]> {
        self.entries
            .get(&id)
            .and_then(|e| e.tex.as_ref().map(|t| t.resolution()))
    }

    /// kittest (#124 item 4): total RGBA bytes of the cached textures —
    /// the LRU budget's volume probe.
    #[doc(hidden)]
    pub fn tex_bytes_for_test(&self) -> u64 {
        self.texture_bytes()
    }

    /// Live RGBA bytes of the cached layer textures (#414/PR #415
    /// review) — the foreground's share of the JOINT texture budget,
    /// read by the background-underlay path before it sizes its own
    /// rasters.
    pub fn texture_bytes(&self) -> u64 {
        self.tex_bytes
    }

    /// Canvas texture bytes held outside this store (the background
    /// underlays), subtracted from the budget before both the
    /// request-density degradation and the landed eviction (PR #415
    /// review): the underlay path calls this with its retained
    /// handles' own sizes at the end of each build pass.
    pub fn reserve_budget(&mut self, bytes: u64) {
        self.reserved_bytes = bytes;
    }

    /// The budget this store may spend on ITS textures: the pinned
    /// budget minus the reserved external bytes (saturating — a
    /// pathological reservation never yields an invalid budget).
    fn effective_budget(&self) -> u64 {
        self.budget_bytes.saturating_sub(self.reserved_bytes)
    }

    /// kittest (PR #415 review): the bytes currently reserved for
    /// canvas textures outside this store (the underlay chain).
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn reserved_bytes_for_test(&self) -> u64 {
        self.reserved_bytes
    }

    /// kittest (#124 item 4): pin the texture byte budget for an
    /// eviction test (the production default is 768 MiB).
    #[doc(hidden)]
    pub fn set_texture_budget_for_test(&mut self, bytes: u64) {
        self.budget_bytes = bytes;
    }

    /// kittest (#93): how many layers have landed textures.
    #[doc(hidden)]
    pub fn landed_count_for_test(&self) -> usize {
        self.entries.values().filter(|e| e.tex.is_some()).count()
    }
    /// kittest (#593): how many shape-layer raster jobs are
    /// outstanding — posted, not yet landed. The crossing-window
    /// profile's quiet gate: stage counters advance only when a span
    /// ENDS, so a counter-quiet streak can begin while a slow worker
    /// is still mid-job; "settled" there also requires this to be
    /// zero.
    #[doc(hidden)]
    pub fn inflight_count_for_test(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.inflight.is_some())
            .count()
    }
    /// kittest (#219): damage-region patch jobs posted. Consumed by
    /// the in-module decision tests only.
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn patch_posts_for_test(&self) -> u64 {
        self.patch_posts
    }
    /// kittest (#222): RGBA bytes of landed layer textures the store
    /// currently holds — the neighbor-retention profile's memory
    /// datum. A retained adjacent-bucket raster per entry is this
    /// footprint again (roughly — the neighbor's own bucket sizes
    /// it), folded into the same LRU budget the entries already
    /// share.
    #[doc(hidden)]
    pub fn texture_bytes_for_test(&self) -> u64 {
        self.tex_bytes
    }
    /// kittest (#219): full re-render jobs posted.
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn full_posts_for_test(&self) -> u64 {
        self.full_posts
    }
    /// kittest (#219): patch completions landed (sync or drained).
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn patch_landings_for_test(&self) -> u64 {
        self.patch_landings
    }
    /// kittest (#22 review): the content version a shape's entry is
    /// keyed by — unchanged exactly when nothing invalidated it (the
    /// ppi bucket may still re-raster a valid entry, so texture ids
    /// are NOT a cache probe).
    #[doc(hidden)]
    pub fn version_for_test(&self, id: i64) -> u64 {
        self.versions.get(&id).copied().unwrap_or(self.base_version)
    }
    /// kittest (#236): whether a top's next render is forced to a full
    /// re-render (its damage cannot be pinned).
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn pending_full_for_test(&self, id: i64) -> bool {
        self.pending_full.contains(&id)
    }
    /// kittest (#236): a top's pending damage rect, if bounded.
    #[doc(hidden)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn pending_damage_for_test(&self, id: i64) -> Option<Rect> {
        self.pending_damage.get(&id).copied()
    }

    /// The frame pass: refresh stale bounds, post raster jobs for
    /// entries that are missing/stale/out-of-bucket (viewport-culled,
    /// capped by the pool), and return the z-ordered quads to
    /// composite. `viewport` is the visible page rect in inches
    /// (y-down); `group_edit` limits compositing to one top-level
    /// group (#78). `ppi` is the current zoom's pixels-per-inch.
    /// Returns (quads, one-shot status message).
    #[allow(clippy::too_many_arguments)]
    pub fn composite(
        &mut self,
        ctx: &Context,
        pool: &mut RasterPool,
        doc: &vsdx::Document,
        page: &vsdx::Page,
        ppi: f32,
        viewport: (f64, f64, f64, f64),
        group_edit: Option<i64>,
        hidden: &[i64],
        skip_text: Option<i64>,
    ) -> (Vec<ShapeQuad>, Option<String>) {
        // Text suppression toggle (#22): only the previously and newly
        // skipped shapes' rasters change — bump their content versions
        // (the Ink discipline) so both the retained SVG and the texture
        // re-render under the new setting. The rest of the store stays
        // cached (a change used to clear it all; #22 review).
        if self.text_skip != skip_text {
            for id in [self.text_skip, skip_text].into_iter().flatten() {
                self.next_version = self.next_version.max(self.base_version) + 1;
                self.versions.insert(id, self.next_version);
            }
            self.text_skip = skip_text;
        }
        self.set_page(page.id);
        // ---- pass 1 (#414/#286): filter, refresh bounds, cull/evict ----
        // The bounds refresh and the #286 content-extent fold live in
        // `refresh_content_bounds` (the frame also calls it BEFORE the
        // pre-composite pan clamp, so the clamp sees same-frame
        // bounds); this walk now only filters and culls against the
        // refreshed bboxes. The visible set is still COLLECTED before
        // any texture request posts, so the density decision below
        // sees the whole frame at once. (All eviction work precedes
        // all posting; the accounting sums are order-independent.)
        self.refresh_content_bounds(doc, page, group_edit, hidden);
        let hidden_member = |s: &vsdx::Shape| -> bool {
            s.sheet
                .cell("LayerMember")
                .and_then(|c| c.numeric())
                .is_some_and(|m| hidden.contains(&(m as i64)))
        };
        let mut vis: Vec<(i64, Rect)> = Vec::new();
        for shape in &page.shapes {
            if hidden_member(shape) {
                continue;
            }
            // Guides are canvas-overlay furniture (#113), never ink:
            // no raster layer for them.
            if shape.type_.as_deref() == Some("Guide") {
                continue;
            }
            if let Some(g) = group_edit {
                if shape.id != g {
                    continue;
                }
            }
            // Unresolvable geometry or ink entirely beyond the ±2in
            // viewBox window: `refresh_content_bounds` dropped its
            // bbox (and its retained placement) — nothing to cull.
            let Some(&bbox) = self.bboxes.get(&shape.id) else {
                continue;
            };
            // Culling: rasterize (and draw) only what the viewport can
            // show, plus a margin for smooth scrolling.
            let (vx, vy, vw, vh) = viewport;
            let m = 0.5; // inches of look-ahead
            let on_screen = bbox.0 < vx + vw + m
                && bbox.0 + bbox.2 > vx - m
                && bbox.1 < vy + vh + m
                && bbox.1 + bbox.3 > vy - m;
            if !on_screen {
                // #93's memory bound: culling stopped RASTERIZING
                // off-screen shapes, but landed textures were kept
                // forever — texture memory tracked everything ever
                // visible, not the screen. Release the texture well
                // past the draw margin; the retained svg/version make
                // the re-post cheap when the shape scrolls back. (A
                // job already in flight may still land once more; the
                // next frame releases it again.)
                let far = bbox.0 < vx + vw + EVICT_MARGIN
                    && bbox.0 + bbox.2 > vx - EVICT_MARGIN
                    && bbox.1 < vy + vh + EVICT_MARGIN
                    && bbox.1 + bbox.3 > vy - EVICT_MARGIN;
                if !far {
                    if let Some(e) = self.entries.get_mut(&shape.id) {
                        if e.tex.take().is_some() {
                            self.tex_bytes = self.tex_bytes.saturating_sub(e.bytes);
                            e.bytes = 0;
                        }
                    }
                }
                // #218 review: an entry that was created but never
                // posted (budget-deferred, then culled before its
                // post) has no texture, no failure and no landed
                // version — render_drained() would wait on it
                // forever and hold the #242 scrim open. Never-posted
                // work holds nothing; drop it. Failed/landed/in-flight
                // entries stay (their pixels or their landing matter).
                if let Some(e) = self.entries.get(&shape.id) {
                    if e.version == u64::MAX
                        && e.tex.is_none()
                        && e.inflight.is_none()
                        && e.failed.is_none()
                    {
                        self.entries.remove(&shape.id);
                    }
                }
                continue;
            }
            // #414: the visible set — input to the density decision.
            vis.push((shape.id, bbox));
        }
        // ---- #414: the effective raster density ----
        // The byte budget is the real memory guardrail now that the
        // device-derived texture ceiling (svgimg's `MAX_TEX`) admits
        // 4K/5K-width rasters: when the VISIBLE set's textures at the
        // requested density would bust it, the request density
        // degrades until the projection fits. Every layer still
        // rasterizes and its quad still covers its bounds — softer,
        // never missing or clipped (content is never lost). Bytes
        // scale with the SQUARE of density, so the squeeze is gentle;
        // typical pages never trip it and keep their ppi exactly.
        let ppi = degrade_to_budget(ppi, &vis, self.effective_budget());
        let bucket = (ppi * 4.0).round().max(4.0) as u32; // ±0.25 ppi
                                                          // Bucket-settle state (#124 item 6.2): how many consecutive
                                                          // frames this exact bucket has held. First fills and content
                                                          // edits never wait for it; only pure re-buckets do.
        if self.last_bucket != Some(bucket) {
            self.settle = 0;
        } else {
            self.settle = self.settle.saturating_add(1);
        }
        self.last_bucket = Some(bucket);
        let bucket_settled = self.settle >= SETTLE_FRAMES;
        let bucket_ppi = bucket as f32 / 4.0;
        // Budget enforcement runs after the loop (a method call would
        // conflict with the iteration's entry borrow); remember what
        // landed inline this frame so the LRU never evicts it.
        let mut just_landed: Option<i64> = None;
        self.drawn.clear();
        self.composited = true;
        self.deferred = false;
        let mut quads = Vec::new();
        let mut status = None;
        // ONE field context for the whole repaint (CodeRabbit agent
        // review): the shared `Sheet.N!` layer caches per context, so
        // a per-root context rebuilt the page tree for every
        // field-bearing shape.
        let fields = dc::fields::FieldsCtx::for_page(doc, page);
        // ---- pass 2: request, land, draw ----
        // The loop body is the single loop's second half verbatim;
        // every raster decision below (bucket, greeking, request
        // width) keys on the degraded ppi, so a density change rides
        // the same settle/re-render path a zoom step always has.
        for (shape_id, bbox) in vis {
            // The device density THIS layer's texture really gets
            // (#355): the raster clamps at the texture ceiling on BOTH
            // axes (svgimg's `render_tree` caps width and height), so
            // a layer whose LARGER side exceeds ceiling/ppi rasterizes
            // coarser than the zoom asks — a tall layer's vertical
            // density is ceiling/height, width alone never sees it
            // (PR #591 review: horizontal hairlines on a 1×100-in
            // layer stayed faint while the floor keyed on the unclamped
            // axis). Greeking and the stroke floor both key on the
            // effective density — the floor must match the device
            // pixels the texture really has, and the greeked text
            // tracks the size it really renders at. The CANONICAL form
            // is the quarter-bucket twin (`bucket_ppi_eff`):
            // serialization, damage patches, and the reuse profiles
            // all read the same number.
            let cap_ppi = (crate::svgimg::max_texture_dimension() as f32)
                / (bbox.2.max(bbox.3).max(1e-6) as f32);
            let bucket_ppi_eff = bucket_ppi.min(cap_ppi);
            let version = self
                .versions
                .get(&shape_id)
                .copied()
                .unwrap_or(self.base_version);
            // Pending damage state, read before the entry borrow: the
            // #219 patch decision needs it plus the entry's texture.
            // Mutable snapshots: the failed-render retry below
            // forces a full and must be able to refresh them (#218
            // review) — the patch decision reads these, not the maps.
            let mut pending_damage = self.pending_damage.get(&shape_id).copied();
            let mut damage_unbounded = self.pending_full.contains(&shape_id);
            let entry = self.entries.entry(shape_id).or_insert_with(|| Entry {
                version: u64::MAX, // never matches a real version
                bucket,
                tex: None,
                tex_bounds: None,
                svg: None,
                svg_version: u64::MAX,
                inflight: None,
                failed: None,
                tree: None,
                tree_version: u64::MAX,
                greek_sizes: None,
                greek_count: 0,
                stroke_floor: 0.0,
                min_stroke: f64::INFINITY,
                floored: false,
                bytes: 0,
                last_used: 0,
            });
            let current = entry.tex.is_some() && entry.version == version && entry.bucket == bucket;
            if !current
                && entry.inflight.as_ref().map(|i| (i.version, i.bucket)) != Some((version, bucket))
            {
                // Retry a failure only when the content moved on.
                if let Some((failed_at, _)) = &entry.failed {
                    if *failed_at == version {
                        continue;
                    }
                    entry.failed = None;
                    // The failed edit's region is not in this edit's
                    // damage — patching only the new rect would leave
                    // the failure's region stale until some later full
                    // render. Force the full render (#218 review) —
                    // AND refresh the decision inputs: the snapshots
                    // below predate this branch, so the patch planner
                    // would still see bounded damage and mark the
                    // texture current over the failed region.
                    self.pending_damage.remove(&shape_id);
                    self.pending_full.insert(shape_id);
                    pending_damage = None;
                    damage_unbounded = true;
                }
                // Settle gate (#124 item 6.2): while the zoom is still
                // moving, a shape whose texture already shows its
                // current content keeps that texture (scaled) and the
                // re-bucket waits for the bucket to hold for
                // SETTLE_FRAMES frames. First fills (no texture) and
                // content edits (version moved) post immediately.
                let rebucket_only = entry.tex.is_some() && entry.version == version;
                if rebucket_only && !bucket_settled {
                    // Keep the scaled texture this frame, but ask for
                    // another frame so the settle counter can advance
                    // without user input — otherwise the scaled
                    // (blurry) texture persists until some unrelated
                    // event repaints (#203 review).
                    ctx.request_repaint();
                } else if !pool.has_budget() {
                    // The cap defers the WORK, not just the post: skip
                    // before serializing so a big page's fill spreads
                    // over frames instead of bursting O(page) strings
                    // on frame one (#93).
                    self.deferred = true;
                    continue;
                } else {
                    // The texture's own density and raster grid: the
                    // patch must floor, greek, and map damage exactly
                    // like the pixels it lands among (#219/#355), so
                    // both derive from the entry's landed bucket through
                    // the same formulas the full render used — the grid
                    // is the model bounds widened by the floor bleed
                    // (`floor_padded_bounds`), which `plan_patch` checks
                    // against the texture's recorded anchor.
                    let ppi_patch = (entry.bucket as f32 / 4.0).min(cap_ppi);
                    let grid = floor_padded_bounds(bbox, ppi_patch);
                    // The damage covers the floored ink's FULL extent:
                    // below ~16 ppi the class floor outgrows the 0.08 in
                    // bleed pad the rect was harvested with, and a
                    // patch that stops short of the overhang leaves it
                    // behind as ghost ink (PR #591 review). The texture's
                    // own recorded floor — the widest stroke class its
                    // serialization raised to — is the widest overhang
                    // it can leave.
                    let floor = entry.stroke_floor;
                    let damage_widened = pending_damage.map(|d| {
                        (
                            d.0 - floor,
                            d.1 - floor,
                            d.2 + 2.0 * floor,
                            d.3 + 2.0 * floor,
                        )
                    });
                    let patch_plan = damage_widened
                        .filter(|_| !damage_unbounded)
                        // A superseded in-flight job is discarded on
                        // landing, and its damage left `pending_damage`
                        // when it was posted — patching only the new
                        // rect would lose that region (ghosts). Fall
                        // back to the full render, which covers
                        // everything and replaces the inflight mark
                        // (#185 review).
                        .filter(|_| entry.inflight.is_none())
                        .filter(|_| entry.tex.is_some() && entry.tex_bounds.is_some())
                        .and_then(|damage| plan_patch(entry, grid, damage));
                    if let Some(plan) = patch_plan {
                        // #219 damage-region patch: a localized content
                        // edit re-renders just the damaged rect of the
                        // EXISTING texture and composites it with
                        // set_partial. The patch greeks and floors at
                        // the TEXTURE's own (ceiling-capped, #355) ppi —
                        // the patch must match the pixels around it,
                        // not the current zoom's intent.
                        // #236: the serialization culls to the shapes
                        // whose ink can reach the patch rect — the
                        // serialize + usvg-parse cost drops from
                        // O(subtree) to O(culled set). The rect pads
                        // the damage by the max stroke half-width plus
                        // the floor bleed (a neighbor's floored ink
                        // reaches floor/2 past its ink box, #355
                        // review) plus 4 device px of anti-aliasing
                        // reach at the texture's own scale, so a shape
                        // whose ink only grazes the damage is kept;
                        // omitted shapes lie entirely outside and
                        // change no pixel the patch shows (the full
                        // render's own viewBox clips anything beyond
                        // the ink boxes).
                        let [tex_w, tex_h] =
                            entry.tex.as_ref().expect("checked above").resolution();
                        let ppi_tex =
                            (tex_w as f64 / grid.2.max(1e-9)).min(tex_h as f64 / grid.3.max(1e-9));
                        let bleed = 0.08 + floor + 4.0 / ppi_tex.max(1e-9);
                        let damage = damage_widened.expect("plan implies damage");
                        let cull_rect = (
                            damage.0 - bleed,
                            damage.1 - bleed,
                            damage.2 + 2.0 * bleed,
                            damage.3 + 2.0 * bleed,
                        );
                        let _s =
                            crate::perf::span(crate::perf::Stage::Svg(crate::perf::Kind::Page));
                        match dc::svg::render_shape_layer_opts_culled(
                            doc,
                            page,
                            shape_id,
                            hidden,
                            grid,
                            skip_text,
                            Some(ppi_patch),
                            cull_rect,
                            Some(&fields),
                        ) {
                            Ok((_, svg)) => {
                                let job = RasterJob::ParseRegion {
                                    svg,
                                    width: tex_w as u32,
                                    height: tex_h as u32,
                                    crop_x: plan.pos[0] as i32,
                                    crop_y: plan.pos[1] as i32,
                                    patch_w: plan.size[0] as u32,
                                    patch_h: plan.size[1] as u32,
                                };
                                self.pending_damage.remove(&shape_id);
                                self.patch_posts += 1;
                                match pool.post(
                                    RasterKey::Shape {
                                        page: page.id,
                                        id: shape_id,
                                        version,
                                        bucket: entry.bucket,
                                    },
                                    job,
                                ) {
                                    Posted::Sync(image, _) => {
                                        // Determinism seam: the patch is
                                        // ready this frame (the kittest
                                        // goldens depend on it).
                                        match image {
                                            Ok(image) => {
                                                if let Some(t) = entry.tex.as_mut() {
                                                    let _s = crate::perf::span(
                                                        crate::perf::Stage::Upload(
                                                            crate::perf::Kind::Page,
                                                        ),
                                                    );
                                                    t.set_partial(
                                                        plan.pos,
                                                        image,
                                                        TextureOptions::LINEAR,
                                                    );
                                                    entry.version = version;
                                                    // The patch rendered at the
                                                    // TEXTURE's own bucket
                                                    // (ppi_patch): claiming the
                                                    // current zoom bucket here
                                                    // would mark a stale-
                                                    // resolution texture
                                                    // `current` and cancel a
                                                    // deferred re-bucket. The
                                                    // queued path keeps the
                                                    // texture's bucket the same
                                                    // way (#185 review).
                                                    self.patch_landings += 1;
                                                }
                                            }
                                            Err(e) => {
                                                entry.failed = Some((version, format!("{e:#}")));
                                                status = Some(
                                                    crate::i18n::strs().msg_layer_composite_failed(
                                                        shape_id,
                                                        format!("{e:#}"),
                                                    ),
                                                );
                                            }
                                        }
                                    }
                                    Posted::Queued => {
                                        entry.inflight = Some(Inflight {
                                            version,
                                            bucket: entry.bucket,
                                            patch: Some(plan),
                                        });
                                    }
                                    // Cap deferral: retried next frame.
                                    Posted::Capped => {
                                        self.pending_damage.insert(
                                            shape_id,
                                            pending_damage.expect("plan implies damage"),
                                        );
                                        self.patch_posts -= 1;
                                    }
                                }
                            }
                            Err(e) => {
                                entry.failed = Some((version, format!("{e:#}")));
                                status = Some(
                                    crate::i18n::strs()
                                        .msg_layer_composite_failed(shape_id, format!("{e:#}")),
                                );
                            }
                        }
                    } else {
                        // A full re-render covers every pending damage.
                        self.pending_damage.remove(&shape_id);
                        self.pending_full.remove(&shape_id);
                        self.full_posts += 1;
                        // The raster grid: the model bounds, widened by
                        // the floor bleed when the class floor outgrows
                        // the 0.08 in pad the ink-bounds walk adds
                        // (#355 PR review) — below ~16 ppi a floored
                        // stroke's ink reaches past that pad, and the
                        // viewBox must cover it or the layer edge clips
                        // it. Above that density the pad already absorbs
                        // the floor and this is the model bounds
                        // verbatim, so sane zooms rasterize exactly as
                        // before.
                        let vb = floor_padded_bounds(bbox, bucket_ppi_eff);
                        // Tree reuse (#124 item 6.3): a bucket change with
                        // a live tree for THIS content version and an
                        // unchanged greek profile re-renders the tree — no
                        // re-serialize, no re-parse. Otherwise serialize
                        // (also when the new bucket would greek different
                        // text blocks, #124 item 2, or floor a stroke
                        // differently, #355).
                        let profile_ok = entry.greek_profile_matches(bucket_ppi_eff)
                            && entry.stroke_profile_matches(bucket_ppi_eff);
                        let use_tree =
                            entry.tree.is_some() && entry.tree_version == version && profile_ok;
                        if !use_tree
                            && (entry.svg.is_none() || entry.svg_version != version || !profile_ok)
                        {
                            let _s =
                                crate::perf::span(crate::perf::Stage::Svg(crate::perf::Kind::Page));
                            // The serialization density is the CANONICAL
                            // one — the effective BUCKET ppi, not the raw
                            // frame ppi — so a full render, a later damage
                            // patch at the same bucket, and the profile
                            // checks all derive the same floor and greek
                            // set from the same number (CodeRabbit on the
                            // #355 wave: a raw 90.52 ppi vs its 90.5
                            // bucket straddling a class boundary made
                            // patches floor a class wider than the texture
                            // they landed into).
                            match dc::svg::render_shape_layer_opts(
                                doc,
                                page,
                                shape_id,
                                hidden,
                                vb,
                                skip_text,
                                Some(bucket_ppi_eff),
                                Some(&fields),
                            ) {
                                Ok((sizes, svg)) => {
                                    entry.stroke_floor = dc::svg::stroke_floor_in(bucket_ppi_eff);
                                    entry.min_stroke = dc::svg::layer_render_min_stroke_in();
                                    entry.floored = dc::svg::layer_render_floored_a_stroke();
                                    entry.svg = Some(svg);
                                    entry.svg_version = version;
                                    entry.greek_count =
                                        dc::svg::greeked_count(&sizes, bucket_ppi_eff);
                                    entry.greek_sizes = if sizes.is_empty() {
                                        None
                                    } else {
                                        Some(sizes.into())
                                    };
                                    // The replaced serialization's retained
                                    // tree is stale — its bytes carry the
                                    // old floor/greek profile. Drop it so a
                                    // bucket settling in the new class
                                    // before the fresh parse completes
                                    // cannot re-render the old tree over
                                    // the correct parse (CodeRabbit on the
                                    // #355 wave; the parse re-establishes
                                    // it on landing).
                                    entry.tree = None;
                                }
                                Err(e) => {
                                    entry.failed = Some((version, format!("{e:#}")));
                                    status = Some(
                                        crate::i18n::strs()
                                            .msg_layer_composite_failed(shape_id, format!("{e:#}")),
                                    );
                                    continue;
                                }
                            }
                        }
                        // The raster width derives from the SAME
                        // effective density the serialization floored
                        // at (`ppi` clamped by the both-axis ceiling):
                        // an uncapped request keeps today's raw-ppi
                        // width bit for bit, while a capped layer —
                        // tall ones now included (PR #591 review) —
                        // rasterizes uniformly at the density its
                        // floor was computed for instead of letting
                        // `render_tree` clamp one axis and stretch.
                        let width = (vb.2 as f32 * ppi.min(cap_ppi))
                            .clamp(1.0, crate::svgimg::max_texture_dimension() as f32);
                        let job = if use_tree {
                            RasterJob::Render {
                                tree: entry.tree.clone().expect("use_tree implies a tree"),
                                width,
                            }
                        } else {
                            RasterJob::Parse {
                                svg: entry.svg.clone().unwrap_or_default(),
                                width,
                            }
                        };
                        match pool.post(
                            RasterKey::Shape {
                                page: page.id,
                                id: shape_id,
                                version,
                                bucket,
                            },
                            job,
                        ) {
                            Posted::Sync(image, tree) => {
                                // Determinism seam: the raster is ready this
                                // frame (the kittest goldens depend on it).
                                match image {
                                    Ok(image) => {
                                        let [iw, ih] = image.resolution();
                                        let new_bytes = (iw as u64) * (ih as u64) * 4;
                                        let tex = {
                                            let _s = crate::perf::span(crate::perf::Stage::Upload(
                                                crate::perf::Kind::Page,
                                            ));
                                            ctx.load_texture(
                                                format!("layer-{}-{}", page.id, shape_id),
                                                image,
                                                TextureOptions::LINEAR,
                                            )
                                        };
                                        if let Some(tree) = tree {
                                            entry.tree = Some(tree);
                                            entry.tree_version = version;
                                        }
                                        self.tex_bytes = self.tex_bytes + new_bytes - entry.bytes;
                                        entry.bytes = new_bytes;
                                        entry.tex = Some(tex);
                                        entry.tex_bounds = Some(vb);
                                        entry.version = version;
                                        entry.bucket = bucket;
                                        self.stamp += 1;
                                        entry.last_used = self.stamp;
                                        just_landed = Some(shape_id);
                                    }
                                    Err(e) => {
                                        entry.failed = Some((version, format!("{e:#}")));
                                        status =
                                            Some(crate::i18n::strs().msg_layer_composite_failed(
                                                shape_id,
                                                format!("{e:#}"),
                                            ));
                                    }
                                }
                            }
                            Posted::Queued => {
                                entry.inflight = Some(Inflight {
                                    version,
                                    bucket,
                                    patch: None,
                                });
                            }
                            // Cap deferral: retried next frame (the pool's
                            // deferred flag repainted).
                            Posted::Capped => {}
                        }
                    }
                }
            }
            // Draw whatever texture exists — a stale-bucket texture
            // keeps showing (scaled) until the new raster lands. The
            // quad places at the TEXTURE's rect: a #219 patch keeps
            // the old texture across a bounds-changing edit until the
            // next full render.
            if let Some(tex) = entry.tex.as_ref() {
                self.drawn.insert(shape_id);
                self.stamp += 1;
                entry.last_used = self.stamp;
                quads.push(ShapeQuad {
                    id: shape_id,
                    tex: tex.id(),
                    bbox: entry.tex_bounds.unwrap_or(bbox),
                });
            }
        }
        // #124 item 4: hold the cache to its byte budget once this
        // frame's landings and draws are accounted for.
        if let Some(id) = just_landed {
            self.enforce_budget(id);
        }
        (quads, status)
    }
}

/// The RGBA bytes the visible set's textures would occupy at raster
/// density `d` (#414) — mirroring `svgimg::render_tree`'s own
/// allocation math (ceil, 1-px minimums, the device texture ceiling
/// per side) so the projection matches what actually lands.
fn projected_bytes(vis: &[(i64, Rect)], d: f32) -> u64 {
    let max_tex = crate::svgimg::max_texture_dimension() as f64;
    vis.iter()
        .map(|&(_, b)| {
            let w = (b.2 * d as f64).clamp(1.0, max_tex).ceil() as u64;
            let h = (b.3 * d as f64).ceil().max(1.0).min(max_tex) as u64;
            w * h * 4
        })
        .sum()
}

/// The frame's EFFECTIVE raster density (#414): the requested `ppi`
/// (96 × zoom × device scale) unless the visible set's textures at
/// that density would bust `budget` — then the largest density whose
/// projection fits, snapped DOWN onto the 0.25-ppi bucket grid (a
/// boundary-straddling estimate must not oscillate re-buckets, the
/// same rule `View::apply_fit` floors with) and floored at 1 ppi (the
/// store's own bucket minimum — content always rasterizes, however
/// soft). Soft before clipped, never content loss: every layer still
/// gets its texture and its quad still covers its bounds. The
/// early return keeps the common case's ppi bit-identical, so pages
/// that fit the budget (all of them, at sane zooms) never see a byte
/// of difference. Shared with the background-underlay path (PR #415
/// review): its page rects enter as the "visible set" against
/// `TEXTURE_BUDGET_BYTES` minus the foreground's live bytes.
pub(crate) fn degrade_to_budget(ppi: f32, vis: &[(i64, Rect)], budget: u64) -> f32 {
    if projected_bytes(vis, ppi) <= budget {
        return ppi;
    }
    // Bytes are monotone in density: bisect the largest fitting one
    // (32 halvings bound f32 precision long before they matter).
    let mut lo = 0.0f32; // fits (the empty limit)
    let mut hi = ppi; // busts
    for _ in 0..32 {
        let mid = (lo + hi) * 0.5;
        if projected_bytes(vis, mid) <= budget {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    ((lo * 4.0).floor() / 4.0).max(1.0)
}

/// The layer's raster grid at one effective density: the model ink
/// bounds, widened past their fixed 0.08 in bleed pad when the class
/// floor outgrows it (#355 PR review — below ~16 ppi, from budget
/// degradation or an extreme zoom-out, a floored stroke's ink reaches
/// past the pad, so the viewBox anchoring the texture must grow with
/// it or the layer edge clips it). Above that density the pad already
/// covers the floor and this returns the bounds verbatim.
fn floor_padded_bounds(bbox: Rect, ppi_eff: f32) -> Rect {
    let pad = (dc::svg::stroke_floor_in(ppi_eff) - 0.08).max(0.0);
    (
        bbox.0 - pad,
        bbox.1 - pad,
        bbox.2 + 2.0 * pad,
        bbox.3 + 2.0 * pad,
    )
}

/// The #219 patch plan for a localized edit against an entry's
/// existing texture, or `None` when the edit must fall back to a full
/// layer re-render: the damage is unknown/unbounded, the model's ink
/// bounds no longer match the texture's grid (the quad would stretch
/// the patched content — a grown/shrunk layer needs a fresh texture),
/// the damage does not fit the texture, or it exceeds half the texture
/// area (DesignCraft's rule — beyond that the full re-render is the
/// cheaper path). The rect is snapped OUTWARD to whole texture pixels
/// so it always covers the damage. `grid` is the expected raster
/// anchor — the caller's `floor_padded_bounds` reconstruction of what
/// the texture rendered through — so a grid drift (bounds or floor
/// class moved since landing) falls back to the full render.
fn plan_patch(entry: &Entry, grid: Rect, damage: Rect) -> Option<PatchPlan> {
    let tex = entry.tex.as_ref()?;
    let tb = entry.tex_bounds?;
    // The model bounds must equal the texture's grid: the patch maps
    // model space onto the texture's pixels, which only holds when
    // both describe the same rect.
    const EPS: f64 = 1e-9;
    let same = (grid.0 - tb.0).abs() < EPS
        && (grid.1 - tb.1).abs() < EPS
        && (grid.2 - tb.2).abs() < EPS
        && (grid.3 - tb.3).abs() < EPS;
    if !same {
        return None;
    }
    let [tw, th] = tex.resolution();
    if tw == 0 || th == 0 {
        return None;
    }
    let sx = tw as f64 / tb.2.max(1e-9);
    let sy = th as f64 / tb.3.max(1e-9);
    let x0 = (((damage.0 - tb.0) * sx).floor() as i64).clamp(0, tw as i64);
    let y0 = (((damage.1 - tb.1) * sy).floor() as i64).clamp(0, th as i64);
    let x1 = (((damage.0 + damage.2 - tb.0) * sx).ceil() as i64).clamp(0, tw as i64);
    let y1 = (((damage.1 + damage.3 - tb.1) * sy).ceil() as i64).clamp(0, th as i64);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    if ((x1 - x0) * (y1 - y0)) as f64 > 0.5 * (tw as f64) * (th as f64) {
        return None;
    }
    Some(PatchPlan {
        pos: [x0 as usize, y0 as usize],
        size: [(x1 - x0) as usize, (y1 - y0) as usize],
    })
}

impl Entry {
    /// Whether a layer rendered at `bucket_ppi` would serialize the
    /// same greek profile the retained SVG/tree was built with (#124
    /// item 2): the same number of blocks greeks — and since
    /// greeked-ness is monotone in size, the same SET of blocks — so
    /// the retained bytes are still exactly what this bucket renders.
    fn greek_profile_matches(&self, bucket_ppi: f32) -> bool {
        match &self.greek_sizes {
            // No text sizes recorded (text-free layer, or never
            // serialized): nothing can change.
            None => true,
            Some(sizes) => dc::svg::greeked_count(sizes, bucket_ppi) == self.greek_count,
        }
    }

    /// Whether the retained SVG still paints this bucket's strokes
    /// (#355): the same canvas stroke floor — or, when the
    /// serialization raised nothing to its floor, a floor below every
    /// stroke at both buckets (a layer of thick strokes stays
    /// device-independent). A floored hairline otherwise stays one
    /// device pixel wide only at the zoom class it was serialized
    /// for, so a class crossing re-serializes; `floored` is the
    /// authoritative witness (the serialized widths alone cannot say
    /// — an arrowhead pen sits in its group's unit space).
    fn stroke_profile_matches(&self, bucket_ppi: f32) -> bool {
        let floor = dc::svg::stroke_floor_in(bucket_ppi);
        // The viewBox widens with the floor below ~16 ppi (the raster
        // grid's floor bleed, #355 PR review): even a thick-stroke
        // layer's bytes carry that widened viewBox, so a crossing that
        // moves the floor past the 0.08 in pad re-serializes however
        // thick the strokes are — a reused tree would otherwise render
        // its old viewBox onto the new grid.
        if ((self.stroke_floor - 0.08).max(0.0) - (floor - 0.08).max(0.0)).abs() >= 1e-12 {
            return false;
        }
        if self.floored {
            return (floor - self.stroke_floor).abs() < 1e-12;
        }
        // Nothing was raised: reuse while the new floor also stays
        // below every stroke (conservative — a scanned width can read
        // above its physical size in a scaled group).
        (floor - self.stroke_floor).abs() < 1e-12 || floor < self.min_stroke
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dc_core::Command as _;

    fn inflight(version: u64, bucket: u32) -> Inflight {
        Inflight {
            version,
            bucket,
            patch: None,
        }
    }

    fn image() -> egui::ColorImage {
        egui::ColorImage::new([2, 2], vec![egui::Color32::RED; 4])
    }

    fn image_px(w: usize, h: usize) -> egui::ColorImage {
        egui::ColorImage::new([w, h], vec![egui::Color32::RED; w * h])
    }

    /// #124 item 4: once a landing pushes the texture volume over the
    /// byte budget, the least-recently-shown layers release their GPU
    /// textures first (SVG/tree retained — a re-show is a re-render),
    /// and neither the just-landed texture nor one drawn this frame is
    /// ever the evicted one. Enforcement runs per landing, so the
    /// budget is pinned after warm-up to simulate a cache that grew
    /// past it.
    #[test]
    fn texture_budget_evicts_lru_first() {
        let ctx = egui::Context::default();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        // Warm three 64-byte textures (4×4 RGBA) under the default.
        for id in [1, 2, 3] {
            layers.entries.insert(id, entry_inflight(1, 384));
            layers.on_shape_done(&ctx, 0, id, 1, 384, Ok(image_px(4, 4)), None);
        }
        assert_eq!(layers.tex_bytes, 192);
        // Explicit stamps (landings already stamped 1..3): shape 2 is
        // the LRU one, shape 1 the most recently shown.
        layers.entries.get_mut(&2).unwrap().last_used = 1;
        layers.entries.get_mut(&3).unwrap().last_used = 2;
        layers.entries.get_mut(&1).unwrap().last_used = 3;
        // Pin the budget (two 64-byte textures fit; three do not) —
        // the next landing must trim shape 2 and shape 3, keeping the
        // recently shown shape 1 and the fresh landing.
        layers.set_texture_budget_for_test(140);
        layers.entries.insert(4, entry_inflight(1, 384));
        layers.on_shape_done(&ctx, 0, 4, 1, 384, Ok(image_px(4, 4)), None);
        assert!(
            layers.entries[&4].tex.is_some(),
            "the fresh texture survives"
        );
        assert!(
            layers.entries[&2].tex.is_none(),
            "the LRU texture is evicted first"
        );
        assert!(
            layers.entries[&3].tex.is_none(),
            "the next-LRU texture goes too"
        );
        assert!(
            layers.entries[&1].tex.is_some(),
            "the recently shown texture survives"
        );
        assert_eq!(layers.tex_bytes, 128, "accounting tracks the evictions");
        // Marking a texture as drawn this frame protects it: with the
        // same squeeze, shape 1 (drawn) stays and the new LRU goes.
        layers.drawn.insert(1);
        layers.entries.insert(5, entry_inflight(1, 384));
        layers.on_shape_done(&ctx, 0, 5, 1, 384, Ok(image_px(4, 4)), None);
        assert!(
            layers.entries[&1].tex.is_some(),
            "a drawn-this-frame texture is protected"
        );
        assert!(layers.entries[&4].tex.is_none(), "the new LRU goes instead");
        assert!(
            layers.entries[&5].tex.is_some(),
            "the fresh texture survives"
        );
    }

    /// #124 item 4: membership drops and page/doc clears keep the byte
    /// accounting exact — a stale tex_bytes would make the budget evict
    /// textures it does not actually hold.
    #[test]
    fn membership_and_clear_release_their_bytes() {
        let ctx = egui::Context::default();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        layers.entries.insert(7, entry_inflight(1, 384));
        layers.on_shape_done(&ctx, 0, 7, 1, 384, Ok(image_px(4, 4)), None);
        assert_eq!(layers.tex_bytes, 64);
        let mut touched = dc_core::TouchList::default();
        touched.shapes.push(dc_core::Touched {
            page: 0,
            shape: 7,
            touch: dc_core::Touch::Membership,
            sub: None,
        });
        layers.touch_damage(&vsdx::Document::default(), &touched, &[], 0);
        assert_eq!(layers.tex_bytes, 0, "a membership drop releases its bytes");

        // A landing followed by clear(): the whole store's volume
        // resets with its entries.
        layers.entries.insert(9, entry_inflight(2, 384));
        layers.on_shape_done(&ctx, 0, 9, 2, 384, Ok(image_px(4, 4)), None);
        assert_eq!(layers.tex_bytes, 64);
        layers.clear();
        assert_eq!(layers.tex_bytes, 0, "clear resets the volume");
    }

    /// #124 item 2: the greek profile decides tree reuse — a bucket
    /// whose ppi would greek the same blocks keeps the profile (the
    /// retained bytes are exact for it), while a bucket that crosses a
    /// block's threshold reports a mismatch so the layer re-serializes.
    #[test]
    fn greek_profile_matches_only_when_no_block_flips() {
        let mut e = entry_inflight(1, 384);
        // A layer with 0.02 in and 0.2 in text: at 384 ppi (4 px and
        // 76.8 px em) the small block greeks, the large one doesn't.
        e.greek_sizes = Some(vec![0.02, 0.2].into());
        e.greek_count = dc::svg::greeked_count(&[0.02, 0.2], 96.0);
        assert!(
            e.greek_profile_matches(96.0),
            "the serialized ppi matches itself"
        );
        assert!(
            e.greek_profile_matches(97.0),
            "no flip between 96 and 97 ppi"
        );
        // At 48 ppi the large block still renders (9.6 px em) and the
        // small one greeks: same profile.
        assert!(
            e.greek_profile_matches(48.0),
            "0.02 in still greeks at 48 ppi"
        );
        // At 190 ppi the small block clears 4 px (3.8 → 0.02×190=3.8
        // still greeks; 0.02×210=4.2 clears): crossing the boundary
        // flips the profile.
        assert!(
            !e.greek_profile_matches(210.0),
            "0.02 in clears 4 px at 210 ppi"
        );
    }

    /// #414: when the visible set's full-density textures would bust
    /// the byte budget, the REQUEST density degrades until the
    /// projection fits — every layer still rasterizes (softer, never
    /// missing: content is never lost) and the settled volume stays
    /// within the pinned budget. Under the default budget the same
    /// fill keeps full density bit-identically (the control half).
    #[test]
    fn budget_degrades_density_instead_of_dropping_layers() {
        let doc = plain_group_doc();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        // Control: the default budget never trips — the 192-ppi fill
        // lands at full density.
        fill_ppi(&doc, &mut layers, &ctx, 192.0);
        let [w_full, _] = layers.tex_size_for_test(1).expect("the group layer landed");
        // Pin a budget the 192-ppi projection busts (the two tops'
        // ink areas project to ~100 KB at 192 ppi): the density must
        // come down, not the layers.
        layers.set_texture_budget_for_test(64 * 1024);
        let posts = layers.full_posts_for_test();
        // The re-bucket rides the settle debounce like a zoom step —
        // pump frames until the degraded bucket has held long enough.
        for _ in 0..(SETTLE_FRAMES + 2) {
            fill_ppi(&doc, &mut layers, &ctx, 192.0);
        }
        assert_eq!(
            layers.full_posts_for_test(),
            posts + 2,
            "one re-render per visible layer at the degraded density"
        );
        assert_eq!(
            layers.landed_count_for_test(),
            2,
            "both layers still hold textures — the squeeze is soft, not a drop"
        );
        let [w_deg, _] = layers
            .tex_size_for_test(1)
            .expect("the group layer re-landed");
        assert!(
            w_deg < w_full,
            "the degraded texture is softer ({w_deg} vs {w_full} px)"
        );
        assert!(
            w_deg as f32 > w_full as f32 * 0.5,
            "the squeeze is gentle — bytes scale with density squared ({w_deg} vs {w_full})"
        );
        assert!(
            layers.tex_bytes_for_test() <= 64 * 1024 + 4096,
            "the settled volume is within the budget (+ ceil slack): {}",
            layers.tex_bytes_for_test()
        );
    }

    /// PR #415 review: bytes held outside the store (the background
    /// underlay chain) come off the budget before BOTH the density
    /// decision and the landed eviction — the two canvas texture
    /// paths share ONE budget and can never spend it independently.
    #[test]
    fn reserved_bytes_tighten_the_degradation() {
        let doc = plain_group_doc();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill_ppi(&doc, &mut layers, &ctx, 192.0);
        let [w_full, _] = layers.tex_size_for_test(1).expect("the group layer landed");
        // Reserve all but 32 KiB for the underlay path: the visible
        // set (~100 KB at 192 ppi) must degrade to fit what is LEFT.
        layers.reserve_budget(TEXTURE_BUDGET_BYTES - 32 * 1024);
        for _ in 0..(SETTLE_FRAMES + 2) {
            fill_ppi(&doc, &mut layers, &ctx, 192.0);
        }
        assert_eq!(
            layers.landed_count_for_test(),
            2,
            "the squeeze stays soft — no layer is dropped"
        );
        let [w_deg, _] = layers
            .tex_size_for_test(1)
            .expect("the group layer re-landed");
        assert!(
            w_deg < w_full,
            "the reservation degrades the density ({w_deg} vs {w_full})"
        );
        assert!(
            layers.tex_bytes_for_test() <= 32 * 1024 + 4096,
            "the settled volume respects the reserved share (+ ceil slack): {}",
            layers.tex_bytes_for_test()
        );
    }

    /// #414: a device-scale flip is just another bucket change — the
    /// settle debounce (not the pool) absorbs repeated flips, so a
    /// window hopping between mixed-DPI monitors never thrashes the
    /// raster pool: while the bucket alternates every frame not one
    /// re-bucket posts, and a density that finally holds posts each
    /// visible layer exactly once — at the doubled width.
    #[test]
    fn ppi_flaps_wait_for_the_bucket_to_settle() {
        let doc = plain_group_doc();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill(&doc, &mut layers, &ctx); // 96 ppi
        let [w_lo, _] = layers.tex_size_for_test(1).expect("the group layer landed");
        let posts = layers.full_posts_for_test();
        // Alternate densities every frame — the bucket never holds, so
        // the debounce never releases a post.
        for i in 0..10 {
            fill_ppi(
                &doc,
                &mut layers,
                &ctx,
                if i % 2 == 0 { 192.0 } else { 96.0 },
            );
        }
        assert_eq!(
            layers.full_posts_for_test(),
            posts,
            "a flapping bucket must not re-raster anything"
        );
        // Hold the doubled density: after the debounce each visible
        // layer re-renders exactly once, at double width.
        for _ in 0..(SETTLE_FRAMES + 2) {
            fill_ppi(&doc, &mut layers, &ctx, 192.0);
        }
        assert_eq!(
            layers.full_posts_for_test(),
            posts + 2,
            "one re-render per visible layer after the settle"
        );
        let [w_hi, _] = layers
            .tex_size_for_test(1)
            .expect("the group layer re-landed");
        assert!(
            w_hi as f32 > w_lo as f32 * 1.9,
            "the settled re-render is at the doubled density ({w_hi} vs {w_lo})"
        );
    }

    fn entry_inflight(version: u64, bucket: u32) -> Entry {
        Entry {
            version: u64::MAX,
            bucket,
            tex: None,
            tex_bounds: None,
            svg: None,
            svg_version: u64::MAX,
            inflight: Some(Inflight {
                version,
                bucket,
                patch: None,
            }),
            failed: None,
            tree: None,
            tree_version: u64::MAX,
            greek_sizes: None,
            greek_count: 0,
            stroke_floor: 0.0,
            min_stroke: f64::INFINITY,
            floored: false,
            bytes: 0,
            last_used: 0,
        }
    }

    /// A completion for a job that was superseded while in flight (an
    /// edit bumped the version and composite posted a newer job) is
    /// discarded without consuming the live job's inflight mark —
    /// otherwise the stale image would be cached as current and the
    /// live job's own landing would find no mark and vanish.
    #[test]
    fn superseded_shape_completion_does_not_consume_the_inflight_mark() {
        let mut layers = ShapeLayers::default();
        layers.set_page(0); // the page guard requires a current page
        layers.entries.insert(7, entry_inflight(2, 384));
        let ctx = egui::Context::default();
        // The stale v1 completion lands first (two workers, out of
        // order): discarded, inflight untouched.
        assert!(layers
            .on_shape_done(&ctx, 0, 7, 1, 384, Ok(image()), None)
            .is_none());
        let e = &layers.entries[&7];
        assert_eq!(
            e.inflight,
            Some(inflight(2, 384)),
            "superseded landing must not take the mark"
        );
        assert!(e.tex.is_none(), "superseded image must not be cached");
        // The live v2 job lands: stored, mark cleared.
        assert!(layers
            .on_shape_done(&ctx, 0, 7, 2, 384, Ok(image()), None)
            .is_none());
        let e = &layers.entries[&7];
        assert_eq!(e.inflight, None);
        assert!(e.tex.is_some());
        assert_eq!(e.version, 2);
        assert_eq!(e.bucket, 384);
    }

    /// Completions that outlive their entry — a page switch (ids
    /// collide across pages) or a document reload (same page id) —
    /// must never land in the re-created entry, whose default version
    /// equals the post-clear base while the stale job carries a
    /// pre-clear identity. Pre-fix both sides defaulted to version 0
    /// and were indistinguishable.
    #[test]
    fn stale_completions_across_clear_and_page_switch_are_rejected() {
        let ctx = egui::Context::default();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let old_base = layers.base_version;
        layers.entries.insert(7, entry_inflight(old_base, 384));

        // Page switch: the store clears and the base advances; the new
        // page's colliding shape-7 entry gets the NEW base as its
        // default identity.
        layers.set_page(1);
        let new_base = layers.base_version;
        assert!(new_base > old_base, "clear must advance the version base");
        layers.entries.insert(7, entry_inflight(new_base, 384));
        // The old page's completion is rejected by the page guard.
        layers.on_shape_done(&ctx, 0, 7, old_base, 384, Ok(image()), None);
        assert_eq!(
            layers.entries[&7].inflight,
            Some(inflight(new_base, 384)),
            "a foreign-page completion must not consume the mark"
        );
        assert!(layers.entries[&7].tex.is_none());

        // Same-page reload (App::load clears in place): the page guard
        // passes, so the version identity must reject the stale job.
        layers.clear();
        let re_base = layers.base_version;
        assert!(re_base > new_base);
        layers.entries.insert(7, entry_inflight(re_base, 384));
        layers.on_shape_done(&ctx, 1, 7, new_base, 384, Ok(image()), None);
        assert_eq!(
            layers.entries[&7].inflight,
            Some(inflight(re_base, 384)),
            "a pre-clear completion must not consume the mark"
        );
        assert!(layers.entries[&7].tex.is_none());
        // The live identity still lands.
        layers.on_shape_done(&ctx, 1, 7, re_base, 384, Ok(image()), None);
        assert!(layers.entries[&7].tex.is_some());
        assert_eq!(layers.entries[&7].version, re_base);
    }

    // ---- #355: the canvas stroke floor's reuse profile ----

    /// A plain-group entry with an explicit reuse profile, the state
    /// a real serialization leaves behind.
    fn entry_profile(stroke_floor: f64, min_stroke: f64, floored: bool) -> Entry {
        Entry {
            stroke_floor,
            min_stroke,
            floored,
            ..entry_inflight(1, 384)
        }
    }

    /// #355: a bucket change reuses the retained bytes only while no
    /// stroke would floor differently at the new ppi — the same floor
    /// class always, and across classes only when the serialization
    /// raised nothing AND the new floor stays below every stroke (a
    /// layer of thick strokes is device-independent).
    #[test]
    fn stroke_profile_reuses_bytes_only_when_no_stroke_floors_differently() {
        // A thin-stroke layer (the Visio default weight, floored to
        // the class-13 floor) serialized at 96 ppi.
        let f96 = dc::svg::stroke_floor_in(96.0);
        let thin = entry_profile(f96, f96, true);
        assert!(thin.stroke_profile_matches(115.2), "same class reuses");
        assert!(
            !thin.stroke_profile_matches(181.0),
            "a class crossing with a floored stroke re-serializes"
        );
        assert!(
            !thin.stroke_profile_matches(64.0),
            "zooming out across a class re-serializes too"
        );
        // A hatch-bearing layer is device-dependent in every class it
        // crosses (the hatch pen is exactly the floor).
        let hatch = entry_profile(f96, f96, true);
        assert!(hatch.stroke_profile_matches(120.0));
        assert!(!hatch.stroke_profile_matches(200.0));
        // A thick-stroke layer (0.05 in, nothing raised): above every
        // floor both sides of the crossing — bytes identical, reuse.
        let thick = entry_profile(f96, 0.05, false);
        assert!(thick.stroke_profile_matches(115.2));
        assert!(
            thick.stroke_profile_matches(181.0),
            "no sub-floor stroke: the class crossing changes no byte"
        );
        // Only far enough below every stroke does a coarse floor
        // still leave the bytes alone (64 ppi floors at 0.0156 < 0.05;
        // 32 ppi's 0.03125 is still under it). Below 2^4.5 ppi the
        // floor rises past the stroke and the crossing re-serializes.
        assert!(thick.stroke_profile_matches(64.0));
        assert!(thick.stroke_profile_matches(32.0));
        assert!(
            !thick.stroke_profile_matches(20.0),
            "a floor above the stroke re-serializes (20 ppi floors 0.0625)"
        );
    }

    /// #355 end-to-end through `composite`: a layer's SVG carries the
    /// one-device-pixel floor of the ppi it serialized at — thin
    /// strokes raised, and the bytes re-serialized only when a
    /// half-octave crossing actually changes them.
    #[test]
    fn canvas_layers_floor_hairlines_to_a_pixel() {
        // One rectangle with real Geometry rows, default LineWeight
        // (0.0104 in — below every canvas floor above 92 ppi).
        let mut s = vsdx::model::Shape {
            id: 1,
            type_: Some("Shape".into()),
            ..vsdx::model::Shape::default()
        };
        s.sheet.set_cell("PinX", vsdx::model::Cell::value("4"));
        s.sheet.set_cell("PinY", vsdx::model::Cell::value("5"));
        s.sheet.set_cell("Width", vsdx::model::Cell::value("1"));
        s.sheet.set_cell("Height", vsdx::model::Cell::value("0.6"));
        s.sheet.set_cell("LocPinX", vsdx::model::Cell::value("0.5"));
        s.sheet.set_cell("LocPinY", vsdx::model::Cell::value("0.3"));
        let row = |t: &str, x: f64, y: f64| vsdx::model::Row {
            t: Some(t.into()),
            ix: 0,
            cells: vec![
                ("X".into(), vsdx::model::Cell::value(format!("{x}"))),
                ("Y".into(), vsdx::model::Cell::value(format!("{y}"))),
            ],
            ..vsdx::model::Row::default()
        };
        let geo = vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![
                row("MoveTo", 0.0, 0.0),
                row("LineTo", 1.0, 0.0),
                row("LineTo", 1.0, 0.6),
                row("LineTo", 0.0, 0.6),
                row("LineTo", 0.0, 0.0),
            ],
            ..vsdx::model::Section::default()
        };
        s.sheet.children.push(vsdx::model::SheetChild::Section(geo));
        let doc = vsdx::Document {
            pages: vec![vsdx::model::Page {
                id: 0,
                name: "P".into(),
                shapes: vec![s],
                ..vsdx::model::Page::default()
            }],
            ..vsdx::Document::default()
        };
        let ctx = egui::Context::default();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let settle = |layers: &mut ShapeLayers, ppi: f32| {
            for _ in 0..(SETTLE_FRAMES + 2) {
                fill_ppi(&doc, layers, &ctx, ppi);
            }
        };
        // 96 ppi: the members' default 0.0104-in weight is below the
        // 0.01105-in class-13 floor, so the serialized SVG carries
        // the floored width and the entry records the profile.
        settle(&mut layers, 96.0);
        let entry = &layers.entries[&1];
        let svg96 = entry.svg.clone().expect("serialized");
        assert!(
            (entry.stroke_floor - dc::svg::stroke_floor_in(96.0)).abs() < 1e-12,
            "the floor is recorded"
        );
        assert!(
            entry.floored,
            "the device-dependence flag witnesses the raised stroke"
        );
        assert!(
            (entry.min_stroke - dc::svg::stroke_floor_in(96.0)).abs() < 1e-5,
            "the thin stroke was floored: {}",
            entry.min_stroke
        );
        assert!(svg96.contains(&format!(
            r#"stroke-width="{:.5}""#,
            dc::svg::stroke_floor_in(96.0)
        )));
        // Same half-octave (115.2 ppi, a new bucket): the retained
        // SVG is reused verbatim.
        settle(&mut layers, 115.2);
        assert_eq!(
            layers.entries[&1].svg.as_deref(),
            Some(svg96.as_str()),
            "a same-class bucket change reuses the floored bytes"
        );
        // A class crossing (181.0 ppi, class 14): the floor drops
        // below the authored weight, so the crossing re-serializes
        // and the hairline returns to its authored width — zooming
        // in un-floors it exactly as zooming out floored it.
        settle(&mut layers, 181.0);
        let svg181 = layers.entries[&1].svg.clone().expect("re-serialized");
        assert_ne!(svg96, svg181, "the crossing re-floors the hairline");
        assert!(
            svg181.contains(r#"stroke-width="0.01042""#),
            "the authored width is back (floor 0.0078 is below it): {svg181}"
        );
        assert!((layers.entries[&1].stroke_floor - dc::svg::stroke_floor_in(181.0)).abs() < 1e-12);
        assert!(
            (layers.entries[&1].min_stroke - 1.0 / 96.0).abs() < 1e-5,
            "the stroke is no longer floored: {}",
            layers.entries[&1].min_stroke
        );
        assert!(
            !layers.entries[&1].floored,
            "nothing raised at the thinner class — the layer is device-independent again"
        );
        // Below ~16 ppi the raster grid itself widens with the floor
        // (the floor outgrows the 0.08 in bleed pad), so even a
        // thick-stroke layer's bytes — the widened viewBox — change
        // across a class boundary there: reuse stops (PR #591 review).
        let f4 = dc::svg::stroke_floor_in(4.0); // class 4 → 0.25 in
        let thick_low = entry_profile(f4, 0.5, false);
        assert!(
            thick_low.stroke_profile_matches(5.0),
            "5 ppi is the same class 4 — reuse"
        );
        assert!(
            !thick_low.stroke_profile_matches(3.0),
            "3 ppi is class 3 (floor 0.354): the widened viewBox re-serializes"
        );
        // Above the bleed threshold the widening is zero and the old
        // thick-stroke freedom (asserted above at 181 ppi) survives
        // verbatim.
    }

    /// #355 (PR #591 review): the texture ceiling caps BOTH raster
    /// axes, so the effective density a layer floors at derives from
    /// its LARGER side — a tall layer's vertical density is
    /// ceiling/height, which a width-only cap never saw (horizontal
    /// hairlines on tall layers stayed faint, and the hatch density
    /// keyed on the wrong axis).
    #[test]
    fn tall_layers_floor_at_the_both_axis_texture_cap() {
        // A 1×20-in hairline rectangle (0.001-in weight, floored in
        // every class) on a 24-in page: at 512 ppi the height axis
        // saturates every device's texture ceiling (2048–8192 px →
        // 102.4–409.6 ppi), while the width axis alone would keep all
        // 512.
        let mut s = vsdx::model::Shape {
            id: 1,
            type_: Some("Shape".into()),
            ..vsdx::model::Shape::default()
        };
        s.sheet.set_cell("PinX", vsdx::model::Cell::value("4"));
        s.sheet.set_cell("PinY", vsdx::model::Cell::value("12"));
        s.sheet.set_cell("Width", vsdx::model::Cell::value("1"));
        s.sheet.set_cell("Height", vsdx::model::Cell::value("20"));
        s.sheet.set_cell("LocPinX", vsdx::model::Cell::value("0.5"));
        s.sheet.set_cell("LocPinY", vsdx::model::Cell::value("10"));
        s.sheet
            .set_cell("LineWeight", vsdx::model::Cell::value("0.001"));
        let row = |t: &str, x: f64, y: f64| vsdx::model::Row {
            t: Some(t.into()),
            ix: 0,
            cells: vec![
                ("X".into(), vsdx::model::Cell::value(format!("{x}"))),
                ("Y".into(), vsdx::model::Cell::value(format!("{y}"))),
            ],
            ..vsdx::model::Row::default()
        };
        s.sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "Geometry".into(),
                ix: 0,
                rows: vec![
                    row("MoveTo", 0.0, 0.0),
                    row("LineTo", 1.0, 0.0),
                    row("LineTo", 1.0, 20.0),
                    row("LineTo", 0.0, 20.0),
                    row("LineTo", 0.0, 0.0),
                ],
                ..vsdx::model::Section::default()
            }));
        let mut sheet = vsdx::model::Sheet::default();
        sheet.set_cell("PageWidth", vsdx::model::Cell::value("8.5"));
        sheet.set_cell("PageHeight", vsdx::model::Cell::value("24"));
        let doc = vsdx::Document {
            pages: vec![vsdx::model::Page {
                id: 0,
                name: "P".into(),
                children: vec![vsdx::model::IndexChild::Sheet {
                    tag: "PageSheet".into(),
                    sheet,
                }],
                shapes: vec![s],
                ..vsdx::model::Page::default()
            }],
            ..vsdx::Document::default()
        };
        let ctx = egui::Context::default();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        for _ in 0..(SETTLE_FRAMES + 2) {
            fill_ppi(&doc, &mut layers, &ctx, 512.0);
        }
        // The effective density comes from the layer's own ink bounds
        // (the store's numbers, not a re-derived twin) clamped by the
        // both-axis ceiling.
        let b = dc::svg::shape_ink_bounds(&doc, &doc.pages[0], 1).unwrap();
        let max_tex = crate::svgimg::max_texture_dimension() as f32;
        let eff = 512.0f32.min(max_tex / b.2.max(b.3) as f32);
        let expected = dc::svg::stroke_floor_in(eff);
        assert_ne!(
            expected,
            dc::svg::stroke_floor_in(512.0),
            "the fixture must actually engage the cap on every device"
        );
        let entry = &layers.entries[&1];
        assert!(
            (entry.stroke_floor - expected).abs() < 1e-12,
            "the floor keys on the both-axis cap: {} vs {expected}",
            entry.stroke_floor
        );
        assert!(
            entry
                .svg
                .as_deref()
                .is_some_and(|svg| { svg.contains(&format!(r#"stroke-width="{:.5}""#, expected)) }),
            "the serialized hairline carries the capped floor"
        );
        // The texture really rasterizes uniformly at that density:
        // both axes within a hair of `eff` (the rounded svg
        // width/height attrs can shave fractions of a percent), and
        // neither side over the ceiling.
        let [tw, th] = entry.tex.as_ref().expect("landed").resolution();
        assert!(tw <= max_tex as usize && th <= max_tex as usize);
        let grid = entry.tex_bounds.expect("grid");
        let (dx, dy) = (tw as f64 / grid.2, th as f64 / grid.3);
        assert!(
            (dx - dy).abs() / dx.max(dy) < 0.01,
            "the capped raster stays uniform: {dx} vs {dy} px/in"
        );
    }

    /// #355 (PR #591 review): below ~16 ppi the class floor outgrows
    /// the 0.08 in bleed pad, so the raster grid (the viewBox
    /// anchoring the texture) widens with the floor — and the #219
    /// patch planner reconstructs that SAME widened grid, keeping a
    /// localized edit on the patch path instead of silently falling
    /// back to full re-renders.
    #[test]
    fn low_density_grids_widen_with_the_floor_and_patches_still_plan() {
        // plain_group_doc's members are too small for this: at 4 ppi
        // the widened damage would exceed half the tiny texture and
        // the planner's own rule picks the full render. A 4×3-in group
        // with 1.5×1-in members keeps the member's widened region
        // under half the (still small) 6-ppi texture.
        let member = |id: i64, px: f64| {
            let mut m = vsdx::model::Shape {
                id,
                type_: Some("Shape".into()),
                ..vsdx::model::Shape::default()
            };
            m.sheet
                .set_cell("PinX", vsdx::model::Cell::value(format!("{px}")));
            m.sheet.set_cell("PinY", vsdx::model::Cell::value("1.5"));
            m.sheet.set_cell("Width", vsdx::model::Cell::value("1.5"));
            m.sheet.set_cell("Height", vsdx::model::Cell::value("1"));
            m.sheet
                .set_cell("LocPinX", vsdx::model::Cell::value("0.75"));
            m.sheet.set_cell("LocPinY", vsdx::model::Cell::value("0.5"));
            m
        };
        let mut group = vsdx::model::Shape {
            id: 1,
            type_: Some("Group".into()),
            ..vsdx::model::Shape::default()
        };
        group.sheet.set_cell("PinX", vsdx::model::Cell::value("3"));
        group.sheet.set_cell("PinY", vsdx::model::Cell::value("5"));
        group.sheet.set_cell("Width", vsdx::model::Cell::value("4"));
        group
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("3"));
        group
            .sheet
            .set_cell("LocPinX", vsdx::model::Cell::value("2"));
        group
            .sheet
            .set_cell("LocPinY", vsdx::model::Cell::value("1.5"));
        group.sub_shapes = vec![member(2, 0.75), member(3, 2.75)];
        let doc = vsdx::Document {
            pages: vec![vsdx::model::Page {
                id: 0,
                name: "P".into(),
                shapes: vec![group],
                ..vsdx::model::Page::default()
            }],
            ..vsdx::Document::default()
        };
        let mut ed = dc_core::Editor::new(doc);
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill_ppi(&ed.doc, &mut layers, &ctx, 6.0);
        let bbox = layers.bboxes[&1];
        let pad = (dc::svg::stroke_floor_in(6.0) - 0.08).max(0.0);
        assert!(pad > 0.0, "6 ppi (class 5) floors past the bleed pad");
        let tb = layers.entries[&1].tex_bounds.unwrap();
        assert!(
            (tb.0 - (bbox.0 - pad)).abs() < 1e-9
                && (tb.1 - (bbox.1 - pad)).abs() < 1e-9
                && (tb.2 - (bbox.2 + 2.0 * pad)).abs() < 1e-9
                && (tb.3 - (bbox.3 + 2.0 * pad)).abs() < 1e-9,
            "the landed grid is the floor-widened bounds: {tb:?} vs {bbox:?} + {pad}"
        );
        // The quad draws the widened grid, covering floored ink at
        // the layer edge.
        let (quads, _) = {
            let mut pool = RasterPool::new(0);
            layers.composite(
                &ctx,
                &mut pool,
                &ed.doc,
                &ed.doc.pages[0],
                6.0,
                (0.0, 0.0, 8.5, 11.0),
                None,
                &[],
                None,
            )
        };
        assert!(
            quads
                .iter()
                .any(|q| q.id == 1 && (q.bbox.0 - tb.0).abs() < 1e-9),
            "the layer's quad covers the widened grid"
        );
        // A localized member edit patches against the widened grid —
        // the planner's reconstruction matches what landed.
        apply_setcell(&mut ed, &mut layers, 0, 3, "PinX", "2.4");
        fill_ppi(&ed.doc, &mut layers, &ctx, 6.0);
        assert_eq!(
            layers.patch_posts_for_test(),
            1,
            "the widened grid keeps localized edits on the patch path"
        );
    }

    /// #355 (PR #591 review): the raster grid's floor bleed is zero
    /// until the class floor outgrows the ink-bounds pad, then grows
    /// with it — the boundary sits between class 8 (16 ppi, floor
    /// 0.0625) and class 7 (11.31 ppi, floor 0.0884).
    #[test]
    fn floor_padded_bounds_grow_only_past_the_bleed_pad() {
        let b = (1.0, 2.0, 3.0, 4.0);
        assert_eq!(
            floor_padded_bounds(b, 96.0),
            b,
            "sane densities keep the model bounds verbatim"
        );
        assert_eq!(
            floor_padded_bounds(b, 16.0),
            b,
            "class 8 (floor 0.0625) still fits the 0.08 pad"
        );
        let pad = dc::svg::stroke_floor_in(11.5) - 0.08; // class 7 → 0.0884
        let w = floor_padded_bounds(b, 11.5);
        assert!((w.0 - (b.0 - pad)).abs() < 1e-12 && (w.3 - (b.3 + 2.0 * pad)).abs() < 1e-12);
    }

    // ---- #219: sub-shape damage-region patching ----

    /// A plain group (no masters, no guards): root 1 with two member
    /// rects 2 and 3, plus a separate top-level rect 4. The nested-move
    /// and damage-union tests edit member 3 while member 2 pins the
    /// group's extent so the top-level bounds never move.
    fn plain_group_doc() -> vsdx::Document {
        let member = |id: i64, px: f64, py: f64| {
            let mut m = vsdx::model::Shape {
                id,
                type_: Some("Shape".into()),
                ..vsdx::model::Shape::default()
            };
            m.sheet
                .set_cell("PinX", vsdx::model::Cell::value(format!("{px}")));
            m.sheet
                .set_cell("PinY", vsdx::model::Cell::value(format!("{py}")));
            m.sheet.set_cell("Width", vsdx::model::Cell::value("0.3"));
            m.sheet.set_cell("Height", vsdx::model::Cell::value("0.2"));
            m.sheet
                .set_cell("LocPinX", vsdx::model::Cell::value("0.15"));
            m.sheet.set_cell("LocPinY", vsdx::model::Cell::value("0.1"));
            m
        };
        let mut group = vsdx::model::Shape {
            id: 1,
            type_: Some("Group".into()),
            ..vsdx::model::Shape::default()
        };
        group.sheet.set_cell("PinX", vsdx::model::Cell::value("2"));
        group.sheet.set_cell("PinY", vsdx::model::Cell::value("5"));
        group.sheet.set_cell("Width", vsdx::model::Cell::value("1"));
        group
            .sheet
            .set_cell("Height", vsdx::model::Cell::value("0.6"));
        group
            .sheet
            .set_cell("LocPinX", vsdx::model::Cell::value("0.5"));
        group
            .sheet
            .set_cell("LocPinY", vsdx::model::Cell::value("0.3"));
        group.sub_shapes = vec![member(2, 0.15, 0.3), member(3, 0.85, 0.3)];
        let mut top = member(4, 6.0, 5.0);
        top.type_ = Some("Shape".into());
        vsdx::Document {
            pages: vec![vsdx::model::Page {
                id: 0,
                name: "P".into(),
                shapes: vec![group, top],
                ..vsdx::model::Page::default()
            }],
            ..vsdx::Document::default()
        }
    }

    /// Fill the layers of `doc` at 96 ppi through one sync composite.
    /// One context per test: texture ids are per-context, so a fresh
    /// context per frame would make `tex_id_for_test` comparisons
    /// meaningless.
    fn fill(doc: &vsdx::Document, layers: &mut ShapeLayers, ctx: &egui::Context) {
        fill_ppi(doc, layers, ctx, 96.0);
    }

    /// `fill` at an explicit raster ppi (#414 — a device scale factor
    /// arrives here exactly as a zoom does).
    fn fill_ppi(doc: &vsdx::Document, layers: &mut ShapeLayers, ctx: &egui::Context, ppi: f32) {
        let mut pool = RasterPool::new(0);
        let page = &doc.pages[0];
        let (quads, status) = layers.composite(
            ctx,
            &mut pool,
            doc,
            page,
            ppi,
            (0.0, 0.0, 8.5, 11.0),
            None,
            &[],
            None,
        );
        assert!(status.is_none());
        assert!(!quads.is_empty(), "the fixture must produce layers");
    }

    /// Harvest + apply + route one SetCell on a (possibly nested)
    /// shape, the exact sequence `App::apply` runs.
    fn apply_setcell(
        ed: &mut dc_core::Editor,
        layers: &mut ShapeLayers,
        page: i64,
        shape: i64,
        cell: &str,
        v: &str,
    ) {
        let cmd = dc_core::SetCell::new(
            dc_core::Scope::Shape { page, shape },
            cell,
            vsdx::model::Cell::value(v),
        );
        let pre_touched = cmd.touched(&ed.doc);
        let pre = layers.harvest_pre_damage(&ed.doc, &pre_touched);
        let (_, touched) = ed.apply(cmd).unwrap();
        layers.touch_damage(&ed.doc, &touched, &pre, page);
    }

    /// Point a top-level shape at a new pin directly in the model (the
    /// no-Editor twin of `apply_setcell`'s PinX/PinY edit).
    fn set_pin(doc: &mut vsdx::Document, id: i64, x: &str, y: &str) {
        let s = doc
            .pages
            .get_mut(0)
            .unwrap()
            .shapes
            .iter_mut()
            .find(|s| s.id == id)
            .unwrap();
        s.sheet.set_cell("PinX", vsdx::model::Cell::value(x));
        s.sheet.set_cell("PinY", vsdx::model::Cell::value(y));
    }

    /// PR #562 greptile round 2: ink that leaves the ±2in viewBox
    /// window drops its retained texture PLACEMENT with its bounds —
    /// when the shape returns at a different position there is no old
    /// bbox for the #218 move translation to work from, so a kept
    /// placement would draw the shape at its pre-exit spot until a
    /// version bump re-rendered it. The return re-rasters like an
    /// evicted layer scrolling back.
    #[test]
    fn outside_window_ink_returns_at_its_new_position() {
        let mut doc = plain_group_doc(); // top-level rect id 4 at PinX 6
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill(&doc, &mut layers, &ctx);
        let old = layers.entries[&4].tex_bounds;
        assert!(
            old.is_some(),
            "fixture: the landed layer carries a placement"
        );

        // Ink entirely beyond the −2in window edge: bounds and the
        // WHOLE ENTRY drop (texture, placement, retained SVG/tree —
        // the raster sources describe the old viewBox and would show
        // clipped pixels on the return); the content extent no longer
        // reaches toward it.
        set_pin(&mut doc, 4, "-5.0", "5.0");
        layers.stale_bbox.insert(4);
        fill(&doc, &mut layers, &ctx);
        assert!(!layers.bboxes.contains_key(&4), "outside ink has no bounds");
        assert!(
            !layers.entries.contains_key(&4),
            "the whole entry — texture, placement, raster sources — is dropped"
        );
        assert!(
            !layers.content_bounds.is_some_and(|b| b.0 < -1.0),
            "the extent does not reach toward the outside ink"
        );
        // The resolved-negative result is CACHED (CodeRabbit L5): a
        // second refresh (the frame runs two) must not re-resolve the
        // shape's geometry — `no_ink` holds it until the shape's own
        // edit marks it stale again.
        assert!(
            layers.no_ink.contains(&4),
            "the no-ink result is cached for the outside shape"
        );
        layers.refresh_content_bounds(&doc, &doc.pages[0], None, &[]);
        assert!(
            layers.no_ink.contains(&4),
            "an unchanged outside shape is not re-resolved"
        );

        // Back inside at a DIFFERENT position: the layer re-rasters and
        // its placement is the NEW ink bounds, never the pre-exit one.
        set_pin(&mut doc, 4, "2.0", "5.0");
        layers.stale_bbox.insert(4);
        let mut pool = RasterPool::new(0);
        let page = &doc.pages[0];
        let (quads, status) = layers.composite(
            &ctx,
            &mut pool,
            &doc,
            page,
            96.0,
            (0.0, 0.0, 8.5, 11.0),
            None,
            &[],
            None,
        );
        assert!(status.is_none());
        assert_ne!(
            layers.entries[&4].tex_bounds, old,
            "the placement is not the pre-exit one"
        );
        let q = quads
            .iter()
            .find(|q| q.id == 4)
            .expect("the returned shape draws again");
        assert!(
            q.bbox.0 > 0.0 && q.bbox.0 < 4.0,
            "the quad sits at the new position: {:?}",
            q.bbox
        );
    }

    #[test]
    fn localized_nested_edit_patches_instead_of_full_rerender() {
        let (mut ed, page_id, ids) = crate::group_fixture::taskg_editor();
        let [root, _, icon] = ids;
        let mut layers = ShapeLayers::default();
        layers.set_page(page_id);
        let ctx = egui::Context::default();
        fill(&ed.doc, &mut layers, &ctx);
        assert_eq!(layers.full_posts_for_test(), 1);
        let tex_before = layers.tex_id_for_test(root);

        // A bounds-preserving cell edit on the nested Icon sub (the
        // Body sub FILLS the layer — its damage legitimately falls
        // back; the icon is a small region of a master instance).
        apply_setcell(&mut ed, &mut layers, page_id, icon, "FillForegnd", "2");
        fill(&ed.doc, &mut layers, &ctx);
        assert_eq!(
            layers.patch_posts_for_test(),
            1,
            "the localized edit takes the patch path"
        );
        assert_eq!(
            layers.full_posts_for_test(),
            1,
            "no full re-render was posted for the patched layer"
        );
        assert_eq!(layers.patch_landings_for_test(), 1);
        assert_eq!(
            layers.tex_id_for_test(root),
            tex_before,
            "set_partial composites into the SAME texture"
        );
    }

    #[test]
    fn damage_beyond_half_the_texture_falls_back_to_full_rerender() {
        let (mut ed, page_id, ids) = crate::group_fixture::taskg_editor();
        let [root, body, _] = ids;
        let mut layers = ShapeLayers::default();
        layers.set_page(page_id);
        let ctx = egui::Context::default();
        fill(&ed.doc, &mut layers, &ctx);
        let tex_before = layers.tex_id_for_test(root);

        apply_setcell(&mut ed, &mut layers, page_id, body, "FillForegnd", "2");
        // The Body sub fills the group: its damage is ~the whole layer.
        // Widen it explicitly past the half-texture rule.
        let tb = layers.bboxes[&root];
        layers
            .pending_damage
            .insert(root, (tb.0, tb.1, tb.2 * 0.95, tb.3 * 0.95));
        fill(&ed.doc, &mut layers, &ctx);
        assert_eq!(
            layers.patch_posts_for_test(),
            0,
            "damage past half the texture must not patch"
        );
        assert_eq!(layers.full_posts_for_test(), 2);
        assert_ne!(
            layers.tex_id_for_test(root),
            tex_before,
            "the fallback is a real full re-render"
        );
    }

    #[test]
    fn a_bounds_moving_edit_falls_back_to_full_rerender() {
        let (mut ed, page_id, ids) = crate::group_fixture::taskg_editor();
        let [root, body, _] = ids;
        let mut layers = ShapeLayers::default();
        layers.set_page(page_id);
        let ctx = egui::Context::default();
        fill(&ed.doc, &mut layers, &ctx);
        let tex_before = layers.tex_id_for_test(root);

        // The Body sub IS the group's extent: moving it moves the
        // layer's ink bounds — the old texture's grid no longer maps
        // the model, so the patch is refused.
        apply_setcell(&mut ed, &mut layers, page_id, body, "PinX", "0.6");
        fill(&ed.doc, &mut layers, &ctx);
        assert_eq!(layers.patch_posts_for_test(), 0);
        assert_eq!(layers.full_posts_for_test(), 2);
        assert_ne!(layers.tex_id_for_test(root), tex_before);
    }

    #[test]
    fn a_nested_member_move_patches() {
        // Member 3 moves INSIDE the group while member 2 pins the
        // group's extent: the top-level bounds hold, and the move is a
        // localized old∪new damage rect.
        let doc = plain_group_doc();
        let mut ed = dc_core::Editor::new(doc);
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill(&ed.doc, &mut layers, &ctx);
        let tex_before = layers.tex_id_for_test(1);

        apply_setcell(&mut ed, &mut layers, 0, 3, "PinX", "0.7");
        fill(&ed.doc, &mut layers, &ctx);
        assert_eq!(
            layers.patch_posts_for_test(),
            1,
            "a member move within stable group bounds patches"
        );
        assert_eq!(
            layers.full_posts_for_test(),
            2,
            "only the initial fills (group + sibling) posted fulls"
        );
        assert_eq!(layers.tex_id_for_test(1), tex_before);
    }

    #[test]
    fn damages_union_across_edits_before_the_next_composite() {
        // Two transitions of member 3 land before one composite: the
        // pending region must cover BOTH — the texture still shows the
        // first edit's pre-state.
        let doc = plain_group_doc();
        let mut ed = dc_core::Editor::new(doc);
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill(&ed.doc, &mut layers, &ctx);

        apply_setcell(&mut ed, &mut layers, 0, 3, "PinX", "0.6");
        apply_setcell(&mut ed, &mut layers, 0, 3, "PinX", "0.85");
        let d = layers.pending_damage[&1];
        // The union spans the member at 0.6 AND at 0.85: its width
        // covers both positions plus the stroke pad.
        let member_w = 0.3 + 2.0 * 0.08;
        assert!(
            d.2 > member_w + 0.22,
            "the union must span both member positions, got w={}",
            d.2
        );
    }

    /// #236: a NESTED removal pairs its pre bounds with the post
    /// absence — the removed member's own region becomes the damage,
    /// not a full re-render — and its undo pairs the cached absence
    /// with the restored member's bounds (the creation arm). The two
    /// tri-state cases the cell-edit commands could never produce.
    #[test]
    fn nested_removal_and_its_undo_pair_tri_state_damage() {
        let doc = plain_group_doc();
        let mut ed = dc_core::Editor::new(doc);
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let pre_bounds =
            dc::svg::shape_ink_bounds_focused(&ed.doc, &ed.doc.pages[0], 1, Some(3)).unwrap();

        // t1: remove the nested member. touched() names root+sub both
        // pre (the member still hangs under the top) and post (absent).
        let cmd = dc_core::RemoveShape::new(0, 3);
        let pre_touched = cmd.touched(&ed.doc);
        assert!(
            pre_touched
                .shapes
                .iter()
                .any(|t| t.shape == 1 && t.sub == Some(3) && t.touch == dc_core::Touch::Ink),
            "pre-apply touched names the nested member: {pre_touched:?}"
        );
        let pre = layers.harvest_pre_damage(&ed.doc, &pre_touched);
        let (_, touched) = ed.apply(cmd).unwrap();
        layers.touch_damage(&ed.doc, &touched, &pre, 0);
        assert!(
            !layers.pending_full_for_test(1),
            "a bounded removal never marks the top unbounded"
        );
        let d = layers.pending_damage_for_test(1).unwrap();
        assert!(
            (d.0 - pre_bounds.0).abs() < 1e-9
                && (d.1 - pre_bounds.1).abs() < 1e-9
                && (d.2 - pre_bounds.2).abs() < 1e-9
                && (d.3 - pre_bounds.3).abs() < 1e-9,
            "the removal's damage is the removed member's own region: {d:?} vs {pre_bounds:?}"
        );

        // The composite consumes t1's region; t2 pairs in isolation.
        layers.pending_damage.clear();
        layers.pending_full.clear();

        // t2: undo restores the member — the cache holds Absent (the
        // removal's post state), so the restored bounds are the whole
        // damage: the creation arm.
        let Some((_, touched)) = ed.undo().unwrap() else {
            panic!("the removal must be undoable");
        };
        assert!(
            touched
                .shapes
                .iter()
                .any(|t| t.shape == 1 && t.sub == Some(3)),
            "post-undo touched still names the member: {touched:?}"
        );
        layers.touch_damage(&ed.doc, &touched, &[], 0);
        assert!(
            !layers.pending_full_for_test(1),
            "the undo pairs against the cached absence"
        );
        let post_bounds =
            dc::svg::shape_ink_bounds_focused(&ed.doc, &ed.doc.pages[0], 1, Some(3)).unwrap();
        let d = layers.pending_damage_for_test(1).unwrap();
        assert!(
            (d.0 - post_bounds.0).abs() < 1e-9,
            "undo damage = restored bounds"
        );
    }

    #[test]
    fn undo_pairs_against_the_transition_cache() {
        let doc = plain_group_doc();
        let mut ed = dc_core::Editor::new(doc);
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        let ctx = egui::Context::default();
        fill(&ed.doc, &mut layers, &ctx);

        // The apply writes the post-transition bounds into the cache;
        // the undo (no pre list) pairs against it — a bounded damage,
        // not the conservative full re-render.
        apply_setcell(&mut ed, &mut layers, 0, 3, "PinX", "0.7");
        assert!(layers.pending_damage.contains_key(&1));
        let (_, touched) = ed.undo().unwrap().unwrap();
        layers.touch_damage(&ed.doc, &touched, &[], 0);
        assert!(
            !layers.pending_full.contains(&1),
            "the undo must pair against the cached post-apply bounds"
        );
        assert!(layers.pending_damage.contains_key(&1));
        fill(&ed.doc, &mut layers, &ctx);
        assert_eq!(layers.patch_posts_for_test(), 1);
    }

    #[test]
    fn a_superseded_patch_completion_never_touches_the_texture() {
        let ctx = egui::Context::default();
        let mut layers = ShapeLayers::default();
        layers.set_page(0);
        layers.entries.insert(7, entry_inflight(1, 384));
        layers.on_shape_done(&ctx, 0, 7, 1, 384, Ok(image_px(4, 4)), None);
        let tex_before = layers.entries[&7].tex.as_ref().map(|t| t.id());
        // A patch job goes in flight (identity (5, 384, patch)).
        let plan = PatchPlan {
            pos: [0, 0],
            size: [2, 2],
        };
        layers.entries.get_mut(&7).unwrap().inflight = Some(Inflight {
            version: 5,
            bucket: 384,
            patch: Some(plan),
        });

        // A completion for an OLDER full job (superseded while the
        // patch flew) is discarded without consuming the mark.
        assert!(layers
            .on_shape_done(&ctx, 0, 7, 4, 384, Ok(image_px(4, 4)), None)
            .is_none());
        assert_eq!(
            layers.entries[&7].inflight,
            Some(Inflight {
                version: 5,
                bucket: 384,
                patch: Some(plan)
            })
        );

        // The live patch lands: set_partial into the SAME texture —
        // identity, size and byte accounting unchanged.
        assert!(layers
            .on_shape_done(&ctx, 0, 7, 5, 384, Ok(image_px(2, 2)), None)
            .is_none());
        let e = &layers.entries[&7];
        assert_eq!(e.inflight, None);
        assert_eq!(
            e.tex.as_ref().map(|t| t.id()),
            tex_before,
            "a patch keeps the texture"
        );
        assert_eq!(e.version, 5);
        assert_eq!(e.bytes, 64, "the texture size is unchanged");
        assert_eq!(layers.patch_landings_for_test(), 1);
        assert_eq!(layers.tex_bytes, 64);
    }

    /// #219 acceptance gate (DesignCraft's patch-vs-full pattern): the
    /// damage-region render must be pixel-identical to the
    /// corresponding region of a whole-layer render at the same
    /// texture dimensions. The patch renders the SAME parsed tree
    /// through `render_tree`'s own scale post-translated by an INTEGER
    /// pixel offset — an integer shift moves the sample grid by whole
    /// pixels, so the rasters agree byte for byte.
    #[test]
    fn patch_region_pixels_equal_the_full_layer_render() {
        crate::svgimg::pin_embedded_fonts_for_tests();
        let (mut ed, page_id, ids) = crate::group_fixture::taskg_editor();
        let [root, body, icon] = ids;
        // Text on the Body sub: the font-shaped path is the risky half.
        let page_i = ed.doc.pages.iter().position(|p| p.id == page_id).unwrap();
        let body_shape = ed.doc.pages[page_i].shapes[0]
            .sub_shapes
            .iter_mut()
            .find(|s| s.id == body)
            .unwrap();
        body_shape.sheet.text = Some("Hello patch".into());
        body_shape.sheet.text_raw = Some("Hello patch".into());

        let doc = &ed.doc;
        let page = &doc.pages[page_i];
        let bounds = dc::svg::shape_ink_bounds(doc, page, root).unwrap();
        let width =
            (bounds.2 as f32 * 96.0).clamp(1.0, crate::svgimg::max_texture_dimension() as f32);
        let (_, svg) =
            dc::svg::render_shape_layer_opts(doc, page, root, &[], bounds, None, Some(96.0), None)
                .unwrap();
        let kind = crate::perf::Kind::Page;
        let tree = crate::svgimg::parse_svg(&svg, kind).unwrap();
        let full = crate::svgimg::render_tree(&tree, width, kind).unwrap();
        let [tw, th] = full.resolution();
        assert!(
            tw > 32 && th > 32,
            "fixture layer must raster to a real texture"
        );

        // The damage rect the store would plan for an icon edit, snapped
        // outward to whole texture pixels (the planner's own rule; the
        // planner itself is pinned by the decision tests above).
        let dmg = dc::svg::shape_ink_bounds_focused(doc, page, root, Some(icon)).unwrap();
        let sx = tw as f64 / bounds.2;
        let sy = th as f64 / bounds.3;
        let x0 = (((dmg.0 - bounds.0) * sx).floor() as i64).clamp(0, tw as i64) as i32;
        let y0 = (((dmg.1 - bounds.1) * sy).floor() as i64).clamp(0, th as i64) as i32;
        let x1 = (((dmg.0 + dmg.2 - bounds.0) * sx).ceil() as i64).clamp(0, tw as i64) as i32;
        let y1 = (((dmg.1 + dmg.3 - bounds.1) * sy).ceil() as i64).clamp(0, th as i64) as i32;
        let (pw, ph) = ((x1 - x0) as u32, (y1 - y0) as u32);
        assert!(pw > 4 && ph > 4, "the patch rect must be a real region");

        // The patch: render_tree's own scale for (tw, th), then the
        // integer crop shift — exactly what RasterJob::ParseRegion runs.
        let size = tree.size();
        let t = resvg::usvg::Transform::from_row(
            tw as f32 / size.width().max(1e-3),
            0.0,
            0.0,
            th as f32 / size.height().max(1e-3),
            -(x0 as f32),
            -(y0 as f32),
        );
        let patch = crate::svgimg::render_tree_transform(&tree, t, pw, ph, kind).unwrap();

        // Byte-exact: patch(i, j) == full(x0 + i, y0 + j).
        for j in 0..ph as usize {
            for i in 0..pw as usize {
                let a = patch.pixels()[j * (pw as usize) + i];
                let b = full.pixels()[(j + y0 as usize) * tw + (i + x0 as usize)];
                assert_eq!(a, b, "patch pixel ({i}, {j}) diverges from the full render");
            }
        }
    }

    /// #236 acceptance gate: the CULLED patch serialization is still
    /// pixel-identical to the corresponding region of a whole-layer
    /// render at the same texture dimensions. The cull omits only
    /// shapes whose subtree ink box (plus the store's bleed) cannot
    /// reach the region — the far member and its shaped text — so the
    /// per-shape-set pin holds byte for byte. This is the empirical
    /// half of the identity argument the full-serialization patch had
    /// by construction.
    #[test]
    fn culled_patch_pixels_match_the_full_layer_render() {
        crate::svgimg::pin_embedded_fonts_for_tests();
        let mut doc = plain_group_doc();
        // Text on BOTH members: the far member's shaped glyphs must be
        // omitted by the cull, the near member's must survive it — the
        // font-shaped path is the risky half on both sides.
        {
            let page = &mut doc.pages[0];
            for (id, t) in [(2i64, "Near"), (3i64, "Far away text")] {
                let m = page.shapes[0]
                    .sub_shapes
                    .iter_mut()
                    .find(|s| s.id == id)
                    .unwrap();
                m.sheet.text = Some(t.into());
            }
        }
        let page_ref = &doc.pages[0];
        let bounds = dc::svg::shape_ink_bounds(&doc, page_ref, 1).unwrap();
        let width =
            (bounds.2 as f32 * 96.0).clamp(1.0, crate::svgimg::max_texture_dimension() as f32);
        let kind = crate::perf::Kind::Page;
        let (_, full_svg) = dc::svg::render_shape_layer_opts(
            &doc,
            page_ref,
            1,
            &[],
            bounds,
            None,
            Some(96.0),
            None,
        )
        .unwrap();
        let full_tree = crate::svgimg::parse_svg(&full_svg, kind).unwrap();
        let full = crate::svgimg::render_tree(&full_tree, width, kind).unwrap();
        let [tw, th] = full.resolution();
        assert!(
            tw > 32 && th > 32,
            "fixture layer must raster to a real texture"
        );

        // The cull rect the store computes: the damage (the near
        // member's focused bounds) padded by the max stroke half-width
        // plus 4 device px at the texture's own scale.
        let dmg = dc::svg::shape_ink_bounds_focused(&doc, page_ref, 1, Some(2)).unwrap();
        let ppi_tex = (tw as f64 / bounds.2).min(th as f64 / bounds.3);
        let bleed = 0.08 + 4.0 / ppi_tex;
        let cull = (
            dmg.0 - bleed,
            dmg.1 - bleed,
            dmg.2 + 2.0 * bleed,
            dmg.3 + 2.0 * bleed,
        );
        let (_, culled_svg) = dc::svg::render_shape_layer_opts_culled(
            &doc,
            page_ref,
            1,
            &[],
            bounds,
            None,
            Some(96.0),
            cull,
            None,
        )
        .unwrap();
        // Text serializes as per-character <tspan>s: "Near" is 4, the
        // far member's 13 more must be omitted by the cull.
        let culled_tspans = culled_svg.matches("<tspan").count();
        assert_eq!(
            culled_tspans, 4,
            "only the near member's four glyphs survive the cull: {culled_svg}"
        );
        assert!(
            full_svg.matches("<tspan").count() > 4,
            "the full serialization carries both members' text"
        );
        let culled_tree = crate::svgimg::parse_svg(&culled_svg, kind).unwrap();

        // The patch rect: the damage snapped outward to whole texture
        // pixels (the planner's own rule).
        let sx = tw as f64 / bounds.2;
        let sy = th as f64 / bounds.3;
        let x0 = (((dmg.0 - bounds.0) * sx).floor() as i64).clamp(0, tw as i64) as i32;
        let y0 = (((dmg.1 - bounds.1) * sy).floor() as i64).clamp(0, th as i64) as i32;
        let x1 = (((dmg.0 + dmg.2 - bounds.0) * sx).ceil() as i64).clamp(0, tw as i64) as i32;
        let y1 = (((dmg.1 + dmg.3 - bounds.1) * sy).ceil() as i64).clamp(0, th as i64) as i32;
        let (pw, ph) = ((x1 - x0) as u32, (y1 - y0) as u32);
        assert!(pw > 4 && ph > 4, "the patch rect must be a real region");

        // The culled tree through the same scale + integer crop shift
        // RasterJob::ParseRegion runs.
        let size = culled_tree.size();
        let t = resvg::usvg::Transform::from_row(
            tw as f32 / size.width().max(1e-3),
            0.0,
            0.0,
            th as f32 / size.height().max(1e-3),
            -(x0 as f32),
            -(y0 as f32),
        );
        let patch = crate::svgimg::render_tree_transform(&culled_tree, t, pw, ph, kind).unwrap();

        // Byte-exact: the culled patch equals the full render's region.
        for j in 0..ph as usize {
            for i in 0..pw as usize {
                let a = patch.pixels()[j * (pw as usize) + i];
                let b = full.pixels()[(j + y0 as usize) * tw + (i + x0 as usize)];
                assert_eq!(
                    a, b,
                    "culled patch pixel ({i}, {j}) diverges from the full render"
                );
            }
        }
    }
}
