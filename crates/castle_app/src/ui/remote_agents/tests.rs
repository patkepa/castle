use super::super::{
    coding::tests::{click, project},
    form_factor::FormFactor,
    phone::PhoneTab,
};
use super::*;
use castle_runtime::agents::{Line, Summary};

fn simulated_mac(_: &str, request: Request) -> Result<Reply, Connection> {
    let Request::Watch {
        thread, changes, ..
    } = request
    else {
        return Ok(Reply::Accepted {
            thread: "work".into(),
        });
    };
    Ok(Reply::Snapshot(Box::new(Snapshot {
        accepts_context: false,
        revision: 1,
        grant: "one".into(),
        ticket: "ticket".into(),
        access: Access::Approve,
        accepted: None,
        folder: "Example".into(),
        agents: vec!["Codex".into(), "Claude".into()],
        catalog: None,
        threads: vec![Summary {
            id: "work".into(),
            title: "Check changes".into(),
            agent: "Codex".into(),
            status: "Needs input".into(),
            pinned: false,
            unread: false,
            branch: None,
            activity: None,
        }],
        selected: thread.map(|id| Conversation {
            id,
            turn: "turn".into(),
            can_send: false,
            can_stop: true,
            messages: vec![
                Line::User("What changed?".into()),
                Line::Agent("Running checks now".into()),
            ],
            truncated: false,
            has_changes: true,
            chat: None,
            diff: if changes {
                "diff --git a/a b/a\n@@ -1 +1 @@\n-a\n+b".into()
            } else {
                String::new()
            },
            pending: Some(Pending::Approval {
                request: 1,
                title: "Allow command?".into(),
                detail: "cargo test".into(),
            }),
        }),
    })))
}

fn mobile(
    root: &std::path::Path,
    layout: FormFactor,
    transport: Transport,
    cx: &mut gpui::App,
) -> (Entity<CastleApp>, castle_runtime::LibrarySession) {
    let (launcher, session, ready, events) = project(root);
    let dir = launcher.cache_root().join("desktop-state");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("cloud-server"),
        "iroh://5866666666666666666666666666666666666666666666666666666666666666",
    )
    .unwrap();
    let app = cx.new(|cx| {
        cx.on_release(move |_, _| drop(events)).detach();
        let mut app = CastleApp::with_layout(launcher, Ok(vec![]), Ok(None), layout, cx);
        app.library_chooser_visible = false;
        app.library_state.activate(session.epoch());
        app.library_state.apply(ready);
        app.remote_agents.transport = transport;
        app
    });
    (app, session)
}

#[gpui::test]
fn remote_agents_on_phone_and_tablet_never_start_local_threads(cx: &mut gpui::TestAppContext) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (layout, width) in [(FormFactor::Phone, 375.), (FormFactor::Tablet, 820.)] {
        let temp = tempfile::tempdir().unwrap();
        let (app, session) =
            cx.update(|cx| mobile(temp.path(), layout, Transport(simulated_mac), cx));
        let (_, cx) =
            cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
        cx.simulate_resize(gpui::size(px(width), px(812.)));
        cx.update(|window, _| window.activate_window());
        app.update(cx, |app, cx| app.navigate(Route::Code, cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("remote-agents").is_some());
        app.update(cx, |app, _| {
            assert!(app.coding.selected_thread_key().is_none());
            if let Some(phone) = &app.phone {
                assert_eq!(phone.active, PhoneTab::Agents);
            }
        });
        click(cx, "remote-thread-0");
        let prompt = cx.debug_bounds("code-prompt-0").unwrap();
        let reply = cx.debug_bounds("code-message-0-0").unwrap();
        assert_eq!(reply.top() - prompt.bottom(), px(15.));
        for (copy, text) in [
            ("code-prompt-0-copy", "What changed?"),
            ("code-message-0-0-copy", "Running checks now"),
        ] {
            let bounds = cx.debug_bounds(copy).unwrap();
            assert!(bounds.size.width >= px(44.) && bounds.size.height >= px(44.));
            click(cx, copy);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some(text)
            );
        }
        for name in [
            "remote-stop",
            "remote-allow",
            "remote-deny",
            "remote-changes",
        ] {
            let rect = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("missing {name}"));
            assert!(
                rect.left() >= px(0.) && rect.right() <= px(width) && rect.bottom() <= px(812.),
                "{name} {rect:?}"
            );
        }
        click(cx, "remote-changes");
        assert!(cx.debug_bounds("remote-allow").is_none());
        click(cx, "remote-changes");
        cx.deactivate_window();
        cx.run_until_parked();
        app.update(cx, |app, _| {
            assert!(app.remote_agents.snapshot.is_none());
            assert!(app.remote_agents.watch.is_none());
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(cx.debug_bounds("remote-allow").is_some());
        app.update(cx, |app, cx| app.remote_back(cx));
        click(cx, "remote-new");
        assert!(cx.debug_bounds("remote-send").is_some());
        assert!(cx.debug_bounds("code-attach").is_none());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let key = app.remote_agents.draft_key().unwrap();
                app.remote_agents.drafts[&key].update(cx, |input, cx| {
                    input.set_value("Please check the diff", window, cx)
                });
            })
        });
        click(cx, "remote-send");
        app.update(cx, |app, _| {
            assert_eq!(app.remote_agents.selected().unwrap().id, "work");
            assert!(app.coding.selected_thread_key().is_none());
        });
        session.shutdown();
    }
}

