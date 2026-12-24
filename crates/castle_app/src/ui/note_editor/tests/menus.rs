use super::{
    draw,
    header::press,
    input::{click, open, place, point_at, shown, written},
    open_in_app,
};
use gpui::{Focusable, Modifiers, MouseMoveEvent, TestAppContext};

#[gpui::test]
fn equations_can_be_inserted_previewed_edited_and_undone(cx: &mut TestAppContext) {
    let (editor, cx) = open("See", cx);
    place(&editor, "See|", cx);
    cx.simulate_input(" /math");
    cx.simulate_keystrokes("enter");
    assert!(cx.debug_bounds("note-equation-form").is_some());
    cx.simulate_input(r"\frac{1}{2}");
    draw(cx);
    assert!(cx.debug_bounds("markdown-equation").is_some());
    cx.simulate_keystrokes("enter");
    let original = r"See $\frac{1}{2}$";
    assert_eq!(written(&editor, cx), original);
    assert_eq!(shown(&editor, cx), "See \u{fffc}|");
    let at = point_at(&editor, "\u{fffc}", cx);
    click(at, 1, Modifiers::default(), cx);
    assert_eq!(shown(&editor, cx), "See ^\u{fffc}|");
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_input("x^2");
    cx.simulate_keystrokes("enter");
    assert_eq!(written(&editor, cx), "See $x^2$");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), original);
}

#[gpui::test]
fn editing_an_existing_equation_saves_latex_in_the_note(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nSee $x$.\n", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    place(&editor, "See \u{fffc}|.", cx);
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_input(r"\frac{1}{2}");
    cx.simulate_keystrokes("enter cmd-s");
    library.settle(cx);
    assert_eq!(
        library.read("notes/walk.md", cx),
        "# Walk\n\nSee $\\frac{1}{2}$.\n"
    );
}

#[gpui::test]
fn block_math_fits_the_note_and_keeps_following_text(cx: &mut TestAppContext) {
    let (editor, cx) = open("Before after", cx);
    place(&editor, "Before |after", cx);
    cx.simulate_input("/latex");
    cx.simulate_keystrokes("down enter");
    cx.simulate_input(r"\int_0^1 x^2\,dx");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(
        written(&editor, cx),
        "Before\n\n$$\\int_0^1 x^2\\,dx$$\n\nafter"
    );
    assert_eq!(shown(&editor, cx), "|after");
    let bounds = cx.debug_bounds("markdown-equation").unwrap();
    assert!(bounds.size.width > gpui::px(30.) && bounds.size.width < gpui::px(400.));
}

#[gpui::test]
fn find_visits_text_labels_and_cells_and_returns_the_keyboard(cx: &mut TestAppContext) {
    let source = "one RÉD\n\n[[red|réd harbor]] now\n\n| a | b |\n| - | - |\n| réD | c |\n\n```\nred réD\n```\n";
    let (editor, cx) = open(source, cx);
    cx.simulate_keystrokes("cmd-f");
    assert!(cx.debug_bounds("note-find").is_some());
    cx.simulate_input("réd");
    assert_eq!(shown(&editor, cx), "one ^RÉD|");
    cx.simulate_keystrokes("cmd-g");
    assert_eq!(shown(&editor, cx), "^\u{fffc}| now");
    cx.simulate_keystrokes("enter");
    assert_eq!(shown(&editor, cx), "^réD|");
    cx.simulate_keystrokes("shift-enter");
    assert_eq!(shown(&editor, cx), "^\u{fffc}| now");
    cx.simulate_keystrokes("shift-cmd-g shift-cmd-g escape");
    assert_eq!(shown(&editor, cx), "red ^réD|");
    assert!(cx.debug_bounds("note-find").is_none());
    cx.update(|window, cx| assert!(editor.focus_handle(cx).is_focused(window)));
    assert_eq!(written(&editor, cx), source);
}

#[gpui::test]
fn find_uses_the_selection_literally_and_handles_missing_words(cx: &mut TestAppContext) {
    let (editor, cx) = open("first a.b a-b\n\nsecond a.b", cx);
    place(&editor, "first |a.b|", cx);
    cx.simulate_keystrokes("cmd-f cmd-g");
    assert_eq!(shown(&editor, cx), "second ^a.b|");
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("never");
    cx.simulate_keystrokes("cmd-g escape");
    assert_eq!(written(&editor, cx), "first a.b a-b\n\nsecond a.b");
}

