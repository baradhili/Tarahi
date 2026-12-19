//! Async rasterization behavior (GitHub #92) — the one test binary
//! that does NOT set the sync determinism seam, so the raster pool
//! really runs workers. What is provable headlessly without timing
//! flakiness: completions only ever land at the START of a frame's
//! drain, so (a) after the first `run` the page texture is absent even
//! if a worker already finished, (b) once it appears, exactly one page
//! parse happened (#91 tree reuse held off-thread), and (c) the
//! stencil pane populates progressively — no single frame may ever
//! queue more than the per-frame post cap (a count-after-N-frames
//! assert would race `mount`'s run-to-stable pump, whose pass count
//! is machine-speed-dependent: on a slow runner every pass is long
//! enough for the workers to finish, so ALL masters can legitimately
//! be textured by the first explicit step — observed on the 2-core
//! CI runner).
//! Fixtures are generated in code (repo policy: no Microsoft content).

use dc_ui::app::App;
use dc_ui::perf;
use egui_kittest::Harness;
use std::time::{Duration, Instant};

mod common;
use common::many_shape_fixture as fixture;

/// Serializes this binary's ignored wall-clock profiles (the #593
/// crossing window and the #220 open-fill wall below): both read the
/// process-global stage counters for their context lines, and libtest
/// runs `--ignored` tests in parallel by default. The documented
/// recipes pass `--test-threads=1` (#590's class); this lock makes
/// the ordering a guarantee rather than a convention, as perf_budget's
/// `SUITE_ORDER` does for its two suites.
static PROFILE_ORDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn mount(app: App) -> Harness<'static, App> {
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        )
}