#[gpui::test]
fn remote_agents_reconcile_lost_receipts_and_forget_revoked_threads(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let (app, cx) = cx.add_window_view(|_, cx| {
        CastleApp::with_layout(
            SessionLauncher::new(temp.path(), temp.path()),
            Ok(vec![]),
            Ok(None),
            FormFactor::Phone,
            cx,
        )
    });
    app.update(cx, |app, cx| {
        let remote = &mut app.remote_agents;
        remote.page = Page::New("Codex".into());
        remote.uncertain = Some(Submission {
            ticket: "original".into(),
            draft: Some(("new".into(), "Send".into())),
            edit: None,
            extras: None,
            archive: false,
        });
        let Ok(Reply::Snapshot(mut view)) = simulated_mac(
            "",
            Request::Watch {
                changes: false,
                thread: None,
                after: None,
            },
        ) else {
            panic!()
        };
        view.accepted = Some(("original".into(), "work".into()));
        remote.receive(Ok(Reply::Snapshot(view)), cx);
        assert!(matches!(&remote.page, Page::Thread(id) if id == "work"));
        assert!(remote.notice.is_none() && remote.command.is_none());
        remote.receive(Ok(Reply::NoAccess), cx);
        assert!(remote.snapshot.is_none() && !remote.in_thread() && remote.grant.is_none());
    });
}

fn current_mac(endpoint: &str, request: Request) -> Result<Reply, Connection> {
    use castle_runtime::agents::{Catalog, Chat, LineInfo, Model, StepKind};
    let mut reply = simulated_mac(endpoint, request)?;
    if let Reply::Snapshot(view) = &mut reply {
        let model = Choice {
            model: "gpt-5.5".into(),
            effort: Some("high".into()),
        };
        view.accepts_context = true;
        view.catalog = Some(vec![Catalog {
            agent: "Codex".into(),
            default: Some(model.clone()),
            remaining: Some(76),
            models: vec![Model {
                id: model.model.clone(),
                default_effort: Some("medium".into()),
                efforts: vec!["medium".into(), "high".into()],
            }],
        }]);
        let summary = &mut view.threads[0];
        summary.title = "Sidebar search".into();
        summary.pinned = true;
        summary.branch = Some("feat/search".into());
        summary.status = "Working".into();
        if let Some(t) = &mut view.selected {
            t.pending = None;
            t.messages = vec![
                Line::User("Can you check the sidebar search changes?".into()),
                Line::Step("Ran · 2s · cargo test search".into()),
                Line::Agent("The **search tests** passed. Filtering now keeps the selected thread visible.\n\nI’ll check the empty state next.".into())
            ];
            t.chat = Some(Chat {
                lines: vec![
                    LineInfo::Prompt {
                        plan: vec![
                            ("Run search tests".into(), "completed".into()),
                            ("Check empty state".into(), "inProgress".into()),
                        ],
                        duration_ms: None,
                    },
                    LineInfo::Step {
                        kind: StepKind::Command,
                        detail: "3 tests passed".into(),
                        diff: false,
                    },
                    LineInfo::Text,
                ],
                elapsed_ms: Some(14000),
                choice: Some(model),
                can_queue: true,
                can_steer: true,
                ..Default::default()
            });
            if !t.diff.is_empty() {
                t.diff = "diff --git a/src/sidebar.rs b/src/sidebar.rs\n--- a/src/sidebar.rs\n+++ b/src/sidebar.rs\n@@ -124,3 +124,3 @@\n fn visible(&self) -> bool {\n-    self.matches()\n+    self.selected || self.matches()\n }".into();
            }
        }
    }
    Ok(reply)
}

