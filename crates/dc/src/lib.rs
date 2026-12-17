//! dc library surface — the SVG renderer and edit CLI logic, shared by
//! the `dc` binary and the `dc-ui` desktop app.

pub mod curve;
// Native-only (#32 W2.1): `dc data` rides dc-data (rusqlite/bundled
// underneath), which does not build for wasm32 — and dc-web's browser
// graph reaches this lib through dc-ui. The #511 empty-web-stand-in
// pattern does not fit a driver surface, so the module is simply
// absent on the web target.
#[cfg(not(target_arch = "wasm32"))]
pub mod data;
pub mod edit;
pub mod emf;
pub mod export;
pub mod fields;
pub mod geom;
pub mod pdf;
// Wall-clock perf harness core (#221): median-of-K scenario timing,
// load-average noise detection, relative budgets. Native-only like
// `data` — file I/O and /proc.
#[cfg(not(target_arch = "wasm32"))]
pub mod perf;
pub mod raster;
pub mod spellcheck;
pub mod svg;
pub mod textfunc;
pub mod textmetrics;

/// The vendored complex-script face (Vazirmatn v33.003, OFL —
/// provenance and license beside the files in
/// `assets/fonts/vazirmatn/`). ONE on-disk drop serves every consumer
/// (PR #269 review): the dc CLI registers it before any export, and
/// dc-ui's `theme::install_fonts` registers the same bytes while also
/// loading them into egui as the Arabic-script fallback family.
pub const VAZIRMATN_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/vazirmatn/Vazirmatn-Regular.ttf");
/// The bold weight of [`VAZIRMATN_REGULAR`].
pub const VAZIRMATN_BOLD: &[u8] = include_bytes!("../assets/fonts/vazirmatn/Vazirmatn-Bold.ttf");

/// The vendored Latin faces (GitHub #145, #539): Carlito — the
/// style-complete metric-compatible Calibri stand-in that anchors the
/// generic families — and the Liberation Sans/Serif/Mono sets that
/// make the Arial/Times New Roman/Courier New substitution chains
/// resolve the face they NAME on every machine. OFL; provenance and
/// licenses beside the files in `assets/fonts/`. ONE embedded drop
/// per face serves EVERY consumer — the raster font database
/// (`raster::font_db`), the measurement database (`textmetrics`), and
/// dc-ui's editor fallback (`textedit`, via the accessors below) —
/// subject to the two single-copy rules the #539 forensics measured:
///
/// 1. WITHIN dc, a const's bytes materialize once per codegen unit
///    that references them (consts have no stable symbol), so the
///    release profile compiles dc with `codegen-units = 1` (see the
///    workspace `Cargo.toml`) — otherwise the raster and textmetrics
///    CGUs each carried a full copy into every binary.
/// 2. ACROSS crates, a const's VALUE is re-created in the consuming
///    crate's codegen, so dc-ui must not reference these consts
///    directly (its objects re-embedded the Carlito set). Cross-crate
///    consumers go through the `#[inline(never)]` accessors below,
///    whose bodies — and therefore the bytes — stay in dc.
///
/// The order in the arrays that reference these consts is the
/// databases' load order (usvg walks the database as loaded — the
/// per-cluster fallback chain); keep `VENDORED`/`EMBEDDED_FONTS` in
/// this order.
pub const CARLITO_REGULAR: &[u8] = include_bytes!("../assets/fonts/Carlito-Regular.ttf");
/// The bold weight of [`CARLITO_REGULAR`].
pub const CARLITO_BOLD: &[u8] = include_bytes!("../assets/fonts/Carlito-Bold.ttf");
/// The italic style of [`CARLITO_REGULAR`].
pub const CARLITO_ITALIC: &[u8] = include_bytes!("../assets/fonts/Carlito-Italic.ttf");
/// The bold-italic style of [`CARLITO_REGULAR`].
pub const CARLITO_BOLD_ITALIC: &[u8] = include_bytes!("../assets/fonts/Carlito-BoldItalic.ttf");
/// The regular weight of the vendored Liberation Sans (Arial
/// metric-compatible) set — see [`CARLITO_REGULAR`] for the one-drop
/// contract.
pub const LIBERATION_SANS_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/LiberationSans-Regular.ttf");
/// The bold weight of [`LIBERATION_SANS_REGULAR`].
pub const LIBERATION_SANS_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationSans-Bold.ttf");
/// The italic style of [`LIBERATION_SANS_REGULAR`].
pub const LIBERATION_SANS_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/LiberationSans-Italic.ttf");
/// The bold-italic style of [`LIBERATION_SANS_REGULAR`].
pub const LIBERATION_SANS_BOLD_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/LiberationSans-BoldItalic.ttf");
/// The regular weight of the vendored Liberation Serif (Times New
/// Roman metric-compatible) set — see [`CARLITO_REGULAR`] for the
/// one-drop contract.
pub const LIBERATION_SERIF_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/LiberationSerif-Regular.ttf");
/// The bold weight of [`LIBERATION_SERIF_REGULAR`].
pub const LIBERATION_SERIF_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationSerif-Bold.ttf");
/// The italic style of [`LIBERATION_SERIF_REGULAR`].
pub const LIBERATION_SERIF_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/LiberationSerif-Italic.ttf");
/// The bold-italic style of [`LIBERATION_SERIF_REGULAR`].
pub const LIBERATION_SERIF_BOLD_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/LiberationSerif-BoldItalic.ttf");
/// The regular weight of the vendored Liberation Mono (Courier New
/// metric-compatible) set — see [`CARLITO_REGULAR`] for the one-drop
/// contract.
pub const LIBERATION_MONO_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/LiberationMono-Regular.ttf");
/// The bold weight of [`LIBERATION_MONO_REGULAR`].
pub const LIBERATION_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/LiberationMono-Bold.ttf");
/// The italic style of [`LIBERATION_MONO_REGULAR`].
pub const LIBERATION_MONO_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/LiberationMono-Italic.ttf");
/// The bold-italic style of [`LIBERATION_MONO_REGULAR`].
pub const LIBERATION_MONO_BOLD_ITALIC: &[u8] =
    include_bytes!("../assets/fonts/LiberationMono-BoldItalic.ttf");

