use std::path::{Component, Path, PathBuf};

use gpui::{AnyView, App, Context, Entity, PathPromptOptions, Window};
use gpui_kit::base::Root;
use percent_encoding::percent_decode_str;
use url::Url;

use super::{CastleApp, Navigation};
use crate::route::Route;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OpenRequest {
    CastleLink {
        path: String,
        heading: Option<String>,
    },
    File(PathBuf),
}

impl OpenRequest {
    pub(crate) fn from_url(raw: &str) -> Option<Self> {
        let url = Url::parse(raw).ok()?;
        if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
            return None;
        }
        match (url.scheme(), url.host_str()) {
            ("castle", Some("app"))
                if url.path().starts_with('/') && !url.path().starts_with("//") =>
            {
                let mut path = url.path().to_owned();
                if let Some(query) = url.query() {
                    path.push('?');
                    path.push_str(query);
                }
                let heading =
                    url.fragment()
                        .filter(|fragment| !fragment.is_empty())
                        .map(|fragment| {
                            percent_decode_str(fragment)
                                .decode_utf8_lossy()
                                .into_owned()
                        });
                Some(Self::CastleLink { path, heading })
            }
            ("file", None | Some("localhost"))
                if url.query().is_none() && url.fragment().is_none() =>
            {
                let path = url.to_file_path().ok()?;
                file_kind(&path)?;
                Some(Self::File(path))
            }
            _ => None,
        }
    }
}

pub(crate) fn view_in_root(root: AnyView, cx: &App) -> Option<Entity<CastleApp>> {
    let root = root.downcast::<Root>().ok()?;
    root.read(cx).view().clone().downcast::<CastleApp>().ok()
}

impl CastleApp {
    pub(crate) fn request_open(&mut self, request: OpenRequest, cx: &mut Context<Self>) {
        self.pending_open = Some(request);
        cx.notify();
    }

    pub(super) fn pick_desktop_file(&mut self, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open a Canvas, spreadsheet, or library note".into()),
        });
        cx.spawn(async move |view, cx| {
            let result = selected.await;
            let _ = view.update(cx, |view, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        view.request_open(OpenRequest::File(path), cx);
                    }
                }
                Ok(Err(_)) => {
                    view.show_context_feedback("Castle could not open the file picker.", cx)
                }
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn open_pending_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library_chooser_visible
            || self.switching_library
            || self.library_state.snapshot().is_none()
        {
            return;
        }
        if let Some(request) = self.pending_open.take() {
            let view = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = view.update(cx, |view, cx| view.open_request(request, window, cx));
            });
        }
    }

    fn open_request(&mut self, request: OpenRequest, window: &mut Window, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            self.request_open(request, cx);
            return;
        };
        match request {
            OpenRequest::CastleLink { path, heading } => {
                let route = Route::from_library_path(&path, library);
                if route == Route::NotFound {
                    self.show_context_feedback(
                        "The Castle link was not found in this library.",
                        cx,
                    );
                } else {
                    self.follow_reader_route(route, heading, window, cx);
                }
            }
            OpenRequest::File(path) => {
                let Some(kind) = file_kind(&path) else {
                    self.show_context_feedback(
                        "Choose a Canvas, ODS spreadsheet, or Markdown note.",
                        cx,
                    );
                    return;
                };
                let root = library.library_root();
                match kind {
                    FileKind::Note => {
                        let note = relative_file(&path, root)
                            .and_then(|source| library.note_by_source(&source));
                        if let Some(note) = note {
                            self.follow_reader_route(
                                Route::Note(note.id.clone()),
                                None,
                                window,
                                cx,
                            );
                        } else {
                            self.show_context_feedback(
                                "The note is outside the active library or has not been indexed.",
                                cx,
                            );
                        }
                    }
                    FileKind::Canvas | FileKind::Sheet => {
                        let section = if matches!(kind, FileKind::Canvas) {
                            "canvas"
                        } else {
                            "sheets"
                        };
                        let managed = relative_file(&path, &root.join(section));
                        self.open_document_file(path, kind, managed, window, cx);
                    }
                }
            }
        }
    }

    fn open_document_file(
        &mut self,
        path: PathBuf,
        kind: FileKind,
        managed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_close(cx) {
            self.show_context_feedback(
                "Save or discard your pending changes before opening a file.",
                cx,
            );
            return;
        }
        let route = match (&kind, &managed) {
            (FileKind::Canvas, _) => Route::Canvas,
            (FileKind::Sheet, Some(path)) => {
                Route::Sheet(path.split('/').map(str::to_owned).collect())
            }
            (FileKind::Sheet, None) => Route::SheetLibrary(Vec::new()),
            (FileKind::Note, _) => return,
        };
        if self.navigate_with_history(Navigation::push(route, None), cx) {
            self.focus_shell(window, cx);
            match kind {
                FileKind::Canvas => self.open_canvas_file(path, managed, cx),
                FileKind::Sheet if managed.is_none() => self.open_local_sheet(path, cx),
                _ => {}
            }
        }
    }
}