/// Pump frames until `f` holds (workers are async; the drain at each
/// frame's start is what lands their results).
fn pump_until(h: &mut Harness<'_, App>, mut f: impl FnMut(&App) -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !f(h.state()) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The async contract of #92/#93, in one sequential flow (one fn: the
/// perf counters are process-global, so parallel tests would smear
/// them).
#[test]
fn rasters_run_off_thread_and_land_on_later_frames() {
    let tmp = tempfile::tempdir().unwrap();

    // --- Phase 1: a large drawing's open does not block on any page
    //     raster (#92). Completions only land at a frame's drain, so
    //     after the first step the layers are absent regardless of
    //     worker speed — a structural guarantee, not a timing race. ---
    let path = fixture(tmp.path(), 1200, 4);
    let mut h = mount(App::with_doc(&path));
    h.step();
    // The post cap makes this deterministic: at most a few dozen small
    // layer jobs can land inside one step (a pre-#92 inline render
    // would have the WHOLE page done).
    let landed = h.state().debug_layer_count_for_test();
    assert!(
        landed < 1200,
        "first step rasterized all {landed} layers — nothing should run inline/serially"
    );
    pump_until(
        &mut h,
        |a| a.debug_page_tex_id_for_test().is_some(),
        "the first layer to land",
    );
    // No whole-page parse ever runs (#93): every page/parse call is a
    // per-shape layer — a monolith parse of this document costs ~half
    // a second; nothing here may come close.
    let parse = perf::snapshot()
        .into_iter()
        .find(|s| s.stage == "page/parse")
        .map(|s| (s.count, s.ns))
        .unwrap_or((0, 0));
    assert!(parse.0 > 0, "layers did rasterize");
    // The stencil pane (4 masters here) also filled in off-thread.
    pump_until(
        &mut h,
        |a| a.debug_stencil_thumb_count_for_test() == 4,
        "all stencil thumbnails",
    );
    // Quiesce the page fill before the move measurement: the O(0)
    // claim below is about the MOVE, not the tail of the fill.
    pump_until(
        &mut h,
        |a| a.debug_layer_count_for_test() == 1200,
        "all 1200 layers to land",
    );

    // No whole-page parse regime (#93), checked on the stable
    // post-fill population: page/parse is exclusively per-layer (thumbs
    // record under thumb/parse), so at least one parse per landed layer
    // — and the tree cache legitimately re-parses evicted layers during
    // fit-settle (observed ~1.7× layers), so the count is a floor, not
    // an equality. The mean discriminates the actual failure mode —
    // REPEATED monolith parses (a monolith of this document costs
    // ~half a second; per-layer trees are sub-millisecond) — with two
    // orders of magnitude of headroom over the per-layer cost.
    let parse = perf::snapshot()
        .into_iter()
        .find(|s| s.stage == "page/parse")
        .map(|s| (s.count, s.ns))
        .unwrap_or((0, 0));
    assert!(
        parse.0 >= 1200,
        "only {} page parses for 1200 layers — layers did not rasterize",
        parse.0
    );
    let mean_ms = parse.1 as f64 / parse.0 as f64 / 1e6;
    assert!(
        mean_ms < 100.0,
        "mean page/parse {mean_ms:.1}ms over {} parses — a whole-page parse regime ran",
        parse.0
    );

    // --- #93 acceptance: a committed MOVE re-renders nothing. Drag
    //     shape 1 (page center) and drop it elsewhere; the layer
    //     texture is translation-invariant, so the SAME texture id
    //     keeps showing and no serialize/parse/render runs. ---
    let tex_before = h.state().debug_layer_tex_id_for_test(1).expect("layer 1");
    let center = h.state().debug_canvas_rect().center();
    let before = perf::snapshot();
    h.hover_at(center);
    h.event(egui::Event::PointerButton {
        pos: center,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    h.hover_at(center + egui::vec2(40.0, -30.0));
    h.step();
    h.event(egui::Event::PointerButton {
        pos: center + egui::vec2(40.0, -30.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    let d = perf::diff(&before, &perf::snapshot());
    for s in &d {
        if s.stage == "page/svg" || s.stage == "page/parse" || s.stage == "page/render" {
            assert_eq!(
                s.count, 0,
                "{} ran {}× for a pure move — moves must be O(0) (#93)",
                s.stage, s.count
            );
        }
    }
    let tex_after = h
        .state()
        .debug_layer_tex_id_for_test(1)
        .expect("layer 1 after move");
    assert_eq!(
        tex_before, tex_after,
        "a move must keep the layer texture (translation-invariant ink)"
    );
    drop(h); // joins the pool's workers

    // --- Phase 2: the #92 guarantee is the per-frame POST CAP, not a
    //     landed count after a fixed number of frames. `mount` pumps
    //     run-to-stable internally: how many passes that takes (and
    //     how many worker completions land inside them) depends on
    //     machine speed — on the 2-core CI runner all 100 masters were
    //     legitimately textured by the first explicit step, which is
    //     fine: the cap still spread the WORK across frames. What must
    //     hold everywhere: no single frame ever queued more than the
    //     cap — the pre-#92 serial burst queued all 121 at once. ---
    perf::reset();
    let path = fixture(tmp.path(), 20, 100);
    let mut h = mount(App::with_doc(&path));
    // #102: the document entry is opt-in — reveal it so all 100 masters
    // (not just Quick Shapes' head 6) get pane thumbnails.
    h.state_mut().show_doc_stencil_for_test();
    h.step();
    let peak = h.state().debug_pool_peak_posts_per_frame_for_test();
    assert!(peak > 0, "no raster job was ever queued");
    let cap = h.state().debug_pool_post_cap_for_test();
    assert!(
        peak <= cap,
        "one frame queued {peak} jobs — the per-frame cap ({cap}) must stagger posts (#92)"
    );
    pump_until(
        &mut h,
        |a| a.debug_stencil_thumb_count_for_test() == 100,
        "all 100 thumbnails",
    );
    // Every master went through the pool (a texture only materializes
    // from its own posted job; re-posts of still-missing entries only
    // push the count higher).
    assert!(
        h.state().debug_pool_total_posts_for_test() >= 100,
        "masters were textured without pool posts — impossible; hook is wrong"
    );
}

/// #93's memory bound: culling must not just stop RASTERIZING
/// off-screen shapes — entries scrolled far off the viewport release
/// their GPU textures (svg/version retained), and scrolling back
/// restores them. Deterministic: wheel-zoom is applied step by step
/// and eviction happens synchronously in composite; only the
/// re-rasters on the way back need the pump.
#[test]
fn far_off_screen_layers_release_their_textures() {
    let tmp = tempfile::tempdir().unwrap();
    // 40 shapes: the center rectangle (id 1) plus a 2-row grid along
    // the page bottom (ids 2..=40).
    let path = fixture(tmp.path(), 40, 1);
    let mut h = mount(App::with_doc(&path));
    pump_until(
        &mut h,
        |a| a.debug_layer_count_for_test() == 40,
        "all 40 layers",
    );
    let center = h.state().debug_canvas_rect().center();
    h.hover_at(center);
    h.step();
    // Zoom in hard — #283: the canvas wheel zooms under the Ctrl/Cmd
    // modifier (plain wheel scrolls the view), each event applying
    // egui's smoothed step (clamped at 8x). At 8x the visible window
    // plus the 2in evict margin is a couple of inches tall around the
    // page center: the bottom-row grid (5in below the anchor) must
    // release, the center shape must keep its texture.
    for _ in 0..30 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::CTRL,
        });
        h.step();
    }
    let kept = h.state().debug_layer_count_for_test();
    assert!(
        kept < 40,
        "off-screen layers must release their textures (kept {kept}/40)"
    );
    assert!(
        h.state().debug_layer_tex_id_for_test(1).is_some(),
        "the zoom-focus shape keeps its texture"
    );
    // Zoom back out through fit and wait: every layer re-rasterizes
    // (the bucket swept) and the count returns to all 40.
    for _ in 0..35 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::CTRL,
        });
        h.step();
    }
    pump_until(
        &mut h,
        |a| a.debug_layer_count_for_test() == 40,
        "all 40 layers back",
    );
}

