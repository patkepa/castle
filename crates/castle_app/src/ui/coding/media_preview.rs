//! Media linked from an answer. One preview covers the conversation, leaving
//! its transcript, draft and any open review in place.
mod view;

use std::{fs::File, io::Read, path::PathBuf, sync::Arc};

use anyhow::{Context as _, Result, ensure};
use castle_runtime::coding::{Key, Workspace, git};
use gpui::{Context, FocusHandle, SharedString, Task, Window};
use percent_encoding::percent_decode_str;
use url::Url;

use super::CastleApp;
use crate::{
    route::Route,
    ui::{
        media::{
            NoteAssetKind,
            image_decode::{DecodedImage, decode_image},
            web_url,
        },
        playback::PlaybackOwner,
        playlists::{allowed_media_url, load_web_picture},
    },
};

enum Target {
    Project(PathBuf),
    Web(Url),
}

/// Give standalone Markdown images a clickable label without fetching them.
/// Only change the rendered copy, leaving code samples and existing links alone.
pub(super) fn image_links(text: SharedString) -> SharedString {
    use markdown::mdast::Node;
    fn visit(node: &Node, offsets: &mut Vec<usize>) {
        match node {
            Node::Link(_) | Node::LinkReference(_) => {}
            Node::Image(_) | Node::ImageReference(_) => {
                if let Some(position) = node.position() {
                    offsets.push(position.start.offset);
                }
            }
            _ => {
                if let Some(children) = node.children() {
                    for child in children {
                        visit(child, offsets);
                    }
                }
            }
        }
    }

    if !text.contains("![") {
        return text;
    }
    let Ok(node) = markdown::to_mdast(&text, &markdown::ParseOptions::gfm()) else {
        return text;
    };
    let mut offsets = Vec::new();
    visit(&node, &mut offsets);
    let mut result = text.to_string();
    for i in offsets.into_iter().rev() {
        if result[i..].starts_with("![]") {
            result.replace_range(i..i + 3, "[Preview]");
        } else {
            result.remove(i);
        }
    }
    result.into()
}

enum Content {
    Loading,
    Image(Arc<DecodedImage>),
    Player,
    Error(String),
}

pub(super) struct Preview {
    thread: Key,
    checkout: PathBuf,
    title: SharedString,
    kind: NoteAssetKind,
    web: Option<Url>,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    content: Content,
    zoomed: bool,
    // Closing a preview also cancels delivery of a pending load.
    _load: Task<()>,
}

fn preview_kind(path: &str) -> Option<NoteAssetKind> {
    NoteAssetKind::from_path(path).filter(|kind| *kind != NoteAssetKind::Document)
}

fn web_media(href: &str) -> Option<(Url, NoteAssetKind)> {
    let url = web_url(href).filter(allowed_media_url)?;
    let kind = preview_kind(url.path())?;
    Some((url, kind))
}

enum Loaded {
    Image(Arc<DecodedImage>),
    Stream(Url),
}

impl Target {
    fn load(self, kind: NoteAssetKind, place: Workspace, folder: Workspace) -> Result<Loaded> {
        let path = match self {
            Self::Web(url) if kind == NoteAssetKind::Image => {
                return load_web_picture(url)
                    .map(Loaded::Image)
                    .context("Couldn’t load this image.");
            }
            Self::Web(url) => return Ok(Loaded::Stream(url)),
            Self::Project(path) => git::project_file(&place, &path)
                .or_else(|error| git::project_file(&folder, &path).map_err(|_| error))
                .context("Choose an existing file inside this project or its worktree.")?,
        };
        if kind != NoteAssetKind::Image {
            // Let the player stream the file, regardless of its size.
            return Ok(Loaded::Stream(
                Url::from_file_path(path)
                    .ok()
                    .context("Invalid media path.")?,
            ));
        }
        const LIMIT: u64 = 32 * 1024 * 1024;
        let mut bytes = Vec::new();
        File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() as u64 <= LIMIT,
            "This image is too large to preview."
        );
        decode_image(bytes, None)
            .map(Loaded::Image)
            .context("Couldn’t decode this image.")
    }
}

impl CastleApp {
    pub(super) fn open_chat_file(
        &mut self,
        path: String,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(kind) = preview_kind(&path) {
            self.preview_media(Target::Project(path.into()), kind, window, cx);
        } else {
            self.open_code_source(path, line, cx);
        }
    }

    pub(super) fn open_chat_url(
        &mut self,
        href: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((url, kind)) = web_media(href) {
            self.preview_media(Target::Web(url), kind, window, cx);
        } else {
            cx.open_url(href);
        }
    }

