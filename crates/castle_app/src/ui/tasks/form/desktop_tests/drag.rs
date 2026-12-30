use super::*;
use gpui::{Bounds, MouseButton::Left, Pixels, Point, VisualTestContext, point};

const CARD: &str = "task-card-task_explore_castle";
const NEXT: &str = "task-card-task_next";
const SLOT: &str = "task-card-destination";
const LANDING: &str = "task-card-landing";

pub(super) fn show_board(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    session: &LibrarySession,
) {
    cx.update(|window, cx| {
        cx.set_reduce_motion(false);
        app.update(cx, |app, cx| {
            let mut preferences = app.library_state.preferences().clone();
            preferences.task_view_mode = TaskViewMode::Kanban;
            app.library_state
                .apply(RuntimeEvent::ViewPreferencesChanged {
                    epoch: session.epoch(),
                    preferences: Ok(preferences),
                });
            cx.notify();
        });
        window.render_frame(cx);
    });
}

pub(super) fn drag(
    cx: &mut VisualTestContext,
    source: Bounds<Pixels>,
    end: Point<Pixels>,
) -> Bounds<Pixels> {
    let start = source.center();
    cx.simulate_mouse_down(start, Left, Default::default());
    cx.simulate_mouse_move(start + point(px(0.), px(6.)), Left, Default::default());
    cx.simulate_mouse_move(end, Left, Default::default());
    cx.update(|window, cx| window.render_frame(cx));
    let preview = cx.debug_bounds("task-drag-preview").unwrap();
    assert_eq!(preview.size, source.size);
    preview
}

fn release(cx: &mut VisualTestContext, end: Point<Pixels>) {
    cx.simulate_mouse_up(end, Left, Default::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("task-drag-preview").is_none());
}

pub(super) fn publish_move(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    events: &std::sync::mpsc::Receiver<RuntimeEvent>,
) {
    loop {
        let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
        if matches!(event, RuntimeEvent::ContentChanged { .. }) {
            app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
            break;
        }
    }
    cx.update(|window, cx| window.render_frame(cx));
}

#[gpui::test]
fn list_drag_keeps_the_row_and_drop_line(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        let source = cx.debug_bounds("task-list-task_explore_castle").unwrap();
        let target = cx.debug_bounds("task-list-task_next").unwrap();
        drag(cx, source, target.center() + point(px(0.), px(4.)));
        let line = cx.debug_bounds("task-drop-line").unwrap();
        assert!(line.top() >= target.bottom() && line.bottom() <= target.bottom() + px(3.));
        let outside = point(px(2.), px(2.));
        cx.simulate_mouse_move(outside, Left, Default::default());
        release(cx, outside);
    });
}

