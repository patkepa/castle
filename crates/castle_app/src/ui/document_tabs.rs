//! Open documents are scoped to a project. History still owns back/forward
//! and reading positions; a tab identifies an item independent of its heading.
use castle_runtime::{AppSnapshot, CatalogNote};
use gpui::{Context, Div, MouseButton, Render, ScrollHandle, Window, div, prelude::*, px, rgb};
use gpui_kit::component::Selectable;

use super::{
    CastleApp,
    calendar::CalendarPeriod,
    canvas::{Board, board_title},
    controls::toolbar_button,
    icons::icon,
    notes::reader_note,
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Document {
    AgentChat(castle_runtime::coding::Key),
    Note(String),
    Person(String),
    Canvas(Board),
    Calendar(CalendarPeriod),
    Sheet(Vec<String>),
}

impl Document {
    fn route(&self) -> Route {
        match self {
            Self::AgentChat(_) => Route::Code,
            Self::Note(id) => Route::Note(id.clone()),
            Self::Person(_) => Route::RelationshipGraph,
            Self::Canvas(_) => Route::Canvas,
            Self::Calendar(_) => Route::Calendar {
                date: None,
                event: None,
            },
            Self::Sheet(path) => Route::Sheet(path.clone()),
        }
    }

    pub(super) fn note<'a>(&self, library: &'a AppSnapshot) -> Option<&'a CatalogNote> {
        match self {
            Self::Note(id) | Self::Person(id) => reader_note(library, id),
            _ => None,
        }
    }

    // Only store project-relative destinations. A standalone canvas belongs
    // to this machine and its absolute path must not enter a shared note.
    pub(super) fn address(&self) -> Option<String> {
        use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
        const PART: &percent_encoding::AsciiSet =
            &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');
        let encode = |part: &str| utf8_percent_encode(part, PART).to_string();
        Some(match self {
            Self::Canvas(Board::Managed(path)) => castle_runtime::canvas_address(path),
            Self::Calendar(period) => period.address(),
            Self::Sheet(path) => format!(
                "/sheet/{}",
                path.iter()
                    .map(|part| encode(part))
                    .collect::<Vec<_>>()
                    .join("/")
            ),
            _ => return None,
        })
    }

    pub(super) fn from_address(address: &str) -> Option<Self> {
        if let Some(file) = address.strip_prefix("/canvas?file=") {
            let path = percent_encoding::percent_decode_str(file)
                .decode_utf8()
                .ok()?;
            if !path.ends_with(".canvas")
                || path.contains('\\')
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return None;
            }
            return Some(Self::Canvas(Board::Managed(path.into_owned())));
        }
        if let Some(period) = CalendarPeriod::from_address(address) {
            return Some(Self::Calendar(period));
        }
        if address.starts_with("/sheet/")
            && let Route::Sheet(path) = Route::from_path(address, |_| None)
        {
            return Some(Self::Sheet(path));
        }
        None
    }

    pub(super) fn label(&self, app: &CastleApp, cx: &gpui::App) -> (&'static str, String) {
        match self {
            Self::AgentChat(key) => ("diagram-tree", app.coding.chat_title(*key, cx)),
            Self::Note(id) | Self::Person(id) => {
                let icon = if matches!(self, Self::Person(_)) {
                    "person"
                } else {
                    "document"
                };
                let name = app
                    .library_state
                    .snapshot()
                    .and_then(|library| reader_note(library, id))
                    .map_or_else(|| id.clone(), |note| note.title.clone());
                (icon, name)
            }
            Self::Calendar(period) => ("calendar", period.label()),
            Self::Canvas(board) => {
                let path = match board {
                    Board::Managed(path) => std::path::Path::new(path),
                    Board::Local(path) => path.as_path(),
                };
                (
                    "graph",
                    board_title(
                        path.file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Canvas"),
                    ),
                )
            }
            Self::Sheet(path) => ("th", path.last().cloned().unwrap_or_default()),
        }
    }
}

#[derive(Clone)]
pub(super) struct TabChange {
    pub(super) destination: Destination,
    target: Option<Document>,
    close: Option<Document>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragOrigin {
    Toolbar,
    Tab,
}

#[derive(Default)]
pub(super) struct DocumentTabs {
    items: Vec<Document>,
    scroll: ScrollHandle,
    drag: Option<(DragOrigin, gpui::WeakEntity<TabPreview>)>,
}

impl DocumentTabs {
    pub(super) fn retain_chats(&mut self, coding: &super::coding::Coding) {
        self.items.retain(
            |item| !matches!(item, Document::AgentChat(key) if coding.chat_index(*key).is_none()),
        );
    }