// --- #593: the class-crossing window on the REAL pool — the real
// app's softer-image moment, measured. The sync-seam scenarios in
// perf_budget price the whole #591 zoom-out sweep in wall clock; this
// profile answers the issue's OTHER half — with the production
// off-thread pool and the settle gate actually running, how long does
// ONE floor-class crossing keep the old scaled texture up (texture
// age), and does the UI thread stay inside its frame budget while it
// does? ---

/// One 60 fps-paced frame: the app's own draw (`step`), then sleep
/// out the remainder of the frame budget — a frame that overruns its
/// budget gets no sleep, exactly the vsync contract the real app runs
/// under. Returns the UI-thread time (the draw itself).
fn paced_frame(h: &mut Harness<'_, App>) -> Duration {
    // 16.666… ms; `Duration::from_secs_f64` is not const, so the
    // nanosecond literal carries the value.
    const FRAME: Duration = Duration::from_nanos(16_666_667);
    let t = Instant::now();
    h.step();
    let ui = t.elapsed();
    if let Some(rest) = FRAME.checked_sub(t.elapsed()) {
        std::thread::sleep(rest);
    }
    ui
}

/// One measured crossing window: pump paced frames until the whole
/// pipeline goes quiet — `common::pump_settled`'s contract (six
/// consecutive zero-work frames on any stage) at real-time pacing,
/// where the pool's workers grind between frames and completions
/// land only at a frame's drain. Quiet ALSO requires zero outstanding
/// layer jobs: spans end before they show in the counters, so a
/// counter-quiet streak alone could close the window while a slow
/// worker is still mid-job.
struct CrossingWindow {
    /// Frames pumped until quiet (the six quiet frames included).
    frames: usize,
    /// 1-based frame index of the LAST texture landing — the texture
    /// age: how long the old scaled texture stayed up while the
    /// crossing's re-serializes and re-parses were in flight. Always
    /// set: a window that rendered but never landed fails validation
    /// in [`pump_crossing_window`] instead of producing this.
    last_landing: usize,
    /// Wall time of the whole pump, ms.
    wall_ms: f64,
    /// Per-frame UI-thread (draw) time, ms — the frame-budget check.
    ui_ms: Vec<f64>,
    /// Counter totals across the window: layer serializations,
    /// parses, renders, uploads (counts, and ms where it names the
    /// stage's own time).
    serializes: u64,
    svg_ms: f64,
    parses: u64,
    parse_ms: f64,
    renders: u64,
    render_ms: f64,
    uploads: u64,
    /// The most layer serializations any single frame posted (the
    /// per-frame post cap's slice of the crossing).
    max_posts_per_frame: u64,
}

fn pump_crossing_window(h: &mut Harness<'_, App>) -> CrossingWindow {
    const QUIET_FRAMES: usize = 6;
    let start = perf::snapshot();
    let mut quiet = 0;
    let mut frames = 0usize;
    let mut ui_ms = Vec::new();
    let mut last_landing: Option<usize> = None;
    let mut max_posts_per_frame = 0u64;
    let t0 = Instant::now();
    while quiet < QUIET_FRAMES {
        let before = perf::snapshot();
        let ui = paced_frame(h);
        frames += 1;
        ui_ms.push(ui.as_secs_f64() * 1000.0);
        let d = perf::diff(&before, &perf::snapshot());
        let uploads = d
            .iter()
            .find(|s| s.stage == "page/upload")
            .map(|s| s.count)
            .unwrap_or(0);
        if uploads > 0 {
            last_landing = Some(frames);
        }
        max_posts_per_frame = max_posts_per_frame.max(
            d.iter()
                .find(|s| s.stage == "page/svg")
                .map(|s| s.count)
                .unwrap_or(0),
        );
        // Quiet needs BOTH signals: stage counters advance only when a
        // span ENDS, so a frame can show no counter work while a slow
        // worker is still mid-job on a layer that spends more than the
        // whole streak parsing — its landing would then spill into the
        // next measured window unseen. The inflight count closes that
        // hole: a posted-but-not-landed layer job keeps the window
        // open.
        let busy = d.iter().any(|s| s.stage != "frame" && s.count > 0)
            || h.state().debug_layer_inflight_count_for_test() > 0;
        quiet = if busy { 0 } else { quiet + 1 };
        assert!(
            frames < 4_000,
            "the crossing window never went quiet ({frames} frames)"
        );
    }
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let total = perf::diff(&start, &perf::snapshot());
    let get = |stage: &str| {
        total
            .iter()
            .find(|s| s.stage == stage)
            .map(|s| (s.count, s.ns as f64 / 1e6))
            .unwrap_or((0, 0.0))
    };
    let (serializes, svg_ms) = get("page/svg");
    let (parses, parse_ms) = get("page/parse");
    let (renders, render_ms) = get("page/render");
    let (uploads, _) = get("page/upload");
    // Validate the workload before it becomes a number (PR #595
    // review): a zoom step must re-render its visible layers — a
    // window that measured nothing (an empty page, a doc that never
    // opened past the start screen) fails here instead of reporting
    // an impressively fast crossing. And renders without a single
    // landing mean every raster FAILED — failed parses produce no
    // texture, so a "texture age" would be a lie.
    assert!(
        renders > 0,
        "the window re-rendered nothing — the zoom step changed no visible layer"
    );
    assert!(
        uploads > 0,
        "the window rendered {renders} layers but nothing landed — every raster failed"
    );
    CrossingWindow {
        frames,
        last_landing: last_landing.expect("uploads > 0 implies a landing frame"),
        wall_ms,
        ui_ms,
        serializes,
        svg_ms,
        parses,
        parse_ms,
        renders,
        render_ms,
        uploads,
        max_posts_per_frame,
    }
}