#[gpui::test]
fn card_glides_from_the_pointer_to_the_preview_before_the_snapshot_arrives(
    cx: &mut gpui::TestAppContext,
) {
    let saved = exercise_with_events(cx, |app, cx, session, events| {
        show_board(&app, cx, session);
        let source = cx.debug_bounds(CARD).unwrap();
        let neighbor = cx.debug_bounds(NEXT).unwrap();
        let end = neighbor.center() + point(px(24.), px(1.));
        let preview = drag(cx, source, end);
        let slot = cx.debug_bounds(SLOT).unwrap();
        assert_eq!(slot.size, source.size);
        assert!(cx.debug_bounds(CARD).is_none());
        assert!(cx.debug_bounds("task-drop-line").is_none());
        assert_eq!(
            slot.top(),
            source.top() + neighbor.size.height + neighbor.top() - source.bottom()
        );
        advance_frame(cx, 48);
        let moving = cx.debug_bounds(NEXT).unwrap();
        assert!(
            source.top() < moving.top() && moving.top() < neighbor.top(),
            "{moving:?}"
        );
        for _ in 0..6 {
            cx.simulate_mouse_move(end, Left, Default::default());
            advance_frame(cx, 16);
            assert_eq!(cx.debug_bounds(SLOT), Some(slot));
        }
        release(cx, end);
        assert_eq!(cx.debug_bounds(LANDING), Some(preview));
        advance_frame(cx, 80);
        let flying = cx.debug_bounds(LANDING).unwrap();
        assert!(slot.left() < flying.left() && flying.left() < preview.left());
        advance_frame(cx, 250);
        assert_eq!(cx.debug_bounds(LANDING), Some(slot));
        publish_move(&app, cx, events);
        assert_eq!(cx.debug_bounds(CARD), Some(slot));
        assert!(cx.debug_bounds(LANDING).is_none());
    });
    let order = |id: &str| {
        saved
            .tasks
            .iter()
            .find(|task| task.id == id)
            .unwrap()
            .sort_order
    };
    assert!(order("task_explore_castle") > order("task_next"));
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn crossing_columns_with_native_fonts_keeps_the_card_size_and_path(cx: &mut gpui::TestAppContext) {
    let fonts = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
    let mut native =
        gpui::TestAppContext::build_with_text_system(cx.dispatcher.clone(), None, fonts);
    exercise_with_events(&mut native, |app, cx, session, events| {
        show_board(&app, cx, session);
        let source = cx.debug_bounds(CARD).unwrap();
        let column = app.read_with(cx, |app, _| {
            app.tasks.board_scroll[1].state.viewport_bounds()
        });
        let end = column.center() + point(px(44.), px(0.));
        let preview = drag(cx, source, end);
        let slot = cx.debug_bounds(SLOT).unwrap();
        release(cx, end);
        assert_eq!(cx.debug_bounds(LANDING), Some(preview));
        advance_frame(cx, 32);
        let before = cx.debug_bounds(LANDING).unwrap();
        publish_move(&app, cx, events);
        assert_eq!(cx.debug_bounds(LANDING), Some(before));
        let mut last = before;
        for _ in 0..15 {
            advance_frame(cx, 16);
            let card = cx.debug_bounds(LANDING).unwrap();
            assert_eq!(card.size, source.size);
            assert!((slot.left()..=last.left()).contains(&card.left()));
            assert!((slot.top()..=last.top()).contains(&card.top()));
            last = card;
        }
        advance_frame(cx, 16);
        assert_eq!(cx.debug_bounds(CARD), Some(slot));
    });
}

#[gpui::test]
fn cancelled_and_same_slot_drops_glide_home_without_writing(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, session| {
        show_board(&app, cx, session);
        let source = cx.debug_bounds(CARD).unwrap();
        for end in [
            source.center() + point(px(30.), px(5.)),
            point(px(2.), px(2.)),
        ] {
            let preview = drag(cx, source, end);
            release(cx, end);
            assert_eq!(cx.debug_bounds(LANDING), Some(preview));
            advance_frame(cx, 64);
            let midway = cx.debug_bounds(LANDING).unwrap().origin;
            let distance = |p: Point<Pixels>| (p - source.origin).magnitude();
            assert!(distance(midway) > 0. && distance(midway) < distance(preview.origin));
            advance_frame(cx, 300);
            assert_eq!(cx.debug_bounds(CARD), Some(source));
            assert!(cx.debug_bounds(LANDING).is_none());
            app.read_with(cx, |app, _| assert!(app.tasks.busy.is_empty()));
        }
    });
    assert_eq!(
        saved
            .tasks
            .iter()
            .find(|task| task.id == "task_explore_castle")
            .unwrap()
            .sort_order,
        10.
    );
}

#[gpui::test]
fn a_card_dropped_into_cancelled_is_filterable_and_stays_cancelled_on_reopen(
    cx: &mut gpui::TestAppContext,
) {
    let saved = exercise_with_events(cx, |app, cx, session, events| {
        cx.simulate_resize(gpui::size(px(2300.), px(900.)));
        show_board(&app, cx, session);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let column = TASK_STATUSES
            .iter()
            .position(|status| *status == TaskStatus::Cancelled)
            .unwrap();
        let target = app.read_with(cx, |app, _| {
            app.tasks.board_scroll[column].state.viewport_bounds()
        });
        let source = cx.debug_bounds(CARD).unwrap();
        drag(cx, source, target.center());
        release(cx, target.center());
        publish_move(&app, cx, events);
        assert_eq!(cx.debug_bounds(CARD).unwrap().origin, target.origin);
        for (filter, visible) in [
            ("filter-In review", false),
            ("filter-Failed", false),
            ("filter-Cancelled", true),
        ] {
            cx.update(|window, cx| {
                window.click(filter, cx);
                window.render_frame(cx);
            });
            assert_eq!(cx.debug_bounds(CARD).is_some(), visible, "{filter}");
        }
    });
    let task = saved
        .tasks
        .iter()
        .find(|t| t.id == "task_explore_castle")
        .unwrap();
    assert_eq!(task.status, TaskStatus::Cancelled);
    assert!(task.completed_at.is_empty());
}

