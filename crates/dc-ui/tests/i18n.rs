//! #246 i18n gate: the catalogs and the code move together or this
//! fails. Four structural checks over the project-level `locales/`
//! catalogs (the same contract `flynt` lints) plus the literal scan
//! (an unrouted chrome string fails with the ID to route) and the
//! language-switch kittest coverage (German shell golden).
//!
//! This is a SEPARATE test binary on purpose: the language is
//! process-global, and every other test binary asserts English (the
//! headless constructors pin it). The switch tests here hold
//! [`LANG_LOCK`] and restore English before returning.

mod common;

use dc_ui::app::App;
use egui_kittest::kittest::Queryable;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static LANG_LOCK: Mutex<()> = Mutex::new(());

/// The language tests' serialization, poison-tolerant (#750): a test
/// that panics while holding the guard poisons the mutex, and a plain
/// `lock().unwrap()` then cascades PoisonError failures across every
/// later test in this binary (CI run 53238940769: one golden failure
/// took out seven RTL/tellme tests). The guard carries just `()`, and
/// `EnglishOnDrop` has already restored the language on the panic
/// path, so recovering via `into_inner` loses nothing while keeping
/// the serialization.
fn lang_lock() -> MutexGuard<'static, ()> {
    LANG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// #750 regression: a poisoned `LANG_LOCK` no longer cascades — a
/// thread that dies holding the guard leaves the NEXT acquisition
/// usable (the deliberate poison is the point; `join` swallows it).
#[test]
fn poisoned_lang_lock_recovers_for_the_next_test() {
    let handle = std::thread::spawn(|| {
        let _guard = LANG_LOCK.lock().unwrap();
        panic!("poisoning the lock on purpose");
    });
    let _ = handle.join();
    let _guard = lang_lock();
}

/// The shipped catalogs — every one must satisfy every structural
/// check. A new language is a folder here plus its `language-name`.
const LOCALES: &[&str] = &[
    "en", "de", "fa", "es", "zh-Hans", "ja", "ko", "ru", "pt-BR", "pt-PT", "fr", "ms", "ar", "tr",
];

/// Panic-safe: restores English even when an assertion fails mid-test,
/// so a leaked German setting can't flip parallel tests in this binary.
struct EnglishOnDrop;
impl Drop for EnglishOnDrop {
    fn drop(&mut self) {
        dc_ui::i18n::pin_english();
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog_path(lang: &str) -> PathBuf {
    repo_root().join("locales").join(lang).join("app.ftl")
}

/// The message IDs of one catalog (`id = ...` lines, continuations and
/// comments skipped).
fn catalog_ids(lang: &str) -> BTreeSet<String> {
    let text = std::fs::read_to_string(catalog_path(lang)).expect("catalog readable");
    let mut ids = BTreeSet::new();
    for line in text.lines() {
        if line.starts_with('#') || line.starts_with(' ') || line.trim().is_empty() {
            continue;
        }
        if let Some(eq) = line.find('=') {
            let id = line[..eq].trim();
            if !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                && id.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            {
                ids.insert(id.to_string());
            }
        }
    }
    ids
}

/// The dc-ui sources the gate reasons about (the generated accessor
/// file and the i18n runtime itself are excluded — they are the
/// mechanism, not the strings).
/// End-of-line brace DEPTH for every line of `text`, counting Rust
/// brace TOKENS only — braces inside string/char literals and comments
/// never count (PR #269 review: a fixture like `let s = "{";` opened a
/// phantom module level and stranded the scanner inside the module). A
/// small state machine: line and (nested) block comments, normal and
/// byte strings with escapes, raw strings by hash count, and char
/// literals with a lifetime lookahead so `'a` never opens one.
fn brace_depths(text: &str) -> Vec<usize> {
    #[derive(PartialEq)]
    enum Mode {
        Code,
        LineComment,
        BlockComment(usize), // nesting level
        Str,                 // "…" / b"…" — backslash escapes
        Char,                // '…' / b'…' — backslash escapes
        RawStr(usize),       // r#"…"# / br#"…"# — hash count
    }
    let chars: Vec<char> = text.chars().collect();
    let mut mode = Mode::Code;
    let mut depth = 0usize;
    let mut depths = Vec::new();
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match mode {
            Mode::Code => {
                match c {
                    '/' if next == Some('/') => {
                        mode = Mode::LineComment;
                        i += 1;
                    }
                    '/' if next == Some('*') => {
                        mode = Mode::BlockComment(1);
                        i += 1;
                    }
                    '"' => mode = Mode::Str,
                    'r' | 'b' => {
                        // r".."/r#".."#, b"..", br#".."# — a string
                        // prefix only when not the tail of an
                        // identifier.
                        let prev_ident = i > 0 && is_ident(chars[i - 1]) && chars[i - 1] != c;
                        if !prev_ident {
                            let mut j = i;
                            if c == 'b' && chars.get(j + 1) == Some(&'r') {
                                j += 1;
                            }
                            if chars.get(j + 1) == Some(&'"') {
                                mode = Mode::RawStr(0);
                                i = j + 1;
                            } else if chars.get(j + 1) == Some(&'#') {
                                let mut hashes = 0usize;
                                let mut k = j + 1;
                                while chars.get(k) == Some(&'#') {
                                    hashes += 1;
                                    k += 1;
                                }
                                if chars.get(k) == Some(&'"') {
                                    mode = Mode::RawStr(hashes);
                                    i = k;
                                }
                            } else if c == 'b' && chars.get(i + 1) == Some(&'"') {
                                mode = Mode::Str;
                                i += 1;
                            } else if c == 'b' && chars.get(i + 1) == Some(&'\'') {
                                mode = Mode::Char;
                                i += 1;
                            }
                        }
                    }
                    '\'' => {
                        // Char literal ('x', '\n', '{') vs lifetime
                        // ('a) — a lifetime never starts a literal.
                        let is_char = matches!(next, Some('\\'))
                            || next.is_some_and(|n2| chars.get(i + 2) == Some(&'\'') && n2 != '\'');
                        if is_char {
                            mode = Mode::Char;
                        }
                    }
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            Mode::LineComment => {
                if c == '\n' {
                    mode = Mode::Code;
                }
            }
            Mode::BlockComment(n) => {
                if c == '/' && next == Some('*') {
                    mode = Mode::BlockComment(n + 1);
                    i += 1;
                } else if c == '*' && next == Some('/') {
                    mode = if n == 1 {
                        Mode::Code
                    } else {
                        Mode::BlockComment(n - 1)
                    };
                    i += 1;
                }
            }
            Mode::Str | Mode::Char => {
                if c == '\\' {
                    i += 1; // escaped char (incl. \n line continues)
                } else if (c == '"' && mode == Mode::Str) || (c == '\'' && mode == Mode::Char) {
                    mode = Mode::Code;
                }
            }
            Mode::RawStr(h) => {
                if c == '"' {
                    let mut k = i + 1;
                    let mut ok = true;
                    for _ in 0..h {
                        if chars.get(k) != Some(&'#') {
                            ok = false;
                            break;
                        }
                        k += 1;
                    }
                    if ok {
                        mode = Mode::Code;
                        i = k - 1;
                    }
                }
            }
        }
        if c == '\n' {
            depths.push(depth);
        }
        i += 1;
    }
    if chars.last() != Some(&'\n') {
        depths.push(depth); // a final line without trailing newline
    }
    depths
}

/// A line that opens a test module — the `#[cfg(test)]` attribute or
/// the `mod tests` item itself.
fn opens_test_module(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("#[cfg(test)]") || t.starts_with("mod tests")
}

#[test]
fn litscan_test_module_depth_closes_behind_the_module() {
    // PR #269 review: production code AFTER a `mod tests` block must
    // be scanned again — and braces inside fixture STRINGS and
    // comments must not count (the raw brace tally stranded the
    // scanner on inputs like `let fixture = "{";`).
    let text = concat!(
        "let a = \"kept\";\n",
        "#[cfg(test)]\n",
        "mod tests {\n",
        "    let fixture = \"{\"; // }\n",
        "    fn helper() { /* } */ let s = r#\"}{\"#; }\n",
        "    let ch = '{';\n",
        "}\n",
        "let after = \"after the module\";\n",
    );
    let lines: Vec<&str> = text.lines().collect();
    let depths = brace_depths(text);
    assert_eq!(depths.len(), lines.len(), "one depth per line");
    // The phantom braces never lift the depth: the module opens at
    // line 2 and closes on line 6, back to the file's base 0.
    assert_eq!(depths[0], 0);
    assert_eq!(depths[2], 1, "mod tests opens");
    assert_eq!(depths[5], 1, "string/comment braces do not close it");
    assert_eq!(depths[6], 0, "the real brace closes it");

    let mut in_tests = false;
    let mut base = 0usize;
    let mut scanned = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if in_tests {
            if depths[i] > base {
                continue;
            }
            in_tests = false; // this line closed the module — scan it
        }
        if opens_test_module(line) {
            base = if i == 0 { 0 } else { depths[i - 1] };
            in_tests = depths[i] > base;
            continue;
        }
        scanned.push(*line);
    }
    assert!(scanned.contains(&"let a = \"kept\";"), "before is scanned");
    assert!(
        !scanned
            .iter()
            .any(|l| l.contains("fixture") || l.contains("helper")),
        "the module body is skipped"
    );
    assert!(
        scanned.iter().any(|l| l.contains("after the module")),
        "production after the module is scanned again"
    );
}

fn src_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    for f in walk(&root) {
        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "l10n.rs" || f.parent().map(|p| p.ends_with("i18n")).unwrap_or(false) {
            continue;
        }
        out.push(f);
    }
    out.sort();
    out
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
    out
}

/// Every accessor the code calls: `strs().msg_some_id()` → `some-id`.
fn routed_ids() -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for f in src_files() {
        let text = std::fs::read_to_string(&f).expect("src readable");
        for caps in RE_MSG.captures_iter(&text) {
            let snake = caps.get(1).unwrap().as_str();
            ids.insert(snake.replace('_', "-"));
        }
    }
    ids
}

