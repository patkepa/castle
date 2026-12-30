//! GPUI 0.3 lays out Castle in a mixture of px and rem. At the platform
//! boundary we can zoom both, including custom painting and Kit popovers.
//! The OS still owns the screen coordinates, window frame and drawable.
//! Only the content viewport and incoming positions get smaller as the
//! number of device pixels per layout pixel grows.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use futures_channel::oneshot;
use gpui::*;
use raw_window_handle::{self as rwh, HasDisplayHandle, HasWindowHandle};
use smallvec::SmallVec;

use super::UiScale;

pub(crate) fn desktop_platform(
    inner: Rc<dyn Platform>,
    root: &Path,
) -> (Rc<dyn Platform>, UiScale) {
    let scale = UiScale::load(root);
    (
        Rc::new(Scaled {
            inner,
            scale: scale.clone(),
        }),
        scale,
    )
}

struct Scaled<T> {
    inner: T,
    scale: UiScale,
}

type DesktopWindow = Scaled<Box<dyn PlatformWindow>>;

impl HasWindowHandle for DesktopWindow {
    fn window_handle(&self) -> Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        self.inner.window_handle()
    }
}

impl HasDisplayHandle for DesktopWindow {
    fn display_handle(&self) -> Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        self.inner.display_handle()
    }
}

