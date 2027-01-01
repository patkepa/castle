//! The white block marks the selected task, or the active group without one.

use super::{drag::show_board, *};
use crate::ui::{brick::POINTED, form_factor::FormFactor};
use gpui::{
    Bounds, Hsla, MouseButton::Left, Pixels, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase,
    VisualTestContext, point,
};

const FIRST: &str = "task-list-task_explore_castle";
const NEXT: &str = "task-list-task_next";

fn white(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    cx.update(|window, _| crate::ui::brick::tests::white(window))
}

/// Where a tab or a row is.
fn stone(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector).unwrap()
}

/// Draws frames until nothing asks for another and returns how many it took.
fn settle(cx: &mut VisualTestContext) -> usize {
    for frame in 0..120 {
        cx.executor().advance_clock(Duration::from_millis(16));
        let animating = cx.update(|window, cx| window.simulate_next_frame(cx)) > 0;
        cx.run_until_parked();
        if !animating {
            return frame;
        }
    }
    panic!("the window never comes to rest");
}

/// How bright the stone painted in these bounds is.
fn gray(cx: &mut VisualTestContext, stone: Bounds<Pixels>) -> u32 {
    cx.update(|window, _| {
        let stone = stone.scale(window.scale_factor());
        let quads = window.painted_quads();
        (6..90).find(|level| {
            quads
                .iter()
                .any(|quad| quad.background == rgb(level * 0x010101).into() && quad.bounds == stone)
        })
    })
    .unwrap_or_else(|| panic!("no stone at {stone:?}"))
}

/// Whether the pointer lifts this stone out of the dark a little.
fn lifted(cx: &mut VisualTestContext, stone: Bounds<Pixels>) -> bool {
    cx.update(|window, _| {
        let stone = stone.scale(window.scale_factor());
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.background == gpui::rgba(POINTED).into() && quad.bounds == stone)
    })
}

/// Pans a row sideways with a finger, which stays down unless `end` lifts it.
fn swipe(cx: &mut VisualTestContext, row: Bounds<Pixels>, dx: f32, end: TouchPhase) {
    for (touch_phase, dx) in [(TouchPhase::Started, dx / 2.), (end, dx / 2.)] {
        cx.simulate_event(ScrollEvent {
            position: row.center(),
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            touch_phase,
            source: ScrollSource::Touch,
            ..Default::default()
        });
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let target = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(target, Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn editing_the_title_keeps_the_heading_in_place(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        settle(cx);
        let before = stone(cx, "task-edit-title");
        click(cx, "task-edit-title");
        settle(cx);
        assert_eq!(stone(cx, "task-editing-title"), before);
        cx.simulate_keystrokes("cmd-a backspace enter");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| {
            app.tasks.form.as_ref().unwrap().error.is_some()
        }));
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(stone(cx, "task-edit-title"), before);
    });
}

#[gpui::test]
fn browsing_tasks_fades_one_inspector_without_restarting_on_rapid_clicks(
    cx: &mut gpui::TestAppContext,
) {
    exercise_tasks(cx, |app, cx, _| {
        cx.simulate_accessibility_activation();
        settle(cx);
        let title = stone(cx, "task-edit-title");
        let opacity = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                assert_eq!(window.find_all("close-task-inspector").len(), 1);
                let tree = window.debug_a11y_tree_json().unwrap();
                assert_eq!(tree.as_str().matches("Edit title").count(), 1);
                let status = window
                    .find("inspector-status")
                    .bounds()
                    .scale(window.scale_factor());
                window
                    .painted_quads()
                    .iter()
                    .filter(|quad| status.contains(&quad.bounds.center()))
                    .map(|quad| quad.border_color.a)
                    .fold(0., f32::max)
            })
        };
        assert_eq!(opacity(cx), 1.);
        click(cx, NEXT);
        let first = opacity(cx);
        assert!(first > 0. && first < 1.);
        advance_frame(cx, 50);
        let partial = opacity(cx);
        assert!(first < partial && partial < 1.);
        click(cx, FIRST);
        assert_eq!(opacity(cx), partial);
        assert_eq!(stone(cx, "task-edit-title"), title);
        advance_frame(cx, 100);
        assert_eq!(opacity(cx), 1.);
        settle(cx);
        app.update(cx, |app, _| {
            app.tasks.selected.as_mut().unwrap().automatic = true
        });
        click(cx, FIRST);
        assert_eq!(opacity(cx), 1.);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.task_selected("task_next")));
        assert_eq!(opacity(cx), 1.);
    });
}