fn report_window(name: &str, w: &CrossingWindow) {
    let mut sorted = w.ui_ms.clone();
    sorted.sort_by(f64::total_cmp);
    let pct = |q: f64| sorted[(((sorted.len() as f64) - 1.0) * q) as usize];
    println!(
        "{name}: {} frames, last texture landing at frame {:>4}, wall {:>7.1} ms — \
         UI p50 {:>5.1} / p95 {:>5.1} / max {:>6.1} ms; {} serializes ({:.0} ms), \
         {} parses ({:.0} ms), {} renders ({:.0} ms), {} uploads, max {}/frame",
        w.frames,
        w.last_landing,
        w.wall_ms,
        pct(0.50),
        pct(0.95),
        sorted[sorted.len() - 1],
        w.serializes,
        w.svg_ms,
        w.parses,
        w.parse_ms,
        w.renders,
        w.render_ms,
        w.uploads,
        w.max_posts_per_frame,
    );
}

/// The #593 real-app profile: park the page settled at 100 %, then
/// cross ONE floor class with a single ×0.89 out-step (96 → 85 ppi —
/// class 13 → 12; the first crossing of the #591 verification's
/// sweep) and pump 60 fps frames until the pipeline goes quiet. The
/// return crossing back to 100 % is measured the same way as its own
/// window. The `DC_PERF_DOC`/`DC_PERF_RUNS`/`DC_PERF_LOAD_THRESHOLD`
/// env follow the perf_budget harness's conventions (default
/// document: the n=2000 many-shape page; default 3 runs — each run
/// parks, crosses down, and crosses back).
#[test]
#[ignore = "release-mode crossing-window profile (#593); run with --release --ignored --test-threads=1 --nocapture"]
fn crossing_window_texture_age_and_frame_budget() {
    let _suite = PROFILE_ORDER.lock().unwrap_or_else(|p| p.into_inner());
    let runs = common::env_or("DC_PERF_RUNS", 3usize);
    assert!(runs >= 1, "DC_PERF_RUNS must be at least 1, got {runs}");
    let load_threshold = common::env_or("DC_PERF_LOAD_THRESHOLD", 1.0f64);
    assert!(
        load_threshold.is_finite() && load_threshold >= 0.0,
        "DC_PERF_LOAD_THRESHOLD must be a finite non-negative number, got {load_threshold}"
    );
    let tmp = tempfile::tempdir().unwrap();
    const N_SHAPES: usize = 2000;
    let (label, path) = common::perf_doc(tmp.path(), N_SHAPES);
    println!(
        "== #593 crossing window (real pool, 60 fps pacing) — host: {}, doc: {label} ({}) ==",
        dc::perf::hostname(),
        path.display()
    );

    let mut h = mount(App::with_doc(&path));
    // First validation (PR #595 review): a `DC_PERF_DOC` that exists
    // but fails to parse leaves the app on the start screen — refuse
    // to measure that as a scenario.
    assert!(
        h.state().debug_doc_open(),
        "DC_PERF_DOC={:?} did not open — the profile refuses to measure the start screen",
        path
    );
    // Park at 100 % (itself a crossing from the mount's fit zoom) and
    // settle: every measured window then starts from a settled,
    // fully-textured page at a known floor class.
    h.state_mut().set_zoom_for_test(1.0);
    let _park = pump_crossing_window(&mut h);

    let mut down = Vec::new();
    let mut back = Vec::new();
    for run in 0..runs {
        // The return window (skipped on the first run — the park above
        // already ended settled at 100 %): 0.89 → 1.00, class 12 → 13.
        if run > 0 {
            h.state_mut().set_zoom_for_test(1.0);
            back.push(pump_crossing_window(&mut h));
        }
        // The down window: 1.00 → 0.89, class 13 → 12.
        h.state_mut().set_zoom_for_test(0.89);
        down.push(pump_crossing_window(&mut h));
        if dc::perf::load1()
            .map(|l| l / dc::perf::cpus() as f64 > load_threshold)
            .unwrap_or(false)
        {
            println!(
                "  (run {}: normalized load above {load_threshold} — medians suspect)",
                run + 1
            );
        }
    }

    // The control arm: a SAME-CLASS step (1.00 → 0.95, 96 → 91.2 ppi —
    // both class 13; a bucket change with no floor-class crossing).
    // Its window re-renders every visible layer from the retained
    // trees and posts under the same per-frame cap, so if ITS texture
    // age matches the crossing's, the soft-image window length is the
    // cap-spread every settled zoom step already paid pre-#591 — not
    // the crossing's re-parse work.
    h.state_mut().set_zoom_for_test(1.0);
    let _return = pump_crossing_window(&mut h);
    h.state_mut().set_zoom_for_test(0.95);
    let same_class = pump_crossing_window(&mut h);

    println!("\n-- per-window profiles --");
    for (i, w) in down.iter().enumerate() {
        report_window(&format!("down  1.00→0.89 #{i}"), w);
    }
    for (i, w) in back.iter().enumerate() {
        report_window(&format!("back  0.89→1.00 #{i}"), w);
    }
    // Honesty note (PR #595 review): a document whose layers are all
    // device-independent (strokes above every floor) or whose textures
    // clamp to the same effective density at both zooms crosses NO
    // floor class — its "crossing" windows then measure bucket-spread
    // alone, exactly like the control. That is the true profile for
    // such a document, but it must not read as a re-parse cost.
    if down.iter().all(|w| w.parses == 0) {
        println!(
            "  NOTE: no floor-class crossing occurred for this document (parses == 0 on every \
             crossing window — device-independent strokes or density-clamped layers); these \
             windows measured bucket-spread only"
        );
    }
    println!("\n-- medians over {} down windows --", down.len());
    report_window("same  1.00→0.95 (no crossing)", &same_class);
    let age: Vec<f64> = down.iter().map(|w| w.last_landing as f64).collect();
    let wall: Vec<f64> = down.iter().map(|w| w.wall_ms).collect();
    let parses: Vec<f64> = down.iter().map(|w| w.parses as f64).collect();
    let worst_ui: Vec<f64> = down
        .iter()
        .map(|w| w.ui_ms.iter().cloned().fold(0.0, f64::max))
        .collect();
    println!(
        "texture age {} frames, window wall {:.1} ms, {} parses, worst UI frame {:.1} ms",
        dc::perf::median(&age),
        dc::perf::median(&wall),
        dc::perf::median(&parses),
        dc::perf::median(&worst_ui),
    );
}

