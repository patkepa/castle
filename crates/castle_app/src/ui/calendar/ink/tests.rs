mod pinch;
mod touch;

use super::super::*;
use crate::ui::form_factor::FormFactor;
use castle_app::SessionLauncher;
use castle_runtime::{
    DrawingPage, LibrarySession, LibrarySessionOptions, RuntimeEvent, SourceDocument,
};
use gpui::{Entity, Modifiers, Point, ScrollDelta, TestAppContext, VisualTestContext, size};
use serde_json::Value;
use std::{fs, path::Path, sync::mpsc::Receiver};

type Spot = Point<Pixels>;

/// A project with one event, on Wednesday 23 December 2026 from 10 to 12.
struct Project {
    folder: tempfile::TempDir,
    file: std::path::PathBuf,
}

/// The app, open on that Wednesday's week.
struct Page<'a> {
    app: Entity<CastleApp>,
    cx: &'a mut VisualTestContext,
    session: LibrarySession,
    events: Receiver<RuntimeEvent>,
}

impl Project {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let library = folder.path().join("library");
        fs::create_dir_all(library.join("events/2026")).unwrap();
        fs::write(
            library.join("events/2026/review.md"),
            "---\ntype: calendar_event\nschema_version: 1\nid: event_review\n\
             title: Review\ndate: \"2026-12-23\"\nstart: \"10:00\"\nend: \"12:00\"\n\
             kind: work\n---\n\n# Review\n",
        )
        .unwrap();
        let file = crate::ui::import_test_project(&library);
        Self { folder, file }
    }

    /// Opens the project in a window of its own, tall enough for every hour
    /// unless the test asks for less.
    fn open(
        &self,
        cx: &mut TestAppContext,
        layout: FormFactor,
        width: f32,
        height: f32,
        test: impl FnOnce(&mut Page),
    ) {
        let cache = self.folder.path().join("cache");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (session, events) =
            LibrarySession::spawn(LibrarySessionOptions::new(&self.file, &repo, &cache));
        let ready = loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            if matches!(event, RuntimeEvent::LibraryReady { .. }) {
                break event;
            }
        };
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        cx.update(|cx| cx.set_reduce_motion(true));
        let mut content = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let launcher = SessionLauncher::new(&repo, &cache);
                let mut app = CastleApp::with_layout(launcher, Ok(vec![]), Ok(None), layout, cx);
                app.library_chooser_visible = false;
                app.library_state.activate(session.epoch());
                app.library_state.apply(ready);
                app.client = Some(session.client());
                app.focus_shell(window, cx);
                app
            });
            content = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(width), px(height)));
        let mut page = Page {
            app: content.unwrap(),
            cx,
            session,
            events,
        };
        page.app.update(page.cx, |app, cx| {
            let date = NaiveDate::from_ymd_opt(2026, 12, 23);
            app.navigate(Route::Calendar { date, event: None }, cx);
        });
        page.cx.run_until_parked();
        test(&mut page);
        page.cx.run_until_parked();
        page.session.shutdown();
    }

    fn desktop(&self, cx: &mut TestAppContext, width: f32, test: impl FnOnce(&mut Page)) {
        self.open(cx, FormFactor::Desktop, width, 1700., test);
    }
}