#[gpui::test]
fn the_white_flies_from_today_to_the_selected_task(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        click(cx, "app-calendar");
        settle(cx);
        let calendar = stone(cx, "calendar-today-heading");
        assert_eq!(white(cx), [calendar]);

        click(cx, "app-tasks");
        let mut passed_between = false;
        for _ in 0..8 {
            advance_frame(cx, 16);
            let strips = white(cx);
            assert!(strips.len() > 1, "{strips:?}");
            let row = stone(cx, FIRST);
            passed_between |= strips.iter().any(|strip| {
                let width = strip.size.width;
                width > calendar.size.width && width < row.size.width
            });
        }
        assert!(passed_between);
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);
    });
}

#[gpui::test]
fn the_white_follows_the_group_and_then_the_selected_card(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, session| {
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);
        cx.update(|window, cx| window.click("close-task-inspector", cx));
        settle(cx);
        assert!(app.read_with(cx, |app, _| app.tasks.selected.is_none()));
        let tasks = stone(cx, "task-selected-group");
        assert_eq!(white(cx), [tasks]);

        // A selected card takes the white from the active group.
        show_board(&app, cx, session);
        cx.simulate_keystrokes("shift-down");
        settle(cx);
        assert!(app.read_with(cx, |app, _| app.task_selected("task_explore_castle")));
        assert_eq!(white(cx), [stone(cx, "task-card-task_explore_castle")]);
        assert_eq!(settle(cx), 0);
    });
}

#[gpui::test]
fn keyboard_moves_carry_the_selected_card_across_columns(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, session, events| {
        const CARD: &str = "task-card-task_next";
        show_board(&app, cx, session);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("down");
        settle(cx);
        let source = stone(cx, CARD);
        let destination = stone(cx, "task-column-in_progress").origin;
        assert!(source.top() > destination.y);
        cx.simulate_keystrokes("shift-right");
        cx.run_until_parked();
        // Waiting for the new snapshot must not use up the animation.
        advance_frame(cx, 400);
        assert_eq!(stone(cx, CARD), source);
        super::drag::publish_move(&app, cx, events);
        assert_eq!(stone(cx, CARD), source);
        advance_frame(cx, 80);
        let between = stone(cx, CARD);
        assert!(
            source.left() < between.left() && between.left() < destination.x,
            "{source:?} -> {between:?} -> {destination:?}"
        );
        assert!(destination.y < between.top() && between.top() < source.top());
        assert_eq!(white(cx), [between]);
        cx.update(|window, cx| {
            assert!(app.read(cx).task_list_focus.is_focused(window));
            let tree = window.debug_a11y_tree_json().unwrap();
            assert_eq!(tree.as_str().matches("Next task, In progress").count(), 1);
        });

        // Reversing direction should start where the card is on screen.
        let neighbor = "task-card-task_explore_castle";
        let before = stone(cx, neighbor);
        cx.simulate_keystrokes("shift-left");
        cx.run_until_parked();
        super::drag::publish_move(&app, cx, events);
        assert_eq!(stone(cx, CARD), between);
        assert_eq!(stone(cx, neighbor), before);
        advance_frame(cx, 80);
        let returning = stone(cx, CARD);
        let shifting = stone(cx, neighbor);
        assert!(source.left() < returning.left() && returning.left() < between.left());
        settle(cx);
        let landed = stone(cx, CARD);
        assert!(before.top() < shifting.top() && shifting.top() < stone(cx, neighbor).top());
        assert_eq!(landed.origin, stone(cx, "task-column-todo").origin);
        assert_eq!(white(cx), [landed]);
        assert_eq!(settle(cx), 0);

        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_keystrokes("shift-right");
        cx.run_until_parked();
        super::drag::publish_move(&app, cx, events);
        assert_eq!(stone(cx, CARD).origin, destination);
        assert_eq!(white(cx), [stone(cx, CARD)]);
    });
}