    pub(super) fn index(&self, item: &Document) -> Option<usize> {
        self.items.iter().position(|tab| tab == item)
    }

    /// Make room for several date labels before the strip needs to scroll.
    pub(super) fn reserved_width(&self, cx: &gpui::App) -> f32 {
        if self.items.is_empty() && !self.dragging(cx) {
            return 0.;
        }
        (self.items.len() as f32 * 160.).max(200.)
    }

    fn dragging(&self, cx: &gpui::App) -> bool {
        cx.has_active_drag() && self.drag_origin() == Some(DragOrigin::Toolbar)
    }

    // GPUI takes the active drag before dispatching the drop, but keeps
    // its preview alive until the handler returns.
    fn drag_origin(&self) -> Option<DragOrigin> {
        let (origin, preview) = self.drag.as_ref()?;
        preview.upgrade()?;
        Some(*origin)
    }

    pub(super) fn dragging_link(&self) -> bool {
        self.drag_origin() == Some(DragOrigin::Tab)
    }

    fn drop_at(&mut self, item: &Document, mut index: usize) {
        if let Some(from) = self.index(item) {
            self.items.remove(from);
            index -= usize::from(from < index);
        }
        self.items.insert(index, item.clone());
        self.scroll.scroll_to_item(index);
    }

    pub(super) fn remove(&mut self, item: &Document) {
        self.items.retain(|tab| tab != item);
    }

    pub(super) fn replace(&mut self, old: &Document, new: &Document) {
        for item in &mut self.items {
            if item == old {
                item.clone_from(new);
            }
        }
    }

    pub(super) fn move_note(&mut self, old: &str, new: &str) {
        for item in &mut self.items {
            if let Document::Note(id) = item
                && id == old
            {
                *id = new.to_owned();
            }
        }
    }
}

impl CastleApp {
    fn current_document(&self) -> Option<Document> {
        if self.on_phone() || self.library_chooser_visible {
            return None;
        }
        self.document_for_route(&self.route)
    }

    fn document_for_route(&self, route: &Route) -> Option<Document> {
        match route {
            Route::Code => self.coding.selected_thread_key().map(Document::AgentChat),
            Route::Note(id) => Some(Document::Note(id.clone())),
            Route::RelationshipGraph => self
                .selected_person()
                .map(|node| Document::Person(node.note_id.clone())),
            Route::Canvas => self.current_board().map(Document::Canvas),
            Route::Calendar { .. } => Some(Document::Calendar(self.calendar.period())),
            Route::Sheet(path) => Some(Document::Sheet(path.clone())),
            _ => None,
        }
    }

    pub(super) fn route_has_document_tab(&self, route: &Route) -> bool {
        !self.document_tabs.items.is_empty()
            && self
                .document_for_route(route)
                .is_some_and(|item| self.document_tabs.index(&item).is_some())
    }

    /// Some apps keep a selection even when another app is visible.
    /// Returning to the app must leave a tabbed selection through the same
    /// save and discard checks as switching between two documents.
    pub(super) fn app_start_navigation(&self, route: Route) -> Navigation {
        if (matches!(route, Route::Canvas | Route::RelationshipGraph)
            && self.route_has_document_tab(&route))
            || (matches!(route, Route::Calendar { .. }) && self.calendar.viewing_tab())
        {
            Navigation::Tab(Box::new(TabChange {
                destination: Destination {
                    route,
                    heading: None,
                },
                target: None,
                close: None,
            }))
        } else {
            Navigation::push(route, None)
        }
    }

    pub(super) fn selected_document_tab(&self) -> Option<usize> {
        if self.document_tabs.items.is_empty()
            || (matches!(self.route, Route::Calendar { .. }) && !self.calendar.viewing_tab())
        {
            return None;
        }
        self.document_tabs.index(&self.current_document()?)
    }

    pub(super) fn track_current_document(&self) {
        if let Some(index) = self.selected_document_tab() {
            self.document_tabs.scroll.scroll_to_item(index);
        }
    }

    pub(super) fn finish_tab_navigation(
        &mut self,
        change: Option<TabChange>,
        cx: &mut Context<Self>,
    ) {
        if let Some(TabChange { target, close, .. }) = change {
            match target {
                Some(Document::AgentChat(key)) => {
                    if let Some(index) = self.coding.chat_index(key) {
                        self.activate_thread(index, cx);
                    }
                }
                Some(Document::Calendar(period)) => {
                    let in_tab = self
                        .document_tabs
                        .index(&Document::Calendar(period))
                        .is_some();
                    self.calendar.show_period(period, in_tab, cx);
                }
                None if matches!(self.route, Route::Calendar { .. }) => {
                    self.calendar.return_to_calendar(cx)
                }
                None if self.route == Route::Canvas => self.show_canvas_home(),
                None if self.route == Route::RelationshipGraph => self.clear_person_selection(),
                Some(Document::Person(id)) => {
                    if !self.open_person_profile(&id, cx) {
                        self.show_context_feedback("This person is no longer available.", cx);
                        return;
                    }
                }
                Some(Document::Canvas(board)) if self.current_board().as_ref() != Some(&board) => {
                    self.resume_board(board, close, cx);
                    return;
                }
                _ => {}
            }
            if let Some(item) = close {
                self.document_tabs.remove(&item);
            }
        }
        self.track_current_document();
    }

