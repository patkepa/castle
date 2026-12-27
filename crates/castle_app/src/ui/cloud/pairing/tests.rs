use super::*;
use crate::ui::{form_factor::FormFactor, open_request::OpenRequest};
use gpui_kit::test::TestWindowExt;

const SERVER: &str = "iroh://5866666666666666666666666666666666666666666666666666666666666666";

fn link() -> PairingLink {
    PairingLink::new(SERVER, "0123456789abcdef0123456789abcdef".into()).unwrap()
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
            app.update(cx, |app, cx| {
                let panel = app.cloud.as_ref().unwrap();
                assert!(panel.job.is_none() && !panel.busy);
                assert!(panel.pairing.as_ref().unwrap().peer.is_none());
                assert_eq!(panel.endpoint.read(cx).text(), SERVER);
                assert!(panel.ticket.read(cx).text().is_empty());
                assert!(app.library_chooser_visible);
            });
            window.click("cloud-cancel-pairing", cx);
        });
        cx.run_until_parked();
        app.update(cx, |app, _| assert!(app.cloud.is_none()));
    }
}