// --- #222: neighboring-ppi-bucket retention — the measure-first
// profile. #593 priced the window EVERY settled zoom step pays (the
// settle gate keeps the old bucket's texture scaled while the new
// bucket fills; 4 + ceil(visible/cap) frames). This profile prices
// what retaining the previous bucket's raster per entry could buy
// against that window — and what it would cost — before the issue
// commits to the memory:
//
// - the immediate-return arms (A→B→A at one and two floor classes)
//   are the win case: today the return re-renders every visible
//   layer at A (a full window of the B texture scaled, parses
//   included when the pair crosses a class); a retained A raster
//   displays instantly and posts nothing;
// - the fresh-gesture arms (the k=2 down jump, and the six-class
//   wheel-burst shape 0.125→1.00) measure what retention can NOT
//   soften: on a fresh jump the previous bucket is k classes from
//   the target, so the retained raster shows exactly the pixels the
//   settle gate already shows — and a coarser-than-previous neighbor
//   (the sharper interim the issue describes) does not exist at post
//   time; rendering it speculatively would double the posts and so
//   double the window (the cap spread IS the window, #593);
// - the landed-texture bytes at each park are the memory datum: one
//   retained raster per entry is roughly that footprint again, and
//   the issue's own constraint folds it into the same 768 MiB LRU
//   budget the entries already share. ---

/// The settled page's memory footprint at one parked zoom: landed
/// entries and their RGBA bytes — the datum a retained adjacent
/// raster per entry would roughly double (#222's memory-cost side).
fn report_park_memory(h: &Harness<'_, App>, name: &str) {
    println!(
        "{name}: {} landed layers, {:.1} MiB of layer textures",
        h.state().debug_layer_count_for_test(),
        h.state().debug_layer_texture_bytes_for_test() as f64 / (1024.0 * 1024.0),
    );
}

