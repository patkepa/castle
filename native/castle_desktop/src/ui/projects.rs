use std::collections::HashMap;

use castle_runtime::{AppSnapshot, Project, ProjectStatus};
use chrono::{DateTime, Local, NaiveDate};
use gpui::{
    AnyElement, ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight, MouseButton,
    ScrollHandle, SharedString, Stateful, div, img, prelude::*, px, rgb,
};
use percent_encoding::percent_decode_str;

use super::{
    CastleApp,
    actions::{LibraryDown, LibraryUp, OpenSelected},
    markdown,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};

const STATUSES: [ProjectStatus; 6] = [
    ProjectStatus::Active,
    ProjectStatus::Planned,
    ProjectStatus::Idea,
    ProjectStatus::Paused,
    ProjectStatus::Completed,
    ProjectStatus::Archived,
];

pub(super) struct ProjectsState {
    pub(super) search: Entity<TextInput>,
    status: Option<ProjectStatus>,
    query: String,
    selection: Option<String>,
    list_focus: FocusHandle,
    list_scroll: ScrollHandle,
    inspector_scroll: ScrollHandle,
    actions_open: bool,
    feedback: Option<&'static str>,
}

impl ProjectsState {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        let search =
            cx.new(|cx| TextInput::new(cx, TextInputKind::ProjectSearch, "Search projects"));
        cx.observe(&search, |this, input, cx| {
            let query = input.read(cx).text().trim().to_lowercase();
            if query != this.projects.query {
                this.projects.query = query;
                this.projects.list_scroll = ScrollHandle::new();
                this.projects.inspector_scroll = ScrollHandle::new();
                this.projects.actions_open = false;
                this.projects.feedback = None;
                cx.notify();
            }
        })
        .detach();
        Self {
            search,
            status: None,
            query: String::new(),
            selection: None,
            list_focus: cx.focus_handle().tab_stop(true),
            list_scroll: ScrollHandle::new(),
            inspector_scroll: ScrollHandle::new(),
            actions_open: false,
            feedback: None,
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
        self.search.update(cx, |input, cx| input.clear(cx));
        self.status = None;
        self.query.clear();
        self.selection = None;
        self.list_scroll = ScrollHandle::new();
        self.inspector_scroll = ScrollHandle::new();
        self.actions_open = false;
        self.feedback = None;
    }

    fn select(&mut self, id: &str) {
        self.selection = Some(id.to_owned());
        self.inspector_scroll = ScrollHandle::new();
        self.actions_open = false;
        self.feedback = None;
    }

    fn visible<'a>(&self, projects: &'a [Project]) -> Vec<&'a Project> {
        projects
            .iter()
            .filter(|project| matches_project(project, self.status, &self.query))
            .collect()
    }
}