// Forward the platform services that don't use content coordinates, including
// optional overrides such as accessibility, native menus and titlebar actions.
macro_rules! forward {
    ($($(#[$attr:meta])* $name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)*) => {
        $(
            $(#[$attr])*
            fn $name(&self, $($arg: $ty),*) $(-> $ret)? {
                self.inner.$name($($arg),*)
            }
        )*
    };
    (mut; $($name:ident($($arg:ident: $ty:ty),*) $(-> $ret:ty)?;)*) => {
        $(
            fn $name(&mut self, $($arg: $ty),*) $(-> $ret)? {
                self.inner.$name($($arg),*)
            }
        )*
    };
}

impl Platform for Scaled<Rc<dyn Platform>> {
    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> Result<Box<dyn PlatformWindow>> {
        Ok(Box::new(Scaled {
            inner: self.inner.open_window(handle, options)?,
            scale: self.scale.clone(),
        }))
    }

    forward! {
        platform_info() -> PlatformInfo;
        background_executor() -> BackgroundExecutor;
        foreground_executor() -> ForegroundExecutor;
        text_system() -> Arc<dyn PlatformTextSystem>;
        run(on_finish_launching: Box<dyn 'static + FnOnce()>);
        quit();
        set_initial_windowing(request: WindowingRequest);
        request_windowing(request: WindowingRequest) -> Task<anyhow::Result<()>>;
        restart(binary_path: Option<PathBuf>, arguments: Vec<OsString>);
        activate(ignoring_other_apps: bool);
        set_activation_policy(policy: ActivationPolicy);
        hide();
        hide_other_apps();
        unhide_other_apps();
        displays() -> Vec<Rc<dyn PlatformDisplay>>;
        primary_display() -> Option<Rc<dyn PlatformDisplay>>;
        on_displays_changed(callback: Box<dyn FnMut()>);
        active_window() -> Option<AnyWindowHandle>;
        window_stack() -> Option<Vec<AnyWindowHandle>>;
        is_screen_capture_supported() -> bool;
        screen_capture_sources() -> oneshot::Receiver<anyhow::Result<Vec<Rc<dyn ScreenCaptureSource>>>>;
        window_appearance() -> WindowAppearance;
        set_window_appearance(appearance: Option<WindowAppearance>);
        button_layout() -> Option<WindowButtonLayout>;
        text_scale_factor() -> f32;
        on_text_scale_factor_change(callback: Box<dyn FnMut()>);
        open_url(url: &str);
        on_open_urls(callback: Box<dyn FnMut(Vec<String>)>);
        register_url_scheme(url: &str) -> Task<Result<()>>;
        prompt_for_paths(options: PathPromptOptions) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>>;
        prompt_for_new_path(directory: &Path, suggested_name: Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>>;
        can_select_mixed_files_and_dirs() -> bool;
        reveal_path(path: &Path);
        open_with_system(path: &Path);
        on_quit(callback: Box<dyn FnMut() -> bool>);
        on_reopen(callback: Box<dyn FnMut()>);
        on_system_sleep(callback: Box<dyn FnMut()>);
        on_system_wake(callback: Box<dyn FnMut()>);
        set_menus(menus: Vec<Menu>, keymap: &Keymap);
        get_menus() -> Option<Vec<OwnedMenu>>;
        set_dock_menu(menu: Vec<MenuItem>, keymap: &Keymap);
        perform_dock_menu_action(action: usize);
        add_recent_document(path: &Path);
        update_jump_list(menus: Vec<MenuItem>, entries: Vec<SmallVec<[PathBuf; 2]>>) -> Task<Vec<SmallVec<[PathBuf; 2]>>>;
        on_app_menu_action(callback: Box<dyn FnMut(&dyn Action)>);
        on_will_open_app_menu(callback: Box<dyn FnMut()>);
        on_validate_app_menu_command(callback: Box<dyn FnMut(&dyn Action) -> bool>);
        debug_state() -> serde_json::Value;
        thermal_state() -> ThermalState;
        on_thermal_state_change(callback: Box<dyn FnMut()>);
        prevent_idle_sleep(reason: &str) -> Task<Result<ActivityGuard>>;
        power_mode() -> PowerMode;
        on_power_mode_change(callback: Box<dyn FnMut()>);
        set_app_identity(identifier: &str, name: &str);
        show_system_notification(notification: SystemNotification);
        dismiss_system_notification(tag: &str) -> Task<()>;
        on_system_notification_response(callback: Box<dyn FnMut(SystemNotificationResponse)>);
        compositor_name() -> &'static str;
        graphical_environment() -> Option<GraphicalEnvironment>;
        app_path() -> Result<PathBuf>;
        path_for_auxiliary_executable(name: &str) -> Result<PathBuf>;
        set_cursor_style(style: CursorStyle);
        hide_cursor_until_mouse_moves();
        is_cursor_visible() -> bool;
        should_auto_hide_scrollbars() -> bool;
        read_from_clipboard() -> Option<ClipboardItem>;
        write_to_clipboard(item: ClipboardItem);
        read_from_clipboard_async() -> Task<Result<Option<ClipboardItem>, ClipboardReadError>>;
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        read_from_primary() -> Option<ClipboardItem>;
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        write_to_primary(item: ClipboardItem);
        #[cfg(target_os = "macos")]
        read_from_find_pasteboard() -> Option<ClipboardItem>;
        #[cfg(target_os = "macos")]
        write_to_find_pasteboard(item: ClipboardItem);
        write_credentials(url: &str, username: &str, password: &[u8]) -> Task<Result<()>>;
        #[cfg(target_os = "macos")]
        write_credentials_if_not_exists(url: &str, username: &str, password: &[u8]) -> Task<Result<bool>>;
        read_credentials(url: &str) -> Task<Result<Option<(String, Vec<u8>)>>>;
        delete_credentials(url: &str) -> Task<Result<()>>;
        keyboard_layout() -> Box<dyn PlatformKeyboardLayout>;
        keyboard_mapper() -> Rc<dyn PlatformKeyboardMapper>;
        on_keyboard_layout_change(callback: Box<dyn FnMut()>);
    }
}

impl PlatformWindow for DesktopWindow {
    fn content_size(&self) -> Size<Pixels> {
        self.inner.content_size().map(|px| px / self.scale.factor())
    }

    fn visual_viewport_bounds(&self) -> Bounds<Pixels> {
        self.inner
            .visual_viewport_bounds()
            .map(|px| px / self.scale.factor())
    }

    fn scale_factor(&self) -> f32 {
        self.inner.scale_factor() * self.scale.factor()
    }

    fn resize(&mut self, size: Size<Pixels>) {
        self.inner.resize(size.map(|px| px * self.scale.factor()));
    }

    fn on_resize(&self, mut callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        let scale = self.scale.clone();
        self.inner.on_resize(Box::new(move |size, density| {
            let zoom = scale.factor();
            callback(size.map(|px| px / zoom), density * zoom);
        }));
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.inner.mouse_position() / self.scale.factor()
    }

    fn on_input(&self, mut callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        let scale = self.scale.clone();
        self.inner.on_input(Box::new(move |mut event| {
            let zoom = scale.factor();
            if zoom != 1. {
                to_layout(&mut event, zoom);
            }
            callback(event)
        }));
    }

    fn show_window_menu(&self, position: Point<Pixels>) {
        self.inner
            .show_window_menu(position.map(|px| px * self.scale.factor()));
    }

    fn on_hit_test_native_view(
        &self,
        mut callback: Box<dyn FnMut(Point<Pixels>) -> Option<NativeViewId>>,
    ) {
        let scale = self.scale.clone();
        self.inner
            .on_hit_test_native_view(Box::new(move |at| callback(at / scale.factor())));
    }

    unsafe fn attach_native_view(
        &self,
        id: NativeViewId,
        view: std::ptr::NonNull<std::ffi::c_void>,
    ) -> Option<Box<dyn std::any::Any>> {
        // The view and its lifetime are unchanged.
        unsafe { self.inner.attach_native_view(id, view) }
    }

    forward! { mut;
        set_input_handler(input_handler: PlatformInputHandler);
        take_input_handler() -> Option<PlatformInputHandler>;
        set_text_input_configuration(configuration: TextInputConfiguration);
        set_title(title: &str);
        set_edited(edited: bool);
        set_app_id(app_id: &str);
        map_window() -> anyhow::Result<()>;
    }

    forward! {
        bounds() -> Bounds<Pixels>;
        is_maximized() -> bool;
        window_bounds() -> WindowBounds;
        on_visual_viewport_changed(callback: Box<dyn FnMut()>);
        prepare_frame() -> bool;
        appearance() -> WindowAppearance;
        display() -> Option<Rc<dyn PlatformDisplay>>;
        modifiers() -> Modifiers;
        capslock() -> Capslock;
        prompt(level: PromptLevel, msg: &str, detail: Option<&str>, answers: &[PromptButton]) -> Option<oneshot::Receiver<usize>>;
        activate();
        request_attention();
        is_active() -> bool;
        visibility() -> WindowVisibility;
        is_hovered() -> bool;
        background_appearance() -> WindowBackgroundAppearance;
        set_background_appearance(background_appearance: WindowBackgroundAppearance);
        minimize();
        zoom();
        toggle_fullscreen();
        is_fullscreen() -> bool;
        debug_state() -> serde_json::Value;
        frame_waker() -> Option<Rc<dyn Fn()>>;
        on_request_frame(callback: Box<dyn FnMut(RequestFrameOptions)>);
        on_active_status_change(callback: Box<dyn FnMut(bool)>);
        on_visibility_change(callback: Box<dyn FnMut(WindowVisibility)>);
        on_hover_status_change(callback: Box<dyn FnMut(bool)>);
        on_moved(callback: Box<dyn FnMut()>);
        on_display_changed(callback: Box<dyn FnMut()>);
        on_should_close(callback: Box<dyn FnMut() -> bool>);
        on_hit_test_window_control(callback: Box<dyn FnMut() -> Option<WindowControlArea>>);
        on_close(callback: Box<dyn FnOnce()>);
        set_focused_native_view(id: Option<NativeViewId>);
        on_native_view_focused(callback: Box<dyn FnMut(NativeViewId)>);
        on_key_down_before_native_view(callback: Box<dyn FnMut(KeyDownEvent) -> bool>);
        on_appearance_changed(callback: Box<dyn FnMut()>);
        on_button_layout_changed(callback: Box<dyn FnMut()>);
        draw(scene: &Scene);
        #[cfg(test)]
        render_to_image(scene: &Scene) -> Result<image::RgbaImage>;
        schedule_frame();
        sprite_atlas() -> Arc<dyn PlatformAtlas>;
        is_subpixel_rendering_supported() -> bool;
        get_title() -> String;
        tabbed_windows() -> Option<Vec<SystemWindowTab>>;
        tab_bar_visible() -> bool;
        set_document_path(path: Option<&std::path::Path>);
        can_preview_files() -> bool;
        preview_file(path: &Path, dismiss_keystrokes: Vec<KeybindingKeystroke>);
        toggle_simple_fullscreen();
        is_simple_fullscreen() -> bool;
        #[cfg(target_os = "macos")]
        set_traffic_light_position(position: Point<Pixels>);
        #[cfg(target_os = "macos")]
        set_native_titlebar_visibility(visible: bool);
        show_character_palette();
        titlebar_double_click(is_resizable: bool, is_minimizable: bool);
        on_move_tab_to_new_window(callback: Box<dyn FnMut()>);
        on_merge_all_windows(callback: Box<dyn FnMut()>);
        on_select_previous_tab(callback: Box<dyn FnMut()>);
        on_select_next_tab(callback: Box<dyn FnMut()>);
        on_toggle_tab_bar(callback: Box<dyn FnMut()>);
        merge_all_windows();
        move_tab_to_new_window();
        toggle_window_tab_overview();
        set_tabbing_identifier(identifier: Option<String>);
        native_window_state() -> Option<Vec<u8>>;
        restore_native_window_state(state: &[u8]);
        #[cfg(target_os = "windows")]
        get_raw_handle() -> windows::Win32::Foundation::HWND;
        inner_window_bounds() -> WindowBounds;
        request_decorations(decorations: WindowDecorations);
        start_window_move();
        can_start_external_drag() -> bool;
        start_external_drag(payload: &ExternalDragPayload) -> bool;
        start_window_resize(edge: ResizeEdge);
        set_exclusive_zone(zone: Pixels);
        set_input_region(region: Option<&[Bounds<Pixels>]>);
        window_decorations() -> Decorations;
        window_controls() -> WindowControls;
        set_client_inset(inset: Pixels);
        set_client_corner_radii(radii: Corners<Pixels>);
        gpu_specs() -> Option<GpuSpecs>;
        update_ime_position(bounds: Bounds<Pixels>);
        play_system_bell();
        a11y_init(callbacks: A11yCallbacks);
        a11y_tree_update(tree_update: accesskit::TreeUpdate);
        a11y_update_window_bounds();
    }
}

fn to_layout(event: &mut PlatformInput, zoom: f32) {
    use PlatformInput::*;
    let position = match event {
        MouseDown(e) => &mut e.position,
        MouseUp(e) => &mut e.position,
        MouseMove(e) => &mut e.position,
        MousePressure(e) => &mut e.position,
        MouseExited(e) => &mut e.position,
        Pinch(e) => &mut e.position,
        Scroll(e) => {
            if let ScrollDelta::Pixels(delta) = &mut e.delta {
                *delta = *delta / zoom;
            }
            &mut e.position
        }
        Touch(e) => {
            e.predicted_position = e.predicted_position.map(|pos| pos / zoom);
            &mut e.position
        }
        LongPress(e) => {
            e.start_position = e.start_position / zoom;
            &mut e.position
        }
        TouchDrag(e) => {
            e.start_position = e.start_position / zoom;
            &mut e.position
        }
        BackGesture(e) => &mut e.start_position,
        FileDrop(
            FileDropEvent::Entered { position, .. }
            | FileDropEvent::Pending { position }
            | FileDropEvent::Submit { position },
        ) => position,
        FileDrop(FileDropEvent::Exited | FileDropEvent::Ended)
        | KeyDown(_)
        | KeyUp(_)
        | ModifiersChanged(_) => return,
    };
    *position = *position / zoom;
}

#[cfg(test)]
mod tests {
    use super::to_layout;
    use gpui::{FileDropEvent, PlatformInput, ScrollDelta, ScrollEvent, point, px};

    #[test]
    fn pointer_and_pixel_scroll_stay_under_the_cursor_at_any_zoom() {
        let at = point(px(360.), px(180.));
        for zoom in [0.8, 1., 1.5] {
            let mut event = PlatformInput::Scroll(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(24.))),
                ..Default::default()
            });
            to_layout(&mut event, zoom);
            let PlatformInput::Scroll(scroll) = event else {
                unreachable!()
            };
            assert_eq!(scroll.position, at / zoom);
            let ScrollDelta::Pixels(delta) = scroll.delta else {
                unreachable!()
            };
            assert_eq!(delta, point(px(0.), px(24.) / zoom));

            let mut drop = PlatformInput::FileDrop(FileDropEvent::Submit { position: at });
            to_layout(&mut drop, zoom);
            let PlatformInput::FileDrop(FileDropEvent::Submit { position }) = drop else {
                unreachable!()
            };
            assert_eq!(position, scroll.position);
        }
    }
}