/// The floor class a zoom lands in (half-octaves of the 96·zoom ppi,
/// `dc::svg::stroke_floor_in`'s quantization) — printed as arm
/// context, never asserted: the classes name the arms, the measured
/// window is the datum.
fn floor_class(z: f32) -> i32 {
    (2.0 * (96.0 * f64::from(z)).log2()).floor() as i32
}

/// #222's value/cost profile (real pool, 60 fps pacing): park settled
/// at 100 %, then per run the k=1 pair (the #591 sweep's own step and
/// its return) and the k=2 pair (the smallest fresh-gesture jump that
/// is NOT the adjacent bucket — its return half is retention's win
/// shape too), each window pumped to quiet through
/// [`pump_crossing_window`]. Once, after the runs: the six-class
/// wheel-burst arm (park 0.125 — the zoom control's floor is 0.1 —
/// jump to 100 %), the worst-case fresh gesture. The
/// `DC_PERF_DOC`/`DC_PERF_RUNS`/`DC_PERF_LOAD_THRESHOLD` env follow
/// the perf_budget harness's conventions (default document: the n=2000
/// many-shape page; default 3 runs).
#[test]
#[ignore = "release-mode neighbor-retention value/cost profile (#222); run with --release --ignored --test-threads=1 --nocapture"]
fn neighbor_bucket_retention_value_and_cost() {
    let _suite = PROFILE_ORDER.lock().unwrap_or_else(|p| p.into_inner());
    let runs = common::env_or("DC_PERF_RUNS", 3usize);
    assert!(runs >= 1, "DC_PERF_RUNS must be at least 1, got {runs}");
    let load_threshold = common::env_or("DC_PERF_LOAD_THRESHOLD", 1.0f64);
    assert!(
        load_threshold.is_finite() && load_threshold >= 0.0,
        "DC_PERF_LOAD_THRESHOLD must be a finite non-negative number, got {load_threshold}"
    );
    let tmp = tempfile::tempdir().unwrap();
    const N_SHAPES: usize = 2000;
    let (label, path) = common::perf_doc(tmp.path(), N_SHAPES);
    println!(
        "== #222 neighbor-bucket retention (real pool, 60 fps pacing) — host: {}, doc: {label} ({}) ==",
        dc::perf::hostname(),
        path.display()
    );

    let mut h = mount(App::with_doc(&path));
    assert!(
        h.state().debug_doc_open(),
        "DC_PERF_DOC={:?} did not open — the profile refuses to measure the start screen",
        path
    );
    // Park settled at 100 % (itself a crossing from the mount's fit
    // zoom): every arm starts and ends settled at a known bucket.
    h.state_mut().set_zoom_for_test(1.0);
    let _park = pump_crossing_window(&mut h);
    report_park_memory(&h, "park  1.00 (96 ppi, class 13)");

    let mut ret1_down = Vec::new();
    let mut ret1_back = Vec::new();
    let mut ret2_down = Vec::new();
    let mut ret2_back = Vec::new();
    for run in 0..runs {
        // k=1 pair: 1.00 → 0.89 (class 13 → 12, the #593 crossing),
        // then the immediate return.
        h.state_mut().set_zoom_for_test(0.89);
        ret1_down.push(pump_crossing_window(&mut h));
        h.state_mut().set_zoom_for_test(1.0);
        ret1_back.push(pump_crossing_window(&mut h));
        // k=2 pair: 1.00 → 0.63 (class 13 → 11, a fresh two-class
        // gesture — at 0.63 the page nearly fills the viewport, so
        // the window spreads over a wider visible set than the 100 %
        // arms), then its immediate return.
        h.state_mut().set_zoom_for_test(0.63);
        ret2_down.push(pump_crossing_window(&mut h));
        h.state_mut().set_zoom_for_test(1.0);
        ret2_back.push(pump_crossing_window(&mut h));
        if dc::perf::load1()
            .map(|l| l / dc::perf::cpus() as f64 > load_threshold)
            .unwrap_or(false)
        {
            println!(
                "  (run {}: normalized load above {load_threshold} — medians suspect)",
                run + 1
            );
        }
    }

    // The six-class wheel-burst arm, once: park at 0.125 (class 7,
    // all 2000 layers visible at tiny raster sizes), then one settled
    // jump to 100 % — the fresh-gesture worst case. Single-shot by
    // design: the datum is the window's length at the burst's visible
    // count, not a median the k-arms already carry.
    h.state_mut().set_zoom_for_test(0.125);
    let _park_low = pump_crossing_window(&mut h);
    report_park_memory(&h, "park  0.125 (12 ppi, class 7)");
    h.state_mut().set_zoom_for_test(1.0);
    let burst = pump_crossing_window(&mut h);

    println!("\n-- per-window profiles --");
    for (i, w) in ret1_down.iter().enumerate() {
        report_window(&format!("k1 down 1.00→0.89 #{i}"), w);
    }
    for (i, w) in ret1_back.iter().enumerate() {
        report_window(&format!("k1 back 0.89→1.00 #{i}"), w);
    }
    for (i, w) in ret2_down.iter().enumerate() {
        report_window(&format!("k2 down 1.00→0.63 #{i}"), w);
    }
    for (i, w) in ret2_back.iter().enumerate() {
        report_window(&format!("k2 back 0.63→1.00 #{i}"), w);
    }
    report_window("k6 burst 0.125→1.00 (single shot)", &burst);
    println!(
        "arm classes: k1 13→{}→13, k2 13→{}→13, k6 7→13; interim on-screen scale of the old \
         texture: k1 ×0.89 (sharp, a downscale), k2 ×0.63 (sharp), k6 ×8.0 (very soft — the \
         settle gate's live-scaled continuation of what the gesture itself showed)",
        floor_class(0.89),
        floor_class(0.63),
    );
    println!("\n-- medians over {runs} runs per arm --");
    for (name, ws) in [
        ("k1 down (gesture, k=1)", &ret1_down),
        ("k1 back (return, k=1)", &ret1_back),
        ("k2 down (gesture, k=2)", &ret2_down),
        ("k2 back (return, k=2)", &ret2_back),
    ] {
        let age: Vec<f64> = ws.iter().map(|w| w.last_landing as f64).collect();
        let wall: Vec<f64> = ws.iter().map(|w| w.wall_ms).collect();
        let parses: Vec<f64> = ws.iter().map(|w| w.parses as f64).collect();
        println!(
            "{name}: texture age {} frames, wall {:.1} ms, {} parses",
            dc::perf::median(&age),
            dc::perf::median(&wall),
            dc::perf::median(&parses),
        );
    }
}