impl Page<'_> {
    fn click(&mut self, id: &'static str) {
        self.cx.run_until_parked();
        let target = self
            .cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is not on screen"))
            .center();
        self.cx.simulate_click(target, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn shows(&mut self, id: &'static str) -> bool {
        self.cx.run_until_parked();
        self.cx.debug_bounds(id).is_some()
    }

    fn choose(&mut self, view: View) {
        self.app.update(self.cx, |app, cx| {
            app.calendar.browse(app.calendar.anchor, view);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    /// A point in the quarter hour that starts `minute` minutes into a day,
    /// at a share of the column's width.
    fn slot(&mut self, day: u32, minute: u32, across: f32) -> Spot {
        self.cx.run_until_parked();
        let id: &'static str = format!("calendar-slot-2026-12-{day}-{minute}").leak();
        let bounds = self.cx.debug_bounds(id).unwrap();
        point(
            bounds.left() + bounds.size.width * across,
            bounds.center().y,
        )
    }

    /// Presses at the first point, passes the others and lets go at the last.
    fn drag(&mut self, path: &[Spot]) {
        let (first, last) = (path[0], *path.last().unwrap());
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(first, MouseButton::Left, none);
        for pair in path.windows(2) {
            for step in 1..=4 {
                let to = pair[0] + (pair[1] - pair[0]) * (step as f32 / 4.);
                self.cx.simulate_mouse_move(to, MouseButton::Left, none);
            }
        }
        self.cx.simulate_mouse_up(last, MouseButton::Left, none);
    }

    fn draw(&mut self, path: &[Spot]) {
        self.drag(path);
        self.cx.run_until_parked();
    }

    /// Sweeps the eraser over a point and tells whether it took a stroke.
    fn erases(&mut self, at: Spot) -> bool {
        let before = self.strokes().len();
        self.click("calendar-ink-eraser");
        self.draw(&[at - point(px(0.), px(6.)), at + point(px(0.), px(6.))]);
        self.strokes().len() < before
    }

    fn strokes(&mut self) -> Vec<Value> {
        self.strokes_in("2026-12")
    }

    fn strokes_in(&mut self, month: &str) -> Vec<Value> {
        self.cx.run_until_parked();
        let page = DrawingPage::Calendar(month.into());
        self.session.client().drawings(page).unwrap().strokes
    }

    /// The event's note ID.
    fn note(&mut self) -> String {
        self.app.read_with(self.cx, |app, _| {
            let library = app.library_state.snapshot().unwrap();
            library.calendar_events[0].note_id.clone()
        })
    }

    fn review(&mut self) -> (CalendarEvent, SourceDocument) {
        let note = self.note();
        self.session.client().read_calendar_event(note).unwrap()
    }

    /// Hands the app the change that the library reports next.
    fn receive_change(&mut self) {
        self.receive_until(|event| matches!(event, RuntimeEvent::ContentChanged { .. }));
    }

    fn receive_preferences(&mut self) {
        self.receive_until(|event| matches!(event, RuntimeEvent::ViewPreferencesChanged { .. }));
    }

    fn receive_until(&mut self, received: impl Fn(&RuntimeEvent) -> bool) {
        loop {
            let event = self.events.recv_timeout(Duration::from_secs(30)).unwrap();
            let changed = received(&event);
            self.app
                .update(self.cx, |app, cx| app.apply_runtime_event(event, cx));
            self.cx.run_until_parked();
            if changed {
                return;
            }
        }
    }
}

#[gpui::test]
fn connected_calendar_entries_open_read_only_and_disconnect_without_editing_the_project(
    cx: &mut TestAppContext,
) {
    let project = Project::new();
    for (layout, width) in [
        (FormFactor::Desktop, 1280.),
        (FormFactor::Tablet, 768.),
        (FormFactor::Phone, 375.),
    ] {
        project.open(cx, layout, width, 820., |page| {
            page.cx.simulate_accessibility_activation();
            page.click("calendar-connections");
            assert!(page.shows("calendar-dialog"));
            assert!(page.shows("calendar-allow"));
            page.click("calendar-setup");
            assert!(!page.shows("calendar-allow"));
            page.cx.update(|window, _| {
                let tree = window.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("Choose Microsoft Exchange"));
            });
            page.click("calendar-setup");
            page.click("calendar-allow");
            page.cx.simulate_keystrokes("tab");
            page.cx.update(|window, _| {
                let tree = window.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("Exchange, Design team, Blue"));
                assert!(crate::ui::brick::tests::white(window).is_empty());
            });
            page.click("calendar-option-0");
            page.click("calendar-done");
            assert!(!page.shows("calendar-dialog"));
            let key = page.app.read_with(page.cx, |app, _| {
                app.connections
                    .events()
                    .iter()
                    .find(|e| e.title == "Studio review")
                    .unwrap()
                    .key
                    .clone()
            });
            let entry = format!("calendar-entry-2026-12-23-{key}").leak();
            page.click(entry);
            assert!(page.shows("external-event-details"));
            assert!(page.shows("calendar-join"));
            assert!(!page.shows("calendar-edit-event"));
            page.cx.update(|window, _| {
                let tree = window.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("Join Teams meeting"));
                assert!(tree.contains("Exchange · Read-only"));
            });
            page.app.read_with(page.cx, |app, _| {
                assert!(app.calendar.form.is_none() && !app.calendar.busy());
                assert_eq!(
                    app.library_state.snapshot().unwrap().calendar_events.len(),
                    1
                );
            });
            if layout.is_phone() {
                use gpui_kit::test::TestWindowExt;
                page.cx.update(|window, cx| {
                    window.render_frame(cx);
                    window.click("phone-top-bar-back", cx);
                });
            } else {
                page.click("close-calendar-details");
            }
            page.click("calendar-connections");
            page.click("calendar-disconnect");
            page.cx.simulate_keystrokes("escape");
            assert!(!page.shows("calendar-dialog"));
            assert!(!page.shows(entry));
            let local = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
            assert!(page.shows(local));
        });
    }
}

#[gpui::test]
fn hiding_calendars_keeps_connections_and_only_requests_visible_events(cx: &mut TestAppContext) {
    for (layout, width) in [
        (FormFactor::Desktop, 1280.),
        (FormFactor::Tablet, 1024.),
        (FormFactor::Phone, 375.),
    ] {
        Project::new().open(cx, layout, width, 820., |page| {
            page.cx.simulate_accessibility_activation();
            page.click("calendar-connections");
            page.click("calendar-allow");
            page.click("calendar-option-0");
            page.click("calendar-option-3");
            page.click("calendar-picker-visibility-3");
            page.click("calendar-done");
            let key = page.app.read_with(page.cx, |app, _| {
                assert_eq!(app.connections.queried().len(), 1);
                assert!(app.connections.queried().contains("work"));
                assert_eq!(app.connections.events().len(), 2);
                app.connections.events()[0].key.clone()
            });
            let entry = format!("calendar-entry-2026-12-23-{key}").leak();
            assert!(page.shows(entry));
            if layout.is_phone() {
                page.click("calendar-connections");
                page.click("calendar-picker-visibility-0");
                page.click("calendar-done");
            } else {
                page.click("calendar-sidebar-visibility-0");
                assert!(page.shows("calendar-sidebar-visibility-1"));
            }
            assert!(!page.shows(entry));
            assert!(!page.shows("calendar-health"));
            page.app.read_with(page.cx, |app, _| {
                assert!(app.connections.events().is_empty());
                assert!(app.connections.queried().is_empty());
            });
            page.click("calendar-connections");
            page.cx.update(|window, _| {
                let tree = window.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("Show Design team · Exchange"));
            });
            page.click("calendar-picker-visibility-0");
            page.click("calendar-done");
            assert!(page.shows(entry));
            let local = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
            assert!(page.shows(local));
        });
    }
}

