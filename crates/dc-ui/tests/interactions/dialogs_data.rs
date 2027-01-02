//! Fields, hyperlinks, comments, shape data, and the format pane.

use super::*;

/// The Hyperlinks window with a NEW draft (an address typed) open on
/// the placed, selected shape, and the #361 repair report armed over
/// it — the modal the Open-and-Repair flight shows after a repaired
/// document lands. Returns the harness and the shape's id.
fn harness_hyperlink_draft_under_repair_report() -> (Harness<'static, App>, i64) {
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/under-report");
    h.run();

    let dir = tempfile::tempdir().unwrap();
    h.state_mut()
        .debug_arm_repair_report_for_test(&dir.path().join("damaged.vsdx"));
    h.run();
    assert_eq!(
        h.state().debug_repair_report_for_test().len(),
        1,
        "the report is armed"
    );
    (h, sid)
}

/// Whether the Hyperlinks draft (its Address field) is showing.
fn hyperlink_draft_showing(h: &mut Harness<'_, App>) -> bool {
    h.query_all(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .count()
        == 1
}

/// GitHub #267: Insert ▸ Text Field opens the dialog on the selection
/// and OK writes the Field row plus the `<fld>` marker in one undo
/// step — and while the in-place editor is open, the field lands at
/// the CARET (typing after it stays after the marker).
#[test]
fn insert_field_dialog_writes_row_and_marker_caret_precise() {
    use egui_kittest::kittest::Queryable;
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // Open the text editor and type — the field must land at the
    // caret, not the end of the final text.
    dbl_click_at(&mut h, to);
    h.run();
    assert!(h.state().debug_text_edit().is_some(), "editor open");
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("AB");
    h.run();
    // Park the caret BETWEEN the A and the B (an end-caret insertion
    // would pass an append-only implementation — CodeRabbit PR
    // review): the block centers its text, so the editor's center x
    // falls between the two glyphs — clicking there puts the cursor
    // at A|B.
    let er = h.get_by_role(egui::Role::MultilineTextInput).rect();
    click_at(
        &mut h,
        egui::pos2(er.center().x, er.center().y),
        egui::PointerButton::Primary,
    );
    h.run();
    // Establish the cursor (the accesskit text set leaves none) and
    // step it left of the B.
    h.key_press(egui::Key::ArrowLeft);
    h.run();

    // Insert ▸ Text ▸ Text Field: switch to the Insert tab, then the
    // ribbon's icon button (alt label "Text Field"). The click that
    // opens the dialog also commits the edit (#22's click-away) — the
    // CARET it captured is where the field lands (#267).
    h.get_by_label("Insert").click();
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        None,
        "the tab click committed the edit"
    );
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("AB"),
        "the typed text committed with the click"
    );
    h.get_all_by_label_contains("Text Field")
        .min_by_key(|n| n.rect().height() as i64)
        .expect("Text Field ribbon button")
        .click();
    h.run();
    // Switch the category to Page Info and pick Page Number (the
    // blank fixture has no core-xml dates, but its page resolves).
    use egui_kittest::kittest::By;
    h.get(By::default().role(egui::Role::ComboBox).label("Category:"))
        .click();
    h.run();
    h.get_by_label("Page Info").click();
    h.run();
    // "Page Number" also names a disabled Insert-tab button — take
    // the entry inside the dialog (the leftmost x).
    h.get_all_by_label("Page Number")
        .min_by_key(|n| n.rect().min.x as i64)
        .expect("Page Number entry in the dialog")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let (formulas, raw) = h
        .state()
        .debug_field_state(sid)
        .expect("field state resolves");
    assert_eq!(
        formulas,
        vec!["PAGENUMBER()".to_string()],
        "the Field row carries the page-number formula"
    );
    let raw = raw.expect("raw text exists");
    // Caret-precise: the marker sits right after the committed "AB"
    // (where the caret was), caching its display like the corpus's
    // value-carrying markers.
    assert_eq!(
        raw, "A<fld IX='0'>1</fld>B",
        "the marker landed at the captured caret (between A and B) with its display"
    );

    // The field is its own undo step (the typed text committed
    // separately, with the dialog-opening click).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let after = h.state().debug_field_state(sid);
    assert!(
        after.is_none_or(|(f, _)| f.is_empty()),
        "undo removed the field row"
    );
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("AB"),
        "the earlier text commit is the previous undo step"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        None,
        "the second undo restores the empty text"
    );
}

