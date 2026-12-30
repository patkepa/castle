use super::{
    CastleApp, OpenCanvas,
    geometry::Rect,
    web_preview::{HEADER_HEIGHT, PreviewKey, page_size},
};
use crate::theme::*;
use castle_runtime::CanvasNodeKind;
use gpui::{
    Bounds, Context, Div, MouseButton, Pixels, SharedString, Window, canvas, div, prelude::*, px,
    rgb,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use wry::{WebView, WebViewBuilder};

const LIMIT: usize = 4;

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    full: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    viewport: gpui::Size<Pixels>,
}

pub(super) struct Browser {
    pub(super) source: String,
    location: Rc<RefCell<String>>,
    viewport: Rc<Cell<Option<[f64; 4]>>>,
    #[cfg(target_os = "macos")]
    ink: RefCell<super::drawing::PageInk>,
    #[cfg(target_os = "macos")]
    pub(super) committed: Rc<Cell<bool>>,
    #[cfg(target_os = "macos")]
    drawing_preview: RefCell<Option<mac::DrawingPreview>>,
    pub(super) view: WebView,
    frame: Cell<Option<Placement>>,
    blocked: Cell<bool>,
    clip: Cell<Bounds<Pixels>>,
    _events: gpui::Task<()>,
}

fn viewport_message(body: &str) -> Option<[f64; 4]> {
    if body.len() > 160 {
        return None;
    }
    let [x, y, w, h]: [f64; 4] = serde_json::from_str(body).ok()?;
    (x.abs() <= 1e9 && y.abs() <= 1e9 && (1.0..=65536.).contains(&w) && (1.0..=65536.).contains(&h))
        .then_some([x, y, w, h])
}