#[gpui::test]
fn hidden_categories_accept_a_card_and_stay_visible_once_occupied(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, session, events| {
        app.update(cx, |app, _| {
            let mut preferences = app.library_state.preferences().clone();
            preferences.show_empty_task_columns = false;
            app.library_state
                .apply(RuntimeEvent::ViewPreferencesChanged {
                    epoch: session.epoch(),
                    preferences: Ok(preferences),
                });
        });
        show_board(&app, cx, session);
        assert!(cx.debug_bounds("task-column-in_progress").is_none());
        let source = cx.debug_bounds(CARD).unwrap();
        drag(cx, source, source.center() + point(px(0.), px(12.)));
        let target = cx.debug_bounds("task-column-in_progress").unwrap().center();
        cx.simulate_mouse_move(target, Left, Default::default());
        advance_frame(cx, 16);
        release(cx, target);
        publish_move(&app, cx, events);
        advance_frame(cx, 350);
        let column = cx.debug_bounds("task-column-in_progress").unwrap();
        assert!(column.contains(&cx.debug_bounds(CARD).unwrap().center()));
        assert!(cx.debug_bounds("task-column-blocked").is_none());
    });
}

#[gpui::test]
fn empty_column_previews_the_first_slot_even_with_reduced_motion(cx: &mut gpui::TestAppContext) {
    let saved = exercise_tasks(cx, |app, cx, session| {
        show_board(&app, cx, session);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let source = cx.debug_bounds(CARD).unwrap();
        let column = app.read_with(cx, |app, _| {
            app.tasks.board_scroll[1].state.viewport_bounds()
        });
        let end = column.center();
        drag(cx, source, end);
        let slot = cx.debug_bounds(SLOT).unwrap();
        assert_eq!(slot.origin, column.origin);
        assert_eq!(slot.size, source.size);
        release(cx, end);
        assert_eq!(cx.debug_bounds(LANDING), Some(slot));
    });
    let moved = saved
        .tasks
        .iter()
        .find(|task| task.id == "task_explore_castle")
        .unwrap();
    assert_eq!(moved.status, TaskStatus::InProgress);
}

#[gpui::test]
fn tablet_hold_lifts_and_reorders_a_card(cx: &mut gpui::TestAppContext) {
    reorder_by_touch(cx, TaskViewMode::Kanban);
}

#[gpui::test]
fn tablet_hold_lifts_and_reorders_a_row(cx: &mut gpui::TestAppContext) {
    reorder_by_touch(cx, TaskViewMode::List);
}

fn reorder_by_touch(cx: &mut gpui::TestAppContext, mode: TaskViewMode) {
    use gpui::TouchPhase::{Ended, Moved, Started};
    let saved = exercise_with_events(cx, |app, cx, session, events| {
        app.update(cx, |app, _| {
            app.form_factor = crate::ui::form_factor::FormFactor::Tablet
        });
        let (source, target, marker) = if mode == TaskViewMode::Kanban {
            show_board(&app, cx, session);
            (CARD, NEXT, SLOT)
        } else {
            cx.update(|window, cx| window.render_frame(cx));
            (
                "task-list-task_explore_castle",
                "task-list-task_next",
                "task-drop-line",
            )
        };
        let start = cx.debug_bounds(source).unwrap().center();
        let end = cx.debug_bounds(target).unwrap().center() + point(px(0.), px(4.));
        let touch = |phase, position| gpui::TouchEvent {
            id: gpui::TouchId(1),
            phase,
            position,
            ..Default::default()
        };
        cx.simulate_event(touch(Started, start));
        advance_frame(cx, 550);
        assert!(cx.debug_bounds("task-drag-preview").is_some());
        cx.simulate_event(touch(Moved, end));
        advance_frame(cx, 16);
        assert!(cx.debug_bounds(marker).unwrap().top() > start.y);
        cx.simulate_event(touch(Ended, end));
        publish_move(&app, cx, events);
    });
    let order = |id: &str| {
        saved
            .tasks
            .iter()
            .find(|task| task.id == id)
            .unwrap()
            .sort_order
    };
    assert!(order("task_explore_castle") > order("task_next"));
}