#[gpui::test]
fn lost_calendar_access_clears_the_details_and_offers_recovery(cx: &mut TestAppContext) {
    for (layout, width) in [(FormFactor::Desktop, 1280.), (FormFactor::Phone, 375.)] {
        Project::new().open(cx, layout, width, 820., |page| {
            page.cx.simulate_accessibility_activation();
            page.click("calendar-connections");
            page.click("calendar-allow");
            page.click("calendar-option-0");
            page.click("calendar-done");
            let key = page
                .app
                .read_with(page.cx, |app, _| app.connections.events()[0].key.clone());
            let entry = format!("calendar-entry-2026-12-23-{key}").leak();
            page.click(entry);
            assert!(page.shows("calendar-join"));
            let refresh = |page: &mut Page, reply| {
                page.app.update(page.cx, |app, cx| {
                    app.connections.set_test_response(reply);
                    app.connections.invalidate();
                    cx.notify();
                });
                page.cx.run_until_parked();
            };
            refresh(page, Some(br#"{"access":"denied"}"#));
            assert!(!page.shows("calendar-join"));
            assert!(!page.shows(entry));
            assert!(page.shows("calendar-health"));
            page.cx.update(|window, _| {
                let tree = window.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("Open calendar access settings"));
            });
            page.app.update(page.cx, |app, cx| {
                app.lifecycle_changed(gpui::AppLifecyclePhase::Background, cx);
                app.connections.set_test_response(None);
                app.lifecycle_changed(gpui::AppLifecyclePhase::Foreground, cx);
            });
            assert!(!page.shows("calendar-health"));
            assert!(page.shows(entry));
            refresh(page, Some(b"invalid response"));
            assert!(page.shows("calendar-recover"));
            page.app
                .update(page.cx, |app, _| app.connections.set_test_response(None));
            page.click("calendar-recover");
            assert!(!page.shows("calendar-health"));
            assert!(page.shows(entry));
            refresh(page, Some(br#"{"access":"granted","calendars":[]}"#));
            page.click("calendar-recover");
            page.cx.update(|window, _| {
                let tree = window.debug_a11y_tree_json().unwrap();
                assert!(tree.contains("Design team · Exchange"));
            });
            page.click("calendar-forget");
            page.cx.simulate_keystrokes("escape");
            assert!(!page.shows("calendar-health"));
            refresh(page, None);
            assert!(!page.shows(entry));
        });
    }
}

#[gpui::test]
fn calendar_lasso_selects_and_moves_without_opening_actions(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1400., |page| {
        page.click("calendar-draw");
        let start = page.slot(22, 540, 0.5);
        let end = page.slot(22, 660, 0.5);
        page.draw(&[start, end]);
        page.click("calendar-ink-lasso");
        page.draw(&[start]);
        assert!(!page.shows("ink-copy"));
        page.click("calendar-ink-lasso");
        assert!(!page.shows("ink-copy"));
        let target = page.slot(23, 540, 0.5);
        page.draw(&[start, target]);
        assert!(!page.shows("ink-copy"));
        assert!(!page.erases(start));
        assert!(page.erases(target));
    });
}

#[gpui::test]
fn calendar_pencil_cycles_with_alt_click_and_reopens_on_the_chosen_edge(cx: &mut TestAppContext) {
    let project = Project::new();
    project.open(cx, FormFactor::Desktop, 1240., 800., |page| {
        let area = page.cx.debug_bounds("calendar-ink-area").unwrap();
        let pencil = page.cx.debug_bounds("calendar-draw").unwrap();
        assert_eq!(pencil.right(), area.right() - px(18.));
        assert_eq!(pencil.center().y, area.center().y);
        page.cx.simulate_click(
            pencil.center(),
            Modifiers {
                alt: true,
                ..Default::default()
            },
        );
        page.receive_preferences();
        let moved = page.cx.debug_bounds("calendar-ink").unwrap();
        assert_eq!(moved.bottom(), area.bottom() - px(14.));
        assert_eq!(moved.center().x, area.center().x);
        assert!(!page.shows("calendar-ink-pen"));
        assert!(!page.shows("calendar-date"));
        page.click("calendar-draw");
        page.click("calendar-ink-ink");
        let red = page.cx.debug_bounds("Red").unwrap();
        assert!(red.bottom() < page.cx.debug_bounds("calendar-ink").unwrap().top());
        page.click("calendar-actions");
        page.click("toggle-drawing-tools");
        page.receive_preferences();
        assert!(!page.shows("calendar-draw"));
        assert!(!page.shows("Red"));
        page.click("calendar-slot-2026-12-22-540");
        assert!(page.shows("calendar-date"));
    });
    project.open(cx, FormFactor::Desktop, 980., 750., |page| {
        page.choose(View::Year);
        assert!(!page.shows("calendar-draw"));
        let full = page.cx.debug_bounds("calendar-year-grid").unwrap();
        page.click("calendar-actions");
        page.click("toggle-drawing-tools");
        page.receive_preferences();
        let area = page.cx.debug_bounds("calendar-ink-area").unwrap();
        let tools = page.cx.debug_bounds("calendar-ink").unwrap();
        let grid = page.cx.debug_bounds("calendar-year-grid").unwrap();
        assert_eq!(tools.bottom(), area.bottom() - px(14.));
        assert_eq!(full.bottom(), area.bottom());
        assert!(grid.bottom() <= tools.top());
        assert!(!page.shows("calendar-ink-pen"));
        assert!(page.shows("calendar-draw"));
    });
}

#[gpui::test]
fn phone_calendar_can_move_the_open_tools_above_the_tabs_from_more(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        page.click("calendar-draw");
        page.click("phone-calendar-actions");
        page.click("move-drawing-tools");
        page.receive_preferences();
        let tools = page.cx.debug_bounds("calendar-ink").unwrap();
        assert!(tools.size.width > tools.size.height);
        assert!(tools.bottom() < px(844.));
        let add = page
            .cx
            .update(|window, _| window.find("phone-new-event").bounds());
        assert!(!tools.intersects(&add), "{tools:?} overlaps {add:?}");
        page.click("calendar-draw");
        assert!(!page.shows("calendar-ink-pen"));
        assert!(page.shows("calendar-draw"));
        assert!(!page.shows("calendar-date"));
    });
}