enum FileKind {
    Canvas,
    Sheet,
    Note,
}

fn file_kind(path: &Path) -> Option<FileKind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "canvas" => Some(FileKind::Canvas),
        "ods" => Some(FileKind::Sheet),
        "md" | "mdx" => Some(FileKind::Note),
        _ => None,
    }
}

fn relative_file(path: &Path, root: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    if relative.as_os_str().is_empty() {
        return None;
    }
    relative
        .components()
        .map(|component| match component {
            Component::Normal(segment) => segment.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

#[cfg(test)]
mod tests {
    use gpui::AppContext;

    use super::*;

    #[test]
    fn accepts_castle_links_and_local_document_urls() {
        assert_eq!(
            OpenRequest::from_url("castle://app/note/notes/za%C5%BC%C3%B3%C5%82%C4%87#next%20step"),
            Some(OpenRequest::CastleLink {
                path: "/note/notes/za%C5%BC%C3%B3%C5%82%C4%87".into(),
                heading: Some("next step".into()),
            }),
        );
        assert_eq!(
            OpenRequest::from_url("castle://app/calendar?date=2026-12-01"),
            Some(OpenRequest::CastleLink {
                path: "/calendar?date=2026-12-01".into(),
                heading: None,
            }),
        );
        assert!(matches!(
            OpenRequest::from_url("file:///tmp/Local%20Map.canvas"),
            Some(OpenRequest::File(path)) if path.ends_with("Local Map.canvas")
        ));
        for invalid in [
            "https://app/note/notes/guide",
            "castle://other/note/notes/guide",
            "castle://user@app/note/notes/guide",
            "castle://app:80/note/notes/guide",
            "castle://app//other.example",
            "file://elsewhere/tmp/document.ods",
            "file:///tmp/file.txt",
        ] {
            assert_eq!(OpenRequest::from_url(invalid), None, "{invalid}");
        }
    }

    #[gpui::test]
    fn opens_a_queued_note_link_after_the_library_is_ready(cx: &mut gpui::TestAppContext) {
        use castle_app::SessionLauncher;
        use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
        use gpui_kit::test::TestWindowExt;
        use std::{fs, time::Duration};

        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("library");
        let cache = temp.path().join("cache");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(library.join("notes/guide.md"), "# Guide\n\n## Details\n").unwrap();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            &repository,
            &cache,
        ));
        let ready = loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            if matches!(event, RuntimeEvent::LibraryReady { .. }) {
                break event;
            }
        };
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        cx.update(crate::ui::app_menu::install);
        let mut content = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut view = CastleApp::new(
                    SessionLauncher::new(&repository, &cache),
                    Ok(vec![]),
                    Ok(None),
                    cx,
                );
                view.library_state.activate(session.epoch());
                view.client = Some(session.client());
                view.library_chooser_visible = false;
                let request =
                    OpenRequest::from_url("castle://app/note/notes/guide#details").unwrap();
                view.request_open(request, cx);
                view
            });
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = content.unwrap();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(view.read(cx).route, Route::library_root());
            view.update(cx, |view, cx| {
                assert!(view.library_state.apply(ready));
                cx.notify();
            });
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let view = view.read(cx);
            let library = view.library_state.snapshot().unwrap();
            let note = library.note_by_source("notes/guide.md").unwrap();
            assert_eq!(view.route, Route::Note(note.id.clone()));
            assert_eq!(view.history().current().heading.as_deref(), Some("details"));
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("cmd-shift-o");
        assert!(view.read_with(cx, |view, _| view.library_chooser_visible));
        session.shutdown();
    }
}