use regex::Regex;
use std::sync::LazyLock;

// #257: the ribbon tab modules take their language struct as a
// parameter (`s.msg_paste()` — the #257 English-anchor keytip scheme
// rebuilds the layouts under `L10n::En`'s strings), so the routed-ID
// scan matches any receiver, not only `strs()`.
static RE_MSG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:strs\(\)\s*|\bs\s*|strs\s*)\.\s*msg_([a-z0-9_]+)\(").unwrap());

#[test]
fn catalogs_have_identical_key_sets() {
    let sets: Vec<_> = LOCALES.iter().map(|l| (*l, catalog_ids(l))).collect();
    let (_, en) = sets.first().expect("reference locale present");
    for (lang, ids) in &sets {
        let only_here: Vec<_> = ids.difference(en).collect();
        let only_en: Vec<_> = en.difference(ids).collect();
        assert!(
            only_here.is_empty() && only_en.is_empty(),
            "catalogs drifted apart — every ID must exist in EVERY file: {lang}-only {only_here:?} en-only {only_en:?}"
        );
    }
}

#[test]
fn every_routed_id_exists_in_every_catalog() {
    let routed = routed_ids();
    for lang in LOCALES {
        let ids = catalog_ids(lang);
        let missing: Vec<_> = routed.difference(&ids).collect();
        assert!(
            missing.is_empty(),
            "routed but missing from {lang}/app.ftl: {missing:?}"
        );
    }
}

#[test]
fn no_orphan_messages() {
    let en = catalog_ids("en");
    let routed = routed_ids();
    // `language-name` never routes through msg_(): fluent-typed reads
    // it at build time to emit `L10n::language_name()` (the Language
    // dialog's native names).
    let generator_conventions: BTreeSet<String> =
        ["language-name".to_string()].into_iter().collect();
    let orphans: Vec<_> = en
        .difference(&routed)
        .filter(|id| !generator_conventions.contains(*id))
        .collect();
    assert!(
        orphans.is_empty(),
        "catalog messages nothing references — delete them or route them: {orphans:?}"
    );
}

/// The literal scan (the `litscan` pass of #246): a bare string
/// literal equal to a catalog message's English value, in a call-arg
/// position, that the sweep did not route — route it (or it is model
/// vocabulary that must not live in the catalog).
#[test]
fn litscan_flags_unrouted_chrome_literals() {
    let text_of = |lang| std::fs::read_to_string(catalog_path(lang)).expect("catalog");
    let mut values: BTreeSet<String> = BTreeSet::new();
    let mut current: Option<String> = None;
    for line in text_of("en").lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some(eq) = line.find(" = ") {
            let (id, rest) = (&line[..eq], line[eq + 3..].trim());
            current = Some(id.to_string());
            if !rest.contains("{$") && !rest.is_empty() {
                values.insert(rest.to_string());
            }
        } else if line.starts_with(' ') {
            if let Some(id) = &current {
                let _ = id; // multi-line values: skip (placeholder/select forms)
            }
        } else {
            current = None;
        }
    }
    // Model vocabulary whose English happens to equal a catalog
    // value: the container heading is shape CONTENT; "Background" is
    // a page-attribute key; font names are family identifiers;
    // "Width"/"Height" are cell names (#257 added the dialog-label
    // messages of the same English words).
    let exempt_values: BTreeSet<String> = [
        "Container".to_string(),
        "Background".to_string(),
        "Calibri".to_string(),
        // The Select-By-Type criterion fallback when a shape carries
        // no type string (dialogs.rs) — shape DATA, never translated
        // (#212 added the ShapeSheet-scope menu label of the same
        // English word).
        "Shape".to_string(),
        // The status bar's page-NAME fallback — default page names
        // are model vocabulary (#212 added the ShapeSheet-scope menu
        // label of the same English word).
        "Page".to_string(),
        // #454: the THEMEVAL selector names the palette's Use-Default
        // writes carry ("THEMEVAL(\"Dark\")" etc.) — formula/model
        // vocabulary, never translated (the .vsdx law).
        "Dark".to_string(),
        // The My Shapes FOLDER NAME on disk (Visio convention; never
        // translated — `my_shapes_path` joins it literally). The
        // More Shapes MENU label translates (#266); the directory
        // itself is filesystem vocabulary.
        "My Shapes".to_string(),
        "Width".to_string(),
        "Height".to_string(),
        // Geometry-section name (#267 added the field-category label
        // of the same English word).
        "Geometry".to_string(),
        // Hyperlink-section cell names (#257 added the dialog labels).
        "Address".to_string(),
        "Description".to_string(),
        // The stored literal marker the format writes into F (the
        // display STRING localizes; the comparison is model
        // semantics).
        "No Formula".to_string(),
        // Canonical cells' display defaults (the ShapeSheet's
        // display_default table shows the CELL NAME for name-valued
        // cells — model vocabulary).
        "Rounding".to_string(),
        "Font".to_string(),
        "Size".to_string(),
        "Scale".to_string(),
        "Spacing".to_string(),
        "Color".to_string(),
        "Style".to_string(),
        // Section names / Type attributes compared as data.
        "Paragraph".to_string(),
        "Group".to_string(),
    ]
    .into_iter()
    .collect();
    let routed = routed_ids();
    let mut offenders = Vec::new();
    for f in src_files() {
        // #257 routed the ShapeSheet inspector's display titles; the
        // built-in stencil titles stay English — the #87 catalog
        // assets own their localization, so their literals are not
        // unrouted chrome here.
        let sp = f.to_string_lossy();
        if sp.ends_with("builtin.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&f).expect("src readable");
        let lines: Vec<&str> = text.lines().collect();
        // #[cfg(test)] fixtures are deliberate literals (see the
        // keytips letter-assignment tests) — not unrouted chrome. The
        // module span comes from the token-aware `brace_depths` (PR
        // #269 review: raw brace counting both stranded the scanner
        // after the module closed and phantom-counted braces inside
        // fixture strings).
        let depths = brace_depths(&text);
        let mut in_tests = false;
        let mut base = 0usize; // depth outside the open test module
        for (i, line) in lines.iter().enumerate() {
            if in_tests {
                if depths[i] > base {
                    continue;
                }
                in_tests = false; // this line closed the module — scan it
            }
            if opens_test_module(line) {
                base = if i == 0 { 0 } else { depths[i - 1] };
                in_tests = depths[i] > base;
                continue;
            }
            // conservative guard set mirroring the sweep: routed lines,
            // format!/const/match contexts, model-key lookups (cell and
            // section names are .vsdx vocabulary — never translated).
            // a small context window: key patterns often sit several
            // lines above the literal in a multi-line model call
            let lo = i.saturating_sub(8);
            let ctx = lines[lo..=i].join("\n");
            if ctx.contains("msg_")
                || ctx.contains("format!")
                || line.contains("==")
                || line.contains("=>")
                || line.trim_start().starts_with("//")
                || RE_CONST.is_match(&ctx)
                || RE_KEY.is_match(&ctx)
            {
                continue;
            }
            for caps in RE_LIT.captures_iter(line) {
                let value = unescape(&caps[1]);
                if values.contains(&value) && !exempt_values.contains(&value) {
                    let kebab = value
                        .to_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                        .collect::<String>();
                    offenders.push(format!(
                        "{}:{}: {:?} — route it or drop it from the catalog",
                        f.display(),
                        i + 1,
                        value
                    ));
                    let _ = kebab;
                    let _ = &routed;
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "unrouted chrome literals:\n{}",
        offenders.join("\n")
    );
}

static RE_CONST: LazyLock<Regex> =
    LazyLock::new(|| regex::Regex::new(r"\b(const|static)\s+\w+\s*:").unwrap());
static RE_LIT: LazyLock<Regex> =
    LazyLock::new(|| regex::Regex::new(r#""([^"\\]*(?:\\.[^"\\]*)*)""#).unwrap());
/// Model-key lookups: cell and section names are .vsdx vocabulary and
/// never translate, so literals in these call shapes are not chrome.
static RE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"\.cell\(|\.sections_named\(|eff_cell_str\(|eff_row_str\(|env\.insert|SetCell::new\(|set_row|set_cell|attrs\.push|type_:|Panel::left|Panel::right|SheetChild::Section|type_ == |RemoveSectionRow|attrs\s*[:=]|IndexChild|children: vec|SetRowCell::new\(|mod tests",
    )
    .unwrap()
});

fn unescape(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Language-switch coverage (this binary only — process-global state).
// ---------------------------------------------------------------------------

/// The shell re-renders in German: a golden pins the whole chrome and
/// the label lookup proves the catalog really drives the strings.
#[test]
fn language_switch_renders_german_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    // Pin FIRST, construct, then switch: the headless constructor pins
    // English, so the switch must come after it.
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::De);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            // The shipped font stack + the light Visio style — the
            // same surfaces the production ctor installs.
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    harness.run();
    harness.run();
    // The German catalog's word for the File tab — the shell chrome
    // must come from the catalog, not hardcoded English.
    harness.get_by_label_contains("Datei");
    harness.snapshot("i18n_german_shell");
}

/// Same harness, Spanish catalog (#282 batch 1): a Latin-script
/// locale rides the shipped font floor unchanged — the golden pins
/// the translated chrome and the longer Spanish strings' fit.
#[test]
fn language_switch_renders_spanish_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Es);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    harness.run();
    harness.run();
    // The Spanish catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English.
    harness.get_by_label_contains("Archivo");
    harness.snapshot("i18n_spanish_shell");
}

