//! Editing tasks and their relations on the board.

use super::*;
use castle_runtime::{Task, TaskStatus};
use gpui::{MouseDownEvent, MouseUpEvent};

/// The task `id` as the library has it.
fn library_task(app: &Entity<CastleApp>, cx: &gpui::VisualTestContext, id: &str) -> Task {
    cx.read(|cx| {
        let library = app.read(cx).library_state.snapshot().unwrap();
        let task = library.tasks.iter().find(|task| task.id == id);
        task.unwrap().clone()
    })
}

fn press(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    let center = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"))
        .center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
}

/// The board's arrows as from, to and what each means.
fn arrows(app: &Entity<CastleApp>, cx: &gpui::VisualTestContext) -> Vec<(String, String, String)> {
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let edges = active.document.data.edges.iter();
        edges
            .map(|edge| {
                let relation = edge.properties.get("castleRelation");
                (
                    edge.from_node.clone(),
                    edge.to_node.clone(),
                    relation.map_or("", |name| name.as_str().unwrap()).into(),
                )
            })
            .collect()
    })
}

fn arrow(from: &str, to: &str, relation: &str) -> Vec<(String, String, String)> {
    vec![(from.into(), to.into(), relation.into())]
}

/// Makes Design block Build, which draws an arrow from one card to the other.
fn block_build(
    app: &Entity<CastleApp>,
    cx: &mut gpui::VisualTestContext,
    events: &std::sync::mpsc::Receiver<RuntimeEvent>,
) -> String {
    app.update(cx, |app, cx| {
        app.add_task_relation(
            "task_design".into(),
            castle_runtime::TaskRelationKind::Blocking,
            "task_build".into(),
            cx,
        )
    });
    cx.run_until_parked();
    apply_content_change(app, cx, events);
    assert_eq!(arrows(app, cx), arrow("a", "b", "blocks"));
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        active.document.data.edges[0].id.clone()
    })
}

#[gpui::test]
fn task_cards_show_a_markdown_preview_when_there_is_no_checklist(cx: &mut TestAppContext) {
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    let preview = cx.debug_bounds("canvas-markdown-block-0").unwrap();
    assert!(preview.left() >= position(&app, cx, 500, 0).x);
    assert!(preview.right() <= position(&app, cx, 800, 0).x);
    assert!(preview.bottom() < position(&app, cx, 500, 170).y);
    assert_eq!(
        library_task(&app, cx, "task_build").description,
        "**Review** the plan"
    );
}

#[gpui::test]
fn a_status_is_chosen_on_the_card_without_moving_or_opening_it(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    for (selector, status) in [
        ("canvas-task-set-in_progress", TaskStatus::InProgress),
        ("canvas-task-set-in_review", TaskStatus::InReview),
        ("canvas-task-set-failed", TaskStatus::Failed),
        ("canvas-task-set-cancelled", TaskStatus::Cancelled),
    ] {
        press(cx, "canvas-task-status-a");
        press(cx, selector);
        apply_content_change(&app, cx, &events);
        assert_eq!(library_task(&app, cx, "task_design").status, status);
    }
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.task_menu.is_none() && !active.details_open);
        assert_eq!(active.document.data.nodes[0].x, 0);
    });

    press(cx, "canvas-task-check-a");
    apply_content_change(&app, cx, &events);
    assert_eq!(
        library_task(&app, cx, "task_design").status,
        TaskStatus::Done
    );
}

#[gpui::test]
fn pressing_an_open_editors_control_again_closes_it(cx: &mut TestAppContext) {
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    let open = |app: &Entity<CastleApp>, cx: &gpui::VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().menu_open())
    };
    for control in [
        "canvas-task-status-a",
        "canvas-task-due-a",
        "canvas-task-estimate-a",
    ] {
        press(cx, control);
        assert!(open(&app, cx), "{control}");
        press(cx, control);
        assert!(!open(&app, cx), "{control}");
    }
    press(cx, "canvas-task-due-a");
    cx.simulate_keystrokes("escape");
    assert!(!open(&app, cx));
}