/// Single-definition accessor for [`CARLITO_REGULAR`] — the ONLY form
/// a cross-crate consumer may use (see the const docs: a direct const
/// reference re-embeds the bytes in the consuming crate). dc-internal
/// code references the consts directly.
#[inline(never)]
pub fn carlito_regular() -> &'static [u8] {
    CARLITO_REGULAR
}

/// Single-definition accessor for [`CARLITO_BOLD`] — see
/// [`carlito_regular`].
#[inline(never)]
pub fn carlito_bold() -> &'static [u8] {
    CARLITO_BOLD
}

/// Single-definition accessor for [`CARLITO_ITALIC`] — see
/// [`carlito_regular`].
#[inline(never)]
pub fn carlito_italic() -> &'static [u8] {
    CARLITO_ITALIC
}

/// Single-definition accessor for [`CARLITO_BOLD_ITALIC`] — see
/// [`carlito_regular`].
#[inline(never)]
pub fn carlito_bold_italic() -> &'static [u8] {
    CARLITO_BOLD_ITALIC
}

/// The vendored CJK face (#282 zh-Hans wave — Noto Sans SC subset
/// OTFs, OFL; provenance and license beside the files in
/// `assets/fonts/noto-sc/`). Same one-drop contract as Vazirmatn:
/// registered into the measurement and raster databases, and loaded
/// into egui as the CJK fallback family by `theme::install_fonts`.
///
/// #511: the three CJK faces (~35 MB together) are NATIVE-only — a
/// wasm binary carrying them would multiply its download several
/// times over. On wasm32 the constants are EMPTY and every consumer
/// ([`register_complex_script_faces`], dc-ui's
/// `theme::install_fonts`) must treat an empty slice as "face
/// absent": CJK clusters fall back down the Latin chain (the same
/// behavior as an install without the faces). The documented web
/// limitation and the lazy-load/subset follow-up live in
/// `docs/web.md`.
#[cfg(not(target_arch = "wasm32"))]
pub const NOTO_SANS_SC_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/noto-sc/NotoSansSC-Regular.otf");
/// The bold weight of [`NOTO_SANS_SC_REGULAR`].
#[cfg(not(target_arch = "wasm32"))]
pub const NOTO_SANS_SC_BOLD: &[u8] = include_bytes!("../assets/fonts/noto-sc/NotoSansSC-Bold.otf");
/// The empty web stand-in for [`NOTO_SANS_SC_REGULAR`] (#511).
#[cfg(target_arch = "wasm32")]
pub const NOTO_SANS_SC_REGULAR: &[u8] = &[];
/// The empty web stand-in for [`NOTO_SANS_SC_BOLD`] (#511).
#[cfg(target_arch = "wasm32")]
pub const NOTO_SANS_SC_BOLD: &[u8] = &[];

