use super::super::tests::open_example;
use super::*;

fn grant(app: &CastleApp, access: Access) -> Grant {
    let t = app.coding.current();
    Grant {
        id: id(),
        ticket: id(),
        accepted: None,
        access,
        folder: t.folder.clone().unwrap(),
        owners: [(t.agent, app.coding.backend(t.agent).owner.clone().unwrap())].into(),
    }
}

fn action(g: &Grant, action: Command) -> Request {
    Request::Act {
        ticket: g.ticket.clone(),
        action,
    }
}

fn first_watch(host: &DesktopHost, device: &str, access: Access) -> AgentSession {
    let (calls, lease) = host.share_agents_with_lease(device.to_owned());
    AgentSession {
        device: device.into(),
        calls,
        lease,
        access,
    }
}

#[gpui::test]
fn remote_agents_open_in_the_saved_folder_without_leaving_the_current_tab(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let host = app.launcher.host.clone();
            let folder = app.coding.current().folder.clone().unwrap();
            app.set_default_folder(Some(folder.path().to_owned()), cx);
            app.navigate(Route::Tasks, cx);
            app.focus_shell(window, cx);
            app.coding = Coding::default();
            app.ensure_code(window, cx);
            assert!(app.coding.agent_listener.is_some());
            assert!(app.coding.threads.is_empty());
            let revoked = first_watch(&host, "removed", Access::Approve);
            host.unshare_agents("removed");
            app.open_paired_agents(revoked, window, cx);
            assert!(app.coding.threads.is_empty());
            let phone = first_watch(&host, "phone", Access::Approve);
            app.open_paired_agents(phone, window, cx);
            assert_eq!(app.route, Route::Tasks);
            assert!(app.shell_focus.is_focused(window));
            assert_eq!(app.coding.shares["phone"].folder.path(), folder.path());
            assert_eq!(app.coding.shares["phone"].access, Access::Approve);
            assert!(app.coding.shares["phone"].owners.is_empty());
            let ready = Event::Ready {
                owner: "test".into(),
                plan: "plus".into(),
            };
            app.coding.event(ready, cx);
            let tablet = first_watch(&host, "tablet", Access::View);
            app.open_paired_agents(tablet, window, cx);
            assert_eq!(app.coding.threads.len(), 1);
            let share = &app.coding.shares["tablet"];
            assert_eq!(share.access, Access::View);
            assert_eq!(share.owners[&Agent::Codex], "test");
            assert_ne!(share.grant, app.coding.shares["phone"].grant);
            app.coding.event(Event::SignedOut(None), cx);
            assert!(app.coding.shares.is_empty());
        })
    });
    session.shutdown();
}

#[gpui::test]
fn remote_agents_bind_the_current_folder_and_ignore_a_replaced_session(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let host = app.launcher.host.clone();
            app.open_paired_agents(first_watch(&host, "phone", Access::Approve), window, cx);
            let original = app.coding.shares["phone"].grant.clone();
            let folder = app.coding.shared_folder().unwrap().path().to_owned();
            app.coding.current_mut().worktree = Some(Workspace::open(temp.path()).unwrap());
            assert_eq!(app.coding.shared_folder().unwrap().path(), folder);
            app.coding.current_mut().worktree = None;
            app.coding
                .current_mut()
                .move_to(Workspace::open(temp.path()).unwrap());
            assert_eq!(app.coding.shares["phone"].folder.path(), folder);
            app.open_paired_agents(first_watch(&host, "phone", Access::Control), window, cx);
            let share = &app.coding.shares["phone"];
            assert_ne!(share.grant, original);
            assert!(share.lease.active());
            assert_eq!(share.access, Access::Control);
            assert_eq!(
                share.folder.path(),
                app.coding.shared_folder().unwrap().path()
            );
            host.unshare_agents("phone");
        })
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| assert!(app.coding.shares.is_empty()));
    session.shutdown();
}

