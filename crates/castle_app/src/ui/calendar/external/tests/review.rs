//! Render the real views against a temporary project and synthetic invitations.
use super::*;
use crate::ui::form_factor::FormFactor;
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::size;
use gpui_kit::test::TestWindowExt;
use std::sync::Arc;

#[test]
#[ignore = "requires a Metal device"]
fn render_external_calendars() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = repo.join("target/calendar-review");
    fs::create_dir_all(&out).unwrap();
    let mut cx = gpui::HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(crate::ui::icons::IconAssets),
        || {
            Ok(Some(Box::new(
                gpui_apple::metal_renderer::MetalHeadlessRenderer::new()?,
            )))
        },
    );
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (name, layout, width, height) in [
        ("mac", FormFactor::Desktop, 1280., 800.),
        ("narrow", FormFactor::Desktop, 660., 540.),
        ("ipad", FormFactor::Tablet, 1024., 768.),
        ("iphone", FormFactor::Phone, 390., 844.),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let cache = temp.path().join("cache");
        let folder = temp.path().join("Studio");
        fs::create_dir_all(folder.join("events/2026")).unwrap();
        for (i, (title, date, start, end)) in [
            ("Planning", 21, "09:00", "10:00"),
            ("Workshop", 22, "14:00", "16:30"),
            ("Write proposal", 23, "10:00", "11:30"),
            ("Site visit", 23, "15:00", "16:00"),
            ("Brunch", 26, "11:00", "12:30"),
        ]
        .into_iter()
        .enumerate()
        {
            fs::write(folder.join(format!("events/2026/event{i}.md")), format!("---\ntype: calendar_event\nschema_version: 1\nid: event_{i}\ntitle: {title}\ndate: \"2026-12-{date}\"\nstart: \"{start}\"\nend: \"{end}\"\nkind: work\n---\n\n# {title}\n")).unwrap();
        }
        let file = crate::ui::import_test_project(&folder);
        let (session, events) =
            LibrarySession::spawn(LibrarySessionOptions::new(&file, &repo, &cache));
        let ready = events
            .iter()
            .find(|e| matches!(e, RuntimeEvent::LibraryReady { .. }))
            .unwrap();
        let date = day("2026-12-23");
        let app = cx.new(|cx| {
            let launcher = SessionLauncher::new(&repo, &cache);
            let mut app = CastleApp::with_layout(launcher, Ok(vec![]), Ok(None), layout, cx);
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app
        });
        let win = cx
            .open_window(size(px(width), px(height)), |window, cx| {
                cx.new(|cx| gpui_kit::base::Root::new(app.clone(), window, cx))
            })
            .unwrap();
        cx.simulate_window_scale_factor_change(win.into(), 1.);
        cx.update_window(win.into(), |_, window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| {
                app.navigate(
                    Route::Calendar {
                        date: Some(date),
                        event: None,
                    },
                    cx,
                );
            });
        })
        .unwrap();
        cx.run_until_parked();
        app.update(&mut cx, |app, cx| app.show_calendars(cx));
        for state in [
            "ask",
            "setup",
            "denied",
            "empty",
            "picker",
            "grid",
            "meeting",
            "hidden",
            "picker-hidden",
            "missing",
            "review-missing",
            "access-off",
            "failed",
        ] {
            cx.run_until_parked();
            cx.update_window(win.into(), |_, window, cx| {
                app.update(cx, |app, cx| {
                    let connections = &mut app.connections;
                    connections.setup = state == "setup";
                    match state {
                        "denied" => connections.catalog.access = Access::Denied,
                        "empty" => connections.catalog.access = Access::Granted,
                        "picker" => app
                            .select_calendars(BTreeSet::from(["work".into(), "family".into()]), cx),
                        "grid" => {
                            connections.focus = None;
                            app.focus_shell(window, cx);
                        }
                        "meeting" => {
                            let key = connections.events()[0].key.clone();
                            app.edit_calendar_event(key, date, window, cx);
                        }
                        "hidden" => {
                            app.close_calendar_details(window, cx);
                            app.toggle_calendar_visibility("family", cx);
                        }
                        "picker-hidden" | "review-missing" => app.show_calendars(cx),
                        "access-off" => {
                            connections.focus = None;
                            connections.set_test_response(Some(br#"{"access":"denied"}"#));
                            connections.invalidate();
                            app.focus_shell(window, cx);
                        }
                        "failed" => {
                            connections.set_test_response(Some(b"invalid reply"));
                            connections.invalidate();
                        }
                        "missing" => {
                            connections.focus = None;
                            app.focus_shell(window, cx);
                            let mut reply: serde_json::Value =
                                serde_json::from_slice(&sample()).unwrap();
                            reply["calendars"].as_array_mut().unwrap().remove(0);
                            app.connections
                                .set_test_response(Some(&serde_json::to_vec(&reply).unwrap()));
                            app.connections.invalidate();
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            })
            .unwrap();
            // Brick offers its white in prepaint. Draw the settled contrast
            // on the following frame, including with Reduce Motion enabled.
            for _ in 0..3 {
                cx.run_until_parked();
                cx.advance_clock(Duration::from_millis(20));
                cx.update_window(win.into(), |_, window, cx| window.render_frame(cx))
                    .unwrap();
            }
            cx.capture_screenshot(win.into())
                .unwrap()
                .save(out.join(format!("{name}-{state}.png")))
                .unwrap();
        }
        session.shutdown();
    }
}