#[gpui::test]
fn wheel_colors_can_be_saved_reused_after_reopening_and_removed(cx: &mut TestAppContext) {
    let project = Project::new();
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        page.click("calendar-ink-ink");
        page.click("ink-wheel");
        let disk = page.cx.debug_bounds("ink-wheel-disk").unwrap();
        let cyan = disk.center() - point(disk.size.width, px(0.));
        page.drag(&[disk.center(), cyan]);
        page.receive_preferences();
        page.click("ink-brightness");
        page.receive_preferences();
        page.click("ink-save-color");
        page.receive_preferences();
        assert!(page.shows("ink-saved-008080"));
        assert!(page.strokes().is_empty());
    });
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        page.click("calendar-ink-highlighter");
        page.click("calendar-ink-highlighter");
        page.click("Extra thick");
        page.receive_preferences();
        page.click("calendar-ink-ink");
        page.click("ink-saved-008080");
        page.receive_preferences();
        page.click("ink-wheel");
        page.click("ink-save-color");
        page.receive_preferences();
        assert!(!page.shows("ink-saved-008080"));
        page.click("ink-swatches");
        assert!(page.shows("Red"));
        let line = [page.slot(23, 600, 0.3), page.slot(23, 600, 0.7)];
        page.draw(&line);
        let strokes = page.strokes();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["color"], "#008080");
        assert_eq!(strokes[0]["width"].as_f64(), Some(40.));
    });
    // Removing a saved swatch leaves both tools' current colors intact.
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(23, 660, 0.3), page.slot(23, 660, 0.7)];
        page.draw(&line);
        page.click("calendar-ink-highlighter");
        let line = [page.slot(23, 720, 0.3), page.slot(23, 720, 0.7)];
        page.draw(&line);
        let strokes = page.strokes();
        assert_eq!(strokes[1]["color"], "#008080");
        assert_eq!(strokes[1]["width"].as_f64(), Some(4.));
        assert_eq!(strokes[2]["color"], "#008080");
        assert_eq!(strokes[2]["width"].as_f64(), Some(40.));
    });
}

#[gpui::test]
fn ink_returns_to_the_same_day_and_time_at_another_window_size(cx: &mut TestAppContext) {
    let project = Project::new();
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(23, 600, 0.3), page.slot(23, 600, 0.7)];
        page.draw(&line);
        let strokes = page.strokes();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["pin"]["view"], "week");
        assert_eq!(strokes[0]["pin"]["date"], "2026-12-23");
    });
    project.desktop(cx, 1700., |page| {
        page.click("calendar-draw");
        for (day, minute, across) in [(22, 600, 0.5), (23, 630, 0.5), (23, 600, 0.9)] {
            let elsewhere = page.slot(day, minute, across);
            assert!(!page.erases(elsewhere), "{day} {minute} {across}");
        }
        let there = page.slot(23, 600, 0.68);
        assert!(page.erases(there));
    });
}

#[gpui::test]
fn day_and_week_keep_their_own_ink(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(23, 600, 0.3), page.slot(23, 600, 0.7)];
        page.draw(&line);
        page.choose(View::Day);
        let same = page.slot(23, 600, 0.5);
        assert!(!page.erases(same));
        page.click("calendar-ink-pen");
        let line = [page.slot(23, 900, 0.3), page.slot(23, 900, 0.7)];
        page.draw(&line);
        let views: Vec<_> = page
            .strokes()
            .iter()
            .map(|stroke| stroke["pin"]["view"].clone())
            .collect();
        assert_eq!(views, ["week", "day"]);
        page.choose(View::Week);
        let day_ink = page.slot(23, 900, 0.5);
        assert!(!page.erases(day_ink));
        let week_ink = page.slot(23, 600, 0.5);
        assert!(page.erases(week_ink));
    });
}

#[gpui::test]
fn a_stroke_across_days_stays_whole_and_belongs_to_the_first(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(22, 420, 0.5), page.slot(24, 420, 0.5)];
        page.draw(&line);
        let strokes = page.strokes();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["pin"]["date"], "2026-12-22");
        let points = strokes[0]["points"].as_str().unwrap();
        let (x, y) = points.rsplit(' ').next().unwrap().split_once(',').unwrap();
        let (x, y): (f64, f64) = (x.parse().unwrap(), y.parse().unwrap());
        // The gaps between days are part of the distance, not the column width.
        let left = page.slot(22, 420, 0.).x;
        let width = page.slot(22, 420, 1.).x - left;
        let expected = 1_000. * f64::from((line[1].x - left) / width);
        assert!((x - expected).abs() < 1., "{x} vs {expected}");
        assert!((420. ..435.).contains(&y), "{y}");
        let end = page.slot(24, 420, 0.3);
        assert!(page.erases(end));
    });
}

#[gpui::test]
fn drawing_makes_no_event_and_ink_blocks_no_clicks_afterwards(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(22, 540, 0.2), page.slot(22, 540, 0.8)];
        page.draw(&line);
        assert_eq!(page.strokes().len(), 1);
        assert!(!page.shows("calendar-date"));
        assert!(!page.shows("calendar-entry-2026-12-22-new-event"));
        page.cx.simulate_keystrokes("escape");
        assert!(!page.shows("calendar-ink-pen"));
        page.click("calendar-slot-2026-12-22-540");
        assert!(page.shows("calendar-date"));
    });
}