#[gpui::test]
fn remote_agents_share_live_turns_without_replaying_or_using_the_mac_draft(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| app.update(cx, |app, cx| {
        let mut phone = grant(app, Access::Control);
        let mut tablet = grant(app, Access::Approve);
        let mut viewer = grant(app, Access::View);
        app.coding.current_mut().set_draft("Private draft".into(), window, cx);
        let start = Command::Start { agent: "Codex".into(), prompt: "Check the tests".into(),choice:None,records:vec![] };
        assert!(matches!(viewer.handle(app, action(&viewer, start.clone()), 1, None, window, cx), Reply::Rejected(_)));
        let request = action(&phone, start);
        let Reply::Accepted { thread } = phone.handle(app, request.clone(), 1, None, window, cx) else { panic!("Start failed") };
        assert!(matches!(phone.handle(app, request, 1, None, window, cx), Reply::Rejected(_)));
        assert_eq!(app.coding.current().draft.read(cx).value(), "Private draft");
        assert!(matches!(app.coding.commands.as_slice(), [Action::Send { options, .. }] if options.attachments.is_empty()));
        let t = app.coding.threads.last_mut().unwrap();
        let key = t.key();
        let turn = t.remote_turn.clone();
        t.update(Update::Text { id: "1".into(), delta: "Here is the result.".into() });
        t.update(Update::Diff("-old\n+new".into()));
        t.update(Update::Approval(Approval {
            request: 123, title: "Run tests?", detail: "cargo test".into(), diff: false,
        }));
        let Reply::Snapshot(chat) = viewer.snapshot(&app.coding, Some(thread.clone()), 2, false) else { panic!() };
        let summary = chat.selected.unwrap();
        assert!(summary.has_changes && summary.diff.is_empty());
        let Reply::Snapshot(view) = viewer.snapshot(&app.coding, Some(thread.clone()), 2, true) else { panic!() };
        assert_eq!(view.threads.len(), 1);
        let selected = view.selected.unwrap();
        assert_eq!(selected.diff, "-old\n+new");
        assert!(matches!(&selected.messages[1], agents::Line::Agent(s) if s == "Here is the result."));
        assert!(matches!(selected.pending, Some(Pending::Approval { request: 123, .. })));
        let decide = Command::Decide { thread: thread.clone(), turn: turn.clone(), request: 123, allow: true };
        assert!(matches!(phone.handle(app, action(&phone, decide.clone()), 2, None, window, cx), Reply::Rejected(_)));
        assert!(matches!(tablet.handle(app, action(&tablet, decide.clone()), 2, None, window, cx), Reply::Accepted {..}));
        assert!(matches!(tablet.handle(app, action(&tablet, decide), 3, None, window, cx), Reply::Rejected(_)));
        app.coding.selected = app.coding.threads.len() - 1;
        app.decide_code(key, 123, true);
        assert!(matches!(app.coding.commands.as_slice(), [_, Action::Decide { allow: true, .. }]));
        app.coding.current_mut().update(Update::Question {request: 124, questions: vec![Question {
            id: "task".into(), text: "Which test?".into(), options: vec![],
        }]});
        let answer = Command::Answer { thread: thread.clone(), turn: turn.clone(), request: 124, index: 0, text: "Unit tests".into() };
        assert!(matches!(phone.handle(app, action(&phone, answer.clone()), 3, None, window, cx), Reply::Accepted { .. }));
        assert!(matches!(tablet.handle(app, action(&tablet, answer), 3, None, window, cx), Reply::Rejected(_)));
        assert!(matches!(app.coding.commands.last(), Some(Action::Answer { request: 124, .. })));
        app.coding.current_mut().update(Update::Finished(None));
        app.coding.current_mut().permissions = Permissions::FullAccess;
        let send = Command::Send { thread: thread.clone(), turn: turn.clone(), prompt: "Fix it".into(),choice:None,records:vec![] };
        assert!(matches!(phone.handle(app, action(&phone, send), 4, None, window, cx), Reply::Accepted { .. }));
        assert!(matches!(app.coding.commands.last(), Some(Action::Send { permissions: Permissions::Workspace, .. })));
        assert_eq!(app.coding.current().permissions, Permissions::FullAccess);
        let stop = Command::Stop { thread: thread.clone(), turn };
        assert!(matches!(tablet.handle(app, action(&tablet, stop), 4, None, window, cx), Reply::Rejected(_)));
        let stop = Command::Stop { thread, turn: app.coding.current().remote_turn.clone() };
        assert!(matches!(tablet.handle(app, action(&tablet, stop), 5, None, window, cx), Reply::Accepted { .. }));
        assert!(matches!(app.coding.commands.last(), Some(Action::Stop(k)) if *k == key));
    }));
    session.shutdown();
}