#[gpui::test]
fn remote_agents_share_the_desktop_transcript_and_adapt_the_review_panel(
    cx: &mut gpui::TestAppContext,
) {
    let cx = &mut crate::ui::coding::tests::native_text(cx);
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (layout, width, side_by_side) in [
        (FormFactor::Phone, 320., false),
        (FormFactor::Phone, 430., false),
        (FormFactor::Tablet, 820., false),
        (FormFactor::Tablet, 1366., true),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (app, session) =
            cx.update(|cx| mobile(temp.path(), layout, Transport(current_mac), cx));
        let (_, cx) =
            cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
        cx.simulate_resize(gpui::size(px(width), px(844.)));
        cx.update(|window, _| window.activate_window());
        app.update(cx, |app, cx| app.navigate(Route::Code, cx));
        cx.run_until_parked();
        if layout == FormFactor::Phone {
            click(cx, "remote-thread-0");
        }
        for name in [
            "remote-messages",
            "code-plan-0",
            "code-answer-0-1",
            "remote-model",
            "remote-effort",
            "remote-steer",
            "remote-queue",
            "remote-stop",
        ] {
            let b = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("{width}: missing {name}"));
            assert!(
                b.left() >= px(0.) && b.right() <= px(width) && b.bottom() <= px(844.),
                "{width}: {name} {b:?}"
            );
        }
        click(cx, "code-plan-0");
        click(cx, "remote-changes");
        let changes = cx.debug_bounds("remote-changes-panel").unwrap();
        assert!(cx.debug_bounds("remote-composer").is_some());
        if side_by_side {
            assert!(cx.debug_bounds("remote-messages").unwrap().right() <= changes.left());
        } else {
            assert!(cx.debug_bounds("remote-messages").is_none());
        }
        assert!(cx.debug_bounds("code-comment-file-0").is_some());
        app.update(cx, |app, cx| {
            assert!(app.coding.selected_thread_key().is_none());
            app.remote_agents.snapshot.as_mut().unwrap().access = Access::View;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("remote-composer").is_none());
        assert!(cx.debug_bounds("remote-stop").is_none());
        assert!(cx.debug_bounds("code-comment-file-0").is_none());
        assert!(cx.debug_bounds("code-diff").is_some());
        session.shutdown();
    }
}

/// Render the actual GPUI views with Castle's fonts and icon assets for a Brick review.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a Metal device"]
fn render_synced_chats() {
    use std::sync::Arc;
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/agents-review");
    std::fs::create_dir_all(&out).unwrap();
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
        ("iphone", FormFactor::Phone, 390., 844.),
        ("ipad", FormFactor::Tablet, 1366., 1024.),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (app, session) =
            cx.update(|cx| mobile(temp.path(), layout, Transport(current_mac), cx));
        let window = cx
            .open_window(gpui::size(px(width), px(height)), |window, cx| {
                cx.new(|cx| gpui_kit::base::Root::new(app.clone(), window, cx))
            })
            .unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| app.navigate(Route::Code, cx));
        })
        .unwrap();
        cx.run_until_parked();
        app.update(&mut cx, |app, cx| {
            app.open_remote(Page::Thread("work".into()), cx)
        });
        cx.run_until_parked();
        cx.simulate_window_scale_factor_change(window.into(), 1.);
        for suffix in ["", "-changes", "-review", "-items", "-attachment"] {
            cx.update_window(window.into(), |_, window, cx| {
                app.update(cx, |app, cx| match suffix {
                    "-changes" => app.toggle_remote_changes(cx),
                    "-review" => {
                        use gpui_kit::component::diff::{DiffLineRange, DiffSide};
                        let range =
                            DiffLineRange::new("src/sidebar.rs", DiffSide::Modified, 125, 125);
                        app.comment_on_lines(&range, window, cx);
                        app.remote_agents
                            .editable_review_mut()
                            .unwrap()
                            .type_comment(
                                "Keep the selected row visible when the search is empty.",
                                window,
                                cx,
                            );
                        app.focus_shell(window, cx);
                        cx.notify();
                    }
                    "-items" => {
                        app.toggle_remote_changes(cx);
                        app.open_context_picker(window, cx);
                        app.remote_agents.picker.as_mut().unwrap().kind =
                            castle_runtime::coding::ContextKind::Note;
                    }
                    "-attachment" => {
                        let source = app
                            .remote_library_choices(
                                castle_runtime::coding::ContextKind::Note,
                                "Plan",
                                cx,
                            )
                            .remove(0)
                            .2;
                        app.attach_source(source, cx);
                        app.remote_agents.toggle_preview(0, cx);
                    }
                    _ => {}
                })
            })
            .unwrap();
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(100));
            cx.capture_screenshot(window.into())
                .unwrap()
                .save(out.join(format!("{name}{suffix}.png")))
                .unwrap();
        }
        session.shutdown();
    }
}