#[gpui::test]
fn keyboard_moves_pan_the_board_when_the_destination_is_offscreen(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, session, events| {
        const CARD: &str = "task-card-task_explore_castle";
        cx.simulate_resize(gpui::size(px(580.), px(600.)));
        show_board(&app, cx, session);
        app.update(cx, |app, cx| {
            app.tasks.selected.as_mut().unwrap().automatic = true;
            cx.notify();
        });
        settle(cx);
        let board = app.read_with(cx, |app, _| app.tasks.board_horizontal_scroll.clone());
        for _ in 0..2 {
            let start = board.offset().x;
            cx.simulate_keystrokes("shift-right");
            cx.run_until_parked();
            super::drag::publish_move(&app, cx, events);
            assert_eq!(board.offset().x, start);
            advance_frame(cx, 80);
            assert!(board.bounds().contains(&stone(cx, CARD).center()));
            let between = board.offset().x;
            settle(cx);
            if board.offset().x != start {
                assert!(board.offset().x < between && between < start);
            }
        }
        assert!(board.offset().x < px(0.));
        assert_eq!(
            stone(cx, CARD).origin,
            stone(cx, "task-column-in_review").origin
        );
        assert_eq!(white(cx), [stone(cx, CARD)]);
    });
}

#[gpui::test]
fn the_draft_caret_takes_the_white_from_a_selected_card(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, session| {
        show_board(&app, cx, session);
        settle(cx);
        assert!(!white(cx).is_empty());
        cx.update(|window, cx| window.click("new-task", cx));
        cx.simulate_input("Review");
        settle(cx);
        let dialog = stone(cx, "new-task-dialog");
        assert!(white(cx).is_empty());
        cx.update(|window, cx| {
            let form = app.read(cx).tasks.form.as_ref().unwrap();
            let FieldInput::Plain(input) = &form.inputs[0] else {
                panic!("title field")
            };
            assert!(
                app.read(cx)
                    .brick
                    .is_on(&crate::ui::brick::Place::Caret(input.entity_id().as_u64()))
            );
            assert!(dialog.contains(&window.find("submit-task-form").bounds().center()));
        });
    });
}

#[gpui::test]
fn reduced_motion_moves_the_white_at_once(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        cx.update(|_, cx| cx.set_reduce_motion(true));
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);
        cx.simulate_keystrokes("down");
        assert_eq!(white(cx), [stone(cx, NEXT)]);
        assert!(settle(cx) <= 1);
        assert_eq!(white(cx), [stone(cx, NEXT)]);
    });
}

#[gpui::test]
fn a_landed_block_asks_for_no_more_frames(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        settle(cx);
        assert_eq!(settle(cx), 0);
        cx.simulate_keystrokes("down");
        let frames = settle(cx);
        assert!((8..=16).contains(&frames), "{frames} frames");
        assert_eq!(white(cx), [stone(cx, NEXT)]);
        assert_eq!(settle(cx), 0);
    });
}

#[gpui::test]
fn stones_get_darker_away_from_the_white(cx: &mut gpui::TestAppContext) {
    exercise_list(cx, 12, |_, cx, _, _| {
        settle(cx);
        let gray = |cx: &mut VisualTestContext, row| {
            let stone = stone(cx, row);
            gray(cx, stone)
        };
        assert_eq!(gray(cx, NEXT), 37);
        assert!(gray(cx, "task-list-task_2") < 34);
        assert!(gray(cx, "task-list-task_9") < 20);
    });
}

#[gpui::test]
fn losing_activation_outlines_the_selection_and_returning_restores_it(
    cx: &mut gpui::TestAppContext,
) {
    exercise_tasks(cx, |_, cx, _| {
        settle(cx);
        let row = stone(cx, FIRST);
        let next = stone(cx, NEXT);
        let bright = gray(cx, next);
        assert_eq!(white(cx), [row]);
        cx.deactivate_window();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let area = row.scale(window.scale_factor());
            assert!(window.painted_quads().iter().any(|q| {
                q.bounds == area && q.border_color == rgb(crate::ui::brick::WHITE).into()
            }));
        });
        assert!(white(cx).is_empty());
        assert!(gray(cx, next) < bright);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        settle(cx);
        assert_eq!(white(cx), [row]);
        assert_eq!(gray(cx, next), bright);
    });
}