#[gpui::test]
fn remote_agents_hide_other_accounts_and_checkouts_and_require_complete_previews(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut access = grant(app, Access::Approve);
            let t = app.coding.current_mut();
            t.started_turn("Review".into(), None);
            t.update(Update::Approval(Approval {
                request: 1,
                title: "Edit?",
                detail: "a".repeat(50 * 1024),
                diff: true,
            }));
            let decision = Command::Decide {
                thread: t.remote_id.clone(),
                turn: t.remote_turn.clone(),
                request: 1,
                allow: true,
            };
            assert!(matches!(pending(t), Some(Pending::OnMac)));
            assert!(matches!(
                access.handle(app, action(&access, decision), 1, None, window, cx),
                Reply::Rejected(_)
            ));
            let t = app.coding.current_mut();
            t.worktree = Some(Workspace::open(temp.path()).unwrap());
            assert!(!access.contains(&app.coding, app.coding.current()));
            app.coding.current_mut().worktree = None;
            app.coding.codex.owner = Some("different".into());
            assert!(!access.contains(&app.coding, app.coding.current()));
            std::fs::rename(temp.path().join("Example"), temp.path().join("Moved")).unwrap();
            std::fs::create_dir(temp.path().join("Example")).unwrap();
            assert!(matches!(
                access.handle(
                    app,
                    Request::Watch {
                        changes: false,
                        thread: None,
                        after: None
                    },
                    2,
                    None,
                    window,
                    cx
                ),
                Reply::NoAccess
            ));
        })
    });
    session.shutdown();
}

#[gpui::test]
fn remote_agents_validate_models_and_keep_tools_and_followups_scoped(
    cx: &mut gpui::TestAppContext,
) {
    use agents::{ChatAction, Choice, LineInfo};
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.update(|window, cx| app.update(cx, |app, cx| {
        let mut phone = grant(app, Access::Control);
        let mut other = grant(app, Access::Approve);
        let mut viewer = grant(app, Access::View);
        app.coding.codex.models[0].efforts = vec!["high".into()];
        let note = agents::Record {kind:ContextKind::Note,title:"Review".into(),text:"Private notes".into()};
        let start = |effort: &str| Command::Start {
            agent: "Codex".into(), prompt: "Check changes".into(),
            records:vec![note.clone()], choice: Some(Choice {model:"test".into(), effort:Some(effort.into())}),
        };
        let count = app.coding.threads.len();
        assert!(matches!(phone.handle(app,action(&phone,start("invalid")),1,None,window,cx),Reply::Rejected(_)));
        let mut oversized = start("high");
        if let Command::Start {records,..} = &mut oversized {records[0].text = "x".repeat(agents::Record::MAX_BYTES+1);}
        assert!(matches!(phone.handle(app,action(&phone,oversized),1,None,window,cx),Reply::Rejected(_)));
        assert_eq!(app.coding.threads.len(), count);
        let Reply::Accepted { thread } = phone.handle(app,action(&phone,start("high")),1,None,window,cx) else {panic!()};
        assert!(matches!(app.coding.commands.last(),Some(Action::Send {options,permissions:Permissions::Workspace,..})
            if options.effort.as_deref()==Some("high") && options.attachments[0].record().as_ref()==Some(&note)));
        let t = &mut app.coding.threads[count];
        let turn = t.remote_turn.clone();
        let chat = |command| Command::Chat {thread:thread.clone(),turn:turn.clone(),command};
        let last = t.turns.last_mut().unwrap();
        last.plan.push(("Run tests".into(),"inProgress".into()));
        last.items.push(Item { id:"checks".into(), content:Content::Activity {
            kind:castle_runtime::coding::StepKind::Command, label:"Running · cargo test".into(),
            detail:"✅".repeat(9000), diff:false,
        }});
        let queue = chat(ChatAction::Queue {prompt:"Next step".into(),choice:None,records:vec![note.clone()]});
        assert!(matches!(viewer.handle(app,action(&viewer,queue.clone()),2,None,window,cx),Reply::Rejected(_)));
        let request = action(&phone,queue);
        assert!(matches!(phone.handle(app,request.clone(),2,None,window,cx),Reply::Accepted{..}));
        assert!(matches!(phone.handle(app,request,2,None,window,cx),Reply::Rejected(_)));
        let read = |grant:&Grant, app:&CastleApp| {
            let Reply::Snapshot(view) = grant.snapshot(&app.coding,Some(thread.clone()),3,false) else {panic!()};
            view.selected.unwrap().chat.unwrap()
        };
        let snapshot = read(&phone,app);
        assert_eq!(snapshot.queue.len(),1);
        assert_eq!(snapshot.queue[0].records,std::slice::from_ref(&note));
        let Reply::Snapshot(other_view) = other.snapshot(&app.coding,Some(thread.clone()),3,false) else {panic!()};
        assert!(other_view.accepts_context);
        assert!(!serde_json::to_string(&other_view).unwrap().contains(&note.text));
        assert!(matches!(&snapshot.lines[0],LineInfo::Prompt{plan,..} if plan[0].0=="Run tests"));
        assert!(matches!(&snapshot.lines[1],LineInfo::Step{detail,kind:agents::StepKind::Command,..}
            if detail.ends_with("[continued on Mac]") && detail.len()<17*1024));
        assert!(read(&other,app).queue.is_empty());
        let remove = chat(ChatAction::Remove { id:snapshot.queue[0].id.clone() });
        assert!(matches!(other.handle(app,action(&other,remove.clone()),3,None,window,cx),Reply::Rejected(_)));
        assert!(matches!(phone.handle(app,action(&phone,remove),3,None,window,cx),Reply::Accepted{..}));
        let steer = chat(ChatAction::Steer {prompt:"Use the small suite".into(),records:vec![note.clone()]});
        app.coding.threads[count].permissions = Permissions::FullAccess;
        assert!(matches!(phone.handle(app,action(&phone,steer.clone()),4,None,window,cx),Reply::Rejected(_)));
        app.coding.threads[count].permissions = Permissions::Workspace;
        assert!(matches!(phone.handle(app,action(&phone,steer),4,None,window,cx),Reply::Accepted{..}));
        assert!(matches!(app.coding.commands.last(),Some(Action::Steer {attachments,..}) if attachments[0].record().as_ref()==Some(&note)));
        let t = &mut app.coding.threads[count];
        t.update(Update::Finished(None));
        t.id = Some("session".into());
        let pin = chat(ChatAction::Pin {pinned:true});
        assert!(matches!(phone.handle(app,action(&phone,pin.clone()),5,None,window,cx),Reply::Accepted{..}));
        assert!(app.coding.pinned(&app.coding.threads[count]));
        app.coding.threads[count].started_turn("Later".into(),None);
        assert!(matches!(phone.handle(app,action(&phone,pin),6,None,window,cx),Reply::Rejected(_)));
    }));
    session.shutdown();
}

