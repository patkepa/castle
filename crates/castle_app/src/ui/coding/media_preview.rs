//! The file inspector belongs to the selected chat and its current checkout.
mod changes;
pub(super) use changes::image_key;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod html;
mod view;

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, ensure};
use castle_runtime::coding::{Key, Workspace, git};
use gpui::{Context, FocusHandle, SharedString, Task, Window};
use percent_encoding::percent_decode_str;
use url::Url;

use super::{Activity, Attachment, CastleApp, Panel};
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

#[derive(Clone, PartialEq)]
enum Target {
    Project(PathBuf, NoteAssetKind),
    Html(PathBuf, String),
    Web(Url, NoteAssetKind),
    // Only images explicitly attached by the user can live outside the project.
    AttachedImage(PathBuf),
}

/// Give standalone Markdown images and bare file URLs clickable labels without
/// fetching anything. Leave code, existing links and the copyable answer alone.
pub(super) fn answer_links(text: SharedString) -> SharedString {
    use markdown::mdast::Node;
    use std::{ops::Range, sync::LazyLock};
    static FILE_URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"\bfile://(?:localhost)?/[^\s<>"'\x60()\[\]]+"#).unwrap()
    });

    fn visit(node: &Node, text: &str, edits: &mut Vec<(Range<usize>, String)>) {
        match node {
            Node::Link(_) | Node::LinkReference(_) => {}
            Node::Image(_) | Node::ImageReference(_) => {
                if let Some(position) = node.position() {
                    let start = position.start.offset;
                    if text[start..].starts_with("![]") {
                        edits.push((start..start + 3, "[Preview]".into()));
                    } else {
                        edits.push((start..start + 1, String::new()));
                    }
                }
            }
            Node::Text(_) => {
                let Some(position) = node.position() else {
                    return;
                };
                let offset = position.start.offset;
                for found in FILE_URL.find_iter(&text[offset..position.end.offset]) {
                    let url = found
                        .as_str()
                        .trim_end_matches(['.', ',', ';', ':', '!', '?']);
                    let start = offset + found.start();
                    edits.push((start..start + url.len(), format!("<{url}>")));
                }
            }
            _ => {
                if let Some(children) = node.children() {
                    for child in children {
                        visit(child, text, edits);
                    }
                }
            }
        }
    }

    if !text.contains("![") && !text.contains("file://") {
        return text;
    }
    let Ok(node) = markdown::to_mdast(&text, &markdown::ParseOptions::gfm()) else {
        return text;
    };
    let mut edits = Vec::new();
    visit(&node, &text, &mut edits);
    if edits.is_empty() {
        return text;
    }
    let mut result = text.to_string();
    for (range, replacement) in edits.into_iter().rev() {
        result.replace_range(range, &replacement);
    }
    result.into()
}

enum Content {
    Loading,
    Image(Arc<DecodedImage>),
    Player,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    Html(std::rc::Rc<html::Page>),
    Error(String),
}

pub(super) struct Preview {
    thread: Key,
    checkout: PathBuf,
    title: SharedString,
    target: Target,
    focus: FocusHandle,
    content: Content,
    zoomed: bool,
    // Closing a preview also cancels delivery of a pending load.
    _load: Task<()>,
}

fn preview_kind(path: &str) -> Option<NoteAssetKind> {
    NoteAssetKind::from_path(path).filter(|kind| *kind != NoteAssetKind::Document)
}

pub(super) fn is_html(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

fn web_media(href: &str) -> Option<(Url, NoteAssetKind)> {
    let url = web_url(href).filter(allowed_media_url)?;
    let kind = preview_kind(url.path())?;
    Some((url, kind))
}

enum Loaded {
    Image(Arc<DecodedImage>),
    Stream(Url),
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    Html(html::Document),
}

fn read_preview(path: &Path) -> Result<Vec<u8>> {
    const LIMIT: u64 = 32 * 1024 * 1024;
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "This file is too large to preview."
    );
    Ok(bytes)
}

impl Target {
    fn attachment(item: &Attachment) -> Option<Self> {
        match item {
            Attachment::Path(path) => Self::local(path, ""),
            Attachment::Image(path) => Some(Self::AttachedImage(path.clone())),
            _ => None,
        }
    }

    fn local(path: &Path, suffix: &str) -> Option<Self> {
        if is_html(path) {
            Some(Self::Html(path.into(), suffix.into()))
        } else {
            preview_kind(path.to_str()?).map(|kind| Self::Project(path.into(), kind))
        }
    }

    fn title(&self) -> SharedString {
        match self {
            Self::Project(path, _) | Self::Html(path, _) | Self::AttachedImage(path) => {
                path.file_name().unwrap_or_default().to_string_lossy()
            }
            Self::Web(url, _) => {
                let name = url.path().rsplit('/').next().unwrap_or_default();
                percent_decode_str(name).decode_utf8_lossy()
            }
        }
        .into_owned()
        .into()
    }

    fn media_kind(&self) -> Option<NoteAssetKind> {
        match self {
            Self::Web(_, kind) | Self::Project(_, kind) => Some(*kind),
            Self::AttachedImage(_) => Some(NoteAssetKind::Image),
            Self::Html(..) => None,
        }
    }

