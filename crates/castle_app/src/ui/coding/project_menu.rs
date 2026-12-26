//! Where a new thread works. The first visit asks for the default folder before
//! it shows the chat. The composer's menu changes the project until the first
//! message.
use super::{
    projects::name,
    view::{caption, row, thread_item},
    *,
};
use crate::{
    theme::*,
    ui::{
        controls::{primary_action, toolbar_button},
        icons::icon,
    },
};
use gpui::{Anchor, Div, div, rgb};
use gpui_kit::component::{Disableable, Side, menu::DropdownMenu};
use std::path::Path;

impl Coding {
    /// Projects in the default folder that aren't among the recent ones.
    pub(super) fn unused_projects(&self) -> Vec<&PathBuf> {
        let recent = self.projects();
        let projects = self.projects.list.iter().map(|project| &project.path);
        let mut unused: Vec<_> = projects
            .filter(|path| !recent.contains(path) && !self.projects.is_default(path))
            .collect();
        unused.sort_by_key(|path| name(path).to_lowercase());
        unused
    }

    /// Every project the menu offers besides the default folder, with a label.
    fn project_choices(&self) -> Vec<(PathBuf, String)> {
        let mut paths = self.projects();
        paths.retain(|path| !self.projects.is_default(path));
        paths.extend(self.unused_projects().into_iter().cloned());
        let label = |path: &PathBuf| {
            let title = name(path);
            let same = paths.iter().filter(|other| name(other) == title).count();
            match path.parent() {
                Some(parent) if same > 1 => format!("{title} ({})", name(parent)),
                _ => title,
            }
        };
        let labels: Vec<_> = paths.iter().map(label).collect();
        paths.into_iter().zip(labels).collect()
    }
}

impl CastleApp {
    fn use_code_project(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match Workspace::open(path) {
            Ok(folder) => self.use_code_workspace(folder, window, cx),
            Err(error) => {
                self.coding.current_mut().notice = Some(format!("Couldn’t open project. {error}"));
                cx.notify();
            }
        }
    }

    pub(super) fn code_project_picker(
        &self,
        thread: &Thread,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let key = thread.key();
        let label = thread.folder_name();
        let title = thread.folder.as_ref().map_or_else(
            || "Choose project".into(),
            |folder| format!("Project · {}", folder.path().display()),
        );
        let app = cx.weak_entity();
        toolbar_button("code-project-menu")
            .debug_selector(|| "code-project-menu".into())
            .accessibility_label(title.clone())
            .tooltip(title)
            .disabled(self.chooser_open || thread.repo.action)
            .max_w(px(170.))
            .child(icon("folder-open", 14, MUTED))
            .child(
                div()
                    .truncate()
                    .min_w_0()
                    .text_sm()
                    .child(label.unwrap_or_else(|| "Choose project".into())),
            )
            .child(icon("chevron-down", 12, MUTED))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let coding = &view.read(cx).coding;
                let current = coding.current().folder.as_ref().map(Workspace::path);
                let item = |path: &Path, label: String| {
                    let target = path.to_owned();
                    thread_item(&app, key, label, move |app, window, cx| {
                        app.use_code_project(&target, window, cx);
                    })
                    .checked(current == Some(path))
                };
                let mut menu = menu
                    .min_w(px(210.))
                    .max_h(px(420.))
                    .scrollable(true)
                    .check_side(Side::Right);
                if let Some(folder) = &coding.projects.saved.folder {
                    menu = menu
                        .label("Default folder")
                        .item(item(folder, name(folder)))
                        .separator();
                }
                let projects = coding.project_choices();
                if !projects.is_empty() {
                    menu = menu.label("Projects");
                    for (path, label) in projects {
                        menu = menu.item(item(&path, label));
                    }
                    menu = menu.separator();
                }
                menu.item(thread_item(
                    &app,
                    key,
                    "Other folder…",
                    |app, window, cx| app.choose_code_folder(window, cx),
                ))
            })
    }

    /// Asks for the default folder, on the first visit or when it can't be opened.
    pub(super) fn code_first_folder(&self, cx: &mut Context<Self>) -> Div {
        let error = self.coding.projects.error.as_ref().map(|error| {
            caption(error.clone())
                .debug_selector(|| "code-folder-error".into())
                .text_color(rgb(WAITING))
        });
        super::view::column()
            .gap_3()
            .children(error)
            .child(caption(
                "Choose the folder that holds your projects. Your first chat starts there. Agents can read files, make edits and run commands in it.",
            ))
            .child(
                row().child(
                    primary_action("code-folder", "Choose default folder", cx)
                        .disabled(self.chooser_open)
                        .on_click(cx.listener(|app, _, _, cx| app.choose_default_folder(cx))),
                ),
            )
    }
}