#[gpui::test]
fn offline_sync_dims_the_light_and_reduce_motion_keeps_it_steady(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        settle(cx);
        let next = stone(cx, NEXT);
        let normal = gray(cx, next);
        // Keep the session's two-second poll from replacing our simulated status.
        let client = app.update(cx, |app, _| app.client.take());
        let sync = |cx: &mut VisualTestContext, offline| {
            app.update(cx, |app, cx| {
                app.project_cloud.simulate_offline(offline);
                cx.notify();
            });
            cx.run_until_parked();
        };
        sync(cx, true);
        let dim = gray(cx, next);
        assert!(dim < normal);
        let mut dipped = false;
        for _ in 0..32 {
            advance_frame(cx, 100);
            dipped |= gray(cx, next) < dim;
        }
        assert!(dipped);
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            window.render_frame(cx);
        });
        for _ in 0..32 {
            advance_frame(cx, 100);
            assert_eq!(gray(cx, next), dim);
        }
        sync(cx, false);
        assert_eq!(gray(cx, next), normal);
        app.update(cx, |app, _| app.client = client);
    });
}

#[gpui::test]
fn pointing_at_a_row_or_a_tab_brightens_it(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        settle(cx);
        for selector in [NEXT, "app-calendar"] {
            let stone = stone(cx, selector);
            assert!(!lifted(cx, stone), "{selector}");
            cx.simulate_mouse_move(stone.center(), None, Default::default());
            cx.run_until_parked();
            assert!(lifted(cx, stone), "{selector}");
        }
    });
}

#[gpui::test]
fn strips_stay_out_of_the_toolbar(cx: &mut gpui::TestAppContext) {
    exercise_list(cx, 30, |app, cx, _, _| {
        settle(cx);
        // Scroll until the selected row is half hidden under the toolbar.
        let list = app.read_with(cx, |app, _| app.tasks.list_scroll.clone());
        let top = list.bounds().top();
        let hidden = stone(cx, FIRST).center().y - top;
        list.set_offset(point(px(0.), -hidden));
        cx.update(|window, cx| window.render_frame(cx));
        settle(cx);
        let half = stone(cx, FIRST);
        assert!(half.top() < top && top < half.bottom());
        assert_eq!(
            white(cx),
            [Bounds::from_corners(
                point(half.left(), top),
                half.bottom_right()
            )]
        );

        cx.simulate_keystrokes("down");
        let mut strips = white(cx);
        assert!(strips.len() > 1);
        while strips.len() > 1 {
            assert!(strips.iter().all(|strip| strip.top() >= top), "{strips:?}");
            advance_frame(cx, 16);
            strips = white(cx);
        }
        assert_eq!(strips, [stone(cx, NEXT)]);
    });
}

#[gpui::test]
fn the_white_moves_on_when_its_task_disappears(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        settle(cx);
        cx.simulate_keystrokes("down");
        advance_frame(cx, 16);
        advance_frame(cx, 16);
        assert!(white(cx).len() > 1);
        // Search for the other task while the white is still on its way.
        cx.simulate_keystrokes("cmd-f");
        cx.simulate_input("Explore");
        cx.run_until_parked();
        assert!(cx.debug_bounds(NEXT).is_none());
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);

        cx.simulate_input(" nowhere");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.tasks.selected.is_none()));
        settle(cx);
        let tasks = stone(cx, "task-selected-group");
        assert_eq!(white(cx), [tasks]);
    });
}