#[gpui::test]
fn the_date_time_and_estimate_are_set_on_the_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    let today = chrono::Local::now().date_naive();
    press(cx, "canvas-task-due-a");
    press(cx, "canvas-due-Tomorrow");
    apply_content_change(&app, cx, &events);
    let task = library_task(&app, cx, "task_design");
    assert_eq!(
        task.target_date,
        (today + chrono::Duration::days(1)).to_string()
    );

    press(cx, "canvas-task-estimate-a");
    cx.simulate_input("1h 30m");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    apply_content_change(&app, cx, &events);
    assert_eq!(library_task(&app, cx, "task_design").estimate_minutes, 90);

    // What can't be read stays in the editor, and nothing is saved.
    press(cx, "canvas-task-estimate-a");
    cx.simulate_input("a while");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.menu_open());
    });
    assert_eq!(library_task(&app, cx, "task_design").estimate_minutes, 90);
}

#[gpui::test]
fn typing_in_a_card_editor_never_reaches_the_board(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    let title = cx.debug_bounds("canvas-task-title-a").unwrap().center();
    for click_count in 1..=2 {
        cx.simulate_event(MouseDownEvent {
            position: title,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: title,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
    cx.run_until_parked();
    // V, T, K and Backspace are shortcuts of the board.
    cx.simulate_keystrokes("end backspace");
    cx.simulate_input("vtk");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    apply_content_change(&app, cx, &events);
    assert_eq!(library_task(&app, cx, "task_design").title, "Desigvtk");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.tool.is_none());
        assert_eq!(active.document.data.nodes.len(), 2);
    });
}

#[gpui::test]
fn clicking_an_arrow_changes_what_it_means(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    let id = block_build(&app, cx, &events);
    let on_arrow = position(&app, cx, 350, 85);
    cx.simulate_click(on_arrow, Modifiers::default());
    cx.run_until_parked();
    press(cx, "canvas-relate-subtask");
    apply_content_change(&app, cx, &events);
    let build = library_task(&app, cx, "task_build");
    assert_eq!(build.parent_task_id, "task_design");
    assert!(build.blocked_by_task_ids.is_empty());
    assert_eq!(arrows(&app, cx), arrow("a", "b", "subtask"));

    // The same arrow took the new meaning, and is still selected.
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.selected_edge.as_deref(), Some(id.as_str()));
    });
    cx.simulate_click(on_arrow, Modifiers::default());
    cx.run_until_parked();
    press(cx, "canvas-relate-swap");
    apply_content_change(&app, cx, &events);
    assert_eq!(arrows(&app, cx), arrow("b", "a", "subtask"));
    assert_eq!(
        library_task(&app, cx, "task_design").parent_task_id,
        "task_build"
    );
}

#[gpui::test]
fn an_arrow_loses_its_relation_or_goes_with_it(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    block_build(&app, cx, &events);
    let on_arrow = position(&app, cx, 350, 85);
    cx.simulate_click(on_arrow, Modifiers::default());
    cx.run_until_parked();
    press(cx, "canvas-relate-plain");
    apply_content_change(&app, cx, &events);
    assert_eq!(arrows(&app, cx), arrow("a", "b", ""));
    assert!(
        library_task(&app, cx, "task_build")
            .blocked_by_task_ids
            .is_empty()
    );

    // A plain arrow between tasks becomes a relation in place.
    cx.simulate_click(on_arrow, Modifiers::default());
    cx.run_until_parked();
    press(cx, "canvas-relate-related");
    apply_content_change(&app, cx, &events);
    assert_eq!(arrows(&app, cx).len(), 1);
    assert_eq!(arrows(&app, cx)[0].2, "related");

    cx.simulate_click(on_arrow, Modifiers::default());
    cx.run_until_parked();
    press(cx, "canvas-relate-remove");
    apply_content_change(&app, cx, &events);
    assert!(arrows(&app, cx).is_empty());
}

#[gpui::test]
fn a_refused_relation_is_explained_on_the_board(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    block_build(&app, cx, &events);
    app.update(cx, |app, cx| {
        app.add_task_relation(
            "task_build".into(),
            castle_runtime::TaskRelationKind::Blocking,
            "task_design".into(),
            cx,
        )
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("canvas-task-error").is_some());
    press(cx, "dismiss-canvas-task-error");
    assert!(cx.debug_bounds("canvas-task-error").is_none());
    assert_eq!(arrows(&app, cx), arrow("a", "b", "blocks"));
}
