//! Wall-clock perf harness core (GitHub #221): median-of-K scenario
//! timing, `/proc/loadavg` noise detection, and opt-in relative
//! budgets. This is the layer the stage counters (`dc_ui::perf`,
//! `tests/render_perf.rs`) deliberately are not — the counter gates
//! stay the CI contract (they fail on behavior changes and are
//! deterministic under the sync seam); this layer answers "how many
//! milliseconds, on this machine, today", which counters cannot.
//!
//! Three pieces, shared by the `dc perf` subcommand (which runs the
//! document pipeline without the GUI shell) and the dc-ui wall-clock
//! budget test (which drives the same scenarios the counter bench
//! does, through the harness):
//!
//! 1. [`bench`] — one untimed warm-up run, then K timed runs of a
//!    closure, sampling the 1-minute load average around every timed
//!    run. A scenario whose machine was loaded flags itself
//!    ([`ScenarioResult::noisy`]) instead of silently reporting a
//!    slow median.
//! 2. [`Baseline`] — a recorded baseline run's medians as a small
//!    JSON file. Numbers are host-specific, so budgets are RELATIVE
//!    (current median ≤ baseline × margin), never absolute.
//! 3. [`budgets`] / [`strict_failures`] — the `--strict` comparison:
//!    every measured scenario must have a baseline entry, stay within
//!    the margin, and run on a quiet machine.
//!
//! Native-only like `data` (file I/O and `/proc`); dc-web's browser
//! graph keeps a perf-free dc lib.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use anyhow::{bail, Context, Result};

/// The baseline JSON's schema tag; a mismatched file is refused rather
/// than compared half-understood.
pub const BASELINE_SCHEMA: &str = "tarahi-perf-baseline/1";

/// Harness configuration for one measurement pass.
#[derive(Clone, Copy, Debug)]
pub struct Bench {
    /// Timed runs per scenario (one more untimed warm-up runs first).
    pub runs: usize,
    /// The normalized 1-minute load average (`loadavg / cpu count`)
    /// above which a scenario is flagged noisy. 1.0 = the machine's
    /// run queue at capacity.
    pub load_threshold: f64,
}

impl Default for Bench {
    fn default() -> Self {
        Self {
            runs: 5,
            load_threshold: 1.0,
        }
    }
}

/// One scenario's measurement: K per-run wall times plus the noise
/// observation gathered around them.
#[derive(Clone, Debug)]
pub struct ScenarioResult {
    /// Scenario name (`"open"`, `"drag-move x8"`, …).
    pub name: String,
    /// Per-run wall times, milliseconds, in run order.
    pub runs_ms: Vec<f64>,
    /// Median of [`runs_ms`] — the headline number.
    pub median_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
    /// The largest raw 1-minute load average seen around any timed
    /// run; `None` where `/proc/loadavg` does not exist (non-Linux).
    pub max_load1: Option<f64>,
    /// A run sampled a normalized load above the threshold — treat
    /// the median as suspect, and refuse it under `--strict`.
    pub noisy: bool,
}

impl ScenarioResult {
    /// The max load observation normalized by the CPU count — the
    /// number the threshold compares against.
    pub fn normalized_load(&self) -> Option<f64> {
        self.max_load1.map(|l| l / cpus() as f64)
    }
}

/// Run one scenario [`Bench::runs`] times with one untimed warm-up
/// first, timing each run and sampling `/proc/loadavg` around it.
///
/// The closure IS the measured work: setup a run needs but the budget
/// must not see (a fresh mount, a settle pump) belongs in a scenario
/// whose whole body is the work — an open scenario, say — while a
/// drag scenario shares a pre-settled harness across runs and times
/// only the gesture.
pub fn bench<F>(name: &str, bench: &Bench, mut run: F) -> Result<ScenarioResult>
where
    F: FnMut() -> Result<()>,
{
    // Warm-up: page cache, lazy font databases, first-fill effects —
    // everything a cold first run pays that a steady-state run does
    // not. Untimed, and its load samples are not recorded.
    run().with_context(|| format!("warm-up run of scenario {name:?}"))?;

    let runs = bench.runs.max(1);
    let mut runs_ms = Vec::with_capacity(runs);
    let mut max_load1: Option<f64> = None;
    for k in 0..runs {
        let before = load1();
        let t = Instant::now();
        run().with_context(|| format!("run {} of scenario {name:?}", k + 1))?;
        let elapsed = t.elapsed();
        let after = load1();
        for sample in [before, after].into_iter().flatten() {
            max_load1 = Some(max_load1.map_or(sample, |m| m.max(sample)));
        }
        runs_ms.push(elapsed.as_secs_f64() * 1000.0);
    }
    let noisy = max_load1
        .map(|l| l / cpus() as f64 > bench.load_threshold)
        .unwrap_or(false);
    Ok(ScenarioResult {
        name: name.to_string(),
        median_ms: median(&runs_ms),
        min_ms: runs_ms.iter().cloned().fold(f64::INFINITY, f64::min),
        max_ms: runs_ms.iter().cloned().fold(f64::NEG_INFINITY, f64::max),
        runs_ms,
        max_load1,
        noisy,
    })
}