#[gpui::test]
fn repeated_arrows_turn_the_white_without_a_jump(cx: &mut gpui::TestAppContext) {
    exercise_list(cx, 30, |app, cx, _, _| {
        settle(cx);
        let middle = |cx: &mut VisualTestContext| {
            let strips = white(cx);
            strips.iter().map(|strip| strip.center().y).sum::<Pixels>() / strips.len() as f32
        };
        let mut last = middle(cx);
        // Enough rows to scroll the list as well.
        for press in 0..24 {
            cx.simulate_keystrokes("down");
            for _ in 0..2 {
                advance_frame(cx, 16);
                let now = middle(cx);
                assert!(
                    now >= last - px(1.) && now < last + px(50.),
                    "from {last:?} to {now:?} after {press} rows"
                );
                last = now;
            }
        }
        settle(cx);
        assert!(app.read_with(cx, |app, _| app.task_selected("task_22")));
        assert_eq!(white(cx), [stone(cx, "task-list-task_22")]);
    });
}

#[gpui::test]
fn long_lists_follow_keyboard_jumps_scroll_and_filtering(cx: &mut gpui::TestAppContext) {
    exercise_list(cx, 150, |app, cx, _, _| {
        cx.update(|_, cx| cx.set_reduce_motion(true));
        settle(cx);
        let list = app.read_with(cx, |app, _| app.tasks.list_scroll.clone());
        let last = "task-list-task_149";
        assert!(cx.debug_bounds(last).is_none());
        cx.simulate_keystrokes("end");
        settle(cx);
        let at_end = stone(cx, last);
        assert!(list.bounds().contains(&at_end.center()));
        assert_eq!(white(cx), [at_end]);
        assert!(cx.debug_bounds(FIRST).is_none());

        // Scroll away from the focused row, then jump back to the top.
        list.set_offset(point(px(0.), -list.max_offset().y / 2.));
        cx.update(|window, cx| window.render_frame(cx));
        assert!(
            list.bounds()
                .contains(&stone(cx, "task-list-task_74").center())
        );
        cx.simulate_keystrokes("home");
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);
        assert!(list.bounds().contains(&stone(cx, FIRST).center()));
        cx.simulate_keystrokes("end cmd-f");
        cx.simulate_input("Explore");
        settle(cx);
        assert!(list.bounds().contains(&stone(cx, FIRST).center()));
        assert_eq!(white(cx), [stone(cx, FIRST)]);
    });
}

#[gpui::test]
fn a_dragged_task_keeps_its_mark_visible_on_dark_ground(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, session, events| {
        // A finished task has a solid mark on both its row and the drag preview.
        let done = session
            .client()
            .create_task(CreateTaskInput {
                fields: TaskFields {
                    title: "Finished task".into(),
                    status: TaskStatus::Done,
                    ..Default::default()
                },
            })
            .unwrap()
            .task
            .id;
        loop {
            let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
            if matches!(event, RuntimeEvent::ContentChanged { .. }) {
                app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
                break;
            }
        }
        let row = &*format!("task-list-{done}").leak();
        cx.update(|window, cx| window.render_frame(cx));
        let mark = |cx: &mut VisualTestContext, bounds: Bounds<Pixels>| {
            let at = point(bounds.left() + px(24.), bounds.center().y);
            cx.update(|window, _| {
                let scale = window.scale_factor();
                window
                    .painted_quads()
                    .iter()
                    .rev()
                    .find_map(|quad| {
                        (quad.bounds.contains(&at.scale(scale))
                            && quad.bounds.size.width == px(14.).scale(scale))
                        .then(|| quad.background.as_solid())
                        .flatten()
                        .filter(|color| color.a > 0.)
                    })
                    .expect("completed task mark")
            })
        };
        let light: Hsla = rgb(SUCCESS).into();
        let dark: Hsla = rgb(StatusTone::Success.ink(true)).into();
        let original = stone(cx, row);
        assert_eq!(mark(cx, original), light);

        click(cx, row);
        settle(cx);
        let stone = stone(cx, row);
        assert_eq!(white(cx), [stone]);
        assert_eq!(mark(cx, stone), dark);

        let away = stone.center() - point(px(0.), px(90.));
        let preview = drag::drag(cx, stone, away);
        assert!(!preview.intersects(&stone));
        assert_eq!(mark(cx, stone), dark.opacity(0.4));
        assert_eq!(mark(cx, preview), light);
        cx.simulate_mouse_up(stone.center(), Left, Default::default());
    });
}