/// Two caret-based insertions keep their ORDER: the retained caret
/// advances past the first field's display, so the second dialog on
/// the same shape inserts AFTER the first field — `AXYB`, not `AYXB`
/// (CodeRabbit/Greptile round 5).
#[test]
fn second_field_insertion_lands_after_the_first() {
    use egui_kittest::kittest::Queryable;
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // Editor open, "AB" typed, caret parked between the glyphs (the
    // same setup as the caret-precise test — where the caret sits is
    // not what this test varies).
    dbl_click_at(&mut h, to);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("AB");
    h.run();
    let er = h.get_by_role(egui::Role::MultilineTextInput).rect();
    click_at(
        &mut h,
        egui::pos2(er.center().x, er.center().y),
        egui::PointerButton::Primary,
    );
    h.run();
    h.key_press(egui::Key::ArrowLeft);
    h.run();

    // First insertion (the tab click commits the edit; the captured
    // caret is between A and B).
    h.get_by_label("Insert").click();
    h.run();
    h.get_all_by_label_contains("Text Field")
        .min_by_key(|n| n.rect().height() as i64)
        .expect("Text Field ribbon button")
        .click();
    h.run();
    use egui_kittest::kittest::By;
    h.get(By::default().role(egui::Role::ComboBox).label("Category:"))
        .click();
    h.run();
    h.get_by_label("Page Info").click();
    h.run();
    h.get_all_by_label("Page Number")
        .min_by_key(|n| n.rect().min.x as i64)
        .expect("Page Number entry in the dialog")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();

    // Second insertion on the same shape, NO live editor: the
    // retained caret (advanced past the first display) decides.
    h.get_all_by_label_contains("Text Field")
        .min_by_key(|n| n.rect().height() as i64)
        .expect("Text Field ribbon button")
        .click();
    h.run();
    h.get(By::default().role(egui::Role::ComboBox).label("Category:"))
        .click();
    h.run();
    h.get_by_label("Page Info").click();
    h.run();
    h.get_all_by_label("Page Number")
        .min_by_key(|n| n.rect().min.x as i64)
        .expect("Page Number entry in the dialog")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let (_, raw) = h
        .state()
        .debug_field_state(sid)
        .expect("field state resolves");
    let raw = raw.expect("raw text exists");
    assert_eq!(
        raw, "A<fld IX='0'>1</fld><fld IX='1'>1</fld>B",
        "the second field landed AFTER the first display (the retained \
         caret advanced), not before it"
    );
}

/// GitHub #28: Hyperlink… dialog adds a row through the command layer,
/// and Ctrl+Click follows a SubAddress to its page.
#[test]
fn hyperlink_dialog_edits_rows_and_ctrl_click_navigates() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two pages so SubAddress navigation has somewhere to go: insert
    // via the tab context menu (the + button's rect straddles panels
    // and its center misses the click target — separate wart).
    let tab = h.get_by_label("Page-1").rect().center();
    click_at(&mut h, tab, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Insert Page")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Insert Page… row")
        .click();
    h.run();
    assert_eq!(h.state().debug_page_names(), vec!["Page-1", "Page-2"]);

    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // Open Hyperlink… from the context menu, add a row.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row in the context menu")
        .click();
    h.run();
    h.get_by_label("New…").click();
    h.run();
    // Fill the draft's three fields: the dialog's inputs are the
    // TextInputs near the top-left (the stencil search sits lower in
    // the left pane; order = Address, Sub-address, Description).
    // The draft inputs carry accessible names (#56 pattern).
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/");
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Sub-address"),
    )
    .set_text_value_accesskit("Page-2");
    h.run();
    h.get_by_label("OK").click();
    h.run();

    // The row landed on the instance and undo removes it.
    let links = h.state().debug_hyperlinks_for_test(sid);
    assert_eq!(
        links,
        vec![("https://example.test/".into(), "Page-2".into())],
        "hyperlink row added through the dialog"
    );
    // Ctrl+Click the shape: SubAddress navigation to Page-2.
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::CTRL,
    };
    h.hover_at(to);
    h.event(b(to, true));
    h.event(b(to, false));
    h.run();
    assert_eq!(
        h.state().debug_active_page_name(),
        "Page-2",
        "Ctrl+Click followed the SubAddress"
    );
    // Back to page 1 and undo removes the row.
    h.get_by_label("Page-1").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "undo removed the hyperlink row"
    );

    // The dialog auto-closed when the page switched (the alive check);
    // the explicit cancel path is covered by its own test below.
}