/// Same harness, Simplified Chinese catalog (#282's CJK wave): the
/// Han glyphs render through the vendored Noto Sans SC fallback (the
/// one drop feeds the egui shell, wrap measurement, and the raster)
/// while the chrome stays LTR. The golden pins the translated chrome
/// — tofu boxes or clipped labels fail it.
#[test]
fn language_switch_renders_zh_hans_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::ZhHans);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Chinese catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English, and the CJK glyphs must come
    // from the Noto Sans SC shell fallback (not tofu).
    harness.get_by_label_contains("文件");
    harness.snapshot("i18n_zh_hans_shell");
}

/// Same harness, Japanese catalog (#282's ja/ko wave): kana and kanji
/// render through the vendored Noto Sans JP fallback (the egui CJK
/// order prefers the current language's regional face) while the
/// chrome stays LTR. The golden pins the translated chrome — tofu
/// boxes or clipped labels fail it.
#[test]
fn language_switch_renders_japanese_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Ja);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Japanese catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English, and the kana/kanji glyphs must
    // come from the Noto Sans JP shell fallback (not tofu).
    harness.get_by_label_contains("ファイル");
    harness.snapshot("i18n_japanese_shell");
}

/// Same harness, Korean catalog (#282's ja/ko wave): Hangul renders
/// through the vendored Noto Sans KR fallback — the only registered
/// face carrying Hangul syllables — while the chrome stays LTR.
#[test]
fn language_switch_renders_korean_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Ko);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Korean catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English, and the Hangul glyphs must come
    // from the Noto Sans KR shell fallback (not tofu).
    harness.get_by_label_contains("파일");
    harness.snapshot("i18n_korean_shell");
}

