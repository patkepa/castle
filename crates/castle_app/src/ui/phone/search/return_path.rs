//! Project search temporarily links existing tab histories. A result only
//! owns Back while its exact destination is still on top.
use super::{PhoneTab, Target};
use crate::{
    route::Route,
    ui::{CastleApp, Leave, route_history::Navigation},
};
use gpui::{Context, Window};

#[derive(Clone)]
pub(in crate::ui::phone) struct SearchPath {
    pub(in crate::ui::phone) origin: PhoneTab,
    opened: Option<Opened>,
}

#[derive(Clone)]
struct Opened {
    target: Target,
    depth: usize,
    previous_depth: usize,
}

impl CastleApp {
    pub(in crate::ui::phone) fn begin_project_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(origin) = self.phone.as_ref().map(|p| p.active) else {
            return;
        };
        self.select_phone_tab(PhoneTab::Search, cx);
        self.phone.as_mut().unwrap().search_path = Some(SearchPath {
            origin,
            opened: None,
        });
        self.focus_phone_search(window, cx);
    }

    pub(in crate::ui::phone) fn phone_search_origin(&self) -> Option<PhoneTab> {
        let phone = self.phone.as_ref()?;
        phone
            .search_path
            .as_ref()
            .filter(|_| phone.active == PhoneTab::Search)
            .map(|p| p.origin)
    }

    pub(in crate::ui) fn returning_to_results(&self) -> bool {
        let Some(phone) = &self.phone else {
            return false;
        };
        let Some(opened) = phone
            .search_path
            .as_ref()
            .and_then(|path| path.opened.as_ref())
        else {
            return false;
        };
        if self.phone_depth(phone.active) != opened.depth {
            return false;
        }
        match &opened.target {
            Target::Route(route) => {
                self.route == *route && phone.active == PhoneTab::for_route(route)
            }
            Target::Task(id) => {
                phone.active == PhoneTab::Todo && self.phone_task_id() == Some(id.as_str())
            }
            Target::Person(id) => {
                phone.active == PhoneTab::People
                    && self.selected_person().is_some_and(|p| p.note_id == *id)
            }
        }
    }

    pub(super) fn open_phone_search_hit(
        &mut self,
        mut target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(phone) = self.phone.as_ref().filter(|p| p.active == PhoneTab::Search) else {
            return;
        };
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let current = match &target {
            Target::Route(Route::Note(id)) | Target::Person(id) => library.note_by_id(id).is_some(),
            Target::Task(id) => library.tasks.iter().any(|task| task.id == *id),
            Target::Route(_) => true,
        };
        if !current {
            self.refresh_phone_search(true, cx);
            return;
        }
        let path = phone.search_path.clone();
        let docs = self.phone_depth(PhoneTab::Documents);
        if let Some(search) = self.phone_search.as_mut() {
            if search.pending {
                return;
            }
            search.remember();
            search.selected = Some(target.clone());
        }
        self.focus_shell(window, cx);
        let mut previous_depth;
        let opened = match &target {
            Target::Route(route) => {
                let tab = PhoneTab::for_route(route);
                previous_depth = self.phone_depth(tab);
                self.navigate_with_history(Navigation::push(route.clone(), None), cx)
            }
            Target::Task(id) => {
                previous_depth = self.phone_depth(PhoneTab::Todo);
                self.select_phone_tab(PhoneTab::Todo, cx);
                self.select_task(id, window, cx)
            }
            Target::Person(note_id) => {
                previous_depth = self.phone_depth(PhoneTab::People);
                self.select_phone_tab(PhoneTab::People, cx);
                if self.open_person_profile(note_id, cx) {
                    true
                } else {
                    previous_depth = docs;
                    let route = Route::Note(note_id.clone());
                    target = Target::Route(route.clone());
                    self.navigate_with_history(Navigation::push(route, None), cx)
                }
            }
        };
        if let Some(mut path) = path {
            let tab = self.phone.as_ref().unwrap().active;
            if opened && tab != PhoneTab::Search {
                path.opened = Some(Opened {
                    target,
                    previous_depth,
                    depth: self.phone_depth(tab),
                });
            }
            // A rejected navigation can reveal an editor's discard prompt.
            // Never install a return path on that unrelated editor.
            if opened || tab == PhoneTab::Search {
                self.phone.as_mut().unwrap().search_path = Some(path);
            }
        }
        cx.notify();
    }

    pub(in crate::ui::phone) fn back_to_results(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut path) = self.phone.as_ref().and_then(|p| p.search_path.clone()) else {
            return false;
        };
        let Some(opened) = path.opened.take() else {
            return false;
        };
        let tab = self.phone.as_ref().unwrap().active;
        if tab == PhoneTab::Documents
            && (!self.can_leave_sheet(cx)
                || !self.can_leave_source_editor(None, cx)
                || !self.save_then(Leave::PhoneResults, cx))
        {
            return false;
        }
        if opened.depth > opened.previous_depth {
            match tab {
                PhoneTab::Documents => {
                    if !self.navigate_with_history(Navigation::Traverse(opened.previous_depth), cx)
                    {
                        return false;
                    }
                }
                PhoneTab::Todo => self.close_task_overlays(cx),
                PhoneTab::People => self.phone_people_back(cx),
                PhoneTab::Calendar => {
                    self.close_calendar_details(window, cx);
                }
                _ => {}
            }
            if self.phone_depth(tab) >= opened.depth {
                return false;
            }
        }
        self.select_phone_tab(PhoneTab::Search, cx);
        self.phone.as_mut().unwrap().search_path = Some(path);
        self.focus_shell(window, cx);
        true
    }
}