#[gpui::test]
fn moving_or_deleting_an_event_leaves_ink_where_it_was(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(23, 615, 0.3), page.slot(23, 615, 0.7)];
        page.draw(&line);
        let drawn = page.strokes();
        assert_eq!(drawn.len(), 1);

        let (event, source) = page.review();
        let mut fields = castle_runtime::CalendarEventFields::from(&event);
        fields.date = "2026-12-24".into();
        let edit = castle_runtime::CalendarEventEdit {
            note_id: source.note_id,
            expected_revision: source.revision,
        };
        let client = page.session.client();
        client.save_calendar_event(fields, Some(edit)).unwrap();
        page.receive_change();
        let moved: &'static str = format!("calendar-entry-2026-12-24-{}", page.note()).leak();
        assert!(page.shows(moved));
        assert_eq!(page.strokes(), drawn);

        let source = page.review().1;
        client
            .delete_source(castle_runtime::DeleteSourceInput {
                note_id: source.note_id,
                source_file: source.source_file,
                expected_revision: source.revision,
            })
            .unwrap();
        page.receive_change();
        assert!(!page.shows(moved));
        assert_eq!(page.strokes(), drawn);
        let there = page.slot(23, 615, 0.5);
        assert!(page.erases(there));
    });
}

#[gpui::test]
fn partial_erasure_survives_reopening_and_resizing_the_calendar(cx: &mut TestAppContext) {
    let project = Project::new();
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(22, 480, 0.1), page.slot(22, 480, 0.9)];
        page.draw(&line);
        let original = page.strokes();
        page.click("calendar-ink-eraser");
        page.click("ink-erase-partial");
        page.click("Thick");
        let center = page.slot(22, 480, 0.5);
        page.draw(&[center]);
        let cut = page.strokes();
        assert_eq!(cut.len(), 1);
        assert_eq!(cut[0]["pin"], original[0]["pin"]);
        assert_eq!(cut[0]["contours"].as_array().unwrap().len(), 2);
        page.cx.simulate_keystrokes("cmd-z");
        assert_eq!(page.strokes(), original);
        page.cx.simulate_keystrokes("shift-cmd-z");
        assert_eq!(page.strokes(), cut);
    });
    project.desktop(cx, 1520., |page| {
        page.click("calendar-draw");
        let middle = page.slot(22, 480, 0.5);
        assert!(!page.erases(middle));
        let start = page.slot(22, 480, 0.15);
        assert!(page.erases(start));
    });
}

#[gpui::test]
fn undo_redo_and_erase_are_saved(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        for minute in [420, 480] {
            let line = [page.slot(22, minute, 0.2), page.slot(22, minute, 0.8)];
            page.draw(&line);
        }
        let drawn = page.strokes();
        assert_eq!(drawn.len(), 2);
        page.cx.simulate_keystrokes("cmd-z");
        assert_eq!(page.strokes(), drawn[..1]);
        page.cx.simulate_keystrokes("shift-cmd-z");
        assert_eq!(page.strokes(), drawn);
        let second = page.slot(22, 480, 0.5);
        assert!(page.erases(second));
        assert_eq!(page.strokes(), drawn[..1]);
        page.cx.simulate_keystrokes("cmd-z");
        assert_eq!(page.strokes(), drawn);
    });
}

#[gpui::test]
fn changing_week_mid_save_keeps_the_stroke(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        for minute in [420, 480] {
            let line = [page.slot(22, minute, 0.2), page.slot(22, minute, 0.8)];
            page.drag(&line);
        }
        // Neither stroke has been saved when the next week opens.
        page.app
            .update(page.cx, |app, cx| app.step_calendar(true, cx));
        page.cx.run_until_parked();
        assert_eq!(page.strokes().len(), 2);
        page.app
            .update(page.cx, |app, cx| app.step_calendar(false, cx));
        for minute in [420, 480] {
            let there = page.slot(22, minute, 0.5);
            assert!(page.erases(there), "{minute}");
        }
    });
}

#[gpui::test]
fn hour_ink_scrolls_beneath_the_headings(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Desktop, 1240., 700., |page| {
        page.click("calendar-draw");
        let grid = page.cx.debug_bounds("calendar-time-grid").unwrap();
        let line = [page.slot(22, 600, 0.2), page.slot(22, 600, 0.8)];
        assert!(line[0].y > grid.top() + px(60.) && line[0].y < grid.bottom());
        page.draw(&line);
        // Scroll the line up until it would lie on the weekday's name.
        let heading = point(line[0].x + px(30.), grid.top() + px(20.));
        page.cx.simulate_event(gpui::ScrollEvent {
            position: line[0],
            delta: ScrollDelta::Pixels(point(px(0.), heading.y - line[0].y)),
            ..Default::default()
        });
        page.cx.run_until_parked();
        let hidden = page.slot(22, 600, 0.5);
        assert!((hidden.y - heading.y).abs() < px(1.), "it did not scroll");
        assert!(!page.erases(hidden));
        // What is drawn on the heading belongs there and does not scroll.
        page.click("calendar-ink-pen");
        page.draw(&[heading, heading + point(px(30.), px(0.))]);
        let strokes = page.strokes();
        assert_eq!(strokes[1]["pin"]["strip"], "heading");
        assert!(page.erases(heading + point(px(15.), px(0.))));
        assert_eq!(page.strokes(), strokes[..1]);
    });
}