fn allowed(address: &str) -> bool {
    url::Url::parse(address)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

impl CastleApp {
    pub(super) fn toggle_browser(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if let Some(page) = active.browsers.remove(id) {
            let _ = page.view.focus_parent();
            active.focus.focus(window, cx);
        } else {
            let Some(key) = active
                .document
                .data
                .nodes
                .iter()
                .find(|n| n.id == id && n.kind == CanvasNodeKind::Link)
                .and_then(PreviewKey::for_card)
            else {
                return;
            };
            if active.browsers.len() >= LIMIT {
                self.canvas.error = Some("Close a browser before opening a fifth page.".into());
                cx.notify();
                return;
            }
            #[cfg(target_os = "macos")]
            let warm = active.web_previews.take_browser(&key);
            #[cfg(not(target_os = "macos"))]
            let warm: Option<Rc<Browser>> = None;
            match warm.map_or_else(|| Browser::open(&key, window, cx).map(Rc::new), Ok) {
                Ok(page) => {
                    active.browsers.insert(id.to_owned(), page);
                    active.details_open = false;
                }
                Err(error) => {
                    self.canvas.error = Some(format!("Could not open browser: {error}"));
                    cx.notify();
                    return;
                }
            }
        }
        self.canvas.error = None;
        self.refresh_canvas_web_previews(cx);
        cx.notify();
    }

    // Child windows composite above GPUI. Yield to dialogs, gestures and cards
    // drawn later in the board's paint order, keeping the page alive.
    pub(super) fn prepare_browsers(
        &self,
        active: &OpenCanvas,
        nodes: &[usize],
        insets: &gpui::Edges<Pixels>,
    ) {
        if active.browsers.is_empty() {
            return;
        }
        let blocked = self.search_palette.is_some()
            || self.view_settings.open
            || self.editor.is_some()
            || self.library_chooser_visible
            || self.library_context.is_some()
            || self.canvas.creating.is_some()
            || active.document_menu
            || active.find.is_some()
            || active.card_dialog.is_some()
            || active.form.is_some()
            || active.picker.is_some()
            || active.tool.is_some()
            || active.drawing.tool.is_some()
            || active.space_pan
            || active.connection.picking()
            || active.connection.drop_menu().is_some();
        let data = &active.document.data.nodes;
        let clip = page_area(
            active.scroll.bounds(),
            active.details_open,
            !active.selected.is_empty() || active.selected_edge.is_some(),
            insets,
        );
        for (id, page) in &active.browsers {
            page.clip.set(clip);
            let visible = !blocked
                && nodes
                    .iter()
                    .position(|&i| data[i].id == *id)
                    .is_some_and(|index| {
                        let r = active.rect_for(&data[nodes[index]]);
                        active.visible_rect(r)
                            && !active.drawing.covers(r)
                            && !nodes[index + 1..].iter().any(|&i| {
                                let other = active.rect_for(&data[i]);
                                data[i].kind != CanvasNodeKind::Group
                                    && r.x < other.x + other.width
                                    && other.x < r.x + r.width
                                    && r.y < other.y + other.height
                                    && other.y < r.y + r.height
                            })
                    });
            page.blocked.set(!visible);
            if !visible {
                page.hide();
            }
        }
    }
}

// Native child windows composite above GPUI, even during a toolbar move.
fn page_area(
    mut area: Bounds<Pixels>,
    details: bool,
    selected: bool,
    insets: &gpui::Edges<Pixels>,
) -> Bounds<Pixels> {
    let right = insets.right.max(px(if details {
        super::view::INSPECTOR_WIDTH + 3.
    } else {
        0.
    }));
    let top = insets.top.max(px(if selected { 48. } else { 0. }));
    area.origin.x += insets.left;
    area.origin.y += top;
    area.size.width -= insets.left + right;
    area.size.height -= top + insets.bottom;
    area
}

impl Browser {
    pub(super) fn open(
        key: &PreviewKey,
        window: &Window,
        cx: &mut Context<CastleApp>,
    ) -> anyhow::Result<Self> {
        let url = &key.url;
        #[cfg(target_os = "linux")]
        {
            // Wry embeds child windows using Xlib. Avoid a Wayland GDK display
            // when Castle is running under XWayland.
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
        let location = Rc::new(RefCell::new(url.to_string()));
        let current = location.clone();
        let (tx, rx) = async_channel::bounded(1);
        let viewport = Rc::new(Cell::new(None));
        let geometry = viewport.clone();
        let scroll = tx.clone();
        let loading = viewport.clone();
        #[cfg(target_os = "macos")]
        let committed = Rc::new(Cell::new(false));
        #[cfg(target_os = "macos")]
        let loaded = committed.clone();
        let view = WebViewBuilder::new()
            .with_bounds(wry::Rect {
                position: wry::dpi::LogicalPosition::new(0, 0).into(),
                size: wry::dpi::LogicalSize::new(key.width, key.height).into(),
            })
            .with_visible(false)
            .with_focused(false)
            .with_incognito(true)
            .with_autoplay(false)
            .with_url(url.as_str())
            .with_navigation_handler(|s| allowed(&s) || s == "about:blank")
            .with_permission_handler(|_| wry::PermissionResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_initialization_script(include_str!("browser/viewport.js"))
            .with_ipc_handler(move |request| {
                if let Some(frame) = viewport_message(request.body()) {
                    geometry.set(Some(frame));
                    let _ = scroll.try_send(());
                }
            })
            .with_on_page_load_handler(move |phase, address| {
                if matches!(phase, wry::PageLoadEvent::Started) {
                    loading.set(None);
                }
                #[cfg(target_os = "macos")]
                loaded.set(true);
                *current.borrow_mut() = address;
                let _ = tx.try_send(());
            })
            .build_as_child(window)?;
        let events = cx.spawn(async move |this, cx| {
            loop {
                #[cfg(target_os = "linux")]
                {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    for _ in 0..16 {
                        if !gtk::events_pending() {
                            break;
                        }
                        gtk::main_iteration_do(false);
                    }
                    if rx.try_recv().is_err() {
                        continue;
                    }
                }
                #[cfg(not(target_os = "linux"))]
                if rx.recv().await.is_err() {
                    break;
                }
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            source: url.clone(),
            #[cfg(target_os = "macos")]
            committed,
            #[cfg(target_os = "macos")]
            drawing_preview: RefCell::default(),
            location,
            viewport,
            #[cfg(target_os = "macos")]
            ink: RefCell::default(),
            view,
            frame: Cell::new(None),
            blocked: Cell::new(false),
            clip: Cell::default(),
            _events: events,
        })
    }

    pub(super) fn drawing_page(&self, size: gpui::Size<Pixels>) -> super::drawing::Page {
        let [x, y, w, h] = self.viewport.get().unwrap_or([
            0.,
            0.,
            f32::from(size.width) as f64,
            f32::from(size.height) as f64,
        ]);
        let address = self
            .view
            .url()
            .ok()
            .filter(|url| allowed(url))
            .unwrap_or_else(|| self.location());
        super::drawing::Page::new(&address, (x, y), (w, h))
    }

    pub(super) fn location(&self) -> String {
        self.location.borrow().clone()
    }

    fn hide(&self) {
        if self.frame.take().is_some() {
            #[cfg(target_os = "macos")]
            mac::release_focus(&self.view);
            let _ = self.view.set_visible(false);
        }
    }

    fn place(&self, full: Bounds<Pixels>, mask: Bounds<Pixels>, viewport: gpui::Size<Pixels>) {
        let visible = full.intersect(&mask);
        if self.blocked.get()
            || visible.is_empty()
            || full.size.width <= px(0.)
            || full.size.height <= px(0.)
        {
            self.hide();
            return;
        }
        let next = Placement {
            full,
            visible,
            viewport,
        };
        let last = self.frame.get();
        if last == Some(next) {
            return;
        }
        #[cfg(target_os = "macos")]
        mac::place(&self.view, next);
        #[cfg(not(target_os = "macos"))]
        if self
            .view
            .set_bounds(wry::Rect {
                position: wry::dpi::LogicalPosition::new(
                    f32::from(visible.origin.x),
                    f32::from(visible.origin.y),
                )
                .into(),
                size: wry::dpi::LogicalSize::new(
                    f32::from(visible.size.width),
                    f32::from(visible.size.height),
                )
                .into(),
            })
            .is_err()
        {
            self.hide();
            return;
        }
        if last.is_none() {
            let _ = self.view.set_visible(true);
        }
        self.frame.set(Some(next));
    }

    pub(super) fn render(
        self: &Rc<Self>,
        id: &str,
        active: &OpenCanvas,
        rect: Rect,
        mut bar: Div,
        cx: &mut Context<CastleApp>,
    ) -> Div {
        let zoom = active.viewport.zoom as f32;
        let viewport = page_size(rect);
        for (glyph, label, action) in [
            (
                "chevron-left",
                "Back",
                Some(WebView::go_back as fn(&WebView) -> wry::Result<()>),
            ),
            ("chevron-right", "Forward", Some(WebView::go_forward)),
            ("refresh", "Reload", Some(WebView::reload)),
            ("cross", "Close browser", None),
        ] {
            let id = id.to_owned();
            bar = bar.child(
                super::view::control(
                    SharedString::from(format!("browser-{id}-{glyph}")),
                    label,
                    false,
                    HEADER_HEIGHT as f32 * zoom,
                )
                .child(crate::ui::icons::icon(glyph, 10, MUTED).size(px(10. * zoom)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(action) = action {
                        if let Some(page) = this
                            .canvas
                            .active
                            .as_ref()
                            .and_then(|a| a.browsers.get(&id))
                        {
                            let _ = action(&page.view);
                        }
                    } else {
                        this.toggle_browser(&id, window, cx);
                    }
                })),
            );
        }
        let card = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar);
        #[cfg(target_os = "macos")]
        if let Some(image) = self.drawing_preview(active, rect, cx) {
            use gpui::StyledImage;
            return card.child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    gpui::img(image)
                        .size_full()
                        .object_fit(gpui::ObjectFit::Fill),
                ),
            );
        }
        #[cfg(target_os = "macos")]
        let ink = if !self.blocked.get()
            && (active.drawing.has_widget_ink(id) || !self.ink.borrow().is_empty())
        {
            let frame = self.drawing_page(viewport);
            self.ink.borrow_mut().update(&active.drawing, id, &frame);
            Some(frame)
        } else {
            None
        };
        let page = Rc::downgrade(self);
        card.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .items_center()
                        .text_size(px(12.5))
                        .text_color(rgb(MUTED))
                        .child(if self.blocked.get() {
                            "Page hidden while covered"
                        } else {
                            "Resize or zoom in to view page"
                        }),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let Some(page) = page.upgrade() else { return };
                            let area = page.clip.get();
                            page.place(
                                bounds,
                                area.intersect(&window.content_mask().bounds),
                                viewport,
                            );
                            #[cfg(target_os = "macos")]
                            if let Some(frame) = &ink
                                && page.frame.get().is_some()
                            {
                                mac::paint_ink(&page, frame);
                            }
                        },
                    )
                    .size_full(),
                ),
        )
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::{ffi::c_void, sync::Arc};
    use wry::WebViewExtMacOS;

    pub(super) struct DrawingPreview {
        _capture: gpui::Task<()>,
        image: Option<Arc<gpui::RenderImage>>,
    }

    impl Browser {
        // WKWebView sits above GPUI. Keep one still of the current page and
        // scroll position under the ink, without reloading the URL or saving
        // any web content into the board.
        pub(super) fn drawing_preview(
            self: &Rc<Self>,
            active: &OpenCanvas,
            rect: Rect,
            cx: &mut Context<CastleApp>,
        ) -> Option<Arc<gpui::RenderImage>> {
            if active.drawing.tool.is_none() && !active.drawing.covers(rect) {
                self.drawing_preview.take();
                return None;
            }
            if let Some(preview) = &*self.drawing_preview.borrow() {
                return preview.image.clone();
            }
            // WebKit captures the full page viewport at device scale.
            if !self.committed.get() || rect.width.saturating_mul(rect.height) > 2_500_000 {
                return None;
            }
            let job = crate::ui::media::web_snapshot::Job::browser(&self.view)?;
            let background = cx.background_executor().clone();
            let page = Rc::downgrade(self);
            let capture = cx.spawn(async move |this, cx| {
                if let Some(image) = job.frame(&background).await
                    && let Some(page) = page.upgrade()
                    && let Some(preview) = page.drawing_preview.borrow_mut().as_mut()
                {
                    preview.image = Some(image);
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            });
            self.drawing_preview.replace(Some(DrawingPreview {
                _capture: capture,
                image: None,
            }));
            None
        }
    }

    unsafe extern "C" {
        fn castle_browser_place(
            view: *mut c_void,
            x: f64,
            y: f64,
            w: f64,
            h: f64,
            cx: f64,
            cy: f64,
            cw: f64,
            ch: f64,
            width: f64,
            height: f64,
        );
        fn castle_browser_ink(
            view: *mut c_void,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            data: *const u8,
            len: usize,
        );
        fn castle_browser_release_focus(view: *mut c_void);
        fn castle_browser_detach(view: *mut c_void);
    }

    pub(super) fn place(view: &WebView, placement: Placement) {
        let Placement {
            full,
            visible: clip,
            viewport,
        } = placement;
        let p = |v: Pixels| f32::from(v) as f64;
        let native = view.webview();
        // GPUI paint and Drop run on the main thread. The retained WKWebView
        // outlives each synchronous AppKit call.
        unsafe {
            castle_browser_place(
                &*native as *const _ as *mut c_void,
                p(full.origin.x),
                p(full.origin.y),
                p(full.size.width),
                p(full.size.height),
                p(clip.origin.x),
                p(clip.origin.y),
                p(clip.size.width),
                p(clip.size.height),
                p(viewport.width),
                p(viewport.height),
            );
        }
    }

    pub(super) fn paint_ink(page: &Browser, frame: &super::super::drawing::Page) {
        let native = page.view.webview();
        let mut layer = page.ink.borrow_mut();
        let data = layer.take_update();
        let bytes = data.as_deref().unwrap_or_default();
        // Synchronous AppKit call. The native overlay retains only decoded paths.
        unsafe {
            castle_browser_ink(
                &*native as *const _ as *mut c_void,
                frame.offset.0,
                frame.offset.1,
                frame.size.0,
                frame.size.1,
                bytes.as_ptr(),
                bytes.len(),
            );
        }
    }

    pub(super) fn release_focus(view: &WebView) {
        let native = view.webview();
        unsafe {
            castle_browser_release_focus(&*native as *const _ as *mut c_void);
        }
    }

    impl Drop for Browser {
        fn drop(&mut self) {
            release_focus(&self.view);
            let native = self.view.webview();
            unsafe {
                castle_browser_detach(&*native as *const _ as *mut c_void);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn accepts_only_bounded_numeric_page_viewports() {
        assert_eq!(
            viewport_message("[12,250.75,840,560]"),
            Some([12., 250.75, 840., 560.])
        );
        for invalid in [
            "{}",
            "[]",
            "[0,2,0,50]",
            "[0,2,1,-1]",
            "[0,2,3,1e100]",
            "[0,2,3,4,5]",
        ] {
            assert!(viewport_message(invalid).is_none());
        }
    }

    #[test]
    fn page_navigation_requires_an_absolute_web_url() {
        for address in ["https://kepa.pm", "http://localhost:8000/a?q=b"] {
            assert!(allowed(address));
        }
        for address in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,test",
            "castle://open",
            "example.com",
            "https://",
        ] {
            assert!(!allowed(address));
        }
    }

    fn default_page_area(area: Bounds<Pixels>, details: bool, selected: bool) -> Bounds<Pixels> {
        let edges = castle_runtime::ViewPreferences::default().canvas_tool_edges;
        let layout = super::super::toolbars::Layout::new(area.size, px(32.), true, edges.map(Some));
        page_area(area, details, selected, &layout.insets)
    }

    #[test]
    fn live_page_clip_reserves_canvas_controls_and_inspector() {
        let board = Bounds::new(point(px(120.), px(80.)), size(px(960.), px(690.)));
        let clip = default_page_area(board, true, true);
        assert_eq!(clip.origin, point(px(120.), px(128.)));
        assert_eq!(clip.size, size(px(637.), px(578.)));
        let page = Bounds::new(point(px(70.), px(140.)), size(px(900.), px(250.)));
        let visible = page.intersect(&clip);
        assert_eq!(visible.origin, point(px(120.), px(140.)));
        assert_eq!(visible.size, size(px(637.), px(250.)));
        assert_eq!(
            default_page_area(board, false, false).size,
            size(px(896.), px(626.))
        );
    }

    #[test]
    fn compact_board_keeps_both_tool_rows_accessible() {
        let board = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(520.)));
        assert_eq!(default_page_area(board, false, false).size.height, px(402.));
        let short = Bounds::new(point(px(0.), px(0.)), size(px(600.), px(240.)));
        // The eleven drawing controls wrap into three columns of 39 pt.
        assert_eq!(default_page_area(short, false, false).size.width, px(459.));
        let tiny = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(80.)));
        assert!(default_page_area(tiny, true, true).is_empty());
    }
}