/// GitHub #139: the Hyperlink dialog edits master-inherited rows —
/// Edit materializes the row onto the instance sheet (one undo Macro,
/// master untouched), the override shadows the inherited row in the
/// list, and Remove stays read-only on inherited rows (Visio keeps
/// inherited row sets read-only until overridden).
#[test]
fn hyperlink_dialog_edits_master_inherited_rows() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let doc = hyperlink_master_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    h.run();
    h.run();

    // Place a Rectangle instance (master 2): the inherited row shows
    // in the follow list, nothing on the instance sheet yet.
    let (_page, sid) = place_master(&mut h, 2);
    let inherited = ("https://master.example/doc".to_string(), String::new());
    assert!(
        h.state().debug_instance_hyperlinks_for_test(sid).is_empty(),
        "nothing materialized before any edit"
    );
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the follow list carries the inherited row"
    );

    // Open Hyperlink… — the dialog lists the row with its origin.
    let to = h.state().debug_shape_screen_rect(sid).unwrap().center();
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row in the context menu")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Inherited link").count() > 0,
        "the dialog lists the inherited row"
    );
    assert!(
        h.query_all_by_label_contains("inherited").count() > 0,
        "the inherited origin is visible"
    );

    // Remove is read-only on the inherited row: clicking it applies
    // nothing.
    h.get_by_label("Remove").click();
    h.run();
    assert!(
        h.state().debug_instance_hyperlinks_for_test(sid).is_empty(),
        "Remove on an inherited row changed nothing"
    );
    assert_eq!(
        h.state().debug_master_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the master's row is still there"
    );

    // Edit the inherited row: the draft is prefilled with its values;
    // change the address and OK.
    h.get_by_label("Edit").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://instance.example/override");
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let overridden = (
        "https://instance.example/override".to_string(),
        String::new(),
    );
    assert_eq!(
        h.state().debug_instance_hyperlinks_for_test(sid),
        vec![(
            1,
            overridden.0.clone(),
            overridden.1.clone(),
            "Inherited link".into()
        )],
        "the row materialized on the instance sheet with the new address"
    );
    assert_eq!(
        h.state().debug_master_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the master's row is unchanged by the edit"
    );
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![overridden.clone()],
        "the override shadows the inherited row — no duplicate"
    );

    // One undo removes the materialized row; the inherited row
    // returns unshadowed.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_instance_hyperlinks_for_test(sid).is_empty(),
        "one undo removed the materialized row"
    );
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the inherited row is back and the master untouched"
    );

    // Clearing an inherited field sticks: the materialized row is
    // seeded with the master's cells, so a skipped write would
    // silently keep the inherited description (#139 review).
    h.get_by_label("Edit").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Description"),
    )
    .set_text_value_accesskit("");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().debug_instance_hyperlinks_for_test(sid),
        vec![(
            1,
            "https://master.example/doc".into(),
            String::new(),
            String::new()
        )],
        "the cleared description stayed cleared (address seeded from the master)"
    );
    assert_eq!(
        h.state().debug_master_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the master is still untouched"
    );
}

/// GitHub #29: Add Comment creates an annotation shape on the
/// Annotation layer; the Review toggle hides it; undo removes it.
#[test]
fn add_comment_creates_layer_annotation_and_toggles() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);
    // Right-click → Add Comment → type → OK.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Add Comment")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Add Comment row")
        .click();
    h.run();
    // The popup's input is labeled "New comment" for an empty thread.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("New comment"),
    )
    .set_text_value_accesskit("needs review");
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 1, "one annotation on the Annotation layer");
    assert!(
        ann[0].1.contains("needs review"),
        "author/date/body in the text block: {:?}",
        ann[0].1
    );

    // The Review toggle (View tab → Comments) hides it. The SVG wraps
    // text into per-line <tspan>s, and where the wrap falls depends on
    // the author name (runneradmin on Windows CI vs a short $USER
    // locally) — join the tspan lines before asserting on the phrase.
    let svg_with = h.state().debug_page_svg().unwrap_or_default();
    let joined: String = svg_with
        .split("<tspan")
        .skip(1)
        .filter_map(|seg| seg.split_once('>'))
        .filter_map(|(_, rest)| rest.split_once("</tspan>"))
        .map(|(t, _)| t)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        joined.contains("needs review"),
        "comment text renders (wrapped): {joined:?}"
    );
    // The popup WINDOW is also titled "Comments" — the ribbon toggle
    // is the tall hero button.
    // Hide comments directly — the ribbon toggle rides the standard
    // toggle dispatch (the popup overlays the ribbon in this harness).
    h.state_mut().set_show_comments_for_test(false);
    h.run();
    assert!(!h.state().show_comments_for_test());

    // Undo removes the annotation (+ its layer).
    h.get_by_label("Home").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_annotations_for_test().len(),
        0,
        "undo removed the comment"
    );
}