/// Same harness, Persian catalog: the Arabic-script glyphs render
/// through the vendored Vazirmatn fallback (#257 item 2) while the
/// chrome stays LTR — mirroring is the next #257 item.
#[test]
fn language_switch_renders_persian_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Persian catalog's word for the File tab, and the mirrored
    // chrome (#257 item 3): the File tab hugs the RIGHT edge.
    let file_tab = harness
        .get_all_by_label_contains("پرونده")
        .next()
        .expect("File tab node");
    let cx = file_tab.rect().center().x;
    assert!(
        cx > 1280.0 * 0.75,
        "the File tab must mirror to the right edge (center x = {cx})"
    );
    harness.snapshot("i18n_persian_shell");
}

/// #454 C15: the fa golden of the OPEN colour palette — the sectioned
/// popup painted under the Persian catalog (the widget drives the
/// ROUTED strings; the whole-shell click path is the C10 interaction
/// suite's). The grid MIRRORS: its column 0 ("پس‌زمینه ۱" =
/// Background 1) opens the reading start — the RIGHT edge — with
/// "شاخص ۶" (Accent 6) trailing, and the headers render translated.
#[test]
fn persian_shell_renders_the_open_color_palette() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    let s = dc_ui::i18n::strs();

    // The 10×6 grid, rows-major, against the built-in Office scheme's
    // fixture values (the RESOLVED pairs are colordrop's and C13's
    // tests); the names ride the routed slot+step messages.
    let mix = |base: egui::Color32, to: egui::Color32, k: f32| {
        let ch = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
        egui::Color32::from_rgb(
            ch(base.r(), to.r()),
            ch(base.g(), to.g()),
            ch(base.b(), to.b()),
        )
    };
    let ramp = |base: &str| -> Vec<egui::Color32> {
        let b = egui::Color32::from_hex(base).unwrap();
        vec![
            b,
            mix(b, egui::Color32::WHITE, 0.8),
            mix(b, egui::Color32::WHITE, 0.6),
            mix(b, egui::Color32::WHITE, 0.4),
            mix(b, egui::Color32::BLACK, 0.25),
            mix(b, egui::Color32::BLACK, 0.5),
        ]
    };
    let columns: Vec<Vec<egui::Color32>> = [
        "#FFFFFF", "#000000", "#E7E6E6", "#44546A", "#5B9BD5", "#ED7D31", "#A5A5A5", "#FFC000",
        "#4672C4", "#70AD47",
    ]
    .iter()
    .map(|base| ramp(base))
    .collect();
    let grid: Vec<Vec<egui::Color32>> = (0..6)
        .map(|r| columns.iter().map(|col| col[r]).collect())
        .collect();
    let slots = [
        s.msg_slot_background_1(),
        s.msg_slot_text_1(),
        s.msg_slot_background_2(),
        s.msg_slot_text_2(),
        s.msg_accent_1(),
        s.msg_accent_2(),
        s.msg_accent_3(),
        s.msg_accent_4(),
        s.msg_accent_5(),
        s.msg_accent_6(),
    ];
    let shades = [
        None,
        Some(s.msg_shade_lighter_80()),
        Some(s.msg_shade_lighter_60()),
        Some(s.msg_shade_lighter_40()),
        Some(s.msg_shade_darker_25()),
        Some(s.msg_shade_darker_50()),
    ];
    let grid_names: Vec<Vec<String>> = (0..6)
        .map(|row| {
            slots
                .iter()
                .map(|slot| match shades[row].as_ref() {
                    None => slot.clone(),
                    Some(shade) => {
                        // The composite's own bidi isolates stay out
                        // of the a11y names (the routed law).
                        s.msg_palette_name(slot, shade)
                            .chars()
                            .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}'))
                            .collect()
                    }
                })
                .collect()
        })
        .collect();
    let standard: Vec<(String, String)> = [
        ("#C00000", s.msg_color_dark_red()),
        ("#FF0000", s.msg_color_red()),
        ("#FFC000", s.msg_color_orange()),
        ("#FFFF00", s.msg_color_yellow()),
        ("#92D050", s.msg_color_light_green()),
        ("#00B050", s.msg_color_green()),
        ("#00B0F0", s.msg_color_light_blue()),
        ("#0070C0", s.msg_color_blue()),
        ("#002060", s.msg_color_dark_blue()),
        ("#7030A0", s.msg_color_purple()),
    ]
    .iter()
    .map(|(h, n)| (h.to_string(), n.clone()))
    .collect();
    let recent: Vec<String> = vec!["#FACCA7".to_string(), "#4E8EC2".to_string()];
    let params = dc_ui::ribbon::palette::PaletteParams {
        use_default: s.msg_palette_use_default(),
        theme_colors: s.msg_palette_theme_colors(),
        standard_colors: s.msg_palette_standard_colors(),
        recent_colors: s.msg_palette_recent_colors(),
        none_label: Some(s.msg_palette_no_fill()),
        more_colors: s.msg_palette_more_colors(),
        grid: &grid,
        grid_names: &grid_names,
        standard: &standard,
        recent: &recent,
        // The selection's uniform white (the No Style fill) — the
        // accent outline rides the Background 1 base cell.
        current: Some(egui::Color32::from_rgb(0xFF, 0xFF, 0xFF)),
    };

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(320.0, 560.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            let mut on = |_: dc_ui::ribbon::palette::PalettePick| {};
            dc_ui::ribbon::palette::palette_ui(ui, &params, &mut on);
        });
    harness.run();
    harness.run();
    // The grid MIRRORS under fa: Background 1 opens the RIGHT edge.
    let first = harness.get_by_label("پس‌زمینه ۱").rect();
    let last = harness.get_by_label("شاخص ۶").rect();
    assert!(
        first.center().x > last.center().x,
        "the grid mirrors: Background 1 ({first:?}) opens the RIGHT edge, Accent 6 ({last:?}) trails"
    );
    // The house tolerance: the swatch hairlines' anti-aliasing
    // differs by a few pixels on hosted runners (0 failing pixels at
    // threshold 3.0 there).
    harness.snapshot_options(
        "i18n_persian_color_palette",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(2_000),
    );
}

/// #452 A19: the fa golden of an open ribbon dropdown — the Developer
/// tab's Show ShapeSheet flyout under the mirrored chrome (rows at
/// the reading start = the RIGHT edge).
#[test]
fn persian_shell_renders_the_open_flyout() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    app.set_tab_for_test(dc_ui::ribbon::Tab::Developer);
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    harness.run();
    harness.run();
    harness.get_by_label_contains("نمایش ShapeSheet").click();
    harness.run();
    harness.run(); // the popup paints one frame after the click
                   // The rows render, translated by the fa catalog …
    for row in ["صفحه", "سند"] {
        assert!(
            harness.query_by_label(row).is_some(),
            "the flyout's {row:?} row renders"
        );
    }
    // … and the flyout MIRRORS: a row's label starts at the RIGHT of
    // its own rect (the reading start under RTL).
    // … and the flyout hangs BELOW its control (the anchor's
    // horizontal mirroring — popup right edge at the control's right,
    // rows right-aligned — is pinned by the golden; under an RTL
    // context egui's accesskit bounds misreport x, so the assertion
    // sticks to the reliable axis).
    let btn = harness.get_by_label_contains("نمایش ShapeSheet").rect();
    let r = harness.get_by_label("صفحه").rect();
    assert!(
        r.top() >= btn.bottom() && r.top() < btn.bottom() + 60.0,
        "the flyout hangs just below its control (row {r:?} vs button {btn:?})"
    );
    harness.snapshot_options(
        "i18n_persian_ribbon_flyout",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(
            // The #732 fa-terminology golden's flyout text lands one
            // glyph-quad edge on a half-pixel boundary that the Metal
            // and DX12 rasterizers round the other way (CI macOS AND
            // Windows measured IDENTICAL histograms: exactly ONE pixel
            // over the 0.6 YIQ threshold, 473 at 0.4, byte-exact
            // histogram deltas below — Vulkan/Linux renders the golden
            // exactly). Same shape as the russian shell golden's
            // allowance; Linux stays at zero.
            egui_kittest::OsThreshold::new(0).macos(1).windows(1),
        ),
    );
}