    pub(super) fn open_document(
        &mut self,
        item: Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.visit_document(Some(item), None, window, cx);
    }

    fn visit_document(
        &mut self,
        target: Option<Document>,
        close: Option<Document>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_navigate_from_shell() {
            return;
        }
        let destination = Destination {
            route: target
                .as_ref()
                .map_or_else(Route::library_root, Document::route),
            heading: None,
        };
        let navigation = Navigation::Tab(Box::new(TabChange {
            destination,
            target,
            close,
        }));
        if self.navigate_with_history(navigation, cx) {
            if self.route == Route::Code && !self.policy().remote_agents {
                self.focus_thread_draft(window, cx);
            } else {
                self.focus_shell(window, cx);
            }
        }
    }

    pub(super) fn step_document(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = &self.document_tabs;
        let count = tabs.items.len();
        if count == 0 {
            return;
        }
        let current = self.selected_document_tab();
        if count == 1 && current.is_some() {
            return;
        }
        let next = match current {
            Some(index) => (index as isize + step).rem_euclid(count as isize) as usize,
            None if step < 0 => count - 1,
            None => 0,
        };
        self.open_document(tabs.items[next].clone(), window, cx);
    }

    pub(super) fn close_current_document(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = self.current_document() else {
            return false;
        };
        if self.selected_document_tab().is_none() {
            return false;
        }
        self.close_document(&item, window, cx);
        true
    }

    fn close_document(&mut self, item: &Document, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.document_tabs.index(item) else {
            return;
        };
        if self.selected_document_tab() != Some(index) {
            self.document_tabs.remove(item);
            cx.notify();
            return;
        }
        let items = &self.document_tabs.items;
        let next = items
            .get(index + 1)
            .or_else(|| index.checked_sub(1).and_then(|i| items.get(i)))
            .cloned();
        self.visit_document(next, Some(item.clone()), window, cx);
    }

    fn drop_document_tab(&mut self, item: &Document, index: usize, cx: &mut Context<Self>) {
        if matches!(item, Document::Calendar(_))
            && self.document_tabs.drag_origin() == Some(DragOrigin::Toolbar)
        {
            self.calendar.mark_tab();
        }
        self.document_tabs.drop_at(item, index);
        cx.notify();
    }

    pub(super) fn document_drag_source(
        &self,
        bar: gpui::Stateful<Div>,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let Some(item) = self.current_document() else {
            return bar;
        };
        let (_, title) = item.label(self, cx);
        Self::tab_drag_source(bar, item, title, cx)
    }

    pub(super) fn tab_drag_source(
        bar: gpui::Stateful<Div>,
        item: Document,
        title: String,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let app = cx.entity();
        bar.cursor(gpui::CursorStyle::OpenHand)
            .on_drag(item, move |_, _, _, cx| {
                let preview = cx.new(|_| TabPreview(title.clone()));
                app.update(cx, |app, cx| {
                    app.document_tabs.drag = Some((DragOrigin::Toolbar, preview.downgrade()));
                    cx.notify();
                });
                preview
            })
    }

    pub(super) fn render_document_tabs(
        &self,
        space: Div,
        selected: Option<usize>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let dragging = self.document_tabs.dragging(cx);
        div()
            .id("document-tabs")
            .min_w_0()
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("tab-strip")
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_x_scroll()
                    .track_scroll(&self.document_tabs.scroll)
                    .children(
                        self.document_tabs
                            .items
                            .iter()
                            .enumerate()
                            .map(|(index, item)| {
                                self.document_tab(index, item, selected == Some(index), cx)
                            }),
                    ),
            )
            .child(
                space
                    .id("tab-drop")
                    .flex_1()
                    .min_w(px(if dragging { 100. } else { 12. }))
                    .when(dragging, |space| {
                        space
                            .debug_selector(|| "tab-drop-ready".into())
                            .h(px(30.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(ACCENT))
                            .bg(rgb(ACTIVE))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_1()
                            .overflow_hidden()
                            .text_size(px(12.))
                            .text_color(rgb(ACCENT_HOVER))
                            .child(icon("plus", 14, ACCENT_HOVER))
                            .child(div().truncate().child("Drop to add tab"))
                    })
                    .drag_over(|style, _: &Document, _, _| {
                        style.bg(rgb(LINE)).border_color(rgb(ACCENT_HOVER))
                    })
                    .on_drop(cx.listener(|app, item: &Document, _, cx| {
                        let end = app.document_tabs.items.len();
                        app.drop_document_tab(item, end, cx);
                    })),
            )
    }