/// The vendored Japanese face (#282 ja/ko wave — Noto Sans JP subset
/// OTFs, OFL; provenance and license beside the files in
/// `assets/fonts/noto-jp/`). Kana + JIS kanji in the JP regional
/// forms; no Hangul. Same one-drop contract as the SC drop — and the
/// same #511 web exclusion (empty on wasm32).
#[cfg(not(target_arch = "wasm32"))]
pub const NOTO_SANS_JP_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/noto-jp/NotoSansJP-Regular.otf");
/// The bold weight of [`NOTO_SANS_JP_REGULAR`].
#[cfg(not(target_arch = "wasm32"))]
pub const NOTO_SANS_JP_BOLD: &[u8] = include_bytes!("../assets/fonts/noto-jp/NotoSansJP-Bold.otf");
/// The empty web stand-in for [`NOTO_SANS_JP_REGULAR`] (#511).
#[cfg(target_arch = "wasm32")]
pub const NOTO_SANS_JP_REGULAR: &[u8] = &[];
/// The empty web stand-in for [`NOTO_SANS_JP_BOLD`] (#511).
#[cfg(target_arch = "wasm32")]
pub const NOTO_SANS_JP_BOLD: &[u8] = &[];

/// The vendored Korean face (#282 ja/ko wave — Noto Sans KR subset
/// OTFs, OFL; provenance and license beside the files in
/// `assets/fonts/noto-kr/`). Hangul syllables + KS X 1001 Hanja in
/// the KR regional forms. Same one-drop contract as the SC drop —
/// and the same #511 web exclusion (empty on wasm32).
#[cfg(not(target_arch = "wasm32"))]
pub const NOTO_SANS_KR_REGULAR: &[u8] =
    include_bytes!("../assets/fonts/noto-kr/NotoSansKR-Regular.otf");
/// The bold weight of [`NOTO_SANS_KR_REGULAR`].
#[cfg(not(target_arch = "wasm32"))]
pub const NOTO_SANS_KR_BOLD: &[u8] = include_bytes!("../assets/fonts/noto-kr/NotoSansKR-Bold.otf");
/// The empty web stand-in for [`NOTO_SANS_KR_REGULAR`] (#511).
#[cfg(target_arch = "wasm32")]
pub const NOTO_SANS_KR_REGULAR: &[u8] = &[];
/// The empty web stand-in for [`NOTO_SANS_KR_BOLD`] (#511).
#[cfg(target_arch = "wasm32")]
pub const NOTO_SANS_KR_BOLD: &[u8] = &[];

/// Single-definition accessors for the complex-script faces (#546):
/// dc-ui's `theme::install_fonts` consumes these cross-crate, and a
/// DIRECT const reference re-embeds the bytes in the consuming
/// crate's codegen — tarahi carried a second full Vazirmatn copy
/// that way (measured during the #539 forensics). Same contract as
/// [`carlito_regular`]: `#[inline(never)]` keeps the body — and
/// therefore the bytes — in dc, where the release profile's single
/// codegen unit holds them once. The wasm32 empty stand-ins route
/// through the same accessors unchanged: an empty slice inserts no
/// `font_data` entry, exactly as before.
#[inline(never)]
pub fn vazirmatn_regular() -> &'static [u8] {
    VAZIRMATN_REGULAR
}

/// Single-definition accessor for [`VAZIRMATN_BOLD`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn vazirmatn_bold() -> &'static [u8] {
    VAZIRMATN_BOLD
}

/// Single-definition accessor for [`NOTO_SANS_SC_REGULAR`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn noto_sans_sc_regular() -> &'static [u8] {
    NOTO_SANS_SC_REGULAR
}

/// Single-definition accessor for [`NOTO_SANS_SC_BOLD`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn noto_sans_sc_bold() -> &'static [u8] {
    NOTO_SANS_SC_BOLD
}

/// Single-definition accessor for [`NOTO_SANS_JP_REGULAR`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn noto_sans_jp_regular() -> &'static [u8] {
    NOTO_SANS_JP_REGULAR
}

/// Single-definition accessor for [`NOTO_SANS_JP_BOLD`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn noto_sans_jp_bold() -> &'static [u8] {
    NOTO_SANS_JP_BOLD
}

/// Single-definition accessor for [`NOTO_SANS_KR_REGULAR`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn noto_sans_kr_regular() -> &'static [u8] {
    NOTO_SANS_KR_REGULAR
}

/// Single-definition accessor for [`NOTO_SANS_KR_BOLD`] — see
/// [`vazirmatn_regular`].
#[inline(never)]
pub fn noto_sans_kr_bold() -> &'static [u8] {
    NOTO_SANS_KR_BOLD
}

/// The CJK face order BOTH the registration below and the measurement
/// chain (`svg.rs`'s fallback chain, which must copy the raster db's
/// per-cluster order) resolve runs through: the family each face
/// answers to in `textmetrics::resolve`. SC leads — the zh-Hans wave's
/// drop — so shared Han codepoints resolve to Simplified forms
/// everywhere and the shipped zh rendering never moves; JP follows for
/// Japanese documents' kana/Kanji the SC subset lacks, KR last for
/// Hangul (only the KR face covers it). The egui shell is the one
/// place the order varies — per-context, it follows the UI language's
/// regional face (`theme::install_fonts`), with no wrap/raster
/// agreement to preserve.
pub const CJK_FACE_ORDER: &[&str] = &["Noto Sans SC", "Noto Sans JP", "Noto Sans KR"];

