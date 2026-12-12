//! The font accessors dc-ui's `theme::install_fonts` reads through (#546).
//! Each accessor must hand back exactly the bytes of its const, so the
//! consumer sees the same face whichever form it references.
//!
//! The byte-equality checks cannot see duplication: a second copy of a
//! face only appears in the binary when a consumer references the const
//! cross-crate. So the guards below pin the source shape that prevents
//! that: consumers must not name the face consts, and each accessor must
//! stay `#[inline(never)]`.

use std::fs;
use std::path::Path;

const FACE_CONSTS: &[&str] = &[
    "VAZIRMATN_REGULAR",
    "VAZIRMATN_BOLD",
    "NOTO_SANS_SC_REGULAR",
    "NOTO_SANS_SC_BOLD",
    "NOTO_SANS_JP_REGULAR",
    "NOTO_SANS_JP_BOLD",
    "NOTO_SANS_KR_REGULAR",
    "NOTO_SANS_KR_BOLD",
];

const ACCESSORS: &[&str] = &[
    "vazirmatn_regular",
    "vazirmatn_bold",
    "noto_sans_sc_regular",
    "noto_sans_sc_bold",
    "noto_sans_jp_regular",
    "noto_sans_jp_bold",
    "noto_sans_kr_regular",
    "noto_sans_kr_bold",
];

#[test]
fn font_accessors_return_the_const_bytes() {
    assert_eq!(dc::vazirmatn_regular(), dc::VAZIRMATN_REGULAR);
    assert_eq!(dc::vazirmatn_bold(), dc::VAZIRMATN_BOLD);
    assert_eq!(dc::noto_sans_sc_regular(), dc::NOTO_SANS_SC_REGULAR);
    assert_eq!(dc::noto_sans_sc_bold(), dc::NOTO_SANS_SC_BOLD);
    assert_eq!(dc::noto_sans_jp_regular(), dc::NOTO_SANS_JP_REGULAR);
    assert_eq!(dc::noto_sans_jp_bold(), dc::NOTO_SANS_JP_BOLD);
    assert_eq!(dc::noto_sans_kr_regular(), dc::NOTO_SANS_KR_REGULAR);
    assert_eq!(dc::noto_sans_kr_bold(), dc::NOTO_SANS_KR_BOLD);
}

#[test]
fn dc_ui_does_not_reference_face_consts_cross_crate() {
    let theme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-ui/src/theme.rs");
    let src = fs::read_to_string(&theme).expect("read dc-ui theme.rs");
    for name in FACE_CONSTS {
        let needle = format!("dc::{name}");
        assert!(
            !src.contains(&needle),
            "dc-ui references `{needle}` cross-crate; use the dc accessor so the face is not re-embedded (#546)"
        );
    }
}

#[test]
fn font_accessors_are_inline_never() {
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
    let src = fs::read_to_string(&lib).expect("read dc lib.rs");
    for name in ACCESSORS {
        let sig = format!("pub fn {name}() -> &'static [u8]");
        let pos = src
            .find(&sig)
            .unwrap_or_else(|| panic!("accessor `{name}` missing from dc/src/lib.rs"));
        let head = &src[..pos];
        let attr_ok = head.trim_end().lines().last().map(str::trim) == Some("#[inline(never)]");
        assert!(
            attr_ok,
            "accessor `{name}` must be annotated #[inline(never)] (#546)"
        );
    }
}
