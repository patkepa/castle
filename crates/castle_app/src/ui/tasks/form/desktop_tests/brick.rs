//! The white block marks the selected task, or the current tab without one.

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
fn the_white_flies_from_the_tab_to_the_selected_task(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        click(cx, "app-calendar");
        settle(cx);
        let calendar = stone(cx, "app-calendar");
        assert_eq!(white(cx), [calendar]);

        click(cx, "app-tasks");
        let mut passed_between = false;
        for _ in 0..8 {
            advance_frame(cx, 16);
            let strips = white(cx);
            assert!(strips.len() > 1, "{strips:?}");
            let row = stone(cx, FIRST);
            passed_between |= strips
                .iter()
                .any(|strip| strip.top() > calendar.bottom() && strip.bottom() < row.top());
        }
        assert!(passed_between);
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);
    });
}

#[gpui::test]
fn the_white_stays_on_the_tab_without_a_selected_task(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |app, cx, session| {
        settle(cx);
        assert_eq!(white(cx), [stone(cx, FIRST)]);
        cx.update(|window, cx| window.click("close-task-inspector", cx));
        settle(cx);
        assert!(app.read_with(cx, |app, _| app.tasks.selected.is_none()));
        let tasks = stone(cx, "app-tasks");
        assert_eq!(white(cx), [tasks]);

        // Cards on the board don't take it either.
        show_board(&app, cx, session);
        cx.simulate_keystrokes("shift-down");
        settle(cx);
        assert!(app.read_with(cx, |app, _| app.tasks.selected.is_some()));
        assert_eq!(white(cx), [tasks]);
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
        let tasks = stone(cx, "app-tasks");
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
fn a_dragged_task_keeps_light_words(cx: &mut gpui::TestAppContext) {
    exercise_with_events(cx, |app, cx, session, events| {
        // The line through a finished task has the color of its words.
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
        let words = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let mut colors = Vec::new();
                for line in window.painted_underlines() {
                    if !colors.contains(&line.color) {
                        colors.push(line.color);
                    }
                }
                colors
            })
        };
        let light: Hsla = rgb(MUTED).into();
        let dark: Hsla = rgb(0x565656).into();
        assert_eq!(words(cx), [light]);

        click(cx, row);
        settle(cx);
        let stone = stone(cx, row);
        assert_eq!(white(cx), [stone]);
        assert_eq!(words(cx), [dark]);

        cx.simulate_mouse_down(stone.center(), Left, Default::default());
        let away = stone.center() - point(px(0.), px(90.));
        cx.simulate_mouse_move(away, Left, Default::default());
        cx.update(|window, cx| window.render_frame(cx));
        assert!(cx.debug_bounds("task-drag-preview").is_some());
        // The row itself stays in the list, on white and half transparent.
        assert_eq!(words(cx), [dark.opacity(0.4), light]);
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
        assert_eq!(below.top() - above.bottom(), px(3.));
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
fn pressing_a_row_draws_no_focus_line(cx: &mut gpui::TestAppContext) {
    exercise_tasks(cx, |_, cx, _| {
        settle(cx);
        let row = stone(cx, NEXT);
        let line = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.render_frame(cx);
                let row = row.scale(window.scale_factor());
                window.painted_quads().iter().any(|quad| {
                    quad.border_color == rgb(ACCENT).into() && quad.bounds.intersects(&row)
                })
            })
        };
        cx.simulate_mouse_down(row.center(), Left, Default::default());
        assert!(!line(cx));
        // The row has the focus, which the keyboard needs to see.
        cx.simulate_keystrokes("f13");
        assert!(line(cx));
        cx.simulate_mouse_up(row.center(), Left, Default::default());
    });
}