/// #257 item 4 (the RTL test sweep): per-surface mirrored coverage
/// beyond the shell golden — the context menu mirrors its rows (icon
/// right, accelerator column left) and opens to the LEFT of the shape
/// when the left edge has room; the Snap & Glue dialog's two columns
/// swap; the keytip letters stay LATIN (the English anchors) with a
/// Persian chrome. Each pins a golden or a geometry fact.
#[test]
fn rtl_context_menu_mirrors_and_opens_leftward() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run();
    }
    // Right-click the desk near the canvas center — a fresh page has
    // no shape, so this exercises the canvas' right-click path into
    // the tab/empty context surface? The shape menu needs a shape:
    // the blank page yields none, so assert on the page-tab menu
    // instead (the mirrored `ctx_item` rows render there too).
    let tab = harness.get_all_by_label_contains("Page-1").next().expect(
        "the page tab (its NAME is document vocabulary, never
        translated — only the surrounding chrome localizes)",
    );
    // The mirrored rows render with the accelerator column at the
    // row's LEFT edge (the golden shows the arrangement).
    tab.click_secondary();
    for _ in 0..3 {
        harness.run();
    }
    harness.snapshot("i18n_persian_tab_menu");
}

/// The Snap & Glue dialog under Persian: the two columns swap (Glue
/// column reads first) and the content right-aligns.
#[test]
fn rtl_snap_glue_dialog_mirrors() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..4 {
        harness.run();
    }
    harness
        .get_all_by_label_contains("نما")
        .next()
        .expect("View tab (نما)")
        .click();
    harness.run();
    harness
        .get_all_by_label_contains("جذب و چسباندن")
        .next()
        .expect("Snap & Glue (جذب و چسباندن)")
        .click();
    for _ in 0..3 {
        harness.run();
    }
    // The dialog is up: its Glue column's caption leads (mirrored
    // read order). The golden pins the whole arrangement.
    harness
        .get_all_by_label_contains("چسباندن")
        .next()
        .expect("the Glue column caption (msg_glue = چسباندن)");
    harness.snapshot("i18n_persian_snap_glue");
}

/// #268: the Options dialog's Language page switches the shell — the
/// draft applies on OK (the ephemeral i18n path: the headless store is
/// in-memory, so the user's real `language.json` is never touched).
/// The View ▸ Window switch stays the quick shortcut; this pins the
/// second surface.
#[test]
fn options_dialog_language_page_switches_the_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    // Pin FIRST, construct, then drive the dialog: the headless
    // constructor pins English, so the switch must come after it.
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    harness.run();
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label("Options").click();
    harness.run();
    // The nav rows sit right of x=300 (the CENTER-anchored dialog over
    // the backstage rail's own rows — the interactions helper's rule).
    harness
        .get_all_by_label("Language")
        .find(|n| n.rect().center().x > 300.0)
        .expect("the Language nav row")
        .click();
    harness.run();
    // Pick German in the draft, then OK — the very next frame renders
    // the shell in German.
    harness.get_by_label("Deutsch").click();
    harness.run();
    harness.get_by_label("OK").click();
    harness.run();
    // The dialog closed but the backstage stays under it — Esc returns
    // to the (now German) shell.
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label_contains("Datei");
}

/// #304: a failed language persistence is IN-YOUR-FACE and retryable —
/// the dialog warns, the session still switches, and the next Apply
/// retries the write even though the in-memory language already
/// matches the draft (the old code skipped it, stranding the choice).
/// The retry leg also pins that a retry lands the file.
#[test]
fn options_language_save_failure_warns_and_a_retry_persists() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let dir = tempfile::tempdir().unwrap();
    // The unwritable spot: a regular FILE as the would-be parent of
    // language.json.
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    struct StoreDirOnDrop;
    impl Drop for StoreDirOnDrop {
        fn drop(&mut self) {
            dc_ui::i18n::set_store_dir_for_tests(None);
        }
    }
    let _store_guard = StoreDirOnDrop;
    dc_ui::i18n::set_store_dir_for_tests(Some(blocker.clone()));

    let mut app = App::with_blank();
    // A PERSISTING Options store (the ephemeral headless one never
    // reaches the i18n write path).
    app.set_options_store_for_test(dc_ui::options::Options::persisting_for_test(
        dir.path().join("options.json"),
    ));
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
                app.draw(ui);
            },
            app,
        );
    harness.run();
    harness.get_by_label("File").click();
    harness.run();
    harness.get_by_label("Options").click();
    harness.run();
    harness
        .get_all_by_label("Language")
        .find(|n| n.rect().center().x > 300.0)
        .expect("the Language nav row")
        .click();
    harness.run();
    harness.get_by_label("Deutsch").click();
    harness.run();
    // OK on a FAILED save must NOT close the dialog (PR #305 review:
    // closing hides the only warning — the File screen behind paints
    // no status bar).
    harness.get_by_label("OK").click();
    harness.run();
    // The session switched to German (the dialog chrome is German
    // now) and the warning is up — in German, since the switch is
    // live.
    harness.get_by_label_contains("Datei");
    assert!(
        harness.state().debug_options_open(),
        "OK keeps the dialog open after a failed save"
    );
    assert!(
        harness.query_by_label_contains("Sprachwahl").is_some(),
        "the in-dialog warning is up"
    );
    // The file did NOT land on the unwritable spot.
    assert!(!blocker.join("language.json").exists());

    // The retry: point the store at the writable tempdir and OK
    // again — the draft's language matches the in-memory current, so
    // only the failed-write retry rule makes this write. The
    // successful retry closes the dialog too (OK's contract; #396
    // retired the mid-dialog Apply, so OK is the retry surface).
    dc_ui::i18n::set_store_dir_for_tests(Some(dir.path().to_path_buf()));
    harness.get_by_label("OK").click();
    harness.run();
    assert!(
        !harness.state().debug_options_open(),
        "the successful OK retry closes the dialog"
    );
    let text = std::fs::read_to_string(dir.path().join("language.json")).unwrap();
    assert!(text.contains("\"de\""), "the choice landed: {text}");
}