impl CastleApp {
    pub(super) fn dismiss_project_actions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.route == Route::Projects && self.projects.actions_open {
            self.projects.actions_open = false;
            cx.notify();
            return true;
        }
        false
    }

    fn step_project_selection(&mut self, offset: isize, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let visible = self.projects.visible(&library.projects);
        let Some(current) = selected_index(&visible, self.projects.selection.as_deref()) else {
            return;
        };
        let index = current.saturating_add_signed(offset).min(visible.len() - 1);
        let id = visible[index].id.clone();
        self.projects.select(&id);
        self.projects.list_scroll.scroll_to_item(index);
        cx.notify();
    }

    fn project_route_link(
        &self,
        id: impl Into<gpui::ElementId>,
        title: impl Into<SharedString>,
        route: Route,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        project_button(id)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.navigate(route.clone(), cx);
                this.focus_shell(window, cx);
            }))
            .child(title.into())
    }

    pub(super) fn render_projects(&self, library: &AppSnapshot, cx: &mut Context<Self>) -> Div {
        let visible = self.projects.visible(&library.projects);
        let selected = selected_index(&visible, self.projects.selection.as_deref())
            .map(|index| visible[index]);
        let result_count = visible.len();
        let source_folder = Route::Library {
            section: Some("projects".into()),
            directory: Vec::new(),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Projects"),
                    )
                    .child(self.project_route_link(
                        "projects-source-folder",
                        "Markdown source",
                        source_folder,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .w(px(288.))
                            .flex_none()
                            .min_h_0()
                            .border_r_1()
                            .border_color(rgb(LINE))
                            .bg(rgb(NAV))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .p_3()
                                    .child(self.projects.search.clone())
                                    .child(div().flex().flex_wrap().gap_1().children(
                                        std::iter::once(None).chain(STATUSES.map(Some)).map(
                                            |status| {
                                                let label =
                                                    status.map_or("All statuses", status_label);
                                                project_button(label)
                                                    .when(status == self.projects.status, |item| {
                                                        item.bg(rgb(ACTIVE))
                                                            .text_color(rgb(ACCENT_HOVER))
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.projects.status = status;
                                                        this.projects.list_scroll =
                                                            ScrollHandle::new();
                                                        this.projects.inspector_scroll =
                                                            ScrollHandle::new();
                                                        this.projects.actions_open = false;
                                                        this.projects.feedback = None;
                                                        cx.notify();
                                                    }))
                                                    .child(label)
                                            },
                                        ),
                                    ))
                                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                                        "{result_count} {}",
                                        if result_count == 1 {
                                            "project"
                                        } else {
                                            "projects"
                                        }
                                    ))),
                            )
                            .child(self.render_project_list(library, visible, selected, cx)),
                    )
                    .child(self.render_project_inspector(library, selected, cx)),
            )
    }

    fn render_project_list(
        &self,
        library: &AppSnapshot,
        visible: Vec<&Project>,
        selected: Option<&Project>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let open = selected.map(|project| project.note_id.clone());
        div()
            .id("project-list")
            .track_focus(&self.projects.list_focus)
            .track_scroll(&self.projects.list_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .focus(|style| style.bg(rgb(PANEL)))
            .on_action(cx.listener(|this, _: &LibraryUp, _, cx| {
                cx.stop_propagation();
                this.step_project_selection(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &LibraryDown, _, cx| {
                cx.stop_propagation();
                this.step_project_selection(1, cx);
            }))
            .on_action(cx.listener(move |this, _: &OpenSelected, window, cx| {
                cx.stop_propagation();
                if let Some(id) = &open {
                    this.navigate(Route::Note(id.clone()), cx);
                    this.focus_shell(window, cx);
                }
            }))
            .when(visible.is_empty(), |list| {
                list.child(div().p_3().text_sm().text_color(rgb(MUTED)).child(
                    if library.projects.is_empty() {
                        "No projects yet"
                    } else {
                        "No matching projects"
                    },
                ))
            })
            .children(visible.into_iter().map(|project| {
                let id = project.id.clone();
                let context_id = id.clone();
                let active = selected.is_some_and(|selected| selected.id == id);
                div()
                    .id(SharedString::from(format!("project-{id}")))
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .border_b_1()
                    .border_color(rgb(LINE_SOFT))
                    .bg(rgb(if active { ACTIVE } else { NAV }))
                    .hover(|style| style.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.projects.select(&id);
                        this.projects.list_focus.focus(window, cx);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            this.projects.select(&context_id);
                            this.projects.actions_open = true;
                            this.projects.list_focus.focus(window, cx);
                            cx.notify();
                        }),
                    )
                    .child(status_dot(project.status))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_sm()
                                    .truncate()
                                    .child(project.title.clone()),
                            )
                            .child(div().text_xs().truncate().text_color(rgb(MUTED)).child(
                                if project.description.is_empty() {
                                    "No project summary yet.".to_owned()
                                } else {
                                    project.description.clone()
                                },
                            )),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(format!("{} tasks", project.task_ids.len())),
                    )
            }))
    }

    fn render_project_inspector(
        &self,
        library: &AppSnapshot,
        project: Option<&Project>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(project) = project else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child("Select a project")
                .into_any_element();
        };
        let tasks_by_id = library
            .tasks
            .iter()
            .map(|task| (task.id.as_str(), task))
            .collect::<HashMap<_, _>>();
        let events_by_id = library
            .calendar_events
            .iter()
            .map(|event| (event.id.as_str(), event))
            .collect::<HashMap<_, _>>();
        let tasks = project
            .task_ids
            .iter()
            .filter_map(|id| tasks_by_id.get(id.as_str()))
            .copied()
            .collect::<Vec<_>>();
        let events = project
            .event_ids
            .iter()
            .filter_map(|id| events_by_id.get(id.as_str()))
            .copied()
            .collect::<Vec<_>>();
        let metrics = [
            ("Tasks", tasks.len().to_string()),
            ("Events", events.len().to_string()),
            ("People", project.people.len().to_string()),
            ("Updated", project_date(&project.modified_at)),
        ];

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .p_5()
                    .flex()
                    .justify_between()
                    .items_start()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child(status_dot(project.status))
                                    .child(status_label(project.status)),
                            )
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child(project.title.clone()),
                            )
                            .when(!project.description.is_empty(), |title| {
                                title.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(MUTED))
                                        .child(project.description.clone()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.project_route_link(
                                "project-open-note",
                                "Open note",
                                Route::Note(project.note_id.clone()),
                                cx,
                            ))
                            .child(project_button("project-actions").child("Actions").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.projects.actions_open = !this.projects.actions_open;
                                    this.projects.feedback = None;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .when(self.projects.actions_open, |inspector| {
                inspector.child(self.render_project_actions(project, cx))
            })
            .when_some(self.projects.feedback, |inspector, feedback| {
                inspector.child(
                    div()
                        .px_5()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(feedback),
                )
            })
            .child(
                div()
                    .id("project-inspector-scroll")
                    .track_scroll(&self.projects.inspector_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_5()
                    .child(div().grid().grid_cols(4).gap_2().children(metrics.map(
                        |(label, value)| {
                            div()
                                .p_3()
                                .border_1()
                                .border_color(rgb(LINE))
                                .bg(rgb(PANEL))
                                .child(div().text_xs().text_color(rgb(MUTED)).child(label))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(value),
                                )
                        },
                    )))
                    .when(!project.people.is_empty(), |panel| {
                        panel.child(
                            project_section("People").child(
                                div().flex().flex_wrap().gap_2().children(
                                    project.people.iter().map(|person| {
                                        let initials = person
                                            .name
                                            .split_whitespace()
                                            .take(2)
                                            .filter_map(|word| word.chars().next())
                                            .flat_map(char::to_uppercase)
                                            .collect::<String>();
                                        let avatar = library.asset_path(&person.avatar_url);
                                        let resolved_avatar = avatar.is_some();
                                        let route = Route::Note(person.note_id.clone());
                                        project_button(SharedString::from(format!(
                                            "project-person-{}",
                                            person.note_id
                                        )))
                                        .gap_2()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.navigate(route.clone(), cx);
                                            this.focus_shell(window, cx);
                                        }))
                                        .when_some(avatar, |button, path| {
                                            button.child(img(path).size(px(20.)).rounded_full())
                                        })
                                        .when(!resolved_avatar && !initials.is_empty(), |button| {
                                            button.child(
                                                div()
                                                    .px_1()
                                                    .bg(rgb(ACTIVE))
                                                    .text_color(rgb(ACCENT_HOVER))
                                                    .child(initials),
                                            )
                                        })
                                        .child(person.name.clone())
                                    }),
                                ),
                            ),
                        )
                    })
                    .child(
                        project_section("Tasks")
                            .when(tasks.is_empty(), |section| {
                                section.child(project_message("No project tasks yet."))
                            })
                            .children(tasks.into_iter().map(|task| {
                                self.project_activity_link(
                                    SharedString::from(format!("project-task-{}", task.id)),
                                    &task.title,
                                    task.status.as_str().replace('_', " "),
                                    Route::Note(task.note_id.clone()),
                                    cx,
                                )
                            })),
                    )
                    .child(
                        project_section("Events")
                            .when(events.is_empty(), |section| {
                                section.child(project_message("No project events yet."))
                            })
                            .children(events.into_iter().map(|event| {
                                self.project_activity_link(
                                    SharedString::from(format!("project-event-{}", event.id)),
                                    &event.title,
                                    format!("{} · {}", event.date, event.start_time),
                                    if event.route.is_empty() {
                                        Route::Calendar {
                                            date: None,
                                            event: None,
                                        }
                                    } else {
                                        Route::Note(event.note_id.clone())
                                    },
                                    cx,
                                )
                            })),
                    )
                    .child(self.render_project_note_preview(library, project, cx)),
            )
            .into_any_element()
    }

    fn project_activity_link(
        &self,
        id: SharedString,
        title: &str,
        detail: String,
        route: Route,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.project_route_link(id, title.to_owned(), route, cx)
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(rgb(MUTED)).child(detail))
    }

    fn render_project_note_preview(
        &self,
        library: &AppSnapshot,
        project: &Project,
        cx: &mut Context<Self>,
    ) -> Div {
        let preview = project_section("Project note");
        if library.note_by_id(&project.note_id).is_none() {
            return preview.child(project_message("No project note is linked."));
        }
        let Some(content) = library.note_content(&project.note_id) else {
            return preview.child(project_message("The project note could not be loaded."));
        };
        if content.content.trim().is_empty() {
            return preview.child(project_message("This project note is empty."));
        }
        preview.child(
            div()
                .p_4()
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(PANEL))
                .children(
                    markdown::parse(&content.content)
                        .into_iter()
                        .enumerate()
                        .map(|(index, block)| {
                            div().id(("project-markdown-block", index)).child(
                                self.render_markdown_block(
                                    block,
                                    index,
                                    None,
                                    &project.note_id,
                                    library,
                                    cx,
                                ),
                            )
                        }),
                ),
        )
    }

    fn render_project_actions(&self, project: &Project, cx: &mut Context<Self>) -> Div {
        let target = project
            .route
            .strip_prefix("/note/")
            .unwrap_or(&project.route);
        let target = percent_decode_str(target).decode_utf8_lossy();
        let obsidian = format!("[[{target}|{}]]", project.title);
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_5()
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(self.project_route_link(
                "project-context-open",
                "Open",
                Route::Note(project.note_id.clone()),
                cx,
            ))
            .children(
                [
                    (
                        "Copy Castle link",
                        format!("castle://app{}", project.route),
                        "Castle link copied",
                    ),
                    ("Copy Obsidian link", obsidian, "Obsidian link copied"),
                    ("Copy record ID", project.id.clone(), "Project ID copied"),
                ]
                .map(|(label, value, feedback)| {
                    project_button(label).child(label).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                            this.projects.feedback = Some(feedback);
                            this.projects.actions_open = false;
                            cx.notify();
                        },
                    ))
                }),
            )
    }
}