/// The #222 arms' shapes are pinned, not incidental (the
/// `sweep_steps_pin_the_591_shape` discipline): the k=1 pair is the
/// #593 crossing (exactly one floor class), the k=2 pair crosses two,
/// the burst arm crosses six, and the #593 control stays same-class —
/// the class pairs are what the measured windows mean, so a retuned
/// zoom that silently changed an arm's class distance fails here
/// instead of quietly measuring a different question. The burst park
/// (0.125) must also sit above the zoom control's 0.1 floor.
#[test]
fn retention_arms_pin_the_222_shape() {
    assert_eq!(
        (floor_class(1.0), floor_class(0.89)),
        (13, 12),
        "k1 arm: exactly one floor class"
    );
    assert_eq!(
        (floor_class(1.0), floor_class(0.63)),
        (13, 11),
        "k2 arm: two floor classes"
    );
    assert_eq!(
        (floor_class(0.125), floor_class(1.0)),
        (7, 13),
        "k6 burst: six floor classes"
    );
    assert_eq!(
        floor_class(1.0),
        floor_class(0.95),
        "the #593 control arm stays same-class"
    );
    assert!(
        (0.1..=8.0).contains(&0.125),
        "the burst park must clear the zoom control's 0.1 floor"
    );
}

// --- #220: the open fill's WALL CLOCK on the real pool. The #221
// harness's `open+settle` scenario runs under the sync seam — every
// job inline on the pump thread — so pool-side pacing changes (the
// per-frame post cap, the worker count) cannot register there. This
// profile times the same cold-open window the real app pays, with the
// production pool and 60 fps pacing, so the fill wave's wall is the
// datum #220's scheduling slice is proven on. ---

/// Pump 60 fps-paced frames until the open fill goes quiet: at least
/// one texture landed, no job outstanding, and one full frame with no
/// new landing (the drain lands completions between frames, so a
/// frame whose landed count did not move while nothing was in flight
/// is a fill that has actually finished — not one whose workers are
/// merely between drains). Deliberately NOT the #242 scrim flag: the
/// scrim's 2 s minimum display would mask any fill that finishes
/// faster than it.
fn pump_open_fill_quiet(h: &mut Harness<'_, App>) {
    let deadline = Instant::now() + Duration::from_secs(120);
    let (mut landed, mut quiet) = (0usize, false);
    while !quiet {
        assert!(Instant::now() < deadline, "the open fill never went quiet");
        paced_frame(h);
        let now = h.state().debug_layer_count_for_test();
        let outstanding = h.state().debug_layer_inflight_count_for_test();
        quiet = now > 0 && outstanding == 0 && now == landed;
        landed = now;
    }
}