    fn load(self, place: Workspace, folder: Workspace) -> Result<Loaded> {
        let project_file = |path: &Path| {
            git::project_file(&place, path)
                .or_else(|error| git::project_file(&folder, path).map_err(|_| error))
                .context("Choose an existing file inside this project or its worktree.")
        };
        let image = match self {
            Self::Web(url, NoteAssetKind::Image) => {
                return load_web_picture(url)
                    .map(Loaded::Image)
                    .context("Couldn’t load this image.");
            }
            Self::Web(url, _) => return Ok(Loaded::Stream(url)),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Html(path, suffix) => {
                return html::Document::load(project_file(&path)?, &suffix).map(Loaded::Html);
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            Self::Html(..) => anyhow::bail!("HTML previews require a local agent."),
            Self::Project(path, NoteAssetKind::Image) => project_file(&path)?,
            Self::AttachedImage(path) => {
                ensure!(path.is_file(), "This image is unavailable.");
                path
            }
            Self::Project(path, _) => {
                // Let the player stream the file, regardless of its size.
                return Ok(Loaded::Stream(
                    Url::from_file_path(project_file(&path)?)
                        .ok()
                        .context("Invalid media path.")?,
                ));
            }
        };
        decode_image(read_preview(&image)?, None)
            .map(Loaded::Image)
            .context("Couldn’t decode this image.")
    }
}

impl CastleApp {
    pub(super) fn open_chat_file(
        &mut self,
        path: String,
        line: Option<usize>,
        suffix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = Target::local(Path::new(&path), suffix) {
            self.preview_media(target, window, cx);
        } else {
            self.close_chat_preview(window, cx);
            self.open_code_source(path, line, window, cx);
        }
    }

    /// A second click on a chip or removing it dismisses its own preview.
    pub(super) fn close_attachment_preview(
        &mut self,
        item: &Attachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .coding
            .media
            .as_ref()
            .is_some_and(|p| Target::attachment(item).as_ref() == Some(&p.target))
        {
            self.close_chat_preview(window, cx);
            return true;
        }
        let t = self.coding.current_mut();
        if let Attachment::Path(path) = item
            && super::source::is_markdown(path)
            && t.panel == Panel::Changes
            && t.repo
                .source
                .as_ref()
                .is_some_and(|s| Path::new(s.path.as_str()) == path)
        {
            t.repo.source = None;
            self.set_code_panel(Panel::None, window, cx);
            return true;
        }
        false
    }

    pub(super) fn preview_chat_attachment(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item @ (Attachment::Path(_) | Attachment::Image(_))) =
            self.coding.current().options.attachments.get(index)
        else {
            return false;
        };
        let item = item.clone();
        if self.close_attachment_preview(&item, window, cx) {
            return true;
        }
        if let Attachment::Path(path) = &item
            && super::source::is_markdown(path)
        {
            self.coding.current_mut().preview = None;
            self.open_chat_file(path.display().to_string(), None, "", window, cx);
            return true;
        }
        let Some(target) = Target::attachment(&item) else {
            return false;
        };
        self.preview_media(target, window, cx);
        true
    }

    pub(super) fn open_chat_url(
        &mut self,
        href: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((url, kind)) = web_media(href) {
            self.preview_media(Target::Web(url, kind), window, cx);
        } else {
            cx.open_url(href);
        }
    }

    fn preview_media(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        self.close_chat_preview(window, cx);
        let t = self.coding.current_mut();
        let (Some(place), Some(folder)) = (t.place().cloned(), t.folder.clone()) else {
            return;
        };
        let checkout = place.path().to_owned();
        let thread = t.key();
        t.panel = Panel::None;
        t.preview = None;
        let focus = cx.focus_handle();
        if t.waiting() {
            focus.focus(window, cx);
        } else {
            self.focus_thread_draft(window, cx);
        }
        let background = cx.background_executor().clone();
        let request = target.clone();
        let video = target.media_kind() == Some(NoteAssetKind::Video);
        let load = cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { request.load(place, folder) })
                .await;
            let _ = this.update_in(cx, |app, _window, cx| {
                if !app.chat_preview_current() {
                    return;
                }
                let content = match result {
                    Ok(Loaded::Image(image)) => Content::Image(image),
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    Ok(Loaded::Html(document)) => match html::Page::open(document, _window, cx) {
                        Ok(page) => Content::Html(page),
                        Err(error) => Content::Error(error.to_string()),
                    },
                    Ok(Loaded::Stream(url)) => {
                        if app.start_playback(PlaybackOwner::Chat, &url, video, cx) {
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
            title: target.title(),
            target,
            focus,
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
                            && t.panel == Panel::None
                            && !matches!(t.activity, Activity::Resuming | Activity::Archiving)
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
        if restore_focus && preview.focus.contains_focused(window, cx) {
            if self.coding.current().waiting() {
                self.coding.current().page_focus.focus(window, cx);
            } else {
                self.focus_thread_draft(window, cx);
            }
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
            answer_links(input.into()),
            "Voilà [Map](<my map.png>) [Preview](view.gif) [![Link](pic.png)](index.md) `![](sample.jpg)`"
        );
    }

    #[test]
    fn bare_file_urls_get_links_only_in_prose() {
        let input = "Open file:///tmp/a%20b.htm. [Page](file:///tmp/b.html) `file:///tmp/c.html`";
        assert_eq!(
            answer_links(input.into()),
            "Open <file:///tmp/a%20b.htm>. [Page](file:///tmp/b.html) `file:///tmp/c.html`"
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
            Target::Project(path, NoteAssetKind::Video).load(checkout.clone(), project.clone())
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