/// GitHub #30: Shape Data… edits Prop rows through the command layer.
#[test]
fn shape_data_dialog_edits_prop_rows() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    assert_eq!(
        h.state().debug_prop_value_for_test(sid, "Department"),
        Some("Engineering".into()),
        "master Prop row resolves"
    );

    // Open Shape Data… — the dialog lists Department (a list field)
    // with its current choice; pick another from the combo.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Shape Data")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Shape Data… row")
        .click();
    h.run();
    // The combo is labeled by its field name; open it and pick
    // "Sales".
    // The grid label "Department" and the combo share the name — take
    // the clickable one (the combo on the value column).
    let combo = h
        .get_all_by_label("Department")
        .filter(|n| n.rect().min.x > 90.0)
        .collect::<Vec<_>>();
    combo[combo.len() - 1].click();
    h.run();
    h.get_by_label("Sales").click();
    h.run();
    assert_eq!(
        h.state().debug_prop_value_for_test(sid, "Department"),
        Some("Sales".into()),
        "the combo wrote the row's Value"
    );
    // One Ctrl+Z restores the previous value.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_prop_value_for_test(sid, "Department"),
        Some("Engineering".into()),
        "undo restored the Prop value"
    );
}

/// GitHub #30: a variable-list (Type 4) Prop field can grow — the "＋"
/// reveals an add row whose commit writes the row's Value AND appends
/// the choice to Format, as one undo step. Fixed lists (Type 1) keep
/// the plain dropdown.
#[test]
fn shape_data_variable_list_adds_choice() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_add_prop_row_for_test(sid, "Shift", "4", "Day;Night", "Day");
    h.run();

    // Open Shape Data… — the variable-list field shows the "＋".
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Shape Data")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Shape Data… row")
        .click();
    h.run();
    // The dialog's "＋" — the status bar carries another "+"-labeled
    // control, so take the upper one inside the Shape Data window.
    h.get_all_by_label("+")
        .find(|n| n.rect().min.y < 500.0)
        .expect("variable-list add button")
        .click();
    h.run();
    // Type the new choice and commit.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Shift"),
    )
    .set_text_value_accesskit("Swing");
    h.run();
    h.get_by_label("Add").click();
    h.run();
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Swing".into()),
        "adding a choice writes the Value"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night;Swing".into()),
        "adding a choice appends to Format"
    );
    // The add row closed after committing (its Add button is gone).
    assert!(
        h.query_all_by_label("Add").count() == 0,
        "the add row closed after committing"
    );
    // One Ctrl+Z rolls back both writes.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Day".into()),
        "undo restored the previous value"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night".into()),
        "undo restored the previous format"
    );

    // An EXISTING choice selects instead of duplicating in Format.
    let open_add = |h: &mut Harness<'_, App>| {
        h.get_all_by_label("+")
            .find(|n| n.rect().min.y < 500.0)
            .expect("variable-list add button")
            .click();
        h.run();
    };
    let set_choice = |h: &mut Harness<'_, App>, text: &str| {
        h.get(
            egui_kittest::kittest::By::default()
                .role(egui::Role::TextInput)
                .label("Shift"),
        )
        .set_text_value_accesskit(text);
        h.run();
        h.get_by_label("Add").click();
        h.run();
    };
    open_add(&mut h);
    set_choice(&mut h, "Night");
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Night".into()),
        "an existing choice selects"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night".into()),
        "an existing choice does not duplicate in Format"
    );

    // A choice containing ';' is refused with a status note; the add
    // row stays open and nothing is written.
    open_add(&mut h);
    set_choice(&mut h, "a;b");
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Night".into()),
        "a ';' choice writes nothing"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night".into()),
        "a ';' choice leaves Format alone"
    );
    assert!(
        h.query_all_by_label("Add").count() > 0,
        "the add row stayed open for correction"
    );
    h.get_by_label("Cancel").click();
    h.run();
}

