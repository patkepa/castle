//! Browse one directory at a time without asking an agent to index the checkout.
use super::{projects::name, *};
use crate::{
    theme::*,
    ui::{
        controls::{icon_button, toolbar_button},
        icons::icon,
    },
};
use gpui::{Div, SharedString, div, rgb};
use std::path::Path;

const PAGE: usize = 60;

struct Entry {
    label: String,
    directory: bool,
}

pub(super) struct Browser {
    thread: Key,
    root: PathBuf,
    directory: PathBuf,
    entries: Option<Result<Vec<Entry>, String>>,
    visible: usize,
    _load: gpui::Task<()>,
}

impl Browser {
    pub(super) fn matches(&self, thread: &Thread) -> bool {
        self.thread == thread.key() && thread.place().is_some_and(|p| p.path() == self.root)
    }
}

fn read_directory(folder: &Workspace, directory: &Path) -> anyhow::Result<Vec<Entry>> {
    folder.verify()?;
    let path = folder.path().join(directory).canonicalize()?;
    anyhow::ensure!(
        path.starts_with(folder.path()),
        "Choose a folder in this project."
    );
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let Ok(label) = entry.file_name().into_string() else {
            continue;
        };
        let kind = entry.file_type()?;
        if label != ".git" && (kind.is_dir() || kind.is_file()) {
            entries.push(Entry {
                label,
                directory: kind.is_dir(),
            });
        }
    }
    entries.sort_by_cached_key(|entry| (!entry.directory, entry.label.to_lowercase()));
    Ok(entries)
}

impl CastleApp {
    pub(super) fn toggle_project_files(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.coding.chat_index(key) else {
            return;
        };
        if self.coding.selected == index
            && self
                .coding
                .projects
                .files
                .as_ref()
                .is_some_and(|b| b.matches(self.coding.current()))
        {
            self.coding.projects.files = None;
            cx.notify();
            return;
        }
        if self.coding.selected != index {
            self.select_thread(index, window, cx);
        }
        self.browse_directory(PathBuf::new(), cx);
    }

    fn browse_directory(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        let thread = self.coding.current();
        let Some(folder) = thread.place().cloned() else {
            return;
        };
        let key = thread.key();
        let root = folder.path().to_owned();
        let path = directory.clone();
        let worker = cx.background_executor().clone();
        // Replacing the browser drops the pending load, including on refresh.
        let load = cx.spawn(async move |app, cx| {
            let entries =
                worker
                    .spawn(async move {
                        read_directory(&folder, &path).map_err(|error| error.to_string())
                    })
                    .await;
            let _ = app.update(cx, |app, cx| {
                if let Some(browser) = app.coding.projects.files.as_mut() {
                    browser.entries = Some(entries);
                    cx.notify();
                }
            });
        });
        self.coding.projects.files = Some(Browser {
            thread: key,
            root,
            directory,
            entries: None,
            visible: PAGE,
            _load: load,
        });
        cx.notify();
    }

    pub(super) fn project_files(&self, project: &Path, cx: &Context<Self>) -> Option<Div> {
        let browser = self.coding.projects.files.as_ref()?;
        let thread = self.coding.current();
        if !browser.matches(thread) || thread.folder.as_ref()?.project() != project {
            return None;
        }
        let current = browser.directory.clone();
        let title = name(&browser.root.join(&current));
        let header = view::row()
            .when_some(current.parent().map(Path::to_owned), |row, parent| {
                row.child(
                    icon_button("project-parent", "arrow-left", "Parent folder", false).on_click(
                        cx.listener(move |app, _, _, cx| app.browse_directory(parent.clone(), cx)),
                    ),
                )
            })
            .child(view::caption(title).flex_1().min_w_0().truncate())
            .child(
                icon_button("project-refresh", "refresh", "Refresh files", false).on_click(
                    cx.listener(move |app, _, _, cx| app.browse_directory(current.clone(), cx)),
                ),
            )
            .child(
                icon_button("project-files-close", "small-cross", "Close files", false).on_click(
                    cx.listener(|app, _, _, cx| {
                        app.coding.projects.files = None;
                        cx.notify();
                    }),
                ),
            );
        let panel = self
            .brick
            .slab()
            .flex_none()
            .flex()
            .flex_col()
            .p(px(6.))
            .child(header);
        let entries = match &browser.entries {
            Some(Ok(entries)) if entries.is_empty() => {
                return Some(panel.child(view::caption("Empty folder")));
            }
            Some(Ok(entries)) => entries,
            Some(Err(message)) => {
                return Some(panel.child(view::caption(message.clone()).text_color(rgb(DANGER))));
            }
            None => return Some(panel.child(view::caption("Loading files…"))),
        };
        let rows = entries.iter().take(browser.visible).map(|entry| {
            let folder = entry.directory;
            let path = browser.directory.join(&entry.label);
            let id = SharedString::from(format!("project-file-{}", path.display()));
            let selector = id.clone();
            let key = browser.thread;
            let root = browser.root.clone();
            toolbar_button(id)
                .debug_selector(move || selector.to_string())
                .w_full()
                .justify_start()
                .min_w_0()
                .h(self.metrics().sidebar_row)
                .accessibility_label(entry.label.clone())
                .child(icon(if folder { "folder" } else { "document" }, 14, MUTED))
                .child(div().min_w_0().truncate().child(entry.label.clone()))
                .on_click(cx.listener(move |app, _, window, cx| {
                    let t = app.coding.current();
                    if t.key() != key || t.place().is_none_or(|place| place.path() != root) {
                        return;
                    }
                    if folder {
                        app.browse_directory(path.clone(), cx);
                    } else {
                        app.open_chat_file(
                            path.to_string_lossy().into_owned(),
                            None,
                            "",
                            window,
                            cx,
                        );
                        app.close_sidebar_overlay(cx);
                    }
                }))
        });
        Some(
            panel
                .children(rows)
                .when(entries.len() > browser.visible, |panel| {
                    panel.child(
                        toolbar_button("more-project-files")
                            .label("Show more files")
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(files) = &mut app.coding.projects.files {
                                    files.visible += PAGE;
                                    cx.notify();
                                }
                            })),
                    )
                }),
        )
    }
}
