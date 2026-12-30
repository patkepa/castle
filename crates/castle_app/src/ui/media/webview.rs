//! Native child views for Canvas and local chat previews. Each caller supplies
//! its own navigation policy and the content it can access.

pub(in crate::ui) fn builder<'a>() -> anyhow::Result<wry::WebViewBuilder<'a>> {
    #[cfg(target_os = "linux")]
    {
        // Wry embeds child windows using Xlib, including under XWayland.
        if !gtk::is_initialized() {
            unsafe extern "C" {
                fn gdk_set_allowed_backends(backends: *const std::ffi::c_char);
            }
            unsafe {
                gdk_set_allowed_backends(c"x11".as_ptr());
            }
        }
        gtk::init()?;
    }
    Ok(wry::WebViewBuilder::new()
        .with_visible(false)
        .with_focused(false)
        .with_incognito(true)
        .with_autoplay(false)
        .with_permission_handler(|_| wry::PermissionResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny))
}

#[cfg(target_os = "linux")]
pub(in crate::ui) async fn pump(executor: &gpui::BackgroundExecutor) {
    executor.timer(std::time::Duration::from_millis(16)).await;
    for _ in 0..16 {
        if !gtk::events_pending() {
            break;
        }
        gtk::main_iteration_do(false);
    }
}