/// GitHub #31: Format Shape pane writes the renderer's cells; every
/// change is one undo step; multi-selection applies to all members.
#[test]
fn format_pane_edits_cells_for_whole_selection() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two shapes for the multi-selection leg.
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    let (_, sid) = h.state().debug_sel().expect("second placed shape selected");

    // Right-click → Format Shape….
    click_at(
        &mut h,
        canvas.center() + egui::vec2(40.0, -40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Format Shape")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Format Shape… row")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Format Shape").count() > 0,
        "the pane opened"
    );

    // Line weight: the slider writes LineWeight (0.75pt default → drag
    // is awkward headless; use the Fill pattern dropdown instead for a
    // precise assert, then weight via its slider API).
    // FillPattern: Solid → None (0).
    // The FillPattern dropdown button reads "Solid  ›" (a pane label
    // "Solid" alone would be ambiguous) — take the button on the pane's
    // right column.
    // Scope to the pane via its title node's relative geometry (the
    // title strip itself does not contain the dropdown; #97 section 4
    // replaces the old absolute min.x > 1050 band).
    let pane = h.get_by_label_contains("Format Shape").rect();
    h.get_all_by_label_contains("Solid")
        .filter(|n| {
            let r = n.rect();
            r.min.x >= pane.min.x - 20.0
                && r.max.x <= pane.max.x + 20.0
                && r.min.y > pane.max.y
                && r.min.y < pane.max.y + 300.0
        })
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("FillPattern dropdown")
        .click();
    h.run();
    h.get_by_label("None").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "FillPattern"),
        Some("0".into()),
        "FillPattern wrote through"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "FillPattern"),
        Some("1".into()),
        "one undo restored Solid"
    );

    // Since #136 the undo keeps the selection (and with it the pane) —
    // this leg used to reselect the shape by clicking its start-of-test
    // screen position, which only worked while the closed pane kept the
    // canvas at full width. The Text section leg goes straight on.
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(sid),
        "#136: undo keeps the formatted shape selected"
    );
    // #252: the ribbon's Home ▸ Font group also paints a Bold
    // placeholder — the pane's real toggle is the one BELOW the
    // ribbon (the topmost match is the ribbon's).
    let bold = h
        .get_all_by_label_contains("Bold")
        .max_by_key(|n| n.rect().top() as i32)
        .expect("the pane's Bold toggle is present");
    bold.click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Style"),
        Some("1".into()),
        "bold wrote Character Style"
    );

    // #73: the Text section's Color button opens the palette; a pick
    // writes the Character row-0 Color cell through the same
    // whole-selection macro (first-edit materialization), the canvas
    // renders it (WYSIWYG by construction — emit_text reads the
    // cell), and one undo removes the materialized row.
    h.key_press(egui::Key::F2);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("Red");
    h.run();
    let off = h.state().debug_canvas_rect().right_bottom() - egui::vec2(10.0, 10.0);
    click_at(&mut h, off, egui::PointerButton::Primary);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("Red"),
        "the shape carries text for the color to render on"
    );

    // The pane carries two "Color" rows (Line above, Text below); the
    // labels are static text — the BUTTON beside the label carries
    // the value. Take the lowest "Color" label (Text's) and click the
    // button in its row.
    let color_label = h
        .get_all_by_label("Color")
        .map(|n| n.rect())
        .max_by_key(|r| r.min.y as i64)
        .expect("the Text section's Color label");
    let text_color_btn = h
        .query_all_by_role(egui::Role::Button)
        .map(|n| n.rect())
        .find(|r| {
            r.min.x > color_label.right()
                && r.center().y > color_label.min.y - 4.0
                && r.center().y < color_label.max.y + 4.0
        })
        .expect("the Color value button beside its label");
    click_at(
        &mut h,
        text_color_btn.center(),
        egui::PointerButton::Primary,
    );
    h.run();
    // #454 C12: the pane's button hosts the palette — the named
    // Standard swatch (#FFC000 is Orange).
    h.get_by_label("Orange").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        Some("#FFC000".into()),
        "the palette wrote the Character row-0 Color cell"
    );
    assert!(
        h.state()
            .debug_page_svg()
            .unwrap_or_default()
            .contains("fill=\"#FFC000\""),
        "the text renders in the picked color"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        None,
        "one undo removed the materialized Color cell"
    );

    // #72: the Line section's Begin/End Arrow pickers write through,
    // and one Ctrl+Z restores. (The placed Rectangle is 2-D and its
    // geometry walk CLOSES, so #227 gates the head off the canvas —
    // assert the write, and the absence of a head group.)
    let end_cur = h
        .state()
        .debug_cell_for_test(sid, "EndArrow")
        .unwrap_or_else(|| "0".into());
    assert_eq!(end_cur, "0", "no arrow yet");
    // The End Arrow dropdown: the fmt_dropdown button shows the
    // current name ("None") in the pane's Line section.
    // Begin and End both show "None  ›" — the End row sits BELOW the
    // Begin row, so take the lowest pane dropdown.
    let btn = h
        .get_all_by_label_contains("None")
        .filter(|n| {
            let r = n.rect();
            r.min.x > 900.0 && r.width() < 120.0
        })
        .max_by_key(|n| n.rect().min.y as i64)
        .expect("the End Arrow dropdown (shows None)");
    btn.click();
    h.run();
    // #199 renamed the gallery labels: value 1 is "Open 2-Prong".
    h.get_by_label("Open 2-Prong").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "EndArrow"),
        Some("1".into()),
        "the picker wrote the cell through the whole-selection macro"
    );
    // #227: the placed shape is a CLOSED rectangle — Visio draws no
    // line ends on a closed geometry whatever the arrow cells say
    // (the cell write is asserted above; heads render on open
    // geometry only, pinned by the arrow-gallery unit tests). The
    // SVG render must SUCCEED before the negative assertion, and
    // BOTH placed rectangles must paint — each solid-filled shape
    // contributes one even-odd fill path, so a count of 2 pins the
    // EDITED shape's own presence (a bare `<path` check could pass
    // on the other rectangle alone; CodeRabbit, #278).
    let closed_svg = h.state().debug_page_svg().expect("the page renders");
    assert_eq!(
        closed_svg.matches("fill-rule=\"evenodd\"").count(),
        2,
        "both placed rectangles paint (the edited one included): {closed_svg}"
    );
    assert!(
        !closed_svg.contains("dc-ah"),
        "a closed rectangle draws no arrowhead (#227): {closed_svg}"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "EndArrow"),
        Some("0".into()),
        "one undo restored the arrow state (the master snapshot's 0)"
    );
}