    fn document_tab(
        &self,
        index: usize,
        item: &Document,
        active: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let (glyph, name) = item.label(self, cx);
        let target = item.clone();
        let close = item.clone();
        let middle = item.clone();
        let preview = name.clone();
        let app = cx.weak_entity();
        div()
            .id(("document-tab", index))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .rounded(px(6.))
            .pr_1()
            .bg(rgb(if active { ACTIVE } else { NAV }))
            .when(!active, |tab| tab.hover(|style| style.bg(rgb(HOVER))))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, window, cx| {
                    app.close_document(&middle, window, cx);
                }),
            )
            .on_drag(item.clone(), move |item, _, _, cx| {
                let preview = cx.new(|_| TabPreview(preview.clone()));
                if !matches!(
                    item,
                    Document::Canvas(Board::Local(_)) | Document::AgentChat(_)
                ) {
                    let _ = app.update(cx, |app, _| {
                        app.document_tabs.drag = Some((DragOrigin::Tab, preview.downgrade()));
                    });
                }
                preview
            })
            .child(
                toolbar_button("activate")
                    .debug_selector(move || format!("document-tab-{index}"))
                    .selected(active)
                    .aria_selected(active)
                    .accessibility_label(name.clone())
                    .tooltip(name.clone())
                    .bg(gpui::transparent_black())
                    .child(icon(glyph, 14, if active { ACCENT_HOVER } else { MUTED }))
                    .child(
                        div()
                            .max_w(px(144.))
                            .truncate()
                            .text_size(px(13.))
                            .text_color(rgb(if active { TEXT } else { TEXT_SECONDARY }))
                            .child(name.clone()),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if !active || matches!(target, Document::Person(_)) {
                            app.open_document(target.clone(), window, cx);
                        }
                    })),
            )
            .child(
                toolbar_button("close")
                    .debug_selector(move || format!("close-document-{index}"))
                    .size(px(22.))
                    .p_0()
                    .accessibility_label(format!("Close {name}"))
                    .tooltip("Close tab")
                    .child(icon("cross", 12, MUTED))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.close_document(&close, window, cx)
                    })),
            )
            .children([false, true].map(|after| {
                let target = item.clone();
                div()
                    .id(if after { "after" } else { "before" })
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(after, |zone| zone.right_0().left(gpui::relative(0.5)))
                    .when(!after, |zone| zone.left_0().right(gpui::relative(0.5)))
                    .drag_over(move |style, _: &Document, _, _| {
                        let style = style.border_color(rgb(ACCENT_HOVER));
                        if after {
                            style.border_r_2()
                        } else {
                            style.border_l_2()
                        }
                    })
                    .on_drop(cx.listener(move |app, dragged: &Document, _, cx| {
                        if let Some(index) = app.document_tabs.index(&target) {
                            app.drop_document_tab(dragged, index + usize::from(after), cx);
                        }
                    }))
            }))
    }
}

struct TabPreview(String);

impl Render for TabPreview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // GPUI normally uses the grab point within the source toolbar, which
        // can be hundreds of pixels wider than this compact preview.
        gpui::anchored()
            .position(window.mouse_position() + gpui::point(px(10.), px(12.)))
            .snap_to_window_with_margin(px(4.))
            .child(
                div()
                    .debug_selector(|| "tab-drag-preview".into())
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .bg(rgb(ACTIVE))
                    .shadow_md()
                    .text_color(rgb(TEXT))
                    .text_size(px(13.))
                    .max_w(px(180.))
                    .truncate()
                    .child(self.0.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_links_round_trip_project_paths_and_keep_local_paths_private() {
        for item in [
            Document::Canvas(Board::Managed("boards/München #1 (a+b).canvas".into())),
            Document::Sheet(vec!["FY & forecasts".into(), "Q1 #1.ods".into()]),
        ] {
            let address = item.address().unwrap();
            assert_eq!(Document::from_address(&address), Some(item));
        }
        assert!(
            Document::Canvas(Board::Local("/tmp/private.canvas".into()))
                .address()
                .is_none()
        );
        assert!(Document::from_address("/canvas?file=..%2Fprivate.canvas").is_none());
    }
}