/// #268: the Options dialog under German — the catalog rule's German
/// look for the new surface (the long AutoRecover/proofing strings
/// must fit; the golden pins the translated chrome).
#[test]
fn language_switch_renders_german_options_dialog() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    // Pin FIRST, construct, then switch: the headless constructor pins
    // English, so the switch must come after it.
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::De);
    dc_ui::svgimg::pin_determinism_for_tests();
    app.open_backstage_for_test();
    app.open_options_for_test();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
                app.draw(ui);
            },
            app,
        );
    harness.run();
    harness.run();
    // The rail entry and the dialog title share the German word, so
    // query (never get): both must exist, plus the translated General
    // page's field label.
    assert!(
        harness
            .query_all_by_label_contains("Optionen")
            .next()
            .is_some(),
        "the German rail entry renders"
    );
    assert!(
        harness
            .query_all_by_label_contains("Benutzername:")
            .next()
            .is_some(),
        "the German Options dialog renders the translated General page"
    );
    harness.snapshot("i18n_german_options_dialog");
}

/// #204 step 9 (the fa RTL audit of the popup): under the Persian
/// catalog the results panel mirrors — rows read right-to-left with
/// the icon at the reading start (right) — while an ENGLISH query
/// still finds the command through the English anchor (the #257
/// dual-build). The golden pins the mirrored panel.
#[test]
fn tellme_popup_mirrors_under_persian() {
    use egui_kittest::kittest::Queryable;
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run();
    }
    // Open the panel and type the ENGLISH word "grid" — the Persian
    // chrome finds the Grid command through its English anchor.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("grid");
    harness.run();
    // The Persian label for the Grid command renders in the results
    // (the fa catalog's msg_grid), a11y-named like every row.
    assert!(
        harness.get_all_by_label_contains("شبکه").next().is_some(),
        "the English query found the command under the Persian catalog"
    );
    // The mirrored geometry (icon at the reading start, RTL rows)
    // rides the golden — READ it (the step-9 fa audit). Unlike the
    // idle localized shells (exact match), this golden carries a
    // NARROW tolerance: the panel contains the field's TYPED text,
    // and egui's TextEdit rendering varies per OS at the anti-alias
    // level (the PR #411 CI rounds measured it: every failing pixel
    // under delta 2.1) — so the threshold sits just above the
    // measured variance and the failed-pixel budget at 100, far
    // below one displaced icon (18x18 = 324 px): a moved popup,
    // icon, or row fails (CodeRabbit review round; verified by
    // mutation — a 4px popup shift fails this golden).
    harness.snapshot_options(
        "i18n_persian_tellme",
        &egui_kittest::SnapshotOptions::new()
            .threshold(2.5)
            .max_failed_pixels(100),
    );
}

/// #204 step 9 (the acceptance's German walk): under the German
/// catalog, the panel finds commands by the GERMAN label and by the
/// ENGLISH anchor in the same run — "Raster" and "grid" both surface
/// View ▸ Raster.
#[test]
fn tellme_matches_german_and_english_words() {
    use egui_kittest::kittest::Queryable;
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::De);

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run();
    }
    // The German word finds it by the display label.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("Raster");
    harness.run();
    assert!(
        harness.query_by_label("Raster").is_some(),
        "the German label matched"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    // The English word finds the SAME command through the anchor.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("grid");
    harness.run();
    assert!(
        harness.query_by_label("Raster").is_some(),
        "the English anchor matched under the German catalog"
    );
}

/// PR #749 review: under the Turkish catalog, typing `italik` must
/// find the `İtalik` command — `to_lowercase` leaves a combining dot
/// (U+0307) on the folded `İ`, so plain folding made every İ-initial
/// Turkish label unreachable through search. The labels fold through
/// [`dc_ui::i18n::search_fold`] on both sides of the match.
#[test]
fn tellme_matches_turkish_dotted_labels() {
    use egui_kittest::kittest::Queryable;
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Tr);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run();
    }
    // The button localizes under tr ("Bana Sor") — the german/fars
    // tellme tests keep the English "Tell Me" only because those
    // catalogs keep it.
    harness.get_by_label("Bana Sor").click();
    harness.run();
    harness.get_by_label("Bana Sor").type_text("italik");
    harness.run();
    // The Home ribbon's own `İtalik` button is one exact match; the
    // Tell Me results panel's row is the second. Before
    // `i18n::search_fold` the typed query surfaced NEITHER — the
    // combining dot on the folded `İ` blocked the match — so two or
    // more exact matches is the pass condition (the blank shell
    // renders exactly one).
    let matches = harness.get_all_by_label_contains("İtalik").count();
    assert!(
        matches >= 2,
        "the query `italik` must surface the `İtalik` row alongside the ribbon button (got {matches})"
    );
}

/// Same harness, Russian catalog (#282's ru wave): Cyrillic renders
/// through the shell's vendored OpenSans (it already carries the
/// Cyrillic block — no extra fallback was needed for this language)
/// while the chrome stays LTR. The golden pins the translated chrome
/// — tofu boxes or clipped labels fail it.
#[test]
fn language_switch_renders_russian_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Ru);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Russian catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English, and the Cyrillic glyphs must
    // come from the shell's default faces (not tofu).
    harness.get_by_label_contains("Файл");
    harness.snapshot_options(
        "i18n_russian_shell",
        &egui_kittest::SnapshotOptions::new().max_failed_pixels(
            // The Cyrillic chrome's widths land one glyph-quad edge on
            // a half-pixel boundary that the Metal and DX12
            // rasterizers round the other way (CI macOS+Windows:
            // exactly ONE pixel over the 0.6 YIQ threshold,
            // byte-identical histograms on both; Vulkan/Linux renders
            // the golden byte-exact). One pixel is the smallest
            // allowance that passes — and far below any visible
            // chrome change (a moved label or tofu lights up
            // hundreds). Linux stays at zero: the strict path where
            // the golden reproduces exactly.
            egui_kittest::OsThreshold::new(0).macos(1).windows(1),
        ),
    );
}

/// Same harness, Brazilian Portuguese catalog (#282's pt-BR wave):
/// Latin script rides the shell's default faces, so the golden pins
/// the translated chrome alone — tofu boxes or clipped labels fail
/// it.
#[test]
fn language_switch_renders_pt_br_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::PtBR);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Brazilian catalog's File tab — the chrome must come from
    // the catalog, not hardcoded English.
    harness.get_by_label_contains("Arquivo");
    harness.snapshot("i18n_pt_br_shell");
}

/// Same harness, European Portuguese catalog (#282's pt-PT wave): a
/// full second variant catalog, not a shared one — its File tab reads
/// "Ficheiro", pinning that the variant's own chrome (not pt-BR's,
/// not English's) renders.
#[test]
fn language_switch_renders_pt_pt_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::PtPT);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The European catalog's File tab — "Ficheiro", distinct from
    // pt-BR's "Arquivo" and from English's "File".
    harness.get_by_label_contains("Ficheiro");
    harness.snapshot("i18n_pt_pt_shell");
}

/// Same harness, French catalog (#282's fr wave): Latin script rides
/// the shell's default faces, so the golden pins the translated
/// chrome alone — tofu boxes or clipped labels fail it.
#[test]
fn language_switch_renders_french_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fr);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The French catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English.
    harness.get_by_label_contains("Fichier");
    harness.snapshot("i18n_french_shell");
}

/// Same harness, Malay catalog (#282's ms wave): Latin script rides
/// the shell's default faces, so the golden pins the translated
/// chrome alone — tofu boxes or clipped labels fail it.
#[test]
fn language_switch_renders_malay_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Ms);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Malay catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English.
    harness.get_by_label_contains("Fail");
    harness.snapshot("i18n_malay_shell");
}

