use super::*;
use crate::ui::{form_factor::FormFactor, open_request::OpenRequest};
use gpui_kit::test::TestWindowExt;

const SERVER: &str = "iroh://5866666666666666666666666666666666666666666666666666666666666666";

fn link() -> PairingLink {
    PairingLink::new(SERVER, "0123456789abcdef0123456789abcdef".into()).unwrap()
}

#[gpui::test]
fn tablet_follows_the_pairing_project_once_and_preserves_pending_edits(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(crate::theme::init_kit);
    let temp = tempfile::tempdir().unwrap();
    let app = cx.new(|cx| {
        CastleApp::with_layout(
            SessionLauncher::new(temp.path(), temp.path()),
            Ok(vec![]),
            Ok(None),
            FormFactor::Tablet,
            cx,
        )
    });
    let project = |id: &str| CloudProjectInfo {
        id: id.repeat(32),
        name: "Library".into(),
        role: "owner".into(),
    };
    app.update(cx, |app, cx| {
        let mut panel = CloudPanel::new(cx);
        panel.loaded_from = Some(SERVER.into());
        panel.projects = vec![project("b"), project("a")];
        app.cloud = Some(panel);
        app.library_chooser_visible = true;
        app.project_cloud.status = SyncStatus::from_response(&serde_json::json!({
            "enabled":true, "endpoint": SERVER, "project": "b".repeat(32),
        }));
        let target = Some("a".repeat(32));

        app.calendar.saving = true;
        app.open_after_pairing(target.clone(), true, cx);
        let panel = app.cloud.as_ref().unwrap();
        assert!(panel.job.is_none() && panel.message.contains("Save your changes"));
        assert!(panel.message.contains("Library · aaaaaaa"));

        app.calendar.saving = false;
        app.open_after_pairing(target, true, cx);
        // Opening is scheduled without a tap. Cancel before yielding so this
        // test never touches the user's Keychain or actual cloud replicas.
        let panel = app.cloud.as_mut().unwrap();
        assert!(panel.busy && panel.job.take().is_some());
        assert_eq!(panel.message, "Opening “Library · aaaaaaa”…");
        panel.busy = false;

        // Rescanning for the current project should keep its session and views.
        app.open_after_pairing(Some("b".repeat(32)), false, cx);
        assert!(app.cloud.is_none() && !app.library_chooser_visible);
    });
}

#[gpui::test]
fn untargeted_pairing_only_auto_opens_an_unambiguous_project(cx: &mut gpui::TestAppContext) {
    cx.update(crate::theme::init_kit);
    let temp = tempfile::tempdir().unwrap();
    let app = cx.new(|cx| {
        CastleApp::with_layout(
            SessionLauncher::new(temp.path(), temp.path()),
            Ok(vec![]),
            Ok(None),
            FormFactor::Tablet,
            cx,
        )
    });
    app.update(cx, |app, cx| {
        let mut panel = CloudPanel::new(cx);
        panel.loaded_from = Some(SERVER.into());
        app.cloud = Some(panel);
        app.open_after_pairing(None, true, cx);
        let panel = app.cloud.as_mut().unwrap();
        assert!(panel.job.is_none() && panel.message.contains("turn on sync"));
        panel.projects = ["a", "b"]
            .into_iter()
            .map(|id| CloudProjectInfo {
                id: id.repeat(32),
                name: "Library".into(),
                role: "editor".into(),
            })
            .collect();
        app.open_after_pairing(None, true, cx);
        let panel = app.cloud.as_mut().unwrap();
        assert!(panel.job.is_none() && panel.message.contains("Choose"));
        panel.projects.pop();
        app.open_after_pairing(Some("b".repeat(32)), true, cx);
        assert!(app.cloud.as_ref().unwrap().job.is_none());
        app.open_after_pairing(None, false, cx);
        assert!(app.cloud.as_ref().unwrap().job.is_none());
        app.open_after_pairing(None, true, cx);
        let panel = app.cloud.as_mut().unwrap();
        assert!(panel.busy && panel.job.take().is_some());
        assert_eq!(panel.message, "Opening “Library”…");
    });
}

#[test]
fn qr_has_an_opaque_quiet_zone_and_a_visible_server_id() {
    let image = qr_image(&link()).unwrap();
    let side = usize::from(image.size(0).width);
    let bytes = image.as_bytes(0).unwrap();
    assert_eq!(bytes.len(), side * side * 4);
    assert!(bytes[..(4 * 12 * side * 4)].iter().all(|n| *n == 255));
    let offset = (side + 1) * 4 * 12 * 4;
    assert_eq!(&bytes[offset..offset + 4], &[0, 0, 0, 255]);
    assert!(
        server_label(SERVER)
            .replace(' ', "")
            .ends_with(&SERVER[7..])
    );
}

#[gpui::test]
fn scan_on_first_launch_requires_review_before_any_connection(cx: &mut gpui::TestAppContext) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    for layout in [FormFactor::Desktop, FormFactor::Phone] {
        let temp = tempfile::tempdir().unwrap();
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let app = cx.new(|cx| {
                let mut app = CastleApp::with_layout(
                    SessionLauncher::new(temp.path(), temp.path()),
                    Ok(vec![]),
                    Ok(None),
                    layout,
                    cx,
                );
                app.request_open(OpenRequest::from_url(&link().url()).unwrap(), cx);
                app
            });
            handle = Some(app.clone());
            gpui_kit::base::Root::new(app, window, cx)
        });
        let app = handle.unwrap();
        cx.simulate_resize(gpui::size(
            px(if layout.is_phone() { 390. } else { 1024. }),
            px(820.),
        ));
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            app.update(cx, |app, _| {
                let panel = app.cloud.as_ref().unwrap();
                assert!(panel.job.is_none() && !panel.busy);
                assert!(panel.pairing.as_ref().unwrap().peer.is_none());
                assert_eq!(panel.pairing.as_ref().unwrap().link.endpoint(), SERVER);
                assert!(panel.loaded_from.is_none() && panel.monitor.is_none());
                assert!(app.library_chooser_visible);
            });
            window.click("cloud-cancel-pairing", cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, _| assert!(app.cloud.is_none()));
    }
}
