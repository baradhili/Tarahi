//! Wall-clock budget harness (GitHub #221): the render_perf bench's
//! scenarios — open+settle, idle cached frames, a shape drag, a
//! resize-commit, a zoom sweep — timed median-of-K in WALL CLOCK
//! instead of stage counters, with `/proc/loadavg` noise detection.
//! The counter gates stay the CI contract; this layer reports
//! milliseconds and enforces budgets that are opt-in and RELATIVE to
//! a recorded baseline run — numbers are host-specific, so nothing
//! absolute is ever asserted (a DesignCraft-style flat 16 ms gate
//! does not transplant between machines).
//!
//! Under the sync seam like the counter bench (the shared `mount`
//! pins it): the same pipeline, and medians comparable across runs of
//! this harness. Informational by default; run with
//! `cargo test -p dc-ui --release --test perf_budget -- --ignored --test-threads=1 --nocapture`.
//!
//! ```text
//! record:  DC_PERF_SAVE_BASELINE=perf-gui.json cargo test -p dc-ui --release --test perf_budget -- --ignored --test-threads=1 --nocapture
//! drift:   DC_PERF_BASELINE=perf-gui.json      (same command — reports per-scenario deltas)
//! enforce: DC_PERF_BASELINE=perf-gui.json DC_PERF_STRICT=1   (same command — asserts)
//! ```
//!
//! `--test-threads=1` because this binary now carries TWO ignored
//! suites (#221's default set and #593's scale set) and libtest runs
//! them in parallel by default: the stage counters are process-global
//! (the resize sample asserts an exact `renders == 1`), and two
//! wall-clock suites measuring at once load each other's timings —
//! the same class as #590's render_perf recipe. The suites also take
//! a lock below, so a stray parallel invocation serializes instead of
//! corrupting either measurement.
//!
//! `DC_PERF_RUNS` (default 5) tunes the runs per median,
//! `DC_PERF_MARGIN` (default 1.25) the budget multiplier, and
//! `DC_PERF_LOAD_THRESHOLD` (default 1.0, normalized by cpu count)
//! the noise gate. Record and enforce at the same fixture size (500
//! shapes below) — a baseline is only comparable to a run of the same
//! scenario set.
//!
//! GitHub #593 adds a second, deliberately slower test in this file —
//! the zoom-out sweep and idle at REAL scale (the n=2000 page, or a
//! local drawing via `DC_PERF_DOC`), pricing #591's floor-class
//! crossing cost in wall clock; the raster_async binary carries the
//! same issue's async crossing-window profile (the real pool, real
//! pacing). Both ride the same env and baseline contract as this
//! file's default suite — one baseline file per host, merged by
//! scenario name on save (`dc::perf::save_baseline`).

use dc::perf;
use dc_ui::app::App;

mod common;
use common::{env_or, many_shape_fixture, mount, perf_doc, press, pump_settled, release};