#[gpui::test]
fn remote_agents_keyboard_commands_and_followups_use_the_selected_mac_thread(
    cx: &mut gpui::TestAppContext,
) {
    fn verify(endpoint: &str, request: Request) -> Result<Reply, Connection> {
        match request {
            Request::Watch { .. } => current_mac(endpoint, request),
            Request::Act {
                ticket,
                action:
                    Action::Chat {
                        thread,
                        turn,
                        command:
                            ChatAction::Queue {
                                prompt,
                                choice: Some(choice),
                                ..
                            },
                    },
            } if ticket == "ticket"
                && thread == "work"
                && turn == "turn"
                && prompt == "Check the menu"
                && choice.model == "gpt-5.5"
                && choice.effort.as_deref() == Some("medium") =>
            {
                Ok(Reply::Accepted { thread })
            }
            _ => Ok(Reply::Rejected("Unexpected command".into())),
        }
    }
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let temp = tempfile::tempdir().unwrap();
    let (app, session) =
        cx.update(|cx| mobile(temp.path(), FormFactor::Tablet, Transport(verify), cx));
    let (_, cx) =
        cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
    cx.simulate_resize(gpui::size(px(1194.), px(834.)));
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| {
            app.navigate(Route::Code, cx);
            app.focus_shell(window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("]");
    cx.run_until_parked();
    assert!(cx.debug_bounds("remote-changes-panel").is_some());
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(app.remote_agents.filter.is_some());
        assert!(!app.remote_agents.changes);
        assert!(app.remote_agents.dismiss_panel());
        assert!(app.remote_slash("work", "/effort medium", cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.remote_agents.drafts["work"].update(cx, |input, cx| {
                input.set_value("Check the menu", window, cx)
            });
        })
    });
    click(cx, "remote-queue");
    app.update(cx, |app, cx| {
        let r = &app.remote_agents;
        assert!(r.notice.is_none() && !r.busy());
        assert!(r.drafts["work"].read(cx).value().is_empty());
        assert!(app.coding.selected_thread_key().is_none());
    });
    session.shutdown();
}

