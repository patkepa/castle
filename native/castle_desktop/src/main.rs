mod library_state;
mod route;
mod theme;
mod ui;

use std::{env, path::PathBuf};

use castle_desktop::{SessionLauncher, parse_startup_options};
use gpui::{
    App, AppContext, Application, Bounds, PromptLevel, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use ui::CastleApp;

fn main() {
    let repository_root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let startup = parse_startup_options(env::args().skip(1));
    let cache_root = startup
        .as_ref()
        .ok()
        .and_then(|startup| startup.cache.clone())
        .or_else(|| {
            env::var_os("CASTLE_DESKTOP_DATA_ROOT")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        });
    let launcher = SessionLauncher::for_process(
        &repository_root,
        env::current_exe().ok().as_deref(),
        env::home_dir().as_deref(),
        cache_root,
    );
    let recent_libraries = launcher.recent_libraries();
    let configured_library = env::var_os("CASTLE_LIBRARY_ROOT")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let runtime = startup
        .and_then(|startup| {
            launcher.launch_at_startup(
                startup.library.as_deref(),
                configured_library.as_deref(),
                recent_libraries.as_deref().unwrap_or_default(),
            )
        })
        .map_err(|error| SharedString::from(format!("{error:#}")));

    let application = Application::new().with_assets(ui::icons::IconAssets);
    application.run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        set_app_icon();
        ui::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1240.0), px(800.0)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("The Castle".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                |_, cx| cx.new(|cx| CastleApp::new(launcher, recent_libraries, runtime, cx)),
            )
            .expect("failed to open Castle's GPUI window");
        let view = window
            .update(cx, |_, _, cx| cx.entity())
            .expect("failed to access Castle's root view");
        window
            .update(cx, |view, window, _| view.focus_shell(window))
            .expect("failed to focus Castle's shell");
        window
            .update(cx, |_, window, cx| {
                let view = view.downgrade();
                window.on_window_should_close(cx, move |window, cx| {
                    let Some(active_view) = view.upgrade() else {
                        return true;
                    };
                    if active_view.read(cx).may_close(cx) {
                        active_view.update(cx, |view, cx| view.stop_playback(cx));
                        return true;
                    }
                    let answer = window.prompt(
                        PromptLevel::Warning,
                        "Discard unsaved changes?",
                        Some("Your changes have not been saved."),
                        &["Discard Changes", "Cancel"],
                        cx,
                    );
                    let view = view.clone();
                    window
                        .spawn(cx, async move |cx| {
                            if answer.await.ok() == Some(0) {
                                let _ = view.update(cx, |view, cx| {
                                    view.allow_close();
                                    view.stop_playback(cx);
                                });
                                let _ = cx.update(|window, _| window.remove_window());
                            }
                        })
                        .detach();
                    false
                });
            })
            .expect("failed to install Castle's close guard");
        cx.activate(true);
    });
}

#[cfg(target_os = "macos")]
fn set_app_icon() {
    unsafe extern "C" {
        fn castle_set_app_icon(bytes: *const u8, length: usize);
    }

    let icon = include_bytes!("../../../resources/app-icons/castle.png");
    // GPUI calls its launch callback on the main thread. The bridge copies the bytes.
    unsafe { castle_set_app_icon(icon.as_ptr(), icon.len()) };
}
