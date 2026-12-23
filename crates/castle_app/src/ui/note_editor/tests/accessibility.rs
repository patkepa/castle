use super::super::accessibility::text_runs;
use super::{
    draw,
    input::{open, place, point_at, written},
};
use gpui::{
    TestAppContext,
    accesskit::{NodeId, TextPosition},
};

fn key(index: usize) -> NodeId {
    NodeId(index as u64 + 1)
}

#[test]
fn runs_count_combined_characters_and_keep_reversed_selections() {
    let text = "🍎e\u{301}\n👩‍🌾 mint";
    let (runs, selection) = text_runs(text, [text.find("mint").unwrap(), "🍎".len()], key).unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].1.character_lengths(), &[4, 3, 1]);
    assert_eq!(runs[1].1.word_starts(), &[0, 2]);
    assert_eq!(
        selection.anchor,
        TextPosition {
            node: key(1),
            character_index: 2
        }
    );
    assert_eq!(
        selection.focus,
        TextPosition {
            node: key(0),
            character_index: 1
        }
    );
}

#[test]
fn long_lines_continue_and_a_final_newline_gets_an_empty_caret_line() {
    let text = format!("{} apple\n", "x".repeat(256));
    let (runs, selection) = text_runs(&text, [257, text.len()], key).unwrap();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].1.next_on_line(), Some(key(1)));
    assert_eq!(runs[1].1.previous_on_line(), Some(key(0)));
    assert_eq!(runs[1].1.word_starts(), &[1]);
    assert_eq!(runs[2].1.value(), Some(""));
    assert_eq!(
        selection.anchor,
        TextPosition {
            node: key(1),
            character_index: 1
        }
    );
    assert_eq!(
        selection.focus,
        TextPosition {
            node: key(2),
            character_index: 0
        }
    );
    assert_eq!(
        text_runs("", [0, 0], key).unwrap().1.focus.character_index,
        0
    );
}

#[gpui::test]
fn the_active_field_reads_link_labels_image_descriptions_and_selection(cx: &mut TestAppContext) {
    let source = "See [[Dock|the harbor]] and ![a map](pic.png) here.\n\n- [ ] Visit [[Riga]]";
    let (editor, cx) = open(source, cx);
    place(&editor, "See |\u{fffc} and \u{fffc}| here.", cx);
    cx.simulate_accessibility_activation();
    draw(cx);
    draw(cx);
    cx.update(|window, cx| {
        let view = editor.read(cx);
        let row = view.accessible_row(&view.document().blocks()[0], window);
        let active = row.active.unwrap();
        let [from, to] = active.offsets;
        assert_eq!(&active.text[from..to], "the harbor and a map");
        let json = window.debug_a11y_tree_json().unwrap();
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let focused = tree["active_descendant_focus"]
            .as_str()
            .expect("active note field");
        let aria = &tree["nodes"][focused]["aria"];
        assert_eq!(aria["role"], "MultilineTextInput");
        assert_eq!(aria["value"], "See the harbor and a map here.");
        assert!(json.contains("Visit Riga"));
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["role"] == "TextRun" && node["aria"]["value"] == aria["value"]
        }));
    });
    assert_eq!(written(&editor, cx), source);
}

#[gpui::test]
fn accessibility_focus_follows_the_caret_without_moving_cell_text(cx: &mut TestAppContext) {
    let source = "Read first\n\n| Fruit | Season |\n| --- | --- |\n| Plum | Summer |";
    let (editor, cx) = open(source, cx);
    place(&editor, "Pl|um", cx);
    let before = point_at(&editor, "um", cx);
    cx.simulate_accessibility_activation();
    draw(cx);
    draw(cx);
    assert_eq!(point_at(&editor, "um", cx), before);
    for (place_at, field, caret) in [
        ("Pl|um", "Plum", 2),
        ("Sum|mer", "Summer", 3),
        ("Read |first", "Read first", 5),
    ] {
        place(&editor, place_at, cx);
        cx.update(|window, cx| {
            let view = editor.read(cx);
            let mut active = view
                .document()
                .blocks()
                .iter()
                .filter_map(|block| view.accessible_row(block, window).active);
            let current = active.next().unwrap();
            assert_eq!(current.text.as_ref(), field);
            assert_eq!(current.offsets, [caret; 2]);
            assert!(active.next().is_none());
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let focused = tree["active_descendant_focus"].as_str().unwrap();
            assert_eq!(tree["nodes"][focused]["aria"]["value"], field);
        });
    }
}