fn selected_index(visible: &[&Project], selected_id: Option<&str>) -> Option<usize> {
    if visible.is_empty() {
        return None;
    }
    Some(
        selected_id
            .map_or_else(
                || {
                    visible
                        .iter()
                        .position(|project| project.status == ProjectStatus::Active)
                },
                |id| visible.iter().position(|project| project.id == id),
            )
            .unwrap_or(0),
    )
}

fn matches_project(project: &Project, status: Option<ProjectStatus>, query: &str) -> bool {
    if status.is_some_and(|status| status != project.status) {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    [
        project.title.as_str(),
        project.description.as_str(),
        project.status.as_str(),
        &project.tags.join(" "),
        &project
            .people
            .iter()
            .map(|person| person.name.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    ]
    .join(" ")
    .to_lowercase()
    .contains(query)
}

fn project_button(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_sm()
        .text_color(rgb(TEXT_SECONDARY))
        .bg(rgb(PANEL))
        .hover(|item| item.bg(rgb(HOVER)))
        .focus(|item| item.bg(rgb(HOVER)))
}

fn project_section(title: &'static str) -> Div {
    div().flex().flex_col().gap_2().mt_5().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title),
    )
}

fn project_message(label: &'static str) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(label)
}

fn status_label(status: ProjectStatus) -> &'static str {
    match status {
        ProjectStatus::Active => "Active",
        ProjectStatus::Planned => "Planned",
        ProjectStatus::Idea => "Idea",
        ProjectStatus::Paused => "Paused",
        ProjectStatus::Completed => "Completed",
        ProjectStatus::Archived => "Archived",
    }
}