#[gpui::test]
fn calendar_menu_edits_and_links_to_the_event_in_calendar(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    Project::new().desktop(cx, 1240., |page| {
        let entry = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
        let center = page.cx.debug_bounds(entry).unwrap().center();
        for action in ["Copy Castle link", "Edit event"] {
            page.cx
                .simulate_mouse_down(center, MouseButton::Right, Modifiers::default());
            page.cx
                .simulate_mouse_up(center, MouseButton::Right, Modifiers::default());
            page.cx.run_until_parked();
            let target = page.cx.update(|window, cx| {
                window.render_frame(cx);
                let menu = window.within("popup-menu");
                assert!(menu.try_find_by_label("Open").is_none());
                menu.find_by_label(action).bounds().center()
            });
            page.cx.simulate_click(target, Modifiers::default());
            page.cx.run_until_parked();
        }
        page.cx.update(|window, cx| {
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("castle://app/calendar?date=2026-12-23&event=event_review")
            );
            assert_eq!(window.find("calendar-title").value(), Some("Review"));
            assert!(window.try_find("calendar-form-open-note").is_none());
        });
    });
}

#[gpui::test]
fn calendar_colors_are_drafts_for_new_events_and_save_immediately_for_edits(
    cx: &mut TestAppContext,
) {
    use gpui_kit::test::TestWindowExt;

    let project = Project::new();
    project.desktop(cx, 1240., |page| {
        page.click("calendar-slot-2026-12-22-540");
        let reached = (0..20).any(|_| {
            page.cx.simulate_keystrokes("tab");
            page.cx
                .update(|window, _| window.find("calendar-color-red").focused() == Some(true))
        });
        assert!(
            reached,
            "The event color picker must be reachable by keyboard"
        );
        page.cx.update(|window, cx| window.press("space", cx));
        page.app.read_with(page.cx, |app, cx| {
            assert_eq!(
                app.calendar_draft(cx).unwrap().color,
                Some(CalendarEventColor::Red)
            );
        });
        page.cx.simulate_keystrokes("escape");
        page.cx
            .update(|window, cx| window.click("calendar-discard", cx));
        assert!(!page.shows("calendar-title"));

        let entry = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
        page.click(entry);
        page.cx.update(|window, _| {
            assert_eq!(window.find("calendar-color-default").checked(), Some(true));
        });
        page.click("calendar-color-blue");
        page.cx.update(|window, _| {
            let blue = window.find("calendar-color-blue");
            assert_eq!(blue.label(), Some("Blue color"));
            assert_eq!(blue.checked(), Some(true));
            assert_eq!(window.find("calendar-color-default").checked(), Some(false));
            assert!(window.try_find("calendar-save-event").is_none());
        });
        page.receive_change();
        let (event, source) = page.review();
        assert_eq!(event.color, Some(CalendarEventColor::Blue));
        assert_eq!(source.source_file, "events/2026/review.md");
    });
    project.open(cx, FormFactor::Phone, 375., 812., |page| {
        let entry = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
        page.click(entry);
        page.cx.update(|window, _| {
            assert_eq!(window.find("calendar-color-blue").checked(), Some(true));
        });
        let reset = page.cx.debug_bounds("calendar-color-default").unwrap();
        let last = page.cx.debug_bounds("calendar-color-violet").unwrap();
        assert!(reset.size.width >= px(44.) && reset.size.height >= px(44.));
        assert!(last.right() <= px(375.));
        page.touch(gpui::TouchPhase::Started, reset.center());
        page.touch(gpui::TouchPhase::Ended, reset.center());
        page.cx.run_until_parked();
        assert!(page.shows("calendar-title"));
        page.receive_change();
        let (event, source) = page.review();
        assert_eq!(event.color, None);
        assert!(!source.markdown.contains("color:"));
    });
}

#[gpui::test]
fn deleting_an_event_waits_for_edits_and_undo_restores_the_latest_version(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    Project::new().desktop(cx, 1240., |page| {
        let note = page.note();
        let entry = format!("calendar-entry-2026-12-23-{note}").leak();
        page.click(entry);
        page.cx.update(|window, cx| {
            // Make a second change and press Delete before the move returns.
            page.app.update(cx, |app, cx| {
                app.change_event_fields(cx, |fields| fields.date = "2026-12-24".into());
                app.change_event_fields(cx, |fields| fields.kind = CalendarEventKind::Social);
                assert!(app.calendar_has_unsaved(cx));
            });
            window.render_frame(cx);
            window.click("calendar-trash-event", cx);
        });
        page.cx.run_until_parked();
        assert!(!page.shows("calendar-title"));
        assert!(page.session.client().read_source(note.clone()).is_err());
        page.cx
            .update(|window, cx| window.click("calendar-undo-trash", cx));
        page.cx.run_until_parked();
        let (restored, source) = page.session.client().read_calendar_event(note).unwrap();
        assert_eq!(restored.kind, CalendarEventKind::Social);
        assert_eq!(restored.date, "2026-12-24");
        assert_eq!(source.source_file, "events/2026/2026_12_24_review.md");
    });
}

#[gpui::test]
fn incomplete_event_edits_keep_the_saved_event_until_corrected(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;

    Project::new().desktop(cx, 1240., |page| {
        let entry = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
        page.click(entry);
        page.cx.simulate_keystrokes("cmd-a backspace");
        page.cx.executor().advance_clock(Duration::from_millis(400));
        page.cx.run_until_parked();
        assert_eq!(page.review().0.title, "Review");
        page.app.read_with(page.cx, |app, cx| {
            assert!(app.calendar_has_unsaved(cx));
            assert!(app.calendar.error.as_ref().unwrap().contains("title"));
        });
        page.cx.simulate_input("Review meeting");
        page.cx.simulate_keystrokes("escape");
        assert!(!page.shows("calendar-title"));
        assert_eq!(page.review().0.title, "Review meeting");
        page.cx.update(|window, _| {
            assert!(window.try_find("calendar-discard").is_none());
        });
    });
}

