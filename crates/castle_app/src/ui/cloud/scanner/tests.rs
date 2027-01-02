use super::*;
use crate::ui::form_factor::FormFactor;
use gpui_kit::test::TestWindowExt;

#[gpui::test]
fn closing_sync_drops_the_camera_even_if_permission_is_still_pending(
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
    let (camera, result) = async_channel::bounded(1);
    app.update(cx, |app, cx| {
        app.show_cloud(cx);
        app.scan_pairing_code(async move { result.recv().await.unwrap() }, cx);
    });
    cx.run_until_parked();
    assert!(!camera.is_closed());
    app.update(cx, |app, cx| app.hide_library_chooser(cx));
    cx.run_until_parked();
    assert!(camera.is_closed());
}

#[gpui::test]
fn sync_can_retry_after_camera_errors_and_reviews_the_code_before_connecting(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    for (layout, width) in [(FormFactor::Phone, 320.), (FormFactor::Tablet, 1024.)] {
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
                app.show_cloud(cx);
                app
            });
            handle = Some(app.clone());
            gpui_kit::base::Root::new(app, window, cx)
        });
        let app = handle.unwrap();
        cx.simulate_resize(gpui::size(px(width), px(640.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("cloud-scan", cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            let panel = app.cloud.as_ref().unwrap();
            assert!(panel.scan_error == Some(ScanError::Unavailable));
            assert!(!panel.busy && panel.pairing.is_none());
            app.scan_pairing_code(async { Err(ScanError::Denied) }, cx);
        });
        cx.run_until_parked();
        for id in ["cloud-scan", "cloud-camera-settings"] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert!(bounds.size.height >= px(44.));
            assert!(bounds.left() >= px(0.) && bounds.right() <= px(width));
            assert!(bounds.bottom() <= px(640.));
        }

        app.update(cx, |app, cx| {
            app.scan_pairing_code(async { Ok(None) }, cx);
            assert!(app.cloud.as_ref().unwrap().pairing_busy());
            // A second tap while the camera is up must not replace the first scan.
            app.scan_pairing_code(async { Err(ScanError::Denied) }, cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            let panel = app.cloud.as_ref().unwrap();
            assert!(!panel.busy && panel.scan_error.is_none() && panel.pairing.is_none());
            let link =
                PairingLink::new(&format!("iroh://58{}", "66".repeat(31)), "a".repeat(32)).unwrap();
            app.scan_pairing_code(async move { Ok(Some(link)) }, cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("cloud-request-pairing").is_some());
        assert!(cx.debug_bounds("cloud-scan").is_none());
        app.read_with(cx, |app, _| {
            let panel = app.cloud.as_ref().unwrap();
            assert!(panel.pairing.is_some() && !panel.pairing_busy());
            assert!(panel.monitor.is_none() && panel.loaded_from.is_none() && panel.job.is_none());
        });
    }
}