fn status_dot(status: ProjectStatus) -> Div {
    let color = match status {
        ProjectStatus::Active => ACCENT_HOVER,
        ProjectStatus::Planned => 0xa999ec,
        ProjectStatus::Idea => 0xb9a376,
        ProjectStatus::Paused => 0xcd9460,
        ProjectStatus::Completed => 0x75b48c,
        ProjectStatus::Archived => MUTED,
    };
    div().size(px(7.)).flex_none().rounded_full().bg(rgb(color))
}

fn project_date(value: &str) -> String {
    let date = DateTime::parse_from_rfc3339(value)
        .map(|date| date.with_timezone(&Local).date_naive())
        .or_else(|_| NaiveDate::parse_from_str(value, "%Y-%m-%d"));
    date.map_or_else(
        |_| "Unknown".to_owned(),
        |date| date.format("%-d %b %Y").to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: &str, status: ProjectStatus) -> Project {
        Project {
            id: id.into(),
            note_id: id.into(),
            route: format!("/note/projects/{id}"),
            title: "Łódź Studio".into(),
            description: "Design a research workspace.".into(),
            status,
            started_at: String::new(),
            completed_at: String::new(),
            modified_at: String::new(),
            tags: vec!["prototype".into()],
            people: Vec::new(),
            task_ids: Vec::new(),
            event_ids: Vec::new(),
        }
    }

    #[test]
    fn project_filters_use_status_and_reference_search_fields_together() {
        let project = project("studio", ProjectStatus::Planned);
        for term in ["łódź", "research workspace", "planned", "prototype"] {
            assert!(matches_project(
                &project,
                Some(ProjectStatus::Planned),
                term
            ));
            assert!(!matches_project(
                &project,
                Some(ProjectStatus::Active),
                term
            ));
        }
        assert!(!matches_project(&project, None, "mobile"));
        assert!(matches_project(&project, None, ""));
    }

    #[test]
    fn project_selection_prefers_active_and_survives_filtering() {
        let planned = project("planned", ProjectStatus::Planned);
        let active = project("active", ProjectStatus::Active);
        assert_eq!(selected_index(&[&planned, &active], None), Some(1));
        assert_eq!(
            selected_index(&[&planned, &active], Some("planned")),
            Some(0)
        );
        assert_eq!(selected_index(&[&active], Some("planned")), Some(0));
        assert_eq!(selected_index(&[], Some("planned")), None);
    }
}