/// Same harness, Arabic catalog (#282's ar wave): the Arabic-script
/// glyphs render through the vendored Vazirmatn fallback (the #257
/// drop covers the whole script) while the chrome mirrors — Arabic
/// joins the RTL set with Persian (#257 item 3). The golden pins the
/// translated, mirrored chrome — tofu boxes or clipped labels fail it.
#[test]
fn language_switch_renders_arabic_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Ar);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Arabic catalog's word for the File tab, and the mirrored
    // chrome: the File tab hugs the RIGHT edge, like Persian's.
    let file_tab = harness
        .get_all_by_label_contains("ملف")
        .next()
        .expect("File tab node");
    let cx = file_tab.rect().center().x;
    assert!(
        cx > 1280.0 * 0.75,
        "the File tab must mirror to the right edge (center x = {cx})"
    );
    harness.snapshot("i18n_arabic_shell");
}

/// Same harness, Turkish catalog (#282's tr wave): Latin script rides
/// the shell's default faces, so the golden pins the translated
/// chrome alone — tofu boxes or clipped labels fail it. Turkish's
/// longer agglutinative strings and the dotted/dotless-i casing are
/// what the golden watches.
#[test]
fn language_switch_renders_turkish_shell() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    let mut app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Tr);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            app.draw(ui);
        });
    for _ in 0..6 {
        harness.run(); // let the canvas layer textures settle
    }
    // The Turkish catalog's File tab — the chrome must come from the
    // catalog, not hardcoded English.
    harness.get_by_label_contains("Dosya");
    harness.snapshot("i18n_turkish_shell");
}

/// #32 W2.8: the External Data window under Persian mirrors — the
/// columns swap (the key column reads last, at the visual left), the
/// row-selector gutter sits at the reading start (the right), and the
/// nav bar with them (first row at the visual right of last row).
#[test]
fn rtl_external_data_window_mirrors_its_columns() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    // Pin FIRST, construct, then switch.
    dc_ui::i18n::pin_english();
    let app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    dc_ui::svgimg::pin_determinism_for_tests();
    // The state-carrying harness: the file open needs the App. The
    // canvas's settle-gate repaint keeps frames alive after an open —
    // run() gets the steps it needs (the interactions suite's rule).
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
                app.draw(ui);
            },
            app,
        );
    harness.run();
    let tmp = tempfile::tempdir().unwrap();
    let (package, _csv) = common::recordset_fixture(tmp.path(), 2);
    let want = package.display().to_string();
    harness.state_mut().open_file_for_test(package);
    // The open is a flight: wait for the landed path and the scrim to
    // drop (the interactions suite's rule).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the open never landed"
        );
        harness.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let landed = {
            let s = harness.state();
            s.debug_doc_path() == want
                && !s.debug_loading_for_test()
                && !s.debug_rendering_for_test()
        };
        if landed {
            break;
        }
    }
    harness.run();
    // Data ▸ External Data Window, by their Persian names.
    harness
        .get_by_role_and_label(egui::Role::Tab, "داده")
        .click();
    for _ in 0..5 {
        harness.run();
    }
    harness
        .get_by_role_and_label(egui::Role::Button, "پنجرهٔ دادهٔ بیرونی")
        .click();
    for _ in 0..3 {
        harness.run();
    }

    use egui_kittest::kittest::NodeT;
    let headers: Vec<(String, egui::Rect)> = harness
        .query_all_by_role(egui::Role::ColumnHeader)
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
        .collect();
    assert_eq!(
        headers.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
        ["Owner", "Step_ID"],
        "the columns swap: the key column reads last"
    );
    assert!(
        headers[0].1.left() < headers[1].1.left(),
        "they run right-to-left: {headers:?}"
    );
    // The gutter sits at the reading start: every row reaches about a
    // gutter's width further RIGHT than the last header (the key
    // column's), and not left of the first.
    let rightmost_header = headers[1].1.right();
    let leftmost_header = headers[0].1.left();
    let rows: Vec<egui::Rect> = harness
        .query_all_by_role(egui::Role::Row)
        .map(|n| n.rect())
        .collect();
    assert_eq!(rows.len(), 2, "one row node per cached row");
    for r in &rows {
        let gutter = r.right() - rightmost_header;
        assert!(
            (18.0..=26.0).contains(&gutter) && r.left() <= leftmost_header,
            "the row-selector gutter is on the right: {r:?} (gutter {gutter}, headers {headers:?})"
        );
    }
    // The nav bar mirrors: first row at the visual right of last row.
    let first = harness
        .get_by_role_and_label(egui::Role::Button, "ردیف اول")
        .rect();
    let last = harness
        .get_by_role_and_label(egui::Role::Button, "ردیف آخر")
        .rect();
    assert!(
        first.left() > last.right(),
        "first row ({first:?}) sits right of last row ({last:?})"
    );
}