#[gpui::test]
fn closing_the_window_flushes_the_last_calendar_keystrokes(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        let note = page.note();
        let entry = format!("calendar-entry-2026-12-23-{note}").leak();
        page.click(entry);
        page.cx.simulate_keystrokes("cmd-a");
        page.cx.simulate_input("Wrap up");
        let close_now = page.app.update_in(page.cx, |app, window, cx| {
            app.prepare_window_close(false, window, cx)
        });
        assert!(!close_now);
        page.cx.run_until_parked();
        assert!(page.cx.windows().is_empty());
        let (saved, _) = page.session.client().read_calendar_event(note).unwrap();
        assert_eq!(saved.title, "Wrap up");
    });
}

#[gpui::test]
fn a_conflicting_calendar_edit_stays_open_and_preserves_the_other_change(cx: &mut TestAppContext) {
    use castle_runtime::{CalendarEventEdit, CalendarEventFields};
    use gpui_kit::test::TestWindowExt;

    Project::new().desktop(cx, 1240., |page| {
        let entry = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
        page.click(entry);
        let (event, source) = page.review();
        let mut fields = CalendarEventFields::from(&event);
        fields.title = "Other window".into();
        page.session
            .client()
            .save_calendar_event(
                fields,
                Some(CalendarEventEdit {
                    note_id: source.note_id,
                    expected_revision: source.revision,
                }),
            )
            .unwrap();
        page.receive_change();
        page.cx.simulate_keystrokes("cmd-a");
        page.cx.simulate_input("My changes");
        page.click("calendar-close-form");
        assert!(page.shows("calendar-form-error"));
        assert!(
            page.app
                .read_with(page.cx, |app, cx| app.calendar_has_unsaved(cx))
        );
        page.cx.update(|window, cx| {
            assert_eq!(window.find("calendar-title").value(), Some("My changes"));
            window.click("calendar-discard", cx);
        });
        assert!(!page.shows("calendar-title"));
        assert_eq!(page.review().0.title, "Other window");
    });
}

#[gpui::test]
fn turning_drawing_on_closes_an_open_event(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        let entry = format!("calendar-entry-2026-12-23-{}", page.note()).leak();
        page.click(entry);
        assert!(page.shows("calendar-date"));
        page.app.update_in(page.cx, |app, window, cx| {
            app.toggle_calendar_drawing(window, cx)
        });
        assert!(!page.shows("calendar-date"));
        assert!(page.shows("calendar-ink-pen"));
        page.click("calendar-draw");
        assert!(!page.shows("calendar-ink-pen"));
    });
}

impl Page<'_> {
    /// A point in a day of Month, `down` pixels from the top of its cell.
    fn cell(&mut self, date: &str, across: f32, down: f32) -> Spot {
        self.cx.run_until_parked();
        let id: &'static str = format!("month-create-{date}").leak();
        let cell = self.cx.debug_bounds(id).unwrap();
        point(
            cell.left() + cell.size.width * across,
            cell.top() + px(down),
        )
    }

    fn year_day(&mut self, date: &str) -> Spot {
        self.cx.run_until_parked();
        let id = format!("year-day-{date}").leak();
        self.cx.debug_bounds(id).unwrap().center()
    }

    fn touch(&mut self, phase: gpui::TouchPhase, position: Spot) {
        self.cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(1),
            position,
            phase,
            ..Default::default()
        });
    }
}

#[gpui::test]
fn month_ink_keeps_its_distance_from_the_top_when_cells_grow(cx: &mut TestAppContext) {
    let project = Project::new();
    project.open(cx, FormFactor::Desktop, 1240., 800., |page| {
        page.choose(View::Month);
        page.click("calendar-draw");
        let day = "2026-12-23";
        let line = [page.cell(day, 0.2, 44.), page.cell(day, 0.8, 44.)];
        page.draw(&line);
        let strokes = page.strokes();
        assert_eq!(strokes[0]["pin"]["view"], "month");
        assert_eq!(strokes[0]["pin"]["date"], day);
    });
    project.desktop(cx, 1700., |page| {
        page.choose(View::Month);
        page.click("calendar-draw");
        let lower = page.cell("2026-12-23", 0.5, 100.);
        assert!(!page.erases(lower));
        let there = page.cell("2026-12-23", 0.5, 44.);
        assert!(page.erases(there));
    });
}

#[gpui::test]
fn year_ink_follows_its_date_when_months_wrap_after_reopening(cx: &mut TestAppContext) {
    let project = Project::new();
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        page.choose(View::Year);
        assert!(page.shows("calendar-ink-pen"));
        let line = [page.year_day("2026-04-14"), page.year_day("2026-04-16")];
        page.draw(&line);
        let strokes = page.strokes_in("2026-04");
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["pin"]["view"], "year");
        assert_eq!(strokes[0]["pin"]["date"], "2026-04-14");
        page.cx.simulate_keystrokes("cmd-z");
        assert!(page.strokes_in("2026-04").is_empty());
        page.cx.simulate_keystrokes("shift-cmd-z");
        assert_eq!(page.strokes_in("2026-04"), strokes);
        page.cx.simulate_keystrokes("escape");
        page.click("year-day-2026-04-15");
        assert!(page.shows("calendar-slot-2026-04-15-540"));
    });
    project.desktop(cx, 920., |page| {
        page.choose(View::Year);
        page.click("calendar-draw");
        page.click("calendar-ink-eraser");
        let middle = page.year_day("2026-04-15");
        page.draw(&[middle]);
        assert!(page.strokes_in("2026-04").is_empty());
    });
}