    fn preview_media(
        &mut self,
        target: Target,
        kind: NoteAssetKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_chat_preview(window, cx);
        let t = self.coding.current();
        let (Some(place), Some(folder)) = (t.place().cloned(), t.folder.clone()) else {
            return;
        };
        let checkout = place.path().to_owned();
        let thread = t.key();
        let (title, web) = match &target {
            Target::Project(path) => (path.file_name().unwrap_or_default().to_string_lossy(), None),
            Target::Web(url) => {
                let name = url.path().rsplit('/').next().unwrap_or_default();
                (
                    percent_decode_str(name).decode_utf8_lossy(),
                    Some(url.clone()),
                )
            }
        };
        let title = title.into_owned().into();
        let previous = window.focused(cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let background = cx.background_executor().clone();
        let load = cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { target.load(kind, place, folder) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app.chat_preview_current() {
                    return;
                }
                let content = match result {
                    Ok(Loaded::Image(image)) => Content::Image(image),
                    Ok(Loaded::Stream(url)) => {
                        if app.start_playback(
                            PlaybackOwner::Chat,
                            &url,
                            kind == NoteAssetKind::Video,
                            cx,
                        ) {
                            Content::Player
                        } else {
                            Content::Error("This media can’t be played here.".into())
                        }
                    }
                    Err(error) => Content::Error(error.to_string()),
                };
                if let Some(preview) = &mut app.coding.media {
                    preview.content = content;
                }
                cx.notify();
            });
        });
        self.coding.media = Some(Preview {
            thread,
            checkout,
            title,
            kind,
            web,
            focus,
            previous,
            content: Content::Loading,
            zoomed: false,
            _load: load,
        });
        cx.notify();
    }

    fn chat_preview_current(&self) -> bool {
        self.route == Route::Code
            && !self.library_chooser_visible
            && self.coding.media.as_ref().is_some_and(|preview| {
                self.coding
                    .threads
                    .get(self.coding.selected)
                    .is_some_and(|t| {
                        t.key() == preview.thread
                            && t.place().is_some_and(|p| p.path() == preview.checkout)
                    })
                    && self.coding.open()
            })
    }

    pub(super) fn sync_chat_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.coding.media.is_some() && !self.chat_preview_current() {
            self.close_chat_preview(window, cx);
        }
    }

    pub(super) fn close_chat_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let restore_focus = self.chat_preview_current();
        let Some(preview) = self.coding.media.take() else {
            return false;
        };
        match preview.content {
            Content::Image(image) => {
                for frame in image.render_images() {
                    cx.drop_image(frame.clone(), Some(window));
                }
            }
            Content::Player => self.stop_chat_playback(cx),
            _ => {}
        }
        if restore_focus
            && preview.focus.contains_focused(window, cx)
            && let Some(previous) = preview.previous
        {
            previous.focus(window, cx);
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn standalone_images_become_links_without_changing_samples_or_link_destinations() {
        let input = "Voilà ![Map](<my map.png>) ![](view.gif) [![Link](pic.png)](index.md) `![](sample.jpg)`";
        assert_eq!(
            image_links(input.into()),
            "Voilà [Map](<my map.png>) [Preview](view.gif) [![Link](pic.png)](index.md) `![](sample.jpg)`"
        );
    }

    #[test]
    fn only_direct_https_media_links_use_the_viewer() {
        for (link, expected) in [
            (
                "https://cdn.example.org/still.jpg?width=256",
                NoteAssetKind::Image,
            ),
            ("https://cdn.example.org/clip.MOV#t=2", NoteAssetKind::Video),
            ("https://cdn.example.org/voice.m4a", NoteAssetKind::Audio),
        ] {
            assert!(
                web_media(link).is_some_and(|(url, kind)| kind == expected && url.as_str() == link)
            );
        }
        for link in [
            "https://example.org/watch?id=file.mp4",
            "https://example.org/doc.pdf",
            "https://127.0.0.1/clip.mp4",
            "https://user@example.org/clip.mp4",
            "http://example.org/clip.mp4",
        ] {
            assert!(web_media(link).is_none());
        }
    }

    #[test]
    fn videos_stream_from_the_active_checkout_or_original_project_only() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = |name: &str| {
            let path = temp.path().join(name);
            fs::create_dir(&path).unwrap();
            Workspace::open(&path).unwrap()
        };
        let project = workspace("project");
        let checkout = workspace("checkout");
        let load = |path| {
            Target::Project(path).load(NoteAssetKind::Video, checkout.clone(), project.clone())
        };
        for root in [&project, &checkout] {
            let path = root.path().join("demo clip.mp4");
            File::create(&path)
                .unwrap()
                .set_len(40 * 1024 * 1024)
                .unwrap();
            let Loaded::Stream(url) = load("demo clip.mp4".into()).unwrap() else {
                panic!()
            };
            assert_eq!(url.to_file_path().unwrap(), path);
        }
        let outside = temp.path().join("private.mp4");
        fs::write(&outside, []).unwrap();
        assert!(load(outside.clone()).is_err());
        assert!(load("../private.mp4".into()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside, checkout.path().join("link.mp4")).unwrap();
            assert!(load("link.mp4".into()).is_err());
        }
    }
}