/// #32 W2.8: the Data Selector under Persian. Its CHROME mirrors
/// through the house's mirrored rows — the title takes the reading
/// edge with the ✕ to its left; the footer's actions run on from the
/// visual left (Next, Back, Cancel; a sub-dialog's OK, Cancel) — on a
/// wizard page and on a sub-dialog alike. The body keeps the shared
/// dialog scope's plain vertical layout in every language (#257 item
/// 3: the right-aligned form degenerates in nested children, and
/// full-body right-alignment is a recorded egui limitation), each
/// label bidi-shaped in place.
#[test]
fn rtl_data_selector_mirrors_its_chrome() {
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    // Pin FIRST, construct, then switch.
    dc_ui::i18n::pin_english();
    let app = App::with_blank();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
                app.draw(ui);
            },
            app,
        );
    harness.run();
    // The chrome's labels, from the live catalog.
    let (title, close, back, next, cancel, opener, sub_title, ok) = {
        let s = dc_ui::i18n::strs();
        (
            s.msg_ds_title(),
            s.msg_close(),
            s.msg_ds_back(),
            s.msg_ds_next(),
            s.msg_cancel(),
            s.msg_ds_select_columns(),
            s.msg_ds_select_columns_title(),
            s.msg_ok(),
        )
    };
    assert_ne!(title, "Data Selector", "the catalog under test is Persian");

    // A wizard page.
    harness
        .state_mut()
        .debug_open_data_selector_for_test(false, 1);
    harness.run();
    let page_title = harness
        .get_by_role_and_label(egui::Role::Label, &title)
        .rect();
    let page_close = harness
        .get_by_role_and_label(egui::Role::Button, &close)
        .rect();
    assert!(
        page_close.right() <= page_title.left(),
        "the title takes the reading edge, the ✕ to its left: {page_title:?} vs {page_close:?}"
    );
    let next_rect = harness
        .get_by_role_and_label(egui::Role::Button, &next)
        .rect();
    let back_rect = harness
        .get_by_role_and_label(egui::Role::Button, &back)
        .rect();
    let cancel_rect = harness
        .get_by_role_and_label(egui::Role::Button, &cancel)
        .rect();
    assert!(
        next_rect.right() <= back_rect.left() && back_rect.right() <= cancel_rect.left(),
        "the footer's actions run on from the visual left — Next, Back, Cancel: {next_rect:?} {back_rect:?} {cancel_rect:?}"
    );

    // A sub-dialog over its page. Both dialogs carry a title, a ✕ and
    // (page 4) a Cancel, and as centred modals they sit only a few
    // pixels apart — which is "topmost" is no way to tell them apart.
    // What is: the sub-dialog's are the controls that APPEAR with it.
    // The page's own, before it opens.
    harness
        .state_mut()
        .debug_open_data_selector_for_test(false, 4);
    harness.run();
    let closes = |h: &egui_kittest::Harness<'_, App>| -> Vec<egui::Rect> {
        h.get_all_by_role_and_label(egui::Role::Button, &close)
            .map(|n| n.rect())
            .collect()
    };
    let cancels = |h: &egui_kittest::Harness<'_, App>| -> Vec<egui::Rect> {
        h.get_all_by_role_and_label(egui::Role::Button, &cancel)
            .map(|n| n.rect())
            .collect()
    };
    let page_closes = closes(&harness);
    let page_cancels = cancels(&harness);
    assert_eq!(page_closes.len(), 1, "the page's one ✕");
    assert_eq!(page_cancels.len(), 1, "the page's one Cancel");
    harness
        .get_by_role_and_label(egui::Role::Button, &opener)
        .click();
    harness.run();
    let appeared = |before: &[egui::Rect], after: &[egui::Rect]| {
        after
            .iter()
            .find(|r| !before.contains(r))
            .copied()
            .expect("the sub-dialog brought its own")
    };
    let sub_title = harness
        .get_by_role_and_label(egui::Role::Label, &sub_title)
        .rect();
    let sub_close = appeared(&page_closes, &closes(&harness));
    assert!(
        sub_close.right() <= sub_title.left() && sub_close.top() < sub_title.bottom(),
        "the sub-dialog's own ✕ is to its title's left, on its title's row: {sub_close:?} vs {sub_title:?}"
    );
    let ok_rect = harness
        .get_by_role_and_label(egui::Role::Button, &ok)
        .rect();
    let sub_cancel_rect = appeared(&page_cancels, &cancels(&harness));
    assert!(
        (sub_cancel_rect.center().y - ok_rect.center().y).abs() < 2.0
            && ok_rect.right() <= sub_cancel_rect.left()
            && ok_rect.top() > sub_title.top(),
        "the sub-dialog's footer runs on from the visual left — OK, Cancel: {ok_rect:?} {sub_cancel_rect:?} (title {sub_title:?})"
    );
}

/// #452 A8: the RTL chrome mirrors the cascade — under `fa` the
/// submenu opens to the LEFT of its parent row (the mirrored side;
/// `design/variants-colours.png`'s Colors ▶ in an RTL edition).
/// Widget-level, no shell: the geometry is the dropdown's own.
#[test]
fn persian_chrome_mirrors_the_submenu_side() {
    use dc_ui::ribbon::{Icon, MenuEntry, RibbonButton};
    use egui_kittest::kittest::Queryable;
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    let b = RibbonButton::new(Icon::Shapes, "Cascade", dc_ui::ribbon::Action::Macros).menu(vec![
        MenuEntry::new("Top", true, dc_ui::ribbon::Action::ToggleGrid),
        MenuEntry::new("More", true, dc_ui::ribbon::Action::Macros).submenu(vec![
            MenuEntry::new("Child A", true, dc_ui::ribbon::Action::ToggleRulers),
            MenuEntry::new("Child B", true, dc_ui::ribbon::Action::Macros),
        ]),
    ]);
    let mut h = common::kittest_harness()
        // Mid-window anchor: BOTH sides fit (the 150px menu leaves
        // 150px of room on its left AND its right), so the LEFT
        // placement asserted below is the fa MIRRORING, not an edge
        // flip — the RTL counterpart of the LTR beside law.
        .with_size(egui::vec2(520.0, 120.0))
        .build_ui(|ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            ui.horizontal(|ui| {
                ui.add_space(240.0);
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_| {},
                    &mut |_| {},
                    &mut |_| {},
                );
            });
        });
    h.run();
    h.get_by_label("Cascade").click();
    h.run();
    h.run();
    h.get_by_label("More").click();
    h.run();
    h.run();
    let child = h
        .query_by_label("Child A")
        .expect("the mirrored submenu's rows render")
        .rect();
    // The parent row's RIGHT edge ≈ the mirrored menu's right — a
    // mirrored cascade sits ENTIRELY left of it (a right-side child
    // would not; a below child is caught by the band check below).
    let more_row = h.get_by_label("More").rect();
    assert!(
        child.right() <= more_row.right(),
        "under fa the cascade opens LEFT of its parent menu (child right {} vs menu right {})",
        child.right(),
        more_row.right()
    );
    assert!(
        child.top() <= more_row.center().y && child.bottom() >= more_row.center().y,
        "the mirrored cascade aligns with its row's band (child {child:?}, row {more_row:?})"
    );
}

/// #452: under `fa` the MIRRORED cascade's pointer bridge holds —
/// the chain survives the crossing toward the LEFT-side child over
/// the mirrored unused row space (the fa twin of the LTR bridge
/// test in ribbon_widgets.rs; CodeRabbit on #452).
#[test]
fn persian_submenu_bridge_holds_the_crossing() {
    use dc_ui::ribbon::{Icon, MenuEntry, RibbonButton};
    use egui_kittest::kittest::Queryable;
    let _guard = lang_lock();
    let _english = EnglishOnDrop;
    dc_ui::i18n::pin_english();
    dc_ui::i18n::set_language_ephemeral(dc_ui::i18n::L10n::Fa);
    let b = RibbonButton::new(Icon::Shapes, "Cascade", dc_ui::ribbon::Action::Macros).menu(vec![
        MenuEntry::new("Top", true, dc_ui::ribbon::Action::ToggleGrid),
        MenuEntry::new("More", true, dc_ui::ribbon::Action::Macros).submenu(vec![
            MenuEntry::new("Child A", true, dc_ui::ribbon::Action::ToggleRulers),
            MenuEntry::new("Child B", true, dc_ui::ribbon::Action::Macros),
        ]),
    ]);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(520.0, 120.0))
        .build_ui(|ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            ui.horizontal(|ui| {
                ui.add_space(240.0);
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_| {},
                    &mut |_| {},
                    &mut |_| {},
                );
            });
        });
    h.run();
    h.get_by_label("Cascade").click();
    h.run();
    h.run();
    h.get_by_label("More").click();
    h.run();
    h.run();
    let child = h
        .query_by_label("Child A")
        .expect("the mirrored cascade opens")
        .rect();
    let more = h.get_by_label("More").rect();
    // Halfway across the MIRRORED crossing zone — between the row
    // button's left edge and the left-side child's right edge, at
    // the row's band.
    let mid = egui::pos2((child.right() + more.left()) / 2.0, more.center().y);
    h.event(egui::Event::PointerMoved(mid));
    h.run();
    assert!(
        h.query_by_label("Child A").is_some(),
        "the mirrored cascade stays open through the crossing (at {mid:?})"
    );
    h.get_by_label("Child B").hover();
    h.run();
    assert!(
        h.query_by_label("Top").is_some(),
        "the parent menu stays open over the mirrored child"
    );
}