#[gpui::test]
fn a_day_at_a_month_edge_carries_its_ink_into_both_months(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1240., |page| {
        page.choose(View::Month);
        page.click("calendar-draw");
        // The first weekend of January closes December's last week.
        let day = "2027-01-02";
        let line = [page.cell(day, 0.2, 60.), page.cell(day, 0.8, 60.)];
        page.draw(&line);
        assert!(page.strokes().is_empty());
        assert_eq!(page.strokes_in("2027-01").len(), 1);
        page.app
            .update(page.cx, |app, cx| app.step_calendar(true, cx));
        page.click("calendar-ink-eraser");
        let there = page.cell(day, 0.5, 60.);
        page.draw(&[there, there + point(px(2.), px(0.))]);
        assert!(page.strokes_in("2027-01").is_empty());
    });
}

#[gpui::test]
fn one_finger_draws_on_the_phone_calendar(cx: &mut TestAppContext) {
    use gpui::TouchPhase::{Cancelled, Ended, Moved, Started};
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        page.click("calendar-draw");
        let scroll = page
            .app
            .read_with(page.cx, |app, _| app.calendar.time_scroll.offset());
        let hour = page
            .app
            .read_with(page.cx, |app, _| app.calendar.time_scroll.bounds());
        let (from, to) = (
            hour.center() - point(px(60.), px(40.)),
            hour.center() + point(px(60.), px(40.)),
        );
        for end in [Cancelled, Ended] {
            page.touch(Started, from);
            page.touch(Moved, hour.center());
            page.touch(Moved, to);
            page.touch(end, to);
            assert_eq!(page.strokes().len(), usize::from(end == Ended));
        }
        assert_eq!(page.strokes()[0]["pin"]["view"], "day");
        let after = page
            .app
            .read_with(page.cx, |app, _| app.calendar.time_scroll.offset());
        assert_eq!(after, scroll);
        page.click("calendar-draw");
        assert!(!page.shows("calendar-ink-pen"));
    });
}

#[gpui::test]
fn the_all_day_row_stays_for_its_ink(cx: &mut TestAppContext) {
    let project = Project::new();
    // Nothing lasts all day this week, so the row shows only for its ink.
    project.desktop(cx, 1240., |page| {
        assert!(!page.shows("calendar-all-day"));
        let client = page.session.client();
        let stroke = serde_json::json!({
            "id": "a", "kind": "pen", "version": 1, "color": "#ff746b", "width": 4,
            "points": "300,10 700,10",
            "pin": {"view": "week", "strip": "all-day", "date": "2026-12-23"}
        });
        let change = castle_runtime::DrawingChange {
            put: vec![stroke],
            remove: vec![],
        };
        let month = DrawingPage::Calendar("2026-12".into());
        client.edit_drawings(month, change).unwrap();
    });
    project.desktop(cx, 1240., |page| {
        let row = page.cx.debug_bounds("calendar-all-day").unwrap();
        page.click("calendar-draw");
        let below = page.slot(23, 0, 0.5);
        let there = point(below.x, row.top() + px(10.));
        assert!(page.erases(there));
        assert!(!page.shows("calendar-all-day"));
    });
}

#[gpui::test]
fn a_damaged_drawing_file_is_reported_and_kept(cx: &mut TestAppContext) {
    let project = Project::new();
    project.desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let line = [page.slot(23, 600, 0.3), page.slot(23, 600, 0.7)];
        page.draw(&line);
        let root = page.app.read_with(page.cx, |app, _| {
            app.library_state
                .snapshot()
                .unwrap()
                .library_root()
                .to_owned()
        });
        let file = Path::new(&root).join("castle-drawings/calendar/2026-12.json");
        fs::write(&file, "{").unwrap();
        let line = [page.slot(22, 600, 0.3), page.slot(22, 600, 0.7)];
        page.draw(&line);
        assert_eq!(fs::read_to_string(&file).unwrap(), "{");
        assert!(page.shows("calendar-error"));
        let message = page
            .app
            .read_with(page.cx, |app, _| app.calendar.error.clone());
        assert!(message.unwrap().contains("could not save"));
        let is_shown = |app: &CastleApp, _: &gpui::App| app.calendar_ink.layer.any(|_| true);
        assert!(!page.app.read_with(page.cx, is_shown));
    });
}

#[gpui::test]
fn pencil_pressure_stays_with_its_day(cx: &mut TestAppContext) {
    use crate::ui::ink::{Pointer, pencil};
    Project::new().desktop(cx, 1240., |page| {
        page.click("calendar-draw");
        let start = page.slot(23, 600, 0.3);
        let end = page.slot(23, 600, 0.7);
        page.cx.update(|window, cx| {
            page.app.update(cx, |app, cx| {
                pencil::test_stroke(start, end, Pointer::Up, |event, at| {
                    app.draw_on_calendar(event, at, window, cx)
                });
            });
        });
        let strokes = page.strokes();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["nibs"], "a0002d00");
        assert_eq!(strokes[0]["pin"]["date"], "2026-12-23");
    });
}

#[gpui::test]
fn drawing_tools_leave_event_creation_to_the_calendar(cx: &mut TestAppContext) {
    Project::new().desktop(cx, 1200., |page| {
        page.click("calendar-draw");
        page.click("calendar-ink-more-ink");
        assert!(page.cx.debug_bounds("ink-event").is_none());
        assert!(page.cx.debug_bounds("ink-laser").is_some());
        page.click("calendar-draw");
        page.click("calendar-create-event");
        assert!(
            page.app
                .read_with(page.cx, |app, _| app.calendar.form.is_some())
        );
    });
}
