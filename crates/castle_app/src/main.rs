#[cfg(target_os = "ios")]
mod ios;
mod library_state;
mod route;
mod theme;
mod ui;

use std::path::{Path, PathBuf};

use castle_app::{RunningLibrary, SessionLauncher};
use castle_runtime::RecentLibrary;
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, SharedString, TitlebarOptions,
    WindowBounds, WindowOptions, px, size,
};
use ui::{
    CastleApp,
    open_request::{OpenRequest, view_in_root},
};

enum WindowRequest {
    Reopen,
    Open(OpenRequest),
}

fn main() {
    #[cfg(target_os = "ios")]
    let startup = ios::startup();
    #[cfg(not(target_os = "ios"))]
    let startup = match castle_app::parse_startup_options(std::env::args().skip(1)) {
        Ok(None) => {
            println!(
                "Usage: castle-app [--library <PROJECT.castle>] [--cache <DIRECTORY>]\n\n  --library  Open a Castle project\n  --cache    Override the local data directory\n  -h, --help Show this help and exit"
            );
            return;
        }
        Ok(Some(options)) => desktop_startup(options),
        Err(error) => {
            eprintln!("castle-app: {error}\nRun castle-app --help for usage.");
            std::process::exit(2);
        }
    };

    #[cfg(target_os = "ios")]
    let platform = gpui_ios::current_platform(false);
    #[cfg(not(target_os = "ios"))]
    let (platform, scale) = ui::zoom::desktop_platform(
        gpui_kit::platform::current_platform(false),
        startup.0.cache_root(),
    );
    let canvas_fonts = platform.text_system();
    let application = gpui::Application::with_platform(platform).with_assets(ui::icons::IconAssets);
    let (requests, pending_requests) = async_channel::bounded(32);
    let open_requests = requests.clone();
    application.on_open_urls(move |urls| {
        if let Some(request) = urls.iter().find_map(|url| OpenRequest::from_url(url)) {
            let _ = open_requests.try_send(WindowRequest::Open(request));
        }
    });
    application.on_reopen(move |_| {
        let _ = requests.try_send(WindowRequest::Reopen);
    });
    application.run(move |cx: &mut App| {
        #[cfg(not(target_os = "ios"))]
        cx.set_global(scale);
        #[cfg(target_os = "macos")]
        set_app_icon();
        #[cfg(target_os = "ios")]
        gpui_ios::ios::set_status_bar_style(gpui_ios::StatusBarContentStyle::Light);
        cx.set_global(ui::CanvasTextRaster::new(canvas_fonts));
        ui::install_task_notifications();
        theme::init_kit(cx);
        ui::bind_keys(cx);
        ui::app_menu::install(cx);
        start_windows(startup, pending_requests, cx);
    });
}

type Startup = (
    SessionLauncher,
    Option<PathBuf>,
    anyhow::Result<Vec<RecentLibrary>>,
    Result<Option<RunningLibrary>, SharedString>,
);

fn start_windows(startup: Startup, requests: async_channel::Receiver<WindowRequest>, cx: &mut App) {
    let (launcher, configured_library, recent_libraries, runtime) = startup;
    #[cfg(not(target_os = "ios"))]
    {
        let host = launcher.host.clone();
        let closing = host.clone();
        cx.on_app_quit(move |cx| {
            let host = closing.clone();
            cx.background_executor().spawn(async move {
                if let Err(e) = host.shutdown() {
                    eprintln!("Could not stop Castle Server: {e:#}");
                }
            })
        })
        .detach();
        let resume = cx.background_executor().spawn(async move { host.resume() });
        cx.spawn(async move |cx| {
            resume.await;
            cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }
    // Serialize window creation with Finder and Dock events that can arrive during launch.
    cx.spawn(async move |cx| {
        if let Err(error) =
            open_desktop_window(launcher.clone(), recent_libraries, runtime, cx).await
        {
            eprintln!("Failed to open Castle's window: {error:#}");
            cx.update(|cx| cx.quit());
            return;
        }
        cx.update(|cx| cx.activate(true));
        while let Ok(request) = requests.recv().await {
            let window =
                match ensure_desktop_window(&launcher, configured_library.as_deref(), cx).await {
                    Ok(window) => window,
                    Err(error) => {
                        eprintln!("Failed to reopen Castle's window: {error:#}");
                        continue;
                    }
                };
            let _ = window.update(cx, |root, window, cx| {
                if let WindowRequest::Open(request) = request
                    && let Some(view) = view_in_root(root, cx)
                {
                    view.update(cx, |view, cx| view.request_open(request, cx));
                }
                window.activate_window();
            });
        }
    })
    .detach();
}

#[cfg(not(target_os = "ios"))]
fn desktop_startup(startup: castle_app::StartupOptions) -> Startup {
    use std::env;

    let repository_root = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cache_root = startup.cache.or_else(|| {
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
    launcher.host.reserve_local_route();
    let recent_libraries = launcher.recent_libraries();
    let configured_library = env::var_os("CASTLE_LIBRARY_ROOT")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    let runtime = launcher
        .launch_at_startup(
            startup.library.as_deref(),
            configured_library.as_deref(),
            recent_libraries.as_deref().unwrap_or_default(),
        )
        .map_err(|error| SharedString::from(format!("{error:#}")));
    (launcher, configured_library, recent_libraries, runtime)
}

async fn ensure_desktop_window(
    launcher: &SessionLauncher,
    configured_library: Option<&Path>,
    cx: &mut AsyncApp,
) -> anyhow::Result<AnyWindowHandle> {
    if let Some(window) = cx.update(|cx| cx.windows().into_iter().next()) {
        return Ok(window);
    }
    let recent = launcher.recent_libraries();
    let runtime = launcher
        .launch_at_startup(
            None,
            configured_library,
            recent.as_deref().unwrap_or_default(),
        )
        .map_err(|error| SharedString::from(format!("{error:#}")));
    open_desktop_window(launcher.clone(), recent, runtime, cx).await
}

async fn open_desktop_window(
    launcher: SessionLauncher,
    recent_libraries: anyhow::Result<Vec<RecentLibrary>>,
    runtime: Result<Option<RunningLibrary>, SharedString>,
    cx: &mut AsyncApp,
) -> anyhow::Result<AnyWindowHandle> {
    let (window, view) = cx
        .update(|cx| {
            let bounds = Bounds::centered(None, size(px(1240.0), px(800.0)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Castle".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(ui::zoom::traffic_lights(cx)),
                    }),
                    // The top bar is the title bar and moves the window itself.
                    app_owns_titlebar_drag: true,
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(640.), px(480.))),
                    ..Default::default()
                },
                cx,
                move |_, cx| cx.new(|cx| CastleApp::new(launcher, recent_libraries, runtime, cx)),
            )
        })
        .await?;
    window.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.focus_shell(window, cx);
            #[cfg(target_os = "macos")]
            view.install_controller(window, cx);
        });
        let view = view.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let Some(active_view) = view.upgrade() else {
                return true;
            };
            active_view.update(cx, |view, cx| view.prepare_window_close(false, window, cx))
        });
    })?;
    Ok(window)
}

#[cfg(target_os = "macos")]
fn set_app_icon() {
    unsafe extern "C" {
        fn castle_set_app_icon(bytes: *const u8, length: usize);
    }

    let icon = &ui::icons::APP_ICON.bytes;
    // GPUI calls its launch callback on the main thread. The bridge copies the bytes.
    unsafe { castle_set_app_icon(icon.as_ptr(), icon.len()) };
}