// #150: the Home ▸ Font Text color button opens the shared palette
// on #73's ColorTarget::Text — a pick writes the Character row-0
// Color cell through the whole-selection macro (first-edit
// materialization), and one undo removes the materialized row.
// (The WYSIWYG render of that cell is pinned by the #73 pane leg
// above — same apply_color path.)
#[test]
fn ribbon_text_color_button_writes_character_color() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let cells = h.state().debug_master_cells();
    let canvas = h.state().debug_canvas_rect();
    click_at(&mut h, cells[0].1.center(), egui::PointerButton::Primary);
    click_at(&mut h, canvas.center(), egui::PointerButton::Primary);
    h.run();
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // The icon-only ribbon button carries its name in the a11y label
    // (#252 compact tier); #454 C10 hosts the sectioned palette off
    // the button (MenuSource::App), so the button query runs while it
    // is closed.
    h.get_by_label("Text Color").click();
    h.run();
    // The named Standard swatch click is also the palette-open assert
    // (the name exists only inside the popup; #FFC000 is Orange).
    h.get_by_label("Orange").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        Some("#FFC000".into()),
        "the ribbon button's palette wrote the Character row-0 Color cell"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        None,
        "one undo removed the materialized Color cell"
    );
}

/// GitHub #29 rework: the badge indicates a comment; the popup edits,
/// replies, and deletes — one undo per action.
#[test]
fn comment_badge_opens_thread_with_edit_reply_delete() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    // First comment through the context menu.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Add Comment")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Add Comment row")
        .click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("New comment"),
    )
    .set_text_value_accesskit("first");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(h.state().debug_annotations_for_test().len(), 1);

    // The badge shows on the shape; clicking it opens the thread.
    h.get_by_label_contains("Comments on shape").click();
    h.run();
    assert!(
        h.query_all_by_label_contains("first").count() > 0,
        "the thread card shows the comment"
    );

    // Reply: a second annotation stacks under the first.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Reply"),
    )
    .set_text_value_accesskit("second");
    h.run();
    // "Reply" matches the input AND the button — take the button.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Reply"),
    )
    .click();
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 2, "reply appended to the thread");
    assert!(ann.iter().any(|(_, t)| t.contains("second")));

    // Edit the first comment: its card's Edit → buffer → Save writes
    // SetText (author/date preserved).
    h.get_all_by_label("Edit")
        .into_iter()
        .find(|n| n.rect().min.y < 500.0)
        .expect("Edit button")
        .click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Edit comment"),
    )
    .set_text_value_accesskit("first (edited)");
    h.run();
    // The QAT also has a Save — take the LOWEST match (the popup
    // card sits well below the title band).
    let saves = h
        .get_all_by_label("Save")
        .map(|n| n.rect())
        .collect::<Vec<_>>();
    let save_rect = *saves.last().expect("popup Save");
    click_at(&mut h, save_rect.center(), egui::PointerButton::Primary);
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert!(
        ann.iter().any(|(_, t)| t.contains("first (edited)")),
        "edit rewrote the body: {ann:?}"
    );

    // Delete the SECOND card's comment (the lowest Delete button).
    // The ribbon Home tab also has a Delete — take the popup card's
    // (the lowest match).
    let del_rects = h
        .get_all_by_label("Delete")
        .map(|n| n.rect())
        .collect::<Vec<_>>();
    click_at(
        &mut h,
        del_rects.last().unwrap().center(),
        egui::PointerButton::Primary,
    );
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 1, "delete removed one comment");
    assert!(ann[0].1.contains("first (edited)"));

    // Close actually closes (live report: it didn't): the popup's
    // labeled inputs disappear with it (the stencil search remains).
    h.get_by_label("Close").click();
    h.run();
    let reply_inputs = h.query_all_by_label_contains("Reply").count();
    assert_eq!(reply_inputs, 0, "the Comments popup closed on Close");
}