/// #220's real-pool open-fill profile: each run mounts a fresh harness
/// over the document (the n=2000 page, or `DC_PERF_DOC`) and pumps
/// paced frames until the first fill has fully landed, timing the
/// whole parse-bound fill wave — the wall the per-frame post cap paces
/// and the pool's workers grind through. The mount's construction pass
/// is UNPACED (kittest's builder draws one bootstrap frame for
/// AccessKit; it posts and drains like any frame but no 16.6 ms budget
/// applies) — it is part of the cold open the scenario measures, and
/// it is timed and reported as its own component so a document small
/// enough to fill inside construction shows that instead of silently
/// misreading as paced work. Median-of-K under the same env contract
/// as the perf_budget harness (`DC_PERF_RUNS`, default 5, plus one
/// untimed warm-up; `DC_PERF_LOAD_THRESHOLD`), with the per-run stage
/// counters printed under the median so a wall change says what it
/// bought — the parse COUNT is #220's invariant (one per shape per
/// class crossing), the WALL is the improvement.
#[test]
#[ignore = "release-mode real-pool open-fill wall profile (#220); run with --release --ignored --test-threads=1 --nocapture"]
fn open_fill_wall_clock_on_the_real_pool() {
    let _suite = PROFILE_ORDER.lock().unwrap_or_else(|p| p.into_inner());
    let runs = common::env_or("DC_PERF_RUNS", 5usize);
    assert!(runs >= 1, "DC_PERF_RUNS must be at least 1, got {runs}");
    let load_threshold = common::env_or("DC_PERF_LOAD_THRESHOLD", 1.0f64);
    assert!(
        load_threshold.is_finite() && load_threshold >= 0.0,
        "DC_PERF_LOAD_THRESHOLD must be a finite non-negative number, got {load_threshold}"
    );
    let bench = dc::perf::Bench {
        runs,
        load_threshold,
    };
    let tmp = tempfile::tempdir().unwrap();
    const N_SHAPES: usize = 2000;
    let (label, path) = common::perf_doc(tmp.path(), N_SHAPES);
    // The pool's worker count is part of the record (see
    // `RasterPool::worker_count`): #220 measured that the fill wall
    // does NOT divide over it — the post cap is the lever.
    let workers = {
        let h = mount(App::with_doc(&path));
        h.state().debug_pool_workers_for_test()
    };
    println!(
        "== #220 open-fill wall (real pool, 60 fps pacing, {workers} workers) — host: {}, doc: {label} ({}) ==",
        dc::perf::hostname(),
        path.display()
    );
    let counters = perf::snapshot();
    // Per-run construction-pass walls (the unpaced bootstrap draw,
    // included in each run but reported separately — see the test doc).
    let constructs: std::cell::RefCell<Vec<f64>> = std::cell::RefCell::new(Vec::new());
    let r = dc::perf::bench(&format!("open fill [{label}]"), &bench, || {
        let t = Instant::now();
        let mut h = mount(App::with_doc(&path));
        constructs
            .borrow_mut()
            .push(t.elapsed().as_secs_f64() * 1e3);
        assert!(
            h.state().debug_doc_open(),
            "DC_PERF_DOC={:?} did not open — the profile refuses to measure the start screen",
            path
        );
        pump_open_fill_quiet(&mut h);
        drop(h); // joins this run's workers before the next mounts its own
        Ok(())
    })
    .unwrap();
    // Per-run stage context, averaged over the timed runs plus the
    // untimed warm-up (which does the same work).
    let d = perf::diff(&counters, &perf::snapshot());
    let per = |stage: &str| {
        d.iter()
            .find(|s| s.stage == stage)
            .map(|s| (s.count, s.ns as f64 / 1e6))
            .unwrap_or((0, 0.0))
    };
    let incl = (runs + 1) as f64;
    let (serializes, svg_ms) = per("page/svg");
    let (parses, parse_ms) = per("page/parse");
    let (renders, render_ms) = per("page/render");
    let construct = {
        let mut c = constructs.borrow_mut();
        // Drop the warm-up's sample so the component matches the timed
        // runs the median reports.
        if !c.is_empty() {
            c.remove(0);
        }
        dc::perf::median(&c)
    };
    println!(
        "open fill: median {:.0} ms (min {:.0}, max {:.0}, {runs} runs{})",
        r.median_ms,
        r.min_ms,
        r.max_ms,
        if r.noisy { ", NOISY" } else { "" },
    );
    println!(
        "   of which the unpaced construction draw: {:.0} ms; per run: {:.0} layer serializations ({:.0} ms), {:.0} parses ({:.0} ms), {:.0} renders ({:.0} ms)",
        construct,
        serializes as f64 / incl,
        svg_ms / incl,
        parses as f64 / incl,
        parse_ms / incl,
        renders as f64 / incl,
        render_ms / incl,
    );
}
