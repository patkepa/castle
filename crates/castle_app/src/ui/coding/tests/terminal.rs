//! Exercise the path from GPUI through a real PTY in disposable checkouts.
use super::*;
use gpui::{ClipboardItem, MouseButton, point};
use std::time::Instant;

#[track_caller]
fn wait_for(cx: &mut VisualTestContext, mut ready: impl FnMut(&mut VisualTestContext) -> bool) {
    let start = Instant::now();
    loop {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        if ready(cx) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "terminal timed out"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn paste(cx: &mut VisualTestContext, text: &str) {
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned())));
    cx.simulate_keystrokes("cmd-v enter");
    cx.run_until_parked();
}

#[gpui::test]
fn the_drawer_resizes_and_keeps_a_live_shell_when_hidden(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.executor().allow_parking(); // The real PTY wakes GPUI from its I/O thread.
    let folder = temp.path().join("Example");
    let usage = cx.debug_bounds("code-usage").unwrap();
    let toggle = cx.debug_bounds("code-terminal-toggle").unwrap();
    assert!(toggle.left() >= usage.right() && toggle.center().y == usage.center().y);
    assert_eq!(toggle.size.height, usage.size.height);
    assert!(cx.debug_bounds("code-terminal-screen").is_none());
    cx.simulate_input("Unsent draft");
    cx.simulate_keystrokes("cmd-j");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-terminal-screen").is_some());
    cx.simulate_keystrokes("cmd-j");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-terminal-screen").is_none());
    click(cx, "code-terminal-toggle");
    let panel = cx.debug_bounds("code-terminal-panel").unwrap();
    let screen = cx.debug_bounds("code-terminal-screen").unwrap();
    assert!(panel.top() >= cx.debug_bounds("code-page").unwrap().bottom());
    assert!(panel.size.height > px(210.) && panel.size.height < px(270.));
    assert!(screen.size.height > px(100.) && screen.size.width > px(700.));
    cx.simulate_input("pwd > location");
    cx.simulate_keystrokes("enter");
    let expected = format!("{}\n", folder.canonicalize().unwrap().display());
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("location")).ok() == Some(expected.clone())
    });
    paste(cx, "export CHECK=alive; stty size > before");
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("before")).is_ok_and(|s| !s.is_empty())
    });
    let handle = cx.debug_bounds("code-terminal-resize").unwrap().center();
    let end = handle - point(px(0.), px(92.));
    cx.simulate_mouse_down(handle, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        handle - point(px(0.), px(15.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let resized = cx.debug_bounds("code-terminal-panel").unwrap();
    assert!(resized.size.height > panel.size.height + px(60.));
    paste(cx, "stty size > after; sleep 0.1; echo $CHECK > hidden");
    cx.simulate_keystrokes("ctrl-`");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-terminal-screen").is_none());
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("hidden")).is_ok_and(|s| s.trim() == "alive")
    });
    let rows = |file: &str| {
        fs::read_to_string(folder.join(file))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    assert!(rows("after") > rows("before"));
    cx.simulate_keystrokes("ctrl-`");
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("code-terminal-panel").unwrap(), resized);
    paste(cx, "echo $CHECK > restored");
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("restored")).is_ok_and(|s| s.trim() == "alive")
    });
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().draft.read(cx).value(), "Unsent draft");
        assert!(
            !app.coding
                .commands
                .iter()
                .any(|a| matches!(a, Action::Send { .. }))
        );
    });
    cx.simulate_input("exit");
    cx.simulate_keystrokes("enter");
    wait_for(cx, |cx| cx.debug_bounds("code-terminal-restart").is_some());
    click(cx, "code-terminal-restart");
    assert!(cx.debug_bounds("code-terminal-restart").is_none());
    click(cx, "code-terminal-end");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-terminal-screen").is_some());
    click(cx, "code-terminal-end");
    cx.simulate_prompt_answer("End terminal");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-terminal-screen").is_none());
    session.shutdown();
}