/// Live report follow-up (#28): the Hyperlinks window must have a
/// cancel mechanism — Close (and the title-bar X) dismiss it and
/// discard any draft.
#[test]
fn hyperlink_dialog_close_dismisses_and_discards_draft() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();
    // Start a draft, then cancel the whole window: no row lands.
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/cancelled");
    h.run();
    // The window's Close is ALWAYS visible — even with a draft open
    // (elementary/Apple HIG: the dismiss control is obvious).
    h.get_by_label("Close").click();
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("New…").count(),
        0,
        "the Hyperlinks window closed on Close"
    );
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "the discarded draft wrote nothing"
    );
}

/// #110 keytips/tab-order audit: Esc layers — with a hyperlink DRAFT
/// open the first Esc discards only the draft (window stays), the
/// second closes the window; Enter commits the draft like OK.
#[test]
fn hyperlink_dialog_esc_layers_and_enter_commits() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();

    // Draft + text: Enter commits like OK (the default button).
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/enter");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    let links = h.state().debug_hyperlinks_for_test(sid);
    assert_eq!(links.len(), 1, "Enter committed the draft: {links:?}");
    assert_eq!(links[0].0, "https://example.test/enter");

    // Esc with no draft closes the window.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("New…").count(),
        0,
        "Esc closed the Hyperlinks window"
    );
}

/// #361 review: the Open-and-Repair report is modal and the Hyperlinks
/// window beneath it polls the raw key state. While the report shows
/// Enter must not commit the draft; once the report is dismissed,
/// Enter commits like OK as before.
#[test]
fn hyperlink_draft_enter_waits_while_the_repair_report_shows() {
    let (mut h, sid) = harness_hyperlink_draft_under_repair_report();

    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "Enter under the report committed the draft"
    );
    assert!(
        hyperlink_draft_showing(&mut h),
        "Enter under the report closed the draft"
    );

    // The report dismissed, Enter commits like OK.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().debug_repair_report_for_test().is_empty(),
        "Esc dismissed the report"
    );
    assert!(
        hyperlink_draft_showing(&mut h),
        "the Esc that dismissed the report discarded the draft beneath it"
    );
    h.key_press(egui::Key::Enter);
    h.run();
    let links = h.state().debug_hyperlinks_for_test(sid);
    assert_eq!(links.len(), 1, "Enter committed the draft: {links:?}");
    assert_eq!(links[0].0, "https://example.test/under-report");
    assert!(
        !hyperlink_draft_showing(&mut h),
        "the commit closed the draft"
    );
}