/// Register the non-Latin fallback faces into BOTH font databases —
/// `textmetrics` (wrap measurement) and `raster` (the usvg fontdb) —
/// so RTL and CJK shape text measures and rasterizes with the vendored
/// faces instead of falling off at the Latin chain. Registration ORDER
/// is the raster's per-cluster fallback order (usvg walks the database
/// as loaded): Vazirmatn ahead of the CJK faces in [`CJK_FACE_ORDER`],
/// matching how the measurement chain resolves runs. Idempotent per
/// process (the pending lists are consumed at each database's one lazy
/// build; repeated constructors must not stack copies). Call before
/// the first measurement or raster: `main` does it for the CLI,
/// `theme::install_fonts` for every dc-ui context.
///
/// An EMPTY slice (#511: the CJK faces are absent from the web
/// payload) registers nothing — the face is simply not in the chain,
/// exactly like an install without it.
pub fn register_complex_script_faces() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        for bytes in [
            VAZIRMATN_REGULAR,
            VAZIRMATN_BOLD,
            NOTO_SANS_SC_REGULAR,
            NOTO_SANS_SC_BOLD,
            NOTO_SANS_JP_REGULAR,
            NOTO_SANS_JP_BOLD,
            NOTO_SANS_KR_REGULAR,
            NOTO_SANS_KR_BOLD,
        ]
        .into_iter()
        .filter(|bytes| !bytes.is_empty())
        {
            textmetrics::register_face_bytes(bytes.to_vec());
            raster::register_face_bytes(bytes.to_vec());
        }
    });
}

/// The round-trip verifier (`dc roundtrip --verify`).
pub mod roundtrip {
    use anyhow::{bail, Context, Result};
    use std::path::Path;

    use crate::svg;

    /// The `dc roundtrip --verify` contract (v0.2): canonical XML of
    /// re-serialized parts, byte equality of untouched parts, model and
    /// render equality. Public so the harness runs the SAME verifier
    /// (the #115 Replace All round-trip test).
    pub fn verify_roundtrip(
        source: &vsdx::Document,
        src_path: &Path,
        out_path: &Path,
    ) -> Result<()> {
        let src_pkg = source.package.as_ref().context("source package missing")?;
        let out_pkg = vsdx::Package::open(out_path)?;
        let modeled: Vec<String> = vsdx::write::modeled_parts(source);

        let src_names: Vec<&str> = src_pkg.part_names();
        let out_names: Vec<&str> = out_pkg.part_names();
        if src_names != out_names {
            bail!(
                "part inventory differs: missing {:?}, extra {:?}",
                src_names
                    .iter()
                    .filter(|n| !out_names.contains(n))
                    .collect::<Vec<_>>(),
                out_names
                    .iter()
                    .filter(|n| !src_names.contains(n))
                    .collect::<Vec<_>>()
            );
        }

        let mut mismatches = Vec::new();
        for name in &src_names {
            let (a, b) = (src_pkg.part(name).unwrap(), out_pkg.part(name).unwrap());
            if modeled.iter().any(|m| m == name) {
                let (ca, cb) = (vsdx::canonical_form(a), vsdx::canonical_form(b));
                if ca != cb {
                    mismatches.push(format!("{name}: canonical XML differs"));
                }
            } else if a != b {
                mismatches.push(format!("{name}: bytes differ (should be verbatim)"));
            }
        }
        if let Some(first) = mismatches.first() {
            bail!(
                "round-trip verification failed ({} part(s) differ): {}",
                mismatches.len(),
                first
            );
        }

        let reparsed = vsdx::parse::parse(out_path)?;
        if !source.same_model(&reparsed) {
            bail!("re-parsed model differs from source model");
        }

        // Render equality: same picture in, same picture out.
        for (i, (a, b)) in source.pages.iter().zip(&reparsed.pages).enumerate() {
            let sa = svg::render_page(source, a)?;
            let sb = svg::render_page(&reparsed, b)?;
            if sa != sb {
                bail!(
                    "rendered page {} differs between source and round-trip",
                    i + 1
                );
            }
        }
        if !source.masters.is_empty()
            && svg::render_masters(source)? != svg::render_masters(&reparsed)?
        {
            bail!("rendered master contact sheet differs between source and round-trip");
        }

        println!(
            "verify PASS: {} parts ({} re-serialized, {} verbatim), model and renders equal — {}",
            src_names.len(),
            modeled.len(),
            src_names.len() - modeled.len(),
            src_path.display()
        );
        Ok(())
    }
}