#[gpui::test]
fn remote_agents_review_and_attach_without_opening_a_local_thread(cx: &mut gpui::TestAppContext) {
    use castle_runtime::coding::ContextKind;
    fn verify(endpoint: &str, request: Request) -> Result<Reply, Connection> {
        match request {
            Request::Watch { .. } => current_mac(endpoint, request),
            Request::Act {
                action:
                    Action::Chat {
                        command:
                            ChatAction::Queue {
                                prompt, records, ..
                            },
                        thread,
                        ..
                    },
                ..
            } => {
                assert_eq!(thread, "work");
                assert_eq!(
                    prompt,
                    "Review comments\n\nsrc/sidebar.rs\nHandle an empty query."
                );
                assert_eq!(records.len(), 1);
                assert_eq!(records[0].kind, ContextKind::Note);
                assert_eq!(records[0].title, "Plan");
                assert!(records[0].text.contains("pinned thread"));
                Ok(Reply::Accepted { thread })
            }
            _ => Ok(Reply::Rejected("Check the draft".into())),
        }
    }
    let cx = &mut crate::ui::coding::tests::native_text(cx);
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    for (layout, width) in [(FormFactor::Phone, 320.), (FormFactor::Tablet, 1366.)] {
        let temp = tempfile::tempdir().unwrap();
        let (app, session) = cx.update(|cx| mobile(temp.path(), layout, Transport(verify), cx));
        let (_, cx) =
            cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
        cx.simulate_resize(gpui::size(px(width), px(844.)));
        cx.update(|window, _| window.activate_window());
        app.update(cx, |app, cx| app.navigate(Route::Code, cx));
        cx.run_until_parked();
        if layout == FormFactor::Phone {
            click(cx, "remote-thread-0");
        }
        click(cx, "remote-changes");
        assert!(cx.debug_bounds("code-file-menu-0").is_none());
        let target = cx.debug_bounds("code-comment-file-0").unwrap();
        assert!(
            target.right() <= px(width) && target.size.height >= px(44.),
            "{target:?}"
        );
        click(cx, "code-comment-file-0");
        assert!(cx.debug_bounds("code-comment-editor").is_some());
        cx.simulate_input("Handle an empty query.");
        click(cx, "remote-changes");
        click(cx, "code-comment-chip-0");
        assert!(cx.debug_bounds("code-comment-editor").is_some());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("code-comment-0").is_some());
        click(cx, "remote-changes");
        for _ in 0..2 {
            click(cx, "code-attach");
            click(cx, "remote-notes");
            cx.simulate_input("Pla");
            click(cx, "remote-item-0");
        }
        click(cx, "code-preview-attachment-0");
        assert!(cx.debug_bounds("code-attachment-preview").is_some());
        click(cx, "code-preview-attachment-0");
        click(cx, "remote-steer");
        app.update(cx, |app, cx| {
            let r = &app.remote_agents;
            assert_eq!(r.notice.as_deref(), Some("Check the draft"));
            assert!(r.has_extras("work", cx));
            assert_eq!(r.records("work").len(), 1);
        });
        click(cx, "remote-queue");
        app.update(cx, |app, cx| {
            let r = &app.remote_agents;
            assert!(r.notice.is_none(), "{:?}", r.notice);
            assert!(!r.has_extras("work", cx));
            assert!(app.coding.selected_thread_key().is_none());
        });
        session.shutdown();
    }
}