#[gpui::test]
fn slash_filters_and_converts_with_one_undo_step(cx: &mut TestAppContext) {
    let (editor, cx) = open("", cx);
    cx.simulate_input("/");
    assert!(cx.debug_bounds("note-commands").is_some());
    cx.simulate_input("head");
    cx.simulate_keystrokes("down enter");
    cx.simulate_input("Walk");
    assert_eq!(written(&editor, cx).trim(), "## Walk");
    cx.simulate_keystrokes("cmd-z cmd-z");
    assert_eq!(written(&editor, cx).trim(), "/head");
    assert!(cx.debug_bounds("note-commands").is_none());
    cx.simulate_keystrokes("cmd-a backspace");
    cx.simulate_input("/");
    cx.simulate_input("bullet");
    cx.simulate_keystrokes("escape");
    assert_eq!(shown(&editor, cx), "/bullet|");
    cx.update(|window, cx| assert!(editor.focus_handle(cx).is_focused(window)));
}

#[gpui::test]
fn commands_do_not_open_in_code_or_in_a_web_address(cx: &mut TestAppContext) {
    let (editor, cx) = open("https:\n\n```\ncode\n```\n\n`inline`", cx);
    for marker in ["https:|", "code|", "inl|ine"] {
        place(&editor, marker, cx);
        cx.simulate_input("/");
        assert!(cx.debug_bounds("note-commands").is_none());
        if marker != "https:|" {
            cx.simulate_input("[[");
            assert!(cx.debug_bounds("note-commands").is_none());
        }
    }
}

#[gpui::test]
fn selected_text_has_a_working_floating_toolbar(cx: &mut TestAppContext) {
    let (editor, cx) = open("a long walk", cx);
    let at = point_at(&editor, "long", cx);
    click(at, 2, Modifiers::default(), cx);
    draw(cx);
    assert!(cx.debug_bounds("note-toolbar").is_some());
    press("note-Bold", cx);
    assert_eq!(written(&editor, cx), "a **long** walk");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("note-toolbar").is_none());
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), "a long walk");
}

#[gpui::test]
fn command_k_edits_a_link_and_unlink_keeps_the_label(cx: &mut TestAppContext) {
    let (editor, cx) = open("to the **garden**", cx);
    place(&editor, "|garden|", cx);
    cx.simulate_keystrokes("cmd-k");
    assert!(cx.debug_bounds("note-link-form").is_some());
    cx.simulate_input("https://example.com");
    cx.simulate_keystrokes("enter");
    let linked = written(&editor, cx);
    assert!(linked.contains("(https://example.com)"), "{linked}");
    place(&editor, "gar|den", cx);
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_input("/different");
    cx.simulate_keystrokes("escape");
    assert_eq!(written(&editor, cx), linked);
    cx.simulate_keystrokes("cmd-k");
    press("note-unlink", cx);
    assert_eq!(written(&editor, cx), "to the **garden**");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), linked);
}

#[gpui::test]
fn choosing_a_note_links_the_file_then_command_k_can_relabel_it(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nVisit ", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    place(&editor, "Visit|", cx);
    cx.simulate_input(" [[");
    cx.simulate_input("har");
    cx.simulate_keystrokes("enter");
    assert!(
        written(&editor, cx).contains("[[notes/harbor]]"),
        "{}",
        written(&editor, cx)
    );
    cx.simulate_keystrokes("cmd-k tab");
    cx.simulate_input("By the sea");
    cx.simulate_keystrokes("enter");
    assert!(
        written(&editor, cx).contains("[[notes/harbor|By the sea]]"),
        "{}",
        written(&editor, cx)
    );
    cx.simulate_keystrokes("backspace");
    assert!(!written(&editor, cx).contains("harbor"));
    cx.simulate_keystrokes("cmd-k");
    assert!(
        library
            .app
            .read_with(cx, |app, _| app.search_palette.is_some())
    );
}

