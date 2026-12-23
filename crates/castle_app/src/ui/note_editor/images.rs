//! Clipboard images, files dropped on a note and the insert menu share one
//! import path. The project owns the bytes before the note links to them.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};
use castle_runtime::{Atom, LibraryClient, MarkKind, Selection};
use gpui::{
    ClipboardEntry, ClipboardItem, Context, Div, ExternalPaths, Image, PathPromptOptions, Window,
    div, prelude::*, rgb,
};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

use super::{NoteEditor, menus::tool};
use crate::{theme::*, ui::media::NoteAssetKind};

#[derive(Default)]
pub(super) struct Images {
    generation: u64,
    busy: bool,
    pending: Vec<Atom>,
    problem: Option<String>,
}

impl Images {
    pub(super) fn changed(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

enum Source {
    File(PathBuf),
    Clipboard(Image),
}

fn is_image(path: &Path) -> bool {
    path.to_str().and_then(NoteAssetKind::from_path) == Some(NoteAssetKind::Image)
}

fn add(source: Source, client: &LibraryClient) -> Result<Atom> {
    let path = match source {
        Source::File(path) => {
            ensure!(is_image(&path), "Choose an image file.");
            client.add_media(path)?
        }
        Source::Clipboard(image) => {
            let suffix = format!(".{}", image.format().extension());
            let mut file = tempfile::Builder::new()
                .prefix("image-")
                .suffix(&suffix)
                .tempfile()?;
            if is_image(file.path()) {
                file.write_all(image.bytes())?;
                client.add_media(file.path().to_owned())?
            } else {
                let mut png = tempfile::Builder::new()
                    .prefix("image-")
                    .suffix(".png")
                    .tempfile()?;
                image::load_from_memory(image.bytes())?
                    .write_to(&mut png, image::ImageFormat::Png)?;
                client.add_media(png.path().to_owned())?
            }
        }
    };
    const ENCODED: percent_encoding::AsciiSet = NON_ALPHANUMERIC
        .remove(b'.')
        .remove(b'/')
        .remove(b'-')
        .remove(b'_');
    Ok(Atom::Image {
        alt: String::new(),
        address: format!("/{}", utf8_percent_encode(&path, &ENCODED)),
        title: None,
    })
}

impl NoteEditor {
    fn accepts_image(&self, selection: Selection) -> bool {
        let (a, b) = (selection.anchor, selection.head);
        if a.block != b.block || a.cell != b.cell {
            return false;
        }
        let Some(index) = self.document().index_of(a.block) else {
            return false;
        };
        let Some(text) = self.document().blocks()[index].text_at(a.cell) else {
            return false;
        };
        !text.marks.iter().any(|mark| {
            mark.kind == MarkKind::Code
                && mark.range.start < a.offset.max(b.offset)
                && mark.range.end > a.offset.min(b.offset)
        })
    }

    pub(super) fn paste_image(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let selected = self.state.selection();
        if !self.accepts_image(selected) {
            return false;
        }
        for entry in item.entries() {
            let sources = match entry {
                ClipboardEntry::Image(image) => vec![Source::Clipboard(image.clone())],
                ClipboardEntry::ExternalPaths(files) => files
                    .paths()
                    .iter()
                    .filter(|path| is_image(path))
                    .cloned()
                    .map(Source::File)
                    .collect(),
                _ => continue,
            };
            if !sources.is_empty() {
                self.import_images(selected, Some(sources), cx);
                return true;
            }
        }
        false
    }

    pub(super) fn drop_images(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(hit) = self.hit(window.mouse_position()) else {
            return;
        };
        let sources = paths.paths().iter().cloned().map(Source::File).collect();
        window.focus(&self.focus, cx);
        self.import_images(Selection::caret(hit.position), Some(sources), cx);
    }

    pub(super) fn choose_image(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.import_images(selection, None, cx);
    }

    fn import_images(
        &mut self,
        selection: Selection,
        sources: Option<Vec<Source>>,
        cx: &mut Context<Self>,
    ) {
        if self.images.busy || !self.images.pending.is_empty() {
            return;
        }
        if !self.accepts_image(selection) {
            self.images.problem =
                Some("Place the cursor in a paragraph or table cell to add an image.".into());
            cx.notify();
            return;
        }
        let Some(client) = self
            .host
            .app
            .upgrade()
            .and_then(|app| app.read(cx).client.clone())
        else {
            return;
        };
        self.images.busy = true;
        self.images.problem = None;
        let version = self.images.generation;
        let picker = sources.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some("Insert image".into()),
            })
        });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let sources = match picker {
                Some(picker) => match picker.await {
                    Ok(Ok(Some(files))) => Ok(files.into_iter().map(Source::File).collect()),
                    Ok(Err(reason)) => Err(reason),
                    _ => Ok(Vec::new()),
                },
                None => Ok(sources.unwrap_or_default()),
            };
            let (atoms, problem) = executor
                .spawn(async move {
                    let mut atoms = vec![];
                    let result = sources.and_then(|files| {
                        for source in files {
                            atoms.push(add(source, &client)?);
                        }
                        Ok(())
                    });
                    (atoms, result.err().map(|error| format!("{error:#}")))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.images.busy = false;
                view.images.problem = problem;
                view.images.pending = atoms;
                // Never replace newer typing or an incoming revision with
                // the selection that stood here before the import.
                if version == view.images.generation && !view.images.pending.is_empty() {
                    view.insert_images(selection, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn insert_images(&mut self, selection: Selection, cx: &mut Context<Self>) {
        if !self.accepts_image(selection) {
            return;
        }
        let images = std::mem::take(&mut self.images.pending);
        self.edit(cx, |state| {
            state.select(selection);
            state.replace_with_atoms(images);
        });
    }

    pub(super) fn image_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.images.busy && self.images.pending.is_empty() && self.images.problem.is_none() {
            return None;
        }
        let message = if self.images.busy {
            "Adding images…"
        } else {
            self.images
                .problem
                .as_deref()
                .unwrap_or("The note changed while the images were added.")
        };
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(rgb(PANEL))
                .text_sm()
                .text_color(rgb(TEXT_SECONDARY))
                .child(div().flex_1().child(message.to_owned()))
                .when(!self.images.pending.is_empty(), |el| {
                    el.child(tool("Insert at cursor").label("Insert at cursor").on_click(
                        cx.listener(|view, _, window, cx| {
                            let head = view.state.selection().head;
                            view.insert_images(Selection::caret(head), cx);
                            window.focus(&view.focus, cx);
                        }),
                    ))
                })
                .when(!self.images.busy, |el| {
                    el.child(tool("Dismiss").label("Dismiss").on_click(cx.listener(
                        |view, _, _, cx| {
                            view.images.pending.clear();
                            view.images.problem = None;
                            cx.notify();
                        },
                    )))
                }),
        )
    }
}