/// Median of a non-empty sample: the middle element for odd counts,
/// the mean of the two middles for even.
pub fn median(values: &[f64]) -> f64 {
    assert!(
        !values.is_empty(),
        "median of an empty sample — bench always produces at least one run"
    );
    let mut sorted: Vec<f64> = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

/// The system's logical CPU count — the load average's denominator.
pub fn cpus() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
}

/// One sample of `/proc/loadavg`'s 1-minute average. `None` off Linux
/// (or wherever the file is absent) — noise detection simply does not
/// fire there rather than failing the harness.
pub fn load1() -> Option<f64> {
    let raw = std::fs::read_to_string("/proc/loadavg").ok()?;
    parse_loadavg(&raw)
}

/// The 1-minute average out of a `/proc/loadavg` line
/// (`"0.19 0.31 0.24 2/1837 41234"`). Pure so the format handling is
/// testable without the file.
fn parse_loadavg(line: &str) -> Option<f64> {
    line.split_whitespace()
        .next()
        .and_then(|field| field.parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

// ---------------------------------------------------------------------------
// Baselines: a recorded run's medians as one small JSON file.
// ---------------------------------------------------------------------------

/// A recorded baseline run — the medians one earlier harness pass
/// measured, plus enough metadata to say what was compared against
/// what in a report.
#[derive(Clone, Debug, PartialEq)]
pub struct Baseline {
    /// Scenario name → recorded median, milliseconds.
    pub scenarios: BTreeMap<String, f64>,
    /// Host the baseline was recorded on (`HOSTNAME`, informational).
    pub host: String,
    /// Unix seconds the baseline was recorded at (informational).
    pub recorded_unix: u64,
}

impl Baseline {
    fn to_json(&self) -> String {
        serde_json::json!({
            "schema": BASELINE_SCHEMA,
            "recorded": self.recorded_unix,
            "host": self.host,
            "scenarios": self.scenarios,
        })
        .to_string()
    }
}

/// Write one harness pass's medians as a baseline JSON file. The file
/// is the HOST's scenario→median map, shared by every suite that
/// records into it (#593: perf_budget's default and scale suites save
/// into the same path), so a save MERGES: entries whose names this
/// pass does not measure are retained verbatim from any existing
/// valid baseline, this pass's medians replace same-named entries,
/// and a missing, foreign, or malformed file starts fresh.
pub fn save_baseline(path: &Path, results: &[ScenarioResult]) -> Result<()> {
    if results.is_empty() {
        bail!("refusing to record a baseline with no scenarios");
    }
    let mut scenarios: BTreeMap<String, f64> = load_baseline(path)
        .map(|prev| {
            prev.scenarios
                .into_iter()
                .filter(|(name, _)| !results.iter().any(|r| &r.name == name))
                .collect()
        })
        .unwrap_or_default();
    for r in results {
        scenarios.insert(r.name.clone(), r.median_ms);
    }
    let baseline = Baseline {
        scenarios,
        host: hostname(),
        recorded_unix: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    std::fs::write(path, baseline.to_json() + "\n")
        .with_context(|| format!("writing baseline {}", path.display()))
}

/// Load a baseline JSON written by [`save_baseline`]; a foreign or
/// malformed file is an error naming the file, not silent data.
pub fn load_baseline(path: &Path) -> Result<Baseline> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("reading baseline {}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&raw)
        .with_context(|| format!("parsing baseline {}", path.display()))?;
    if value["schema"].as_str() != Some(BASELINE_SCHEMA) {
        bail!(
            "{} is not a {BASELINE_SCHEMA} baseline (schema field {:?})",
            path.display(),
            value["schema"].as_str().unwrap_or("(absent)")
        );
    }
    let scenarios = value["scenarios"]
        .as_object()
        .with_context(|| format!("baseline {} has no scenarios object", path.display()))?;
    let mut map = BTreeMap::new();
    for (name, ms) in scenarios {
        let ms = ms.as_f64().with_context(|| {
            format!(
                "baseline {}: scenario {name:?} is not a number",
                path.display()
            )
        })?;
        if !ms.is_finite() || ms < 0.0 {
            bail!(
                "baseline {}: scenario {name:?} median {ms} is not a usable time",
                path.display()
            );
        }
        map.insert(name.clone(), ms);
    }
    if map.is_empty() {
        bail!("baseline {} records no scenarios", path.display());
    }
    Ok(Baseline {
        scenarios: map,
        host: value["host"].as_str().unwrap_or("unknown").to_string(),
        recorded_unix: value["recorded"].as_u64().unwrap_or(0),
    })
}

/// `HOSTNAME` when the environment carries it (the counter bench's
/// convention), a placeholder otherwise.
pub fn hostname() -> String {
    std::env::var("HOSTNAME").unwrap_or_else(|_| "unknown".into())
}

// ---------------------------------------------------------------------------
// Budgets: the --strict comparison. Relative, never absolute.
// ---------------------------------------------------------------------------

/// One scenario's budget outcome against a baseline.
#[derive(Clone, Debug, PartialEq)]
pub struct Budget {
    pub name: String,
    /// This run's median, milliseconds.
    pub median_ms: f64,
    /// The baseline's recorded median; `None` when the baseline has
    /// no entry for this scenario.
    pub baseline_ms: Option<f64>,
    /// The margin the comparison used (a budget is
    /// `baseline × margin`).
    pub margin: f64,
    /// `Some(false)` when the median exceeded the budget; `None` with
    /// no baseline entry.
    pub within: Option<bool>,
    /// The scenario ran on a loaded machine — a strict failure
    /// regardless of the median.
    pub noisy: bool,
}

impl Budget {
    /// How far over the budget the median landed, percent of the
    /// budget (`150` = 1.5×). `None` when within budget or
    /// unmeasurable.
    pub fn over_pct(&self) -> Option<f64> {
        let (base, margin) = (self.baseline_ms?, self.margin);
        let budget = base * margin;
        let over = (self.median_ms - budget) / budget * 100.0;
        (over > 0.0).then_some(over)
    }
}

/// Compare a harness pass against a recorded baseline, scenario by
/// scenario: within = median ≤ baseline × margin.
pub fn budgets(results: &[ScenarioResult], baseline: &Baseline, margin: f64) -> Vec<Budget> {
    results
        .iter()
        .map(|r| {
            let baseline_ms = baseline.scenarios.get(&r.name).copied();
            Budget {
                name: r.name.clone(),
                median_ms: r.median_ms,
                baseline_ms,
                margin,
                within: baseline_ms.map(|b| r.median_ms <= b * margin),
                noisy: r.noisy,
            }
        })
        .collect()
}

/// The `--strict` failure list, human-readable, one line per failure:
/// a median over budget, a loaded machine, or a measured scenario the
/// baseline does not cover (an empty list is a pass). Strict budgets
/// are opt-in precisely because they need a quiet machine and a
/// current baseline — this is the deliberate-enforcement gate, not a
/// CI contract like the counter gates.
pub fn strict_failures(budgets: &[Budget]) -> Vec<String> {
    let mut failures = Vec::new();
    for b in budgets {
        if b.noisy {
            failures.push(format!(
                "{}: machine was loaded while measuring (normalized load above the threshold) — the median is not enforceable",
                b.name
            ));
        }
        match (b.baseline_ms, b.within) {
            (None, _) => failures.push(format!(
                "{}: no baseline entry — re-record the baseline over the same scenario set",
                b.name
            )),
            (Some(base), Some(false)) => failures.push(format!(
                "{}: {:.1} ms exceeds the budget {:.1} ms (baseline {:.1} ms × {:.2}){}",
                b.name,
                b.median_ms,
                base * b.margin,
                base,
                b.margin,
                b.over_pct()
                    .map(|p| format!(" — {p:.1}% over"))
                    .unwrap_or_default()
            )),
            _ => {}
        }
    }
    failures
}

/// A unix timestamp as `YYYY-MM-DD HH:MM UTC`, for baseline reports
/// (days-from-civil, Howard Hinnant's algorithm; no date dependency).
pub fn unix_to_utc_string(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Civil date from a count of days since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- median ---

    #[test]
    fn median_takes_the_middle_element_for_odd_counts() {
        assert_eq!(median(&[3.0]), 3.0);
        assert_eq!(median(&[5.0, 1.0, 3.0]), 3.0);
        assert_eq!(median(&[9.0, 1.0, 7.0, 3.0, 5.0]), 5.0);
    }

    #[test]
    fn median_averages_the_two_middles_for_even_counts() {
        assert_eq!(median(&[1.0, 3.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
    }

    #[test]
    fn median_ignores_input_order() {
        let a = median(&[10.0, 20.0, 30.0, 40.0, 50.0]);
        let b = median(&[50.0, 10.0, 40.0, 20.0, 30.0]);
        assert_eq!(a, b);
    }

    // --- loadavg parsing ---

    #[test]
    fn parse_loadavg_reads_the_one_minute_field() {
        assert_eq!(parse_loadavg("0.19 0.31 0.24 2/1837 41234"), Some(0.19));
        assert_eq!(parse_loadavg("2.50 1.00 0.50 1/5 999\n"), Some(2.5));
        assert_eq!(parse_loadavg("0.00 0.00 0.00 1/421 8123"), Some(0.0));
    }

    #[test]
    fn parse_loadavg_rejects_garbage_and_empty() {
        assert_eq!(parse_loadavg(""), None);
        assert_eq!(parse_loadavg("none 0.1 0.1"), None);
        assert_eq!(parse_loadavg("nan 0.1 0.1"), None);
    }

    #[test]
    fn load1_agrees_with_the_parser_on_this_machine_or_is_absent() {
        // Wherever /proc/loadavg exists it must parse; where it does
        // not (non-Linux) the harness runs without noise detection.
        match std::fs::read_to_string("/proc/loadavg") {
            Ok(raw) => assert!(load1().is_some(), "a real loadavg line parses: {raw:?}"),
            Err(_) => assert_eq!(load1(), None),
        }
    }

    // --- bench: warm-up excluded, K runs recorded, noise flagged ---

    /// A bench config that can never fire noise detection (the
    /// threshold sits above any real load observation).
    fn quiet_bench(runs: usize) -> Bench {
        Bench {
            runs,
            load_threshold: f64::MAX,
        }
    }

    #[test]
    fn bench_records_exactly_k_runs_and_the_warmup_is_untimed() {
        let mut calls = 0u32;
        let r = bench("counting", &quiet_bench(3), || {
            calls += 1;
            Ok(())
        })
        .unwrap();
        // 1 warm-up + 3 timed runs.
        assert_eq!(calls, 4);
        assert_eq!(r.runs_ms.len(), 3);
        assert_eq!(r.name, "counting");
        assert!(!r.noisy);
        assert_eq!(r.median_ms, median(&r.runs_ms));
        assert!(r.runs_ms.iter().all(|ms| *ms >= 0.0));
    }

    #[test]
    fn bench_propagates_a_failing_run_with_context() {
        let mut first = true;
        let err = bench("failing", &quiet_bench(2), || {
            if first {
                first = false; // the warm-up succeeds
                Ok(())
            } else {
                bail!("boom")
            }
        })
        .unwrap_err();
        assert!(
            err.to_string().contains("run 1 of scenario \"failing\""),
            "{err}"
        );
    }

    #[test]
    fn bench_flags_a_loaded_machine_above_the_threshold() {
        // The threshold is normalized load; 0 CPUs cannot happen
        // (cpus() floors at 1), so a threshold of 0.0 fires on ANY
        // positive load observation. An idle host can legitimately
        // report 0.00 — a valid observation that stays under a strict
        // `>` — so the test asserts the RELATION, not positivity. On
        // /proc/loadavg-less hosts max_load1 is None, which never
        // flags (documented behavior).
        let r = bench(
            "always-noisy",
            &Bench {
                runs: 1,
                load_threshold: 0.0,
            },
            || Ok(()),
        )
        .unwrap();
        match r.max_load1 {
            Some(l) => {
                assert_eq!(
                    r.noisy,
                    l > 0.0,
                    "load {l} must flag only strictly above threshold 0.0"
                );
                assert_eq!(r.normalized_load(), Some(l / cpus() as f64));
            }
            None => assert!(!r.noisy, "no loadavg observation — no noise flag"),
        }
    }

    // --- baselines ---

    #[test]
    fn baseline_round_trips_through_json() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.json");
        let results = vec![
            ScenarioResult {
                name: "open".into(),
                runs_ms: vec![10.0, 12.0, 11.0],
                median_ms: 11.0,
                min_ms: 10.0,
                max_ms: 12.0,
                max_load1: Some(0.5),
                noisy: false,
            },
            ScenarioResult {
                name: "render-svg".into(),
                runs_ms: vec![40.0, 44.0, 42.0],
                median_ms: 42.0,
                min_ms: 40.0,
                max_ms: 44.0,
                max_load1: None,
                noisy: false,
            },
        ];
        save_baseline(&path, &results).unwrap();
        let loaded = load_baseline(&path).unwrap();
        let mut expected = BTreeMap::new();
        expected.insert("open".to_string(), 11.0);
        expected.insert("render-svg".to_string(), 42.0);
        assert_eq!(loaded.scenarios, expected);
        assert!(!loaded.host.is_empty());
    }

    #[test]
    fn load_baseline_refuses_foreign_and_malformed_files() {
        let tmp = tempfile::tempdir().unwrap();
        let foreign = tmp.path().join("foreign.json");
        std::fs::write(&foreign, "{\"schema\":\"other-tool/9\",\"scenarios\":{}}").unwrap();
        assert!(load_baseline(&foreign).is_err());
        let garbage = tmp.path().join("garbage.json");
        std::fs::write(&garbage, "not json").unwrap();
        assert!(load_baseline(&garbage).is_err());
        let empty = tmp.path().join("empty.json");
        std::fs::write(&empty, "{\"schema\":\"tarahi-perf-baseline/1\",\"recorded\":0,\"host\":\"h\",\"scenarios\":{}}").unwrap();
        assert!(load_baseline(&empty).is_err(), "no scenarios recorded");
    }

    #[test]
    fn load_baseline_rejects_non_numeric_and_negative_medians() {
        let tmp = tempfile::tempdir().unwrap();
        let bad = tmp.path().join("bad.json");
        std::fs::write(
            &bad,
            "{\"schema\":\"tarahi-perf-baseline/1\",\"recorded\":0,\"host\":\"h\",\"scenarios\":{\"open\":\"fast\"}}",
        )
        .unwrap();
        assert!(load_baseline(&bad).is_err());
        let negative = tmp.path().join("neg.json");
        std::fs::write(
            &negative,
            "{\"schema\":\"tarahi-perf-baseline/1\",\"recorded\":0,\"host\":\"h\",\"scenarios\":{\"open\":-1.0}}",
        )
        .unwrap();
        assert!(load_baseline(&negative).is_err());
    }

    // --- save merges: one baseline file is the host's map across
    //     suites (#593's scale suite and #221's default suite share a
    //     path; a replacing save would silently drop the first suite's
    //     entries and fail the next strict run) ---

    #[test]
    fn save_baseline_merges_suites_into_one_host_map() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.json");
        save_baseline(&path, &[result("open", 10.0, false)]).unwrap();
        save_baseline(
            &path,
            &[result("zoom-out sweep x19 [n2000]", 8000.0, false)],
        )
        .unwrap();
        let loaded = load_baseline(&path).unwrap();
        assert_eq!(loaded.scenarios.get("open"), Some(&10.0));
        assert_eq!(
            loaded.scenarios.get("zoom-out sweep x19 [n2000]"),
            Some(&8000.0)
        );

        // A re-record replaces same-named entries and keeps foreign ones.
        save_baseline(&path, &[result("open", 12.0, false)]).unwrap();
        let loaded = load_baseline(&path).unwrap();
        assert_eq!(loaded.scenarios.get("open"), Some(&12.0));
        assert_eq!(
            loaded.scenarios.get("zoom-out sweep x19 [n2000]"),
            Some(&8000.0)
        );
    }

    #[test]
    fn save_baseline_starts_fresh_over_a_foreign_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("b.json");
        std::fs::write(&path, "not json").unwrap();
        save_baseline(&path, &[result("open", 10.0, false)]).unwrap();
        let loaded = load_baseline(&path).unwrap();
        assert_eq!(loaded.scenarios.len(), 1);
        assert_eq!(loaded.scenarios.get("open"), Some(&10.0));
    }

    // --- budgets / strict ---

    fn result(name: &str, median_ms: f64, noisy: bool) -> ScenarioResult {
        ScenarioResult {
            name: name.into(),
            runs_ms: vec![median_ms],
            median_ms,
            min_ms: median_ms,
            max_ms: median_ms,
            max_load1: None,
            noisy,
        }
    }

    fn baseline(entries: &[(&str, f64)]) -> Baseline {
        Baseline {
            scenarios: entries.iter().map(|(n, ms)| (n.to_string(), *ms)).collect(),
            host: "test".into(),
            recorded_unix: 0,
        }
    }

    #[test]
    fn budgets_pass_within_the_margin_and_fail_over_it() {
        let base = baseline(&[("open", 100.0)]);
        let b = budgets(&[result("open", 120.0, false)], &base, 1.25);
        assert_eq!(b[0].within, Some(true), "120 ≤ 100 × 1.25 = 125");
        let b = budgets(&[result("open", 126.0, false)], &base, 1.25);
        assert_eq!(b[0].within, Some(false), "126 > 125");
        assert_eq!(b[0].over_pct(), Some(0.8), "126 vs budget 125");
    }

    #[test]
    fn strict_fails_on_over_margin_missing_entry_and_noise() {
        let base = baseline(&[("open", 100.0), ("render-svg", 8.0)]);
        let bs = budgets(
            &[
                result("open", 200.0, false),     // over the 125 ms budget
                result("render-svg", 10.0, true), // within budget, noisy machine
                result("export-png", 5.0, false), // no baseline entry
            ],
            &base,
            1.25,
        );
        let failures = strict_failures(&bs);
        assert_eq!(failures.len(), 3, "{failures:?}");
        assert!(failures
            .iter()
            .any(|f| f.contains("open") && f.contains("200.0 ms")));
        assert!(failures
            .iter()
            .any(|f| f.contains("render-svg") && f.contains("loaded")));
        assert!(failures
            .iter()
            .any(|f| f.contains("export-png") && f.contains("no baseline entry")));
    }

    #[test]
    fn strict_passes_clean_scenarios_within_margin() {
        let base = baseline(&[("open", 100.0), ("save", 50.0)]);
        let bs = budgets(
            &[result("open", 124.0, false), result("save", 10.0, false)],
            &base,
            1.25,
        );
        assert!(strict_failures(&bs).is_empty(), "{bs:?}");
    }

    // --- timestamp rendering ---

    #[test]
    fn unix_zero_is_the_epoch_start() {
        assert_eq!(unix_to_utc_string(0), "1970-01-01 00:00 UTC");
        assert_eq!(unix_to_utc_string(86_399), "1970-01-01 23:59 UTC");
        assert_eq!(unix_to_utc_string(86_400), "1970-01-02 00:00 UTC");
    }

    #[test]
    fn unix_dates_survive_a_leap_year_boundary() {
        // 2024 is a leap year: 2024-02-29 00:00 UTC is day 19723
        // (1709164800 s). Verify through the day count, not a magic
        // constant: 1970-01-01 + 54 years incl. 13 leap days to
        // 2024-01-01 is 19723 - 59 = ... derive instead: the date is
        // reproducible from the seconds below by construction.
        let secs: u64 = 1_709_164_800; // 2024-02-29T00:00:00Z
        let s = unix_to_utc_string(secs);
        assert!(s.starts_with("2024-02-29"), "{s}");
        let next_day = unix_to_utc_string(secs + 86_400);
        assert!(next_day.starts_with("2024-03-01"), "{next_day}");
    }
}
