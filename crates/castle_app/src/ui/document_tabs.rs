//! Open documents are scoped to a project. History still owns back/forward
//! and reading positions; a tab identifies an item independent of its heading.
use castle_runtime::{AppSnapshot, CatalogNote};
use gpui::{Context, Div, MouseButton, Render, ScrollHandle, Window, div, prelude::*, px, rgb};
use gpui_kit::component::Selectable;

use super::{
    CastleApp,
    brick::{self, GAP, Inks, Place},
    calendar::CalendarPeriod,
    canvas::board_title,
    controls::{stone_button, toolbar_button, words},
    icons::icon,
    notes::reader_note,
    panel::afloat,
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};

/// The room for a tab that is dragged into the bar.
const DROP_WIDTH: f32 = 100.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Document {
    AgentChat(castle_runtime::coding::Key),
    Note(String),
    Person(String),
    Canvas(String),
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

    // Only store project-relative destinations in shared notes.
    pub(super) fn address(&self) -> Option<String> {
        use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
        const PART: &percent_encoding::AsciiSet =
            &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');
        let encode = |part: &str| utf8_percent_encode(part, PART).to_string();
        Some(match self {
            Self::Canvas(path) => castle_runtime::canvas_address(path),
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
            if !path
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("canvas"))
                || path.contains('\\')
                || path.split('/').any(|part| matches!(part, "" | "." | ".."))
            {
                return None;
            }
            return Some(Self::Canvas(path.into_owned()));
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
            Self::Canvas(path) => ("graph", board_title(path)),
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
            // The names of the sections make room for a tab in a narrow window.
            .min_w(px(38.))
            .flex_1()
            .h_full()
            .flex()
            .gap(px(GAP))
            .child(
                div()
                    .id("tab-strip")
                    .min_w_0()
                    .h_full()
                    .flex()
                    .gap(px(GAP))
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
                self.brick
                    .slab_of(self.brick.stone(None).base(if dragging {
                        brick::SELECTED
                    } else {
                        0.
                    }))
                    .id("tab-drop")
                    .flex_1()
                    .min_w(px(12.))
                    .when(dragging, |space| {
                        space.w(px(DROP_WIDTH)).max_w(gpui::relative(1.))
                    })
                    .child(space)
                    .when(dragging, |space| {
                        space
                            .debug_selector(|| "tab-drop-ready".into())
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .text_color(rgb(QUIET))
                            .child(div().truncate().child("Drop to add a tab"))
                    })
                    .rounded(brick::CORNER)
                    .drag_over(|style, _: &Document, _, _| style.text_color(rgb(TEXT)))
                    .on_drop(cx.listener(|app, item: &Document, _, cx| {
                        let end = app.document_tabs.items.len();
                        app.drop_document_tab(item, end, cx);
                    })),
            )
    }

    /// A stone with the name of an open document. It has the white when the
    /// document has no better place for it.
    fn document_tab(
        &self,
        index: usize,
        item: &Document,
        active: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let (_, name) = item.label(self, cx);
        let target = item.clone();
        let close = item.clone();
        let middle = item.clone();
        let preview = name.clone();
        let app = cx.weak_entity();
        let place = Place::Row(("document-tab", index).into());
        let inks = if active {
            self.brick.inks(&place)
        } else {
            Inks::ON_STONE
        };
        let stone = if active {
            self.brick.stone(Some(place)).base(brick::SELECTED)
        } else {
            self.brick.stone(None)
        };
        self.brick
            .slab_of(stone)
            .id(("document-tab", index))
            .group("document-tab")
            .h_full()
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |app, _, window, cx| {
                    app.close_document(&middle, window, cx);
                }),
            )
            .on_drag(item.clone(), move |item, _, _, cx| {
                let preview = cx.new(|_| TabPreview(preview.clone()));
                if !matches!(item, Document::AgentChat(_)) {
                    let _ = app.update(cx, |app, _| {
                        app.document_tabs.drag = Some((DragOrigin::Tab, preview.downgrade()));
                    });
                }
                preview
            })
            .child(
                stone_button("activate", cx)
                    .debug_selector(move || format!("document-tab-{index}"))
                    .flex_none()
                    .pl(px(14.))
                    .pr(px(32.))
                    .selected(active)
                    .aria_selected(active)
                    .accessibility_label(name.clone())
                    .tooltip(name.clone())
                    .when(active, |button| button.bg(gpui::transparent_black()))
                    .child(
                        words(name.clone())
                            .max_w(px(144.))
                            .truncate()
                            .text_color(rgb(if active { inks.title } else { QUIET })),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        if !active || matches!(target, Document::Person(_)) {
                            app.open_document(target.clone(), window, cx);
                        }
                    })),
            )
            .child(
                div()
                    .absolute()
                    .right(px(5.))
                    .h_full()
                    .flex()
                    .items_center()
                    // Closing a tab doesn't open it.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(!active && !self.on_tablet(), |cross| {
                        cross
                            .opacity(0.)
                            .group_hover("document-tab", |cross| cross.opacity(1.))
                    })
                    .child(
                        toolbar_button("close")
                            .debug_selector(move || format!("close-document-{index}"))
                            .size(px(24.))
                            .p_0()
                            .accessibility_label(format!("Close {name}"))
                            .tooltip("Close tab")
                            .child(icon("cross", 12, inks.faint))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.close_document(&close, window, cx)
                            })),
                    ),
            )
            // The gap where a dragged tab would go lights up.
            .children([false, true].map(|after| {
                let target = item.clone();
                div()
                    .id(if after { "after" } else { "before" })
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .when(after, |zone| zone.right(px(-GAP)).left(gpui::relative(0.5)))
                    .when(!after, |zone| {
                        zone.left(px(-GAP)).right(gpui::relative(0.5))
                    })
                    .drag_over(move |style, _: &Document, _, _| {
                        let style = style.border_color(rgb(TEXT));
                        if after {
                            style.border_r(px(GAP))
                        } else {
                            style.border_l(px(GAP))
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
                afloat(div())
                    .debug_selector(|| "tab-drag-preview".into())
                    .px(px(14.))
                    .py(px(6.))
                    .text_color(rgb(TEXT))
                    .text_size(px(UI_SIZE))
                    .line_height(px(UI_LINE))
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
    fn tab_links_round_trip_project_paths_and_reject_external_paths() {
        for item in [
            Document::Canvas("boards/München #1 (a+b).canvas".into()),
            Document::Sheet(vec!["FY & forecasts".into(), "Q1 #1.ods".into()]),
        ] {
            let address = item.address().unwrap();
            assert_eq!(Document::from_address(&address), Some(item));
        }
        assert!(Document::from_address("/canvas?file=%2Ftmp%2Fprivate.canvas").is_none());
        assert!(Document::from_address("/canvas?file=..%2Fprivate.canvas").is_none());
    }
}