#[gpui::test]
fn remote_agents_line_comments_follow_the_draft_when_the_patch_changes(
    cx: &mut gpui::TestAppContext,
) {
    use gpui_kit::component::diff::{DiffLineRange, DiffSide};
    let cx = &mut crate::ui::coding::tests::native_text(cx);
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let temp = tempfile::tempdir().unwrap();
    let (app, session) =
        cx.update(|cx| mobile(temp.path(), FormFactor::Phone, Transport(current_mac), cx));
    let (_, cx) =
        cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
    cx.simulate_resize(gpui::size(px(390.), px(844.)));
    cx.update(|window, _| window.activate_window());
    app.update(cx, |app, cx| app.navigate(Route::Code, cx));
    click(cx, "remote-thread-0");
    click(cx, "remote-changes");
    assert!(cx.debug_bounds("code-diff").is_some());
    app.update(cx, |app, cx| {
        let range = DiffLineRange::new("src/sidebar.rs", DiffSide::Original, 124, 125);
        app.remote_agents
            .review()
            .unwrap()
            .diff
            .update(cx, |diff, cx| diff.set_selected_lines(Some(range), cx));
    });
    click(cx, "remote-comment-selection");
    assert!(
        cx.debug_bounds("code-comment-editor").is_some(),
        "selection after click {:?}",
        app.update(cx, |app, cx| app
            .remote_agents
            .review()
            .and_then(|r| r.diff.read(cx).selected_lines())
            .map(|range| (range.start(), range.end())))
    );
    cx.simulate_input("Preserve the filter");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let r = &mut app.remote_agents;
        let message = r.review().unwrap().message_text("", cx);
        assert!(
            message.ends_with("lines 124–125 before the change\nPreserve the filter"),
            "{message}"
        );
        r.uncertain = Some(Submission {
            ticket: "lost".into(),
            draft: Some(("work".into(), String::new())),
            edit: None,
            extras: Some((message, vec![])),
            archive: false,
        });
        let t = r.snapshot.as_mut().unwrap().selected.as_mut().unwrap();
        t.diff.push_str("… [continued on Mac]");
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-diff").is_none());
    assert!(cx.debug_bounds("code-comment-0").is_some());
    click(cx, "code-comment-chip-0");
    cx.simulate_input(" please");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let r = &mut app.remote_agents;
        let mut view = r.snapshot.take().unwrap();
        view.accepted = Some(("lost".into(), "work".into()));
        r.receive(Ok(Reply::Snapshot(view)), cx);
        assert!(
            r.review()
                .unwrap()
                .message_text("", cx)
                .ends_with("Preserve the filter please")
        );
        r.receive(Ok(Reply::NoAccess), cx);
        assert!(r.reviews.is_empty() && r.patch.is_none() && r.contexts.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn remote_agents_restore_queued_snapshots_and_preserve_new_attachments(
    cx: &mut gpui::TestAppContext,
) {
    use castle_runtime::coding::ContextKind;
    let temp = tempfile::tempdir().unwrap();
    cx.update(crate::theme::init_kit);
    let (app, session) =
        cx.update(|cx| mobile(temp.path(), FormFactor::Tablet, Transport(current_mac), cx));
    let (_, cx) =
        cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
    cx.simulate_resize(gpui::size(px(1366.), px(1024.)));
    cx.update(|window, _| window.activate_window());
    app.update(cx, |app, cx| app.navigate(Route::Code, cx));
    cx.run_until_parked();
    let record = Record {
        kind: ContextKind::Task,
        title: "Plan".into(),
        text: "Original task".into(),
    };
    app.update(cx, |app, cx| {
        let msg = Queued {
            id: "queued".into(),
            prompt: "Check this".into(),
            choice: None,
            records: vec![record.clone()],
        };
        app.remote_agents.accepted(
            Submission {
                ticket: "removed".into(),
                draft: None,
                edit: Some(msg),
                extras: None,
                archive: false,
            },
            "work".into(),
            cx,
        );
        cx.notify();
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let r = &mut app.remote_agents;
        assert_eq!(r.records("work"), std::slice::from_ref(&record));
        assert_eq!(r.drafts["work"].read(cx).value(), "Check this");
        let sent = r.contexts["work"].clone();
        let other = Record {
            title: "Another".into(),
            ..record
        };
        r.contexts
            .get_mut("work")
            .unwrap()
            .push(Attachment::from_record("second".into(), other.clone()));
        r.accepted(
            Submission {
                ticket: "sent".into(),
                draft: Some(("work".into(), "Check this".into())),
                edit: None,
                extras: Some((String::new(), sent)),
                archive: false,
            },
            "work".into(),
            cx,
        );
        assert_eq!(r.records("work"), [other]);
        r.receive(Ok(Reply::NoAccess), cx);
        assert!(r.contexts.is_empty() && r.drafts.is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn remote_agents_attach_canvas_as_text_and_remove_it_from_a_new_draft(
    cx: &mut gpui::TestAppContext,
) {
    let cx = &mut crate::ui::coding::tests::native_text(cx);
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    cx.update(|cx| cx.set_reduce_motion(true));
    let temp = tempfile::tempdir().unwrap();
    crate::ui::copy_example_library(&temp.path().join("Example"));
    let (app, session) =
        cx.update(|cx| mobile(temp.path(), FormFactor::Phone, Transport(current_mac), cx));
    let (_, cx) =
        cx.add_window_view(|window, cx| gpui_kit::base::Root::new(app.clone(), window, cx));
    cx.simulate_resize(gpui::size(px(390.), px(844.)));
    cx.update(|window, _| window.activate_window());
    app.update(cx, |app, cx| {
        app.client = Some(session.client());
        app.navigate(Route::Code, cx);
    });
    click(cx, "remote-new");
    click(cx, "code-attach");
    click(cx, "remote-canvas");
    click(cx, "remote-item-0");
    app.update(cx, |app, cx| {
        let r = &app.remote_agents;
        let [Attachment::Castle(board)] = r.contexts["new"].as_slice() else {
            panic!()
        };
        assert!(board.text.contains("8 connections") && board.text.contains("guided by"));
        assert!(board.diagram().is_none());
        assert!(r.drafts["new"].read(cx).value().is_empty());
    });
    click(cx, "code-remove-attachment-0");
    app.update(cx, |app, cx| {
        assert!(!app.remote_agents.has_extras("new", cx))
    });
    session.shutdown();
}