#[gpui::test]
fn shell_input_stays_in_the_selected_worktree_even_during_an_approval(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session, folder) = projects::open_work(&mut cx, temp.path());
    cx.executor().allow_parking();
    choose_menu_item(cx, "code-project-menu", "repo");
    let key = projects::finish_turn(cx, &app, "one");
    let repo = folder.join("repo");
    let other = folder.join("repo-next");
    click(cx, "code-terminal-toggle");
    paste(cx, "export CHECK=first; echo $CHECK > original");
    wait_for(cx, |_| repo.join("original").exists());
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Thread(
                key,
                Update::Worktree(Some(Workspace::open(&other).unwrap())),
            ),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-terminal-screen").is_none());
    click(cx, "code-terminal-toggle");
    app.update(cx, |app, cx| {
        app.coding.event(
            Event::Thread(
                key,
                Update::Approval(Approval {
                    request: 57,
                    title: "Allow command?",
                    detail: "make".into(),
                    diff: false,
                }),
            ),
            cx,
        );
        app.coding.commands.clear();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-allow").is_some());
    cx.simulate_keystrokes("ctrl-k ctrl-b ctrl-f");
    cx.simulate_input("echo next > result");
    cx.simulate_keystrokes("enter");
    wait_for(cx, |_| {
        fs::read_to_string(other.join("result")).is_ok_and(|s| s.trim() == "next")
    });
    assert!(!repo.join("result").exists());
    app.update(cx, |app, cx| {
        assert!(app.coding.commands.is_empty());
        assert_eq!(app.coding.current().approvals.front().unwrap().request, 57);
        app.coding
            .event(Event::Thread(key, Update::Resolved(57)), cx);
        app.coding
            .event(Event::Thread(key, Update::Worktree(None)), cx);
    });
    cx.run_until_parked();
    click(cx, "code-terminal-screen");
    paste(cx, "echo $CHECK > restored");
    wait_for(cx, |_| {
        fs::read_to_string(repo.join("restored")).is_ok_and(|s| s.trim() == "first")
    });
    session.shutdown();
}

#[gpui::test]
fn shift_arrows_switch_chats_from_the_terminal(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.executor().allow_parking();
    cx.simulate_input("First draft");
    cx.update(|window, cx| app.update(cx, |app, cx| app.new_thread_here(window, cx)));
    cx.run_until_parked();
    cx.simulate_input("Second draft");
    click(cx, "code-terminal-toggle");
    cx.simulate_keystrokes("shift-up");
    cx.run_until_parked();
    app.update(cx, |app, _| assert_eq!(app.coding.selected, 0));
    click(cx, "code-terminal-screen");
    cx.simulate_keystrokes("shift-down");
    cx.run_until_parked();
    app.update(cx, |app, _| assert_eq!(app.coding.selected, 1));
    session.shutdown();
}

#[gpui::test]
fn terminal_tabs_keep_independent_shells_and_close_individually(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (_app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.executor().allow_parking();
    let folder = temp.path().join("Example");
    click(cx, "code-terminal-toggle");
    paste(cx, "export CASTLE_TAB=one");
    click(cx, "code-terminal-add");
    paste(cx, "export CASTLE_TAB=two");
    click(cx, "terminal-tab-0");
    paste(cx, "echo $CASTLE_TAB > one");
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("one")).is_ok_and(|s| s.trim() == "one")
    });
    cx.simulate_keystrokes("ctrl-tab");
    cx.run_until_parked();
    paste(cx, "echo $CASTLE_TAB > two");
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("two")).is_ok_and(|s| s.trim() == "two")
    });
    click(cx, "code-terminal-end");
    cx.simulate_prompt_answer("End terminal");
    cx.run_until_parked();
    assert!(cx.debug_bounds("terminal-tab-1").is_none());
    paste(cx, "echo $CASTLE_TAB > remaining");
    wait_for(cx, |_| {
        fs::read_to_string(folder.join("remaining")).is_ok_and(|s| s.trim() == "one")
    });
    session.shutdown();
}

#[gpui::test]
fn bang_commands_run_in_a_new_local_shell_without_messaging_the_agent(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.executor().allow_parking();
    cx.simulate_input("!printf local > result");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-run-command").is_some());
    cx.simulate_keystrokes("enter");
    let file = temp.path().join("Example/result");
    wait_for(cx, |_| {
        fs::read_to_string(&file).as_deref().ok() == Some("local")
    });
    assert!(cx.debug_bounds("code-terminal-screen").is_some());
    app.read_with(cx, |app, cx| {
        assert!(app.coding.current().draft.read(cx).value().is_empty());
        assert!(
            !app.coding
                .commands
                .iter()
                .any(|a| matches!(a, Action::Send { .. } | Action::Steer { .. }))
        );
    });
    assert!(commands::shell_command("![image](file.png)").is_none());
    session.shutdown();
}