#[gpui::test]
fn remote_agents_recheck_the_original_grant_after_preparing_a_queued_send(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    app.update(cx, |app,cx| {
        let g = grant(app,Access::Control);
        let device = "tablet".to_owned();
        let host = app.launcher.host.clone();
        let (_calls, lease) = host.share_agents_with_lease(device.clone());
        app.coding.shares.insert(device.clone(),Share {
            grant:g.id.clone(), folder:g.folder.clone(), owners:g.owners.clone(), device:device.clone(),
            host:host.clone(), access:g.access, lease, _task:gpui::Task::ready(()),
        });
        let index = app.coding.selected;
        app.coding.current_mut().started_turn("Start".into(),None);
        app.coding.current_mut().permissions = Permissions::FullAccess;
        for prompt in ["Sent", "Preparing", "Waiting"] {
            g.chat(&mut app.coding,index,agents::ChatAction::Queue {prompt:prompt.into(),choice:None,records:vec![]},cx).unwrap();
        }
        let dispatch = |coding:&mut Coding| {
            let t = coding.current_mut();
            t.activity = Activity::Preparing;
            let msg = t.queue.pop_front().unwrap();
            coding.dispatch_remote_queue(index,msg,None);
        };
        dispatch(&mut app.coding);
        assert!(matches!(app.coding.commands.as_slice(), [Action::Send {prompt,permissions:Permissions::Workspace,..}] if prompt=="Sent"));
        let _replacement = host.share_agents(device.clone());
        dispatch(&mut app.coding);
        app.coding.retire_remote_queue();
        assert_eq!(app.coding.commands.len(),1);
        assert!(app.coding.current().queue.is_empty());
        assert_eq!(app.coding.current().permissions,Permissions::FullAccess);
    });
    session.shutdown();
}
