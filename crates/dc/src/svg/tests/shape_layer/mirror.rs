//! Master/instance mirroring: uniform-scale vs guarded-absolute children, the mirror env, User-row shadowing, and formula rewriting edge cases.

use super::*;

#[test]
fn mirrored_proportional_child_keeps_uniform_scale() {
    let (root, inst) = role_master_fixture();
    let (iw, ih) = (2.657480296178819, 5.528301723437821);
    let (mw, mh) = (1.181102362204724, 0.7874015748031495);
    let (kx, ky) = (iw / mw, ih / mh); // 2.25 × 7.020943
    let env = mirror_env(&root, &inst, iw, ih);
    // Container (Sheet.5!Width*1 …): exactly the historical uniform
    // scale — no regression for proportional children.
    let (t, k) = mirror_child_transform(&root.sub_shapes[0], &env, (kx, ky)).unwrap();
    assert_eq!(t, "scale(2.250000,7.020943)", "got {t}");
    assert!(
        (k - 2.25f64.min(7.020943)).abs() < 1e-6,
        "the width scale is the smaller axis: {k}"
    );
}

#[test]
fn mirrored_guarded_child_keeps_absolute_size() {
    let (root, inst) = role_master_fixture();
    let (iw, ih) = (2.657480296178819, 5.528301723437821);
    let env = mirror_env(&root, &inst, iw, ih);
    // Icon: 4×4.3 mm stays absolute; its pin re-evaluates against the
    // instance Height (User.IconY = H − InfoPanelHeight/2).
    let (t, _) = mirror_child_transform(&root.sub_shapes[1], &env, (2.25, 7.02)).unwrap();
    let m = parse_tf(&t);
    let e_py = ih - 0.2362204724409449 / 2.0; // 5.410191487…
    let m_py = 0.6692913385826771;
    let m_h = 0.1692913385826771;
    // wanted ∘ placed⁻¹ for angle 0, scale 1: pure translate by the
    // pin delta (effective LocPin = W/2 in both frames).
    let expected_ty = -((e_py - 0.1692913385826771 / 2.0) - (m_py - m_h / 2.0));
    assert!((m[0] - 1.0).abs() < 1e-6, "a={}", m[0]);
    assert!((m[3] - 1.0).abs() < 1e-6, "d={}", m[3]);
    assert!(m[4].abs() < 1e-6, "e={}", m[4]);
    assert!(
        (m[5] - expected_ty).abs() < 1e-5,
        "f={} expected {expected_ty}",
        m[5]
    );
}

#[test]
fn mirrored_literal_child_falls_back_to_uniform_scale() {
    let (root, inst) = role_master_fixture();
    let env = mirror_env(&root, &inst, 2.657480296178819, 5.528301723437821);
    // No formulas anywhere: behavior is byte-identical to the old
    // uniform wrapper.
    let (t, _) = mirror_child_transform(&root.sub_shapes[2], &env, (2.25, 7.020943)).unwrap();
    assert_eq!(t, "scale(2.250000,7.020943)", "got {t}");
}

#[test]
fn mirror_env_resolves_user_formulas_against_instance_height() {
    let (root, inst) = role_master_fixture();
    let env = mirror_env(&root, &inst, 2.657480296178819, 5.528301723437821);
    let v = env.get("User.IconY").copied().unwrap();
    assert!((v - (5.528301723437821 - 0.2362204724409449 / 2.0)).abs() < 1e-9);
}