/// Serializes this binary's two wall-clock suites: the stage counters
/// are process-global and the default suite asserts exact per-commit
/// counts (the resize sample's `renders == 1`), so overlapping the two
/// — libtest runs `--ignored` tests in parallel by default — would
/// both smear those asserts and load each other's timings. The
/// documented recipe passes `--test-threads=1` (#590's class); this
/// lock makes the ordering a guarantee rather than a convention.
static SUITE_ORDER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The harness env (`DC_PERF_RUNS` / `DC_PERF_LOAD_THRESHOLD` /
/// `DC_PERF_MARGIN`), validated — the CLI's perf_cmd rejects these; a
/// deliberate harness run deserves the same refusal BEFORE minutes of
/// measurement, not a silently invalidated one — runs=0 reports zero
/// while measuring one, a NaN threshold disables noise detection
/// entirely, and an infinite margin admits any regression.
fn validated_env() -> (usize, f64, f64) {
    let runs = env_or("DC_PERF_RUNS", 5usize);
    let load_threshold = env_or("DC_PERF_LOAD_THRESHOLD", 1.0f64);
    let margin = env_or("DC_PERF_MARGIN", 1.25f64);
    assert!(runs >= 1, "DC_PERF_RUNS must be at least 1, got {runs}");
    assert!(
        load_threshold.is_finite() && load_threshold >= 0.0,
        "DC_PERF_LOAD_THRESHOLD must be a finite non-negative number, got {load_threshold}"
    );
    assert!(
        margin.is_finite() && margin > 0.0,
        "DC_PERF_MARGIN must be a finite positive number, got {margin}"
    );
    (runs, load_threshold, margin)
}

#[test]
#[ignore = "wall-clock budget harness (#221); run with --release --ignored --test-threads=1 --nocapture; budgets via DC_PERF_BASELINE/DC_PERF_STRICT"]
fn wall_clock_scenarios_median_of_k_with_noise_detection() {
    // Hold the suite-order lock for the whole measurement (see
    // SUITE_ORDER): a parallel `--ignored` run of the scale test below
    // would share these process-global counters and this machine's
    // load. Poisoned just means the other suite panicked — measure on.
    let _suite = SUITE_ORDER.lock().unwrap_or_else(|p| p.into_inner());
    let (runs, load_threshold, margin) = validated_env();
    let bench = perf::Bench {
        runs,
        load_threshold,
    };

    let tmp = tempfile::tempdir().unwrap();
    // n=500, the flatness gate's default-suite leg size — per-frame
    // costs dominate noise, and the whole harness stays minutes-free
    // in release. The baseline must be recorded at the same n.
    const N_SHAPES: usize = 500;
    let path = many_shape_fixture(tmp.path(), N_SHAPES, 4);
    println!(
        "== wall-clock budgets (GitHub #221) — host: {}, {N_SHAPES} shapes, {} runs/scenario (+1 warm-up, untimed) ==",
        perf::hostname(),
        bench.runs
    );

    let mut samples = Vec::new();

    // --- open + fit-settle: the whole cold-open cost, a fresh
    //     harness per run (the closure IS the measured work) ---
    samples.push(
        perf::bench("open+settle", &bench, || {
            let mut h = mount(App::with_doc(&path));
            pump_settled(&mut h);
            Ok(())
        })
        .unwrap(),
    );

    // --- the interaction scenarios share one settled harness; each
    //     run times only its own window ---
    let mut h = mount(App::with_doc(&path));
    pump_settled(&mut h);

    samples.push(
        perf::bench("idle x20", &bench, || {
            for _ in 0..20 {
                h.run();
            }
            Ok(())
        })
        .unwrap(),
    );

    // --- drag: press, 8 preview moves, release (the commit frame
    //     included). Directions alternate run-to-run so the center
    //     shape stays under the canvas-center press forever — a MOVE
    //     commit re-renders nothing (#90), so the cost class is
    //     direction-invariant. ---
    let mut run_no = 0u32;
    samples.push(
        perf::bench("drag-move x8", &bench, || {
            run_no += 1;
            let sign = if run_no % 2 == 1 { 1.0 } else { -1.0 };
            let center = h.state().debug_canvas_rect().center();
            press(&mut h, center);
            for k in 1..=8u32 {
                h.hover_at(center + egui::vec2(k as f32 * 4.0 * sign, -(k as f32 * 3.0) * sign));
                h.run();
            }
            release(&mut h, center + egui::vec2(32.0 * sign, -24.0 * sign));
            Ok(())
        })
        .unwrap(),
    );

    // --- resize: the top-right handle, 4 preview moves, the release
    //     commit's full-page re-raster. Directions alternate
    //     run-to-run (the drag scenario's pattern): every grow is
    //     undone by the next shrink, so the shape oscillates between
    //     two bounded sizes — the measured work stays the same
    //     whatever DC_PERF_RUNS is, and the handle never leaves the
    //     canvas. Every sample asserts its commit through the stage
    //     counters (the flatness gate's own signal — one layer
    //     re-render per resize), so a sample that silently stopped
    //     resizing fails the run instead of timing hover-only frames.
    //     ---
    let mut resize_run_no = 0u32;
    samples.push(
        perf::bench("resize x4", &bench, || {
            resize_run_no += 1;
            let sign = if resize_run_no % 2 == 1 { 1.0 } else { -1.0 };
            h.state()
                .debug_sel()
                .expect("shape selected after the drag");
            let corners = h
                .state()
                .debug_sel_corners()
                .expect("handles for selection");
            let counters_before = dc_ui::perf::snapshot();
            press(&mut h, corners[1]);
            for k in 1..=4u32 {
                h.hover_at(
                    corners[1] + egui::vec2(k as f32 * 8.0 * sign, -(k as f32 * 5.0) * sign),
                );
                h.run();
            }
            release(&mut h, corners[1] + egui::vec2(32.0 * sign, -20.0 * sign));
            let renders = dc_ui::perf::diff(&counters_before, &dc_ui::perf::snapshot())
                .into_iter()
                .find(|s| s.stage == "page/render")
                .map(|s| s.count)
                .unwrap_or(0);
            assert_eq!(
                renders, 1,
                "every resize sample must commit its resize (one layer re-render)"
            );
            Ok(())
        })
        .unwrap(),
    );

    // --- zoom sweep: every run sweeps 2.0 → 1.25 → … → 2.0 (five
    //     settled crossings, tree reuse — the counter gate's
    //     parse-zero twin); the warm-up run leaves the harness at
    //     2.0, so every timed run starts from the same zoom. ---
    samples.push(
        perf::bench("zoom sweep x4", &bench, || {
            for &z in &[1.25f32, 1.5, 1.75, 2.0] {
                h.state_mut().set_zoom_for_test(z);
                // The changed frame counts settle=0; the re-bucket
                // posts on the fourth frame (settle = SETTLE_FRAMES).
                for _ in 0..4 {
                    h.run();
                }
            }
            Ok(())
        })
        .unwrap(),
    );

    // --- report ---
    report_and_enforce(&samples, margin);
}

/// The report + opt-in baseline/strict tail every scenario set in
/// this file shares (the #221 contract): medians to stdout, then the
/// baseline compare/save/enforce dance. The comparison baseline
/// loads BEFORE the save, not after: a run that records and enforces
/// against the SAME file must compare against the PREVIOUS run's
/// medians, never against its own.
fn report_and_enforce(samples: &[perf::ScenarioResult], margin: f64) {
    for s in samples {
        let noise = if s.noisy { "  NOISY" } else { "" };
        println!(
            "{:<26} median {:>9.1} ms  min {:>9.1} ms  max {:>9.1} ms{noise}",
            s.name, s.median_ms, s.min_ms, s.max_ms
        );
    }

    let baseline = std::env::var("DC_PERF_BASELINE")
        .map(|base| {
            let baseline = perf::load_baseline(std::path::Path::new(&base)).unwrap();
            println!(
                "baseline: host {}, recorded {}",
                baseline.host,
                perf::unix_to_utc_string(baseline.recorded_unix)
            );
            baseline
        })
        .ok();

    if let Ok(out) = std::env::var("DC_PERF_SAVE_BASELINE") {
        perf::save_baseline(std::path::Path::new(&out), samples).unwrap();
        println!("baseline written to {out} ({} scenarios)", samples.len());
    }

    let strict = std::env::var("DC_PERF_STRICT").is_ok_and(|v| v == "1");
    if strict && baseline.is_none() {
        panic!("DC_PERF_STRICT=1 requires DC_PERF_BASELINE — there is nothing to enforce without a recorded run (the CLI's --strict requires --baseline for the same reason)");
    }

    match baseline {
        Some(baseline) => {
            let budgets = perf::budgets(samples, &baseline, margin);
            for b in &budgets {
                match (b.baseline_ms, b.over_pct()) {
                    (Some(base_ms), Some(pct)) => println!(
                        "{:<26} {:>9.1} ms vs baseline {:>9.1} ms — {pct:+.1}% OVER budget (×{})",
                        b.name, b.median_ms, base_ms, b.margin
                    ),
                    (Some(base_ms), None) => println!(
                        "{:<26} {:>9.1} ms vs baseline {:>9.1} ms — within ×{}",
                        b.name, b.median_ms, base_ms, b.margin
                    ),
                    (None, _) => println!(
                        "{:<26} {:>9.1} ms — no baseline entry (re-record over this scenario set)",
                        b.name, b.median_ms
                    ),
                }
            }
            if strict {
                let failures = perf::strict_failures(&budgets);
                assert!(
                    failures.is_empty(),
                    "wall-clock budget failures:\n  {}",
                    failures.join("\n  ")
                );
                println!("strict budgets: all scenarios within ×{margin} on a quiet machine");
            }
        }
        None => println!("no DC_PERF_BASELINE set — informational only"),
    }
}

/// The #591 zoom-out sweep's step list (GitHub #593): ×`factor`
/// steps from `from` (100 %) down until a step first lands at or
/// below `floor` (a quarter of Fit Page) — the shape of the #355
/// post-merge verification sweep whose ×2 wall-time datum this issue
/// measures. Pure so the shape itself is unit-pinned (see
/// [`sweep_steps_pin_the_591_shape`]); the caller asserts a non-empty
/// list with document context.
fn zoom_out_sweep_steps(from: f32, floor: f32, factor: f32) -> Vec<f32> {
    assert!(
        (0.0..1.0).contains(&factor),
        "sweep factor {factor} is not a zoom-out step"
    );
    assert!(from > 0.0, "sweep start {from} is not a zoom");
    let mut steps = Vec::new();
    let mut z = from;
    while z > floor {
        z *= factor;
        steps.push(z);
    }
    steps
}

/// Informational stage-counter context for one scenario's bench call:
/// the wall clock is the datum, the counters say what it bought —
/// averaged per run over runs + the untimed warm-up (which does the
/// same work: every run starts from the zoom the previous run ended
/// on). The serialize (`page/svg`) and upload spans sit in the layer
/// loop on the UI thread; resolve/parse/render run inside the raster
/// pool's jobs — under this file's sync seam they all run inline, and
/// the split is what the real app pays per thread.
fn print_counter_context(name: &str, before: &[dc_ui::perf::Stat], runs_incl_warmup: usize) {
    let d = dc_ui::perf::diff(before, &dc_ui::perf::snapshot());
    let per = |stage: &str| {
        d.iter()
            .find(|s| s.stage == stage)
            .map(|s| {
                (
                    s.count as f64 / runs_incl_warmup as f64,
                    s.ns as f64 / 1e6 / runs_incl_warmup as f64,
                )
            })
            .unwrap_or((0.0, 0.0))
    };
    let (serializes, svg_ms) = per("page/svg");
    let (parses, parse_ms) = per("page/parse");
    let (renders, render_ms) = per("page/render");
    let (uploads, upload_ms) = per("page/upload");
    println!(
        "   [{name}] per run: {serializes:.0} layer serializations ({svg_ms:.0} ms), {parses:.0} parses ({parse_ms:.0} ms), {renders:.0} renders ({render_ms:.0} ms), {uploads:.0} uploads ({upload_ms:.0} ms)"
    );
}

/// The #593 scale layer over this harness: the post-#591 zoom-out
/// sweep and settled idle on a real-size page, under the same #221
/// contract as the default suite above (median-of-K, loadavg noise
/// gate, opt-in relative budgets through the same env). The sweep is
/// the #591 verification's shape — 100 % down to a quarter of Fit
/// Page in ×0.89 steps, four frames per step — so every half-octave
/// stroke-floor class it crosses re-serializes and re-parses each
/// floored layer exactly once (the accepted #355 trade; this prices
/// it in wall clock at scale instead of arguing about it). Idle is
/// the retracted #593 idle datum's honest twin: settled frames at
/// scale, priced per 20.
///
/// Each sweep run first jumps back to 100 % — one settled crossing —
/// so every timed run does identical work from the same zoom; that
/// jump is inside the window (documented, and averaged into the
/// counter context printed under the medians).
///
/// The document is the n=2000 many-shape page by default (the n=500
/// default suite above stays the quick layer); `DC_PERF_DOC=<path>`
/// points these scenarios at a local drawing instead — the real
/// network drawings behind #593's numbers are unshareable, so the
/// harness measures them by path. Scenario names carry the document
/// label (file stem plus a content fingerprint), so a baseline
/// recorded over one document never silently budgets another. This
/// test is minutes at the default runs, not seconds — that is the
/// point of a real-size leg.
#[test]
#[ignore = "wall-clock budget harness (#593); run with --release --ignored --test-threads=1 --nocapture; the scale scenarios are minutes at default runs"]
fn zoom_out_sweep_and_idle_at_scale() {
    // Same suite-order lock as the default suite above (see
    // SUITE_ORDER).
    let _suite = SUITE_ORDER.lock().unwrap_or_else(|p| p.into_inner());
    let (runs, load_threshold, margin) = validated_env();
    let bench = perf::Bench {
        runs,
        load_threshold,
    };

    let tmp = tempfile::tempdir().unwrap();
    const N_SHAPES: usize = 2000;
    let (label, path) = perf_doc(tmp.path(), N_SHAPES);
    println!(
        "== #593 scale scenarios — host: {}, doc: {} ({}) ==",
        perf::hostname(),
        label,
        path.display()
    );

    let mut h = mount(App::with_doc(&path));
    // First validation (PR #595 review): a `DC_PERF_DOC` that exists
    // but fails to parse leaves the app on the start screen — refuse
    // to measure that as a scenario.
    assert!(
        h.state().debug_doc_open(),
        "DC_PERF_DOC={:?} did not open — the scenarios refuse to measure the start screen",
        path
    );
    pump_settled(&mut h);

    let mut samples = Vec::new();

    // --- idle at scale: the retracted #593 datum, priced honestly —
    //     fully settled frames, nothing but the shell redraws. ---
    let counters = dc_ui::perf::snapshot();
    samples.push(
        perf::bench(&format!("idle x20 [{label}]"), &bench, || {
            for _ in 0..20 {
                h.run();
            }
            Ok(())
        })
        .unwrap(),
    );
    print_counter_context(&format!("idle x20 [{label}]"), &counters, bench.runs + 1);

    // --- the #591 zoom-out sweep. The stop is a quarter of the fit
    //     zoom (clamped at the zoom control's own 0.1 floor, so a
    //     drawing whose quarter-fit sits below it sweeps to the same
    //     place the real app stops). Four frames per step: the
    //     changed frame, SETTLE_FRAMES stable ones, and the frame the
    //     re-bucket posts on — each step settles, exactly the
    //     verification harness's cadence. ---
    let fit = h.state().debug_zoom();
    let stop = (fit * 0.25).max(0.1);
    let steps = zoom_out_sweep_steps(1.0, stop, 0.89);
    assert!(
        !steps.is_empty(),
        "quarter-fit ({:.3}) is at or above 100 % — nothing for this document's zoom-out sweep to cross",
        fit * 0.25
    );
    println!(
        "sweep: fit zoom {:.3}, stop {:.3}, {} steps of ×0.89 (a floor-class crossing roughly every 3)",
        fit,
        stop,
        steps.len()
    );
    let counters = dc_ui::perf::snapshot();
    samples.push(
        perf::bench(
            &format!("zoom-out sweep x{} [{label}]", steps.len()),
            &bench,
            || {
                // Return to 100 % first: the run's one settled crossing,
                // identical work in every timed run (the warm-up's jump
                // from the fit zoom posts to the same class 13).
                h.state_mut().set_zoom_for_test(1.0);
                for _ in 0..4 {
                    h.run();
                }
                for &z in &steps {
                    h.state_mut().set_zoom_for_test(z);
                    for _ in 0..4 {
                        h.run();
                    }
                }
                Ok(())
            },
        )
        .unwrap(),
    );
    print_counter_context(
        &format!("zoom-out sweep x{} [{label}]", steps.len()),
        &counters,
        bench.runs + 1,
    );

    report_and_enforce(&samples, margin);
}

/// The #591 sweep shape is pinned, not incidental: a uniform ×0.89
/// cadence from 100 %, stopping at the FIRST step at or below the
/// quarter-fit floor, and an empty list when the floor already sits
/// at or above the start (the scale test refuses to measure that as a
/// sweep).
#[test]
fn sweep_steps_pin_the_591_shape() {
    let steps = zoom_out_sweep_steps(1.0, 0.15, 0.89);
    assert!(!steps.is_empty());
    assert_eq!(steps[0], 0.89);
    assert!(*steps.last().unwrap() <= 0.15, "stops at/below the floor");
    assert!(
        steps[steps.len() - 2] > 0.15,
        "the step before the last was still above the floor — the sweep stops at the first crossing"
    );
    assert!(steps.iter().all(|z| *z > 0.0));
    for w in steps.windows(2) {
        assert!((w[1] / w[0] - 0.89).abs() < 1e-4, "uniform ×0.89 cadence");
    }
    assert!(zoom_out_sweep_steps(1.0, 1.0, 0.89).is_empty());
    assert!(zoom_out_sweep_steps(0.5, 0.9, 0.89).is_empty());
}