#[gpui::test]
fn hovering_a_note_link_offers_edit_without_navigation(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nVisit [[Harbor]]", cx);
    let editor = library.editor(cx);
    let at = point_at(&editor, "\u{fffc}", cx);
    cx.simulate_event(MouseMoveEvent {
        position: at,
        ..Default::default()
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(510));
    cx.run_until_parked();
    draw(cx);
    press("note-edit-link", cx);
    assert!(cx.debug_bounds("note-link-form").is_some());
    assert_eq!(library.editor(cx), editor);
}

#[gpui::test]
fn inserts_a_table_and_operates_on_its_selected_cell(cx: &mut TestAppContext) {
    let (editor, cx) = open("", cx);
    cx.simulate_input("/");
    cx.simulate_input("table");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Title");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Date");
    assert!(written(&editor, cx).contains("| Title | Date |"));
    let button = cx.debug_bounds("note-block-menu").unwrap();
    click(
        gpui::point(button.right() - gpui::px(30.), button.center().y),
        1,
        Modifiers::default(),
        cx,
    );
    assert!(cx.debug_bounds("note-commands").is_some());
    cx.simulate_keystrokes("down down down down down enter");
    assert!(
        written(&editor, cx).contains("| --- | :-: | --- |"),
        "{}",
        written(&editor, cx)
    );
}

#[gpui::test]
fn clicking_the_language_changes_only_the_fence(cx: &mut TestAppContext) {
    let (editor, cx) = open("```js\nhello\n```", cx);
    let button = cx.debug_bounds("note-block-menu").unwrap();
    click(
        gpui::point(button.right() - gpui::px(20.), button.center().y),
        1,
        Modifiers::default(),
        cx,
    );
    assert!(cx.debug_bounds("note-link-form").is_some());
    cx.simulate_input("rust");
    cx.simulate_keystrokes("enter");
    assert_eq!(written(&editor, cx), "```rust\nhello\n```");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), "```js\nhello\n```");
}

#[gpui::test]
fn pasting_an_image_stores_its_bytes_and_editing_the_caption_undoes_separately(
    cx: &mut TestAppContext,
) {
    use gpui::{ClipboardItem, Image, ImageFormat};
    let (library, cx) = open_in_app("# Walk\n\nSee ", cx);
    let editor = library.editor(cx);
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(4, 4)
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    let bytes = buffer.into_inner();
    let image = Image::from_bytes(ImageFormat::Png, bytes.clone());
    let url = "https://example.test/garden.png";
    cx.update(|window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
        cx.write_to_clipboard(ClipboardItem {
            entries: vec![url.to_owned().into(), image.into()],
        });
    });
    place(&editor, "See|", cx);
    cx.simulate_keystrokes("shift-cmd-v");
    assert_eq!(shown(&editor, cx), format!("See{url}|"));
    cx.simulate_keystrokes("cmd-z");
    cx.simulate_keystrokes("cmd-v");
    library.settle(cx);
    let pasted = written(&editor, cx);
    assert!(!pasted.contains(url));
    let path = pasted
        .split_once("![](/")
        .unwrap_or_else(|| panic!("{pasted}"))
        .1
        .split(')')
        .next()
        .unwrap();
    assert_eq!(std::fs::read(library.path(path, cx)).unwrap(), bytes);
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_input("The garden");
    cx.simulate_keystrokes("enter cmd-s");
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("![The garden]("));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), pasted);
    cx.simulate_keystrokes("cmd-z");
    assert!(!written(&editor, cx).contains("![]("));
}

#[gpui::test]
fn heading_destinations_survive_loading_and_jump_in_an_open_note(cx: &mut TestAppContext) {
    use crate::{route::Route, ui::Navigation};
    let text = format!(
        "# Walk\n\n## Garden\n\n{}## Garden\n\n{}",
        "street\n\n".repeat(90),
        "harbor\n\n".repeat(100)
    );
    let (library, cx) = open_in_app(&text, cx);
    let navigate = |note: &str, heading: Option<&str>, cx: &mut gpui::VisualTestContext| {
        library.app.update(cx, |app, cx| {
            assert!(app.navigate_with_history(
                Navigation::push(Route::Note(note.into()), heading.map(str::to_owned)),
                cx
            ));
        });
        library.settle(cx);
    };
    navigate("notes/harbor", None, cx);
    navigate("notes/walk", Some("garden-1"), cx);
    let editor = library.editor(cx);
    assert!(editor.read_with(cx, |view, _| view.list.logical_scroll_top().item_ix > 80));
    navigate("notes/walk", Some("garden"), cx);
    assert!(editor.read_with(cx, |view, _| view.list.logical_scroll_top().item_ix < 5));
    assert_eq!(written(&editor, cx), text);
}