#[gpui::test]
fn a_swiped_row_takes_the_white_along(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        app.update(cx, |app, cx| {
            app.form_factor = FormFactor::Tablet;
            cx.notify();
        });
        settle(cx);
        let rest = stone(cx, FIRST);
        assert_eq!(white(cx), [rest]);
        swipe(cx, rest, -70., TouchPhase::Moved);
        let swiped = stone(cx, FIRST);
        assert_eq!(swiped.right(), rest.right() - px(70.));
        assert_eq!(
            white(cx),
            [Bounds::from_corners(rest.origin, swiped.bottom_right())]
        );
    });
}

#[gpui::test]
fn swiping_uncovers_buttons_as_high_as_the_row(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, _| {
        app.update(cx, |app, cx| {
            app.form_factor = FormFactor::Tablet;
            cx.notify();
        });
        settle(cx);
        let rest = stone(cx, FIRST);
        swipe(cx, rest, -150., TouchPhase::Ended);
        settle(cx);
        let (row, button) = (white(cx)[0], stone(cx, "swipe-trash"));
        assert_eq!((button.top(), button.bottom()), (row.top(), row.bottom()));
    });
}

#[gpui::test]
fn the_drop_line_stays_in_the_gap_between_two_rows(cx: &mut gpui::TestAppContext) {
    exercise_list(cx, 3, |_, cx, _, _| {
        settle(cx);
        let above = white(cx)[0];
        let below = stone(cx, NEXT);
        assert_eq!(below.top() - above.bottom(), px(2.));
        let start = stone(cx, "task-list-task_2").center();
        cx.simulate_mouse_down(start, Left, Default::default());
        cx.simulate_mouse_move(start - point(px(0.), px(20.)), Left, Default::default());
        // Over the lower half of one row, the gap and the upper half of the next.
        for y in [
            above.bottom() - px(9.),
            above.bottom() + px(1.),
            below.top() + px(9.),
        ] {
            cx.simulate_mouse_move(point(start.x, y), Left, Default::default());
            cx.update(|window, cx| window.render_frame(cx));
            let line = cx.debug_bounds("task-drop-line").unwrap();
            assert!(
                line.top() >= above.bottom() && line.bottom() <= below.top(),
                "{line:?} between {above:?} and {below:?}, pointer at {y:?}"
            );
        }
        cx.simulate_mouse_up(start, Left, Default::default());
    });
}

#[gpui::test]
fn a_dragged_task_is_brighter_than_the_rows_it_passes(cx: &mut gpui::TestAppContext) {
    exercise_list(cx, 3, |_, cx, _, _| {
        settle(cx);
        let next = stone(cx, NEXT);
        let start = stone(cx, "task-list-task_2").center();
        cx.simulate_mouse_down(start, Left, Default::default());
        cx.simulate_mouse_move(next.center(), Left, Default::default());
        cx.update(|window, cx| window.render_frame(cx));
        let dragged = cx.debug_bounds("task-drag-preview").unwrap();
        assert_eq!(dragged.size, next.size);
        assert!(gray(cx, dragged) > gray(cx, next));
        cx.simulate_mouse_up(start, Left, Default::default());
    });
}

#[gpui::test]
fn a_pressed_row_keeps_focus_when_switching_to_the_keyboard(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        settle(cx);
        let row = stone(cx, NEXT);
        cx.simulate_mouse_down(row.center(), Left, Default::default());
        let focused = cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(!window.last_input_was_keyboard());
            let row = row.scale(window.scale_factor());
            assert!(!window.painted_quads().iter().any(|quad| {
                quad.border_color == rgb(ACCENT).into() && quad.bounds.intersects(&row)
            }));
            window.focused(cx).unwrap()
        });
        cx.simulate_keystrokes("f13");
        cx.update(|window, _| {
            assert!(window.last_input_was_keyboard());
            assert!(focused.is_focused(window));
        });
        cx.simulate_mouse_up(row.center(), Left, Default::default());
    });
}
