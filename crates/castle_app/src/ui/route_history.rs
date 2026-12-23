use gpui::{Context, Div, Window, div, prelude::*};
use gpui_kit::component::{Disableable, button::Button};

use super::{CastleApp, controls::icon_button};
use crate::route::Route;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Destination {
    pub(super) route: Route,
    pub(super) heading: Option<String>,
}

#[derive(Clone)]
pub(super) enum Navigation {
    Push(Destination),
    Replace(Destination),
    Traverse(usize),
}

impl Navigation {
    pub(super) fn push(route: Route, heading: Option<String>) -> Self {
        Self::Push(Destination { route, heading })
    }
}

#[derive(Clone, Copy)]
pub(super) enum HistoryDirection {
    Back,
    Forward,
}

pub(super) struct RouteHistory {
    entries: Vec<Destination>,
    index: usize,
}

impl Default for RouteHistory {
    fn default() -> Self {
        Self::new(Route::library_root())
    }
}

impl RouteHistory {
    pub(super) fn new(route: Route) -> Self {
        Self {
            entries: vec![Destination {
                route,
                heading: None,
            }],
            index: 0,
        }
    }

    pub(super) fn destination<'a>(&'a self, navigation: &'a Navigation) -> Option<&'a Destination> {
        match navigation {
            Navigation::Push(destination) | Navigation::Replace(destination) => Some(destination),
            Navigation::Traverse(index) => self.entries.get(*index),
        }
    }

    pub(super) fn step(&self, direction: HistoryDirection) -> Option<Navigation> {
        let index = match direction {
            HistoryDirection::Back => self.index.checked_sub(1)?,
            HistoryDirection::Forward => self.index + 1,
        };
        (index < self.entries.len()).then_some(Navigation::Traverse(index))
    }

    pub(super) fn recent_routes(&self) -> impl Iterator<Item = &Route> {
        self.entries[..=self.index]
            .iter()
            .rev()
            .map(|entry| &entry.route)
    }

    /// How many entries lie behind the current one.
    pub(super) fn index(&self) -> usize {
        self.index
    }

    /// The entry a back step returns to.
    pub(super) fn previous(&self) -> Option<&Destination> {
        self.entries.get(self.index.checked_sub(1)?)
    }

    pub(super) fn current(&self) -> &Destination {
        &self.entries[self.index]
    }

    pub(super) fn commit(&mut self, navigation: Navigation) {
        match navigation {
            Navigation::Push(destination) if self.current() != &destination => {
                self.entries.truncate(self.index + 1);
                self.entries.push(destination);
                self.index += 1;
            }
            Navigation::Push(_) => {}
            Navigation::Replace(destination) => self.entries[self.index] = destination,
            Navigation::Traverse(index) => self.index = index,
        }
    }
}

impl CastleApp {
    pub(super) fn history(&self) -> &RouteHistory {
        match &self.phone {
            Some(phone) => phone.history(phone.active),
            None => &self.desktop_history,
        }
    }

    pub(super) fn history_mut(&mut self) -> &mut RouteHistory {
        match &mut self.phone {
            Some(phone) => phone.active_history_mut(),
            None => &mut self.desktop_history,
        }
    }

    pub(super) fn can_navigate_from_shell(&self) -> bool {
        !self.library_chooser_visible
            && !self.switching_library
            && self.search_palette.is_none()
            && !self.view_settings.open
            && self.library_context.is_none()
            && !self.chat_visible()
    }

    pub(super) fn traverse_route_history(
        &mut self,
        direction: HistoryDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_navigate_from_shell() {
            return;
        }
        if let Some(navigation) = self.history().step(direction)
            && self.navigate_with_history(navigation, cx)
        {
            self.focus_shell(window, cx);
        }
    }

    pub(super) fn render_route_history_buttons(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .gap_1()
            .child(self.route_history_button(HistoryDirection::Back, cx))
            .child(self.route_history_button(HistoryDirection::Forward, cx))
    }

    fn route_history_button(&self, direction: HistoryDirection, cx: &mut Context<Self>) -> Button {
        let (id, icon, label) = match direction {
            HistoryDirection::Back => ("chrome-Back", "arrow-left", "Back"),
            HistoryDirection::Forward => ("chrome-Forward", "arrow-right", "Forward"),
        };
        let enabled = self.history().step(direction).is_some() && !self.library_chooser_visible;
        icon_button(id, icon, label, false)
            .disabled(!enabled)
            .when(!enabled, |button| button.opacity(0.45))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.traverse_route_history(direction, window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_links_do_not_add_a_back_step_at_startup() {
        let mut history = RouteHistory::default();
        for path in ["/", "/library"] {
            history.commit(Navigation::push(Route::from_path(path, |_| None), None));
        }
        assert_eq!(history.current().route, Route::library_root());
        assert!(history.step(HistoryDirection::Back).is_none());
    }

    #[test]
    fn traverses_workspaces_and_note_headings_and_branches_after_back() {
        let mut history = RouteHistory::default();
        let note = Route::Note("notes/example".into());
        history.commit(Navigation::push(note.clone(), None));
        history.commit(Navigation::push(note.clone(), Some("heading".into())));
        history.commit(Navigation::push(Route::Tasks, None));
        let back = history.step(HistoryDirection::Back).unwrap();
        assert_eq!(
            history.destination(&back).unwrap().heading.as_deref(),
            Some("heading")
        );
        assert_eq!(history.current().route, Route::Tasks);
        history.commit(back);

        assert_eq!(history.current().route, note);
        assert_eq!(history.current().heading.as_deref(), Some("heading"));
        let back = history.step(HistoryDirection::Back).unwrap();
        history.commit(back);
        assert!(history.current().heading.is_none());
        assert!(history.step(HistoryDirection::Forward).is_some());
        history.commit(Navigation::push(Route::Tasks, None));
        assert!(history.step(HistoryDirection::Forward).is_none());
    }

    #[test]
    fn replacing_a_renamed_note_preserves_earlier_and_later_locations() {
        let mut history = RouteHistory::default();
        history.commit(Navigation::push(Route::Note("notes/old".into()), None));
        history.commit(Navigation::push(Route::Tasks, None));
        let back = history.step(HistoryDirection::Back).unwrap();
        history.commit(back);
        let renamed = Route::Note("notes/new".into());
        history.commit(Navigation::Replace(Destination {
            route: renamed.clone(),
            heading: None,
        }));
        assert_eq!(history.current().route, renamed);
        let back = history.step(HistoryDirection::Back).unwrap();
        assert_eq!(
            history.destination(&back).unwrap().route,
            Route::library_root()
        );
        let forward = history.step(HistoryDirection::Forward).unwrap();
        assert_eq!(history.destination(&forward).unwrap().route, Route::Tasks);
    }
}