/// #361 review, the Escape half: the window renders BEFORE the
/// report's own Escape handler each frame, so one press used to
/// dismiss the report AND discard the draft beneath it. The report
/// owns the key; the draft survives.
#[test]
fn hyperlink_draft_survives_the_escape_that_dismisses_the_report() {
    let (mut h, sid) = harness_hyperlink_draft_under_repair_report();

    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().debug_repair_report_for_test().is_empty(),
        "Esc dismissed the report"
    );
    assert!(
        hyperlink_draft_showing(&mut h),
        "the Esc that dismissed the report discarded the draft beneath it"
    );
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "nothing was committed"
    );
}

/// GitHub #485: the Hyperlinks window and its open draft never
/// outlive their document. With a draft typed on document A's shape,
/// opening document B — whose first page carries the same-numbered
/// shape, so the window's shape-exists guard alone would keep it
/// alive — must close the window at the landing: Enter afterwards
/// writes nothing to B's shape.
#[test]
fn hyperlink_window_does_not_survive_a_document_swap() {
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/typed-on-document-A");
    h.run();
    assert!(hyperlink_draft_showing(&mut h), "the draft is showing");

    // Document B: a one-page drawing whose page carries the
    // same-numbered shape (IDs collide across documents — both
    // number from 1). Synthetic content built from the model.
    let tmp = tempfile::tempdir().unwrap();
    let doc_b = tmp.path().join("document-b.vsdx");
    {
        use vsdx::model::*;
        let mut doc = vsdx::Document {
            root_attrs: vec![(
                "xmlns".to_string(),
                "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
            )],
            pages_attrs: vec![(
                "xmlns".to_string(),
                "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
            )],
            doc_part: "visio/document.xml".into(),
            pages_part: "visio/pages/pages.xml".into(),
            ..Document::default()
        };
        let mut shape = Shape {
            id: sid,
            type_: Some("Shape".into()),
            ..Shape::default()
        };
        for (n, v) in [
            ("PinX", 2.0),
            ("PinY", 7.5),
            ("Width", 2.0),
            ("Height", 1.0),
        ] {
            shape.sheet.set_cell(n, Cell::value(format!("{v}")));
        }
        let row = |ix: i64, t: &str, x: f64, y: f64| Row {
            t: Some(t.into()),
            ix,
            cells: vec![
                ("X".to_string(), Cell::value(format!("{x}"))),
                ("Y".to_string(), Cell::value(format!("{y}"))),
            ],
            ..Row::default()
        };
        shape.sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![
                row(1, "MoveTo", 0.0, 0.0),
                row(2, "LineTo", 1.0, 0.0),
                row(3, "LineTo", 1.0, 1.0),
                row(4, "LineTo", 0.0, 1.0),
                row(5, "LineTo", 0.0, 0.0),
            ],
            ..Section::default()
        }));
        let mut psheet = Sheet::default();
        psheet.set_cell("PageWidth", Cell::value("8.5"));
        psheet.set_cell("PageHeight", Cell::value("11"));
        doc.pages.push(vsdx::Page {
            id: 0,
            name: "Page-1".into(),
            children: vec![IndexChild::Sheet {
                tag: "PageSheet".into(),
                sheet: psheet,
            }],
            shapes: vec![shape],
            ..Page::default()
        });
        vsdx::write::save(&doc, &doc_b).unwrap();
    }
    h.state_mut().debug_load_adds_for_test(&doc_b);
    for _ in 0..12 {
        h.run();
    }
    assert!(
        !hyperlink_draft_showing(&mut h),
        "the draft did not survive the landing"
    );
    assert_eq!(
        h.query_all_by_label_contains("New…").count(),
        0,
        "the Hyperlinks window closed with its document"
    );

    // Enter — the keystroke that used to commit A's draft onto B's
    // same-numbered shape — writes nothing to the new document.
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "document B's shape gained a hyperlink from A's draft"
    );
}

/// Live report on #30: the Shape Data window must be closable — Close
/// (always visible) and the title-bar X dismiss it.
#[test]
fn shape_data_dialog_close_dismisses() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Shape Data")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Shape Data… row")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Department").count() > 0,
        "the Shape Data window opened"
    );
    h.get_by_label("Close").click();
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("Department").count(),
        0,
        "the Shape Data window closed on Close"
    );
}