/// A locally CLEARED User row (`V=''`) shadows the master's
/// numeric binding — the string env seeds the empty value, and
/// the numeric env must not keep the master's 42 for the
/// evaluator to read first (CodeRabbit round 5). A restated
/// local value still overrides, and no local row still inherits.
#[test]
fn cleared_user_row_shadows_the_master_number() {
    let user_sheet = |v: Option<&str>| {
        let mut sheet = Sheet::default();
        sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "User".into(),
                rows: vec![vsdx::model::Row {
                    n: Some("Label".into()),
                    cells: vec![(
                        "Value".to_string(),
                        Cell {
                            v: v.map(str::to_string),
                            ..Cell::default()
                        },
                    )],
                    ..vsdx::model::Row::default()
                }],
                ..vsdx::model::Section::default()
            }));
        sheet
    };
    let mut doc = Document::default();
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![Shape {
            id: 1,
            sheet: user_sheet(Some("42")),
            ..Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    // No local row: the master's 42 inherits.
    let inherit = Shape {
        id: 1,
        master: Some(7),
        ..Shape::default()
    };
    let chain = [&inherit];
    assert_eq!(
        shape_env(&doc, &inherit, &chain).get("User.Label").copied(),
        Some(42.0),
        "no local row inherits the master's number"
    );
    // A cleared local row removes the binding.
    let cleared = Shape {
        id: 1,
        master: Some(7),
        sheet: user_sheet(Some("")),
        ..Shape::default()
    };
    let chain = [&cleared];
    assert_eq!(
        shape_env(&doc, &cleared, &chain).get("User.Label"),
        None,
        "a cleared row shadows the master's number"
    );
    // A restated local value overrides.
    let local = Shape {
        id: 1,
        master: Some(7),
        sheet: user_sheet(Some("7")),
        ..Shape::default()
    };
    let chain = [&local];
    assert_eq!(
        shape_env(&doc, &local, &chain).get("User.Label").copied(),
        Some(7.0),
        "a local value overrides the master's"
    );

    // An Inh-marked row inherits instead of overriding — its
    // numeric cache is the stale snapshot; and an Inh-marked
    // EMPTY cache inherits rather than clearing (CodeRabbit
    // agent review).
    let with_row = |f: Option<&str>, v: Option<&str>| {
        let mut sheet = vsdx::model::Sheet::default();
        sheet
            .children
            .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                name: "User".into(),
                rows: vec![vsdx::model::Row {
                    n: Some("Label".into()),
                    cells: vec![(
                        "Value".to_string(),
                        vsdx::model::Cell {
                            v: v.map(str::to_string),
                            f: f.map(str::to_string),
                            ..vsdx::model::Cell::default()
                        },
                    )],
                    ..vsdx::model::Row::default()
                }],
                ..vsdx::model::Section::default()
            }));
        sheet
    };
    let mut doc2 = Document::default();
    doc2.masters.push(vsdx::model::Master {
        id: 8,
        shapes: vec![Shape {
            id: 1,
            sheet: user_sheet(Some("42")),
            ..Shape::default()
        }],
        ..vsdx::model::Master::default()
    });
    let stale = Shape {
        id: 1,
        master: Some(8),
        sheet: with_row(Some("Inh"), Some("41")),
        ..Shape::default()
    };
    let chain = [&stale];
    assert_eq!(
        shape_env(&doc2, &stale, &chain).get("User.Label").copied(),
        Some(42.0),
        "an Inh row's stale cache does not override the master"
    );
    let inh_empty = Shape {
        id: 1,
        master: Some(8),
        sheet: with_row(Some("Inh"), Some("")),
        ..Shape::default()
    };
    let chain = [&inh_empty];
    assert_eq!(
        shape_env(&doc2, &inh_empty, &chain)
            .get("User.Label")
            .copied(),
        Some(42.0),
        "an Inh row's empty cache inherits, it does not clear"
    );
}

/// A master size formula the instance cannot evaluate keeps the
/// master's cached value, whether the instance omits the whole row
/// or only the cell (Greptile on PR #343).
#[test]
fn unevaluable_master_formulas_stay_unscaled_on_both_paths() {
    let render = |omit_row: bool| {
        let mut x = geo_row(2, "LineTo", &[("Y", 0.0)]);
        x.cells.push((
            "X".into(),
            Cell {
                v: Some("1.8".into()),
                f: Some("Width-User.Missing".into()),
                ..Cell::default()
            },
        ));
        let mut master = shape_at(1, (1.0, 0.5), 2.0, 1.0, 0.0);
        push_geo(
            &mut master,
            vec![
                geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
                x,
                geo_row(3, "LineTo", &[("X", 2.0), ("Y", 1.0)]),
            ],
        );
        let mut inst = shape_at(1, (4.0, 5.0), 4.0, 2.0, 0.0);
        inst.master = Some(7);
        let mut rows = vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)])];
        if !omit_row {
            rows.push(geo_row(2, "LineTo", &[("Y", 0.0)]));
        }
        rows.push(geo_row(3, "LineTo", &[("X", 4.0), ("Y", 2.0)]));
        push_geo(&mut inst, rows);
        let (mut doc, page) = page_fixture(vec![inst]);
        doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![master],
            ..vsdx::model::Master::default()
        });
        render_page(&doc, &page).unwrap()
    };
    for omit_row in [true, false] {
        let svg = render(omit_row);
        assert!(
            svg.contains("L 1.80000 ") && !svg.contains("L 3.60000 "),
            "omit_row={omit_row}: {svg}"
        );
    }
}

/// Inherited master cells in local geometry rows (the network LLD's
/// stretched U-Turn arrows): only a whole-identifier Width/Height
/// reference scales with the instance.
#[test]
fn own_size_references_are_whole_identifiers() {
    assert!(refs_own_size("Width*0.5"));
    assert!(refs_own_size("Height-User.BarWidth"));
    assert!(refs_own_size("MIN(Width,Height)"));
    assert!(!refs_own_size("User.BarWidth"));
    assert!(!refs_own_size("Sheet.5!Width*1"));
    assert!(!refs_own_size("TxtHeight*0.5"));
    assert!(!refs_own_size("Controls.Row_1"));
}