#[gpui::test]
fn mentions_scroll_to_the_referenced_link_even_after_a_web_link(cx: &mut TestAppContext) {
    use crate::{route::Route, ui::Navigation};
    let text = format!(
        "# Walk\n\n[docs](https://example.com)\n\n{}🪻 [[Harbor]]\n\n{}",
        "street\n\n".repeat(90),
        "garden\n\n".repeat(100)
    );
    let (library, cx) = open_in_app(&text, cx);
    library.app.update(cx, |app, cx| {
        let target = app
            .library_state
            .snapshot()
            .unwrap()
            .note_content("notes/harbor")
            .unwrap();
        let anchor = target.backlinks[0].occurrences[0].anchor_id.clone();
        assert!(app.navigate_with_history(
            Navigation::push(Route::Note("notes/walk".into()), Some(anchor)),
            cx
        ));
    });
    library.settle(cx);
    let editor = library.editor(cx);
    assert!(editor.read_with(cx, |view, _| view.list.logical_scroll_top().item_ix > 80));
    assert_eq!(written(&editor, cx), text);
}

#[gpui::test]
fn tab_scrolls_a_wide_table_to_the_new_cell(cx: &mut TestAppContext) {
    let source = "| a | b | c | d | e | f | g | h |\n|---|---|---|---|---|---|---|---|\n";
    let (editor, cx) = open(source, cx);
    cx.simulate_keystrokes("tab tab tab tab tab tab tab");
    draw(cx);
    assert_eq!(shown(&editor, cx), "h|");
    let at = point_at(&editor, "h", cx);
    assert!(at.x < gpui::px(440.), "last column is clipped at {at:?}");
    cx.simulate_keystrokes("cmd-up");
    draw(cx);
    assert!(point_at(&editor, "a", cx).x > gpui::px(40.));
}

#[gpui::test]
fn wrapped_selection_stays_visible_below_the_toolbar(cx: &mut TestAppContext) {
    let (editor, cx) = open(
        "Intro.\n\nAlex and Sofia walked to the pocket garden from the harbor steps. They met Mira.",
        cx,
    );
    place(&editor, "|pocket garden from the harbor steps|", cx);
    draw(cx);
    let from = point_at(&editor, "pocket", cx);
    let to = point_at(&editor, "steps", cx);
    let toolbar = cx.debug_bounds("note-toolbar").unwrap();
    assert!(toolbar.bottom() < from.y || toolbar.top() > to.y);
}

#[gpui::test]
fn the_image_picker_replaces_its_query_only_after_success(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nBody", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    place(&editor, "Body|", cx);
    cx.simulate_input(" /image");
    cx.simulate_keystrokes("enter");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    library.settle(cx);
    assert_eq!(shown(&editor, cx), "Body /image|");
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("/image");
    cx.simulate_keystrokes("enter");
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Map #1.png");
    image::DynamicImage::new_rgba8(2, 2).save(&path).unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    library.settle(cx);
    let saved = written(&editor, cx);
    assert!(saved.contains("![](/assets/Map%20%231.png)"), "{saved}");
    assert!(!saved.contains("/image"));
    cx.simulate_keystrokes("cmd-z");
    assert!(written(&editor, cx).ends_with("/image"));
}

#[gpui::test]
fn stale_image_imports_do_not_overwrite_new_typing(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nBody", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    place(&editor, "Body|", cx);
    cx.simulate_input(" /image");
    cx.simulate_keystrokes("enter");
    cx.simulate_input(" more words");
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("map.png");
    image::DynamicImage::new_rgba8(2, 2).save(&path).unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    library.settle(cx);
    assert_eq!(shown(&editor, cx), "Body /image more words|");
}

#[gpui::test]
fn choosing_link_to_note_replaces_the_whole_slash_query(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nVisit", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    place(&editor, "Visit|", cx);
    cx.simulate_input(" /link");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Harbor");
    cx.simulate_keystrokes("tab");
    assert_eq!(written(&editor, cx), "# Walk\n\nVisit [[notes/harbor]]");
    cx.simulate_keystrokes("cmd-k");
    press("note-unlink", cx);
    assert_eq!(written(&editor, cx), "# Walk\n\nVisit Harbor");
}
