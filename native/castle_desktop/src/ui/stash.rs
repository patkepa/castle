use std::{collections::BTreeMap, sync::LazyLock};

use castle_runtime::{AppSnapshot, CastleCreation, CatalogNote};
use chrono::{DateTime, Local, NaiveDate, Utc};
use gpui::{
    ClipboardItem, Context, Div, Entity, FontWeight, MouseButton, SharedString, Stateful, Window,
    div, prelude::*, px, rgb,
};
use regex::Regex;
use url::Url;

use super::{
    CastleApp,
    actions::SubmitStashCapture,
    library::plural,
    library_creation::button,
    media::{PlayableVideo, VideoKind, web_url, youtube_link},
    note_placement::PlacementKind,
    playback::PROVIDER_PLAYBACK_AVAILABLE,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};

const PAGE_SIZE: usize = 24;
static INLINE_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)https?://[^\s<>]+").expect("inline web URL"));

pub(super) struct StashState {
    draft: Entity<TextInput>,
    busy: bool,
    feedback: Option<Result<&'static str, String>>,
    visible: usize,
    filter: String,
    actions: Option<String>,
    copied: Option<(&'static str, String)>,
}

impl StashState {
    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        let draft = cx.new(|cx| {
            TextInput::new(
                cx,
                TextInputKind::Editor,
                "Capture a thought, paste a link, or add Markdown…",
            )
        });
        cx.observe(&draft, |_, _, cx| cx.notify()).detach();
        Self {
            draft,
            busy: false,
            feedback: None,
            visible: PAGE_SIZE,
            filter: String::new(),
            actions: None,
            copied: None,
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
        self.draft.update(cx, |draft, cx| draft.clear(cx));
        self.busy = false;
        self.feedback = None;
        self.reset_list();
    }

    pub(super) fn set_filter(&mut self, query: &str) {
        let filter = query.trim().to_lowercase();
        if self.filter != filter {
            self.filter = filter;
            self.reset_list();
        }
    }

    pub(super) fn reset_list(&mut self) {
        self.visible = PAGE_SIZE;
        self.actions = None;
        self.copied = None;
    }
}

impl CastleApp {
    pub(super) fn dismiss_stash_actions(&mut self, cx: &mut Context<Self>) -> bool {
        if self.route.is_stash() && self.stash.actions.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    fn submit_stash_capture(
        &mut self,
        _: &SubmitStashCapture,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::Library { directory, .. } = &self.route else {
            return;
        };
        if !self.route.is_stash()
            || !directory.is_empty()
            || self.stash.busy
            || self.library_chooser_visible
            || self.search_palette.is_some()
        {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let draft = self.stash.draft.read(cx).text().to_owned();
        if draft.trim().is_empty() {
            return;
        }
        self.stash.busy = true;
        self.stash.feedback = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let capture = draft.clone();
            let result =
                background
                    .spawn(async move {
                        client.run_creation_action(CastleCreation::CaptureStash(capture))
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.stash.busy = false;
                this.stash.feedback = Some(match result {
                    Ok(_) => {
                        if this.stash.draft.read(cx).text() == draft {
                            this.stash.draft.update(cx, |draft, cx| draft.clear(cx));
                        }
                        Ok("Added to stash.")
                    }
                    Err(error) => Err(format!("{error:#}")),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_stash(
        &self,
        library: &AppSnapshot,
        folders: &[usize],
        notes: &[usize],
        root: bool,
        filtered: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut visible = self.stash.visible;
        let groups = group_by_day(notes.iter().map(|index| &library.notes[*index]));
        if let Some((note_id, video)) = self.playing_stash_video() {
            self.reconcile_stash_video_visibility(
                stash_video_visible(&groups, visible, note_id, video),
                cx,
            );
        }
        let remaining = notes.len().saturating_sub(visible);
        div()
            .id("stash-inbox")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .pt_4()
                    .pb_4()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(root && self.client.is_some(), |list| {
                        list.child(self.render_stash_composer(cx))
                    })
                    .when(!folders.is_empty(), |list| {
                        list.child(
                            div()
                                .border_t_1()
                                .border_l_1()
                                .border_color(rgb(LINE))
                                .children(folders.iter().map(|index| {
                                    self.folder_tile("stash", &library.folders[*index], false, cx)
                                        .into_any_element()
                                })),
                        )
                    })
                    .when(folders.is_empty() && notes.is_empty(), |list| {
                        list.child(if filtered {
                            self.empty_search().into_any_element()
                        } else {
                            self.empty_library().into_any_element()
                        })
                    })
                    .children(groups.into_iter().rev().filter_map(|(day, notes)| {
                        if visible == 0 {
                            return None;
                        }
                        let count = notes.len();
                        let show = count.min(visible);
                        visible -= show;
                        Some(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .py_2()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(day.format("%A, %-d %B %Y").to_string()),
                                        )
                                        .child(div().text_xs().text_color(rgb(MUTED)).child(
                                            format!("{count} {}", plural(count, "item", "items")),
                                        )),
                                )
                                .children(
                                    notes
                                        .into_iter()
                                        .take(show)
                                        .map(|note| self.render_stash_note(note, cx)),
                                ),
                        )
                    }))
                    .when(remaining > 0, |list| {
                        list.child(
                            div()
                                .id("stash-load-more")
                                .tab_index(0)
                                .cursor_pointer()
                                .p_3()
                                .flex()
                                .items_center()
                                .justify_between()
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(LINE))
                                .hover(|item| item.bg(rgb(HOVER)))
                                .focus(|item| item.bg(rgb(HOVER)))
                                .child(format!("Load {} more", PAGE_SIZE.min(remaining)))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child(format!("{remaining} remaining")),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stash.visible =
                                        this.stash.visible.saturating_add(PAGE_SIZE);
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }

    fn render_stash_composer(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let busy = self.stash.busy;
        let has_draft = !self.stash.draft.read(cx).text().trim().is_empty();
        div()
            .id("stash-composer")
            .key_context("CastleStashComposer")
            .on_action(cx.listener(Self::submit_stash_capture))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .border_1()
            .border_color(rgb(LINE))
            .rounded_sm()
            .bg(rgb(NAV))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Add to stash"),
            )
            .child(div().h(px(90.)).child(self.stash.draft.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("⌘ / Ctrl + Enter"),
                    )
                    .child(if busy || !has_draft {
                        div()
                            .px_2()
                            .py_1()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(if busy { "Adding…" } else { "Add item" })
                            .into_any_element()
                    } else {
                        button("stash-add-item", "Add item")
                            .bg(rgb(ACTIVE))
                            .text_color(rgb(ACCENT_HOVER))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_stash_capture(&SubmitStashCapture, window, cx)
                            }))
                            .into_any_element()
                    }),
            )
            .when_some(self.stash.feedback.as_ref(), |composer, result| {
                let (message, color) = match result {
                    Ok(message) => (message.to_string(), ACCENT_HOVER),
                    Err(message) => (message.clone(), DANGER),
                };
                composer.child(div().text_xs().text_color(rgb(color)).child(message))
            })
    }

    fn render_stash_note(&self, note: &CatalogNote, cx: &mut Context<Self>) -> Stateful<Div> {
        let content = stash_content(note);
        let id = note.id.clone();
        let menu_id = id.clone();
        let toggle_id = id.clone();
        let actions_open = self.stash.actions.as_ref() == Some(&id);
        let video = youtube_link(content);
        let preview = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap_2()
            .when(video.is_some(), |preview| {
                preview.child(
                    div()
                        .text_xs()
                        .text_color(rgb(ACCENT_HOVER))
                        .child("YouTube"),
                )
            })
            .children(content.lines().enumerate().map(|(index, line)| {
                let mut row = div()
                    .id(("stash-preview-line", index))
                    .flex()
                    .flex_wrap()
                    .min_w_0()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY));
                if line.trim().is_empty() {
                    return row.h(px(5.));
                }
                if let Some(url) = web_url(line) {
                    return row.child(stash_web_link(line.trim(), url, 0, cx));
                }
                let mut offset = 0;
                for link in INLINE_URL.find_iter(line) {
                    row = row.child(line[offset..link.start()].to_owned());
                    row = if let Some(url) = web_url(link.as_str()) {
                        row.child(stash_web_link(link.as_str(), url, link.start(), cx))
                    } else {
                        row.child(link.as_str().to_owned())
                    };
                    offset = link.end();
                }
                row.child(line[offset..].to_owned())
            }));

        div()
            .id(SharedString::from(format!("stash-note-{id}")))
            .border_1()
            .border_color(rgb(LINE))
            .rounded_sm()
            .bg(rgb(PANEL))
            .p_3()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.stash.actions = Some(menu_id.clone());
                    this.stash.copied = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(preview)
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .gap_1()
                            .child(button("open-stash-note", "Open note").on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.navigate(Route::Note(id.clone()), cx);
                                    this.focus_shell(window, cx);
                                },
                            )))
                            .child(
                                button("stash-note-actions", "Actions").on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.stash.actions = (this.stash.actions.as_ref()
                                            != Some(&toggle_id))
                                        .then(|| toggle_id.clone());
                                        this.stash.copied = None;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .when_some(
                video.filter(|_| PROVIDER_PLAYBACK_AVAILABLE),
                |card, video| {
                    if let Some(player) = self.render_stash_playback(&note.id, &video, cx) {
                        card.child(div().mt_3().child(player))
                    } else if let Some(url) = web_url(content) {
                        let poster = PlayableVideo {
                            url: url.clone(),
                            kind: VideoKind::YouTube(video.clone()),
                        };
                        let note_id = note.id.clone();
                        card.child(
                            div()
                                .mt_3()
                                .flex()
                                .flex_col()
                                .items_start()
                                .gap_2()
                                .child(self.render_playlist_poster(&poster, None, 200., cx))
                                .child(button("stash-play-video", "Play video").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if !this.start_stash_video(&note_id, &video, cx) {
                                            cx.open_url(url.as_str());
                                            cx.notify();
                                        }
                                    }),
                                )),
                        )
                    } else {
                        card
                    }
                },
            )
            .when(actions_open, |card| {
                card.child(self.render_stash_note_actions(note, cx))
            })
            .when_some(
                self.stash.copied.as_ref().filter(|(_, id)| id == &note.id),
                |card, (message, _)| {
                    card.child(
                        div()
                            .pt_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(*message),
                    )
                },
            )
    }

    fn render_stash_note_actions(&self, note: &CatalogNote, cx: &mut Context<Self>) -> Div {
        let source = note
            .source_file
            .strip_suffix(".md")
            .or_else(|| note.source_file.strip_suffix(".mdx"))
            .unwrap_or(&note.source_file);
        div()
            .mt_3()
            .pt_2()
            .border_t_1()
            .border_color(rgb(LINE))
            .flex()
            .flex_wrap()
            .gap_1()
            .children(
                [
                    (
                        "Copy Castle link",
                        format!("castle://app{}", note.route),
                        "Castle link copied",
                    ),
                    (
                        "Copy Obsidian link",
                        format!("[[{source}|{}]]", note.title),
                        "Obsidian link copied",
                    ),
                    ("Copy record ID", note.id.clone(), "Record ID copied"),
                ]
                .map(|(label, value, message)| {
                    let id = note.id.clone();
                    button(label, label).on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                        this.stash.actions = None;
                        this.stash.copied = Some((message, id.clone()));
                        cx.notify();
                    }))
                }),
            )
            .children(
                [
                    ("Move to library…", PlacementKind::Move),
                    ("Rename", PlacementKind::Rename),
                ]
                .map(|(label, kind)| {
                    let id = note.id.clone();
                    button(label, label).on_click(cx.listener(move |this, _, window, cx| {
                        this.dismiss_stash_actions(cx);
                        this.begin_note_placement(kind, id.clone(), window, cx);
                    }))
                }),
            )
    }
}

fn stash_web_link(
    raw: &str,
    url: Url,
    offset: usize,
    cx: &mut Context<CastleApp>,
) -> Stateful<Div> {
    let target = url.to_string();
    div()
        .id(("stash-web-link", offset))
        .tab_index(0)
        .cursor_pointer()
        .text_color(rgb(ACCENT_HOVER))
        .focus(|link| link.underline())
        .hover(|link| link.underline())
        .child(raw.to_owned())
        .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&target)))
}

fn stash_content(note: &CatalogNote) -> &str {
    note.preview
        .as_deref()
        .filter(|preview| !preview.is_empty())
        .unwrap_or(&note.excerpt)
}

fn stash_video_visible(
    groups: &BTreeMap<NaiveDate, Vec<&CatalogNote>>,
    visible: usize,
    note_id: &str,
    video: &str,
) -> bool {
    groups
        .iter()
        .rev()
        .flat_map(|(_, notes)| notes)
        .take(visible)
        .any(|note| {
            note.id == note_id && youtube_link(stash_content(note)).as_deref() == Some(video)
        })
}

fn group_by_day<'a>(
    notes: impl Iterator<Item = &'a CatalogNote>,
) -> BTreeMap<NaiveDate, Vec<&'a CatalogNote>> {
    let mut notes = notes
        .map(|note| (stash_timestamp(note), note))
        .collect::<Vec<_>>();
    notes.sort_by_key(|(timestamp, _)| std::cmp::Reverse(*timestamp));
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (timestamp, note) in notes {
        groups
            .entry(timestamp.with_timezone(&Local).date_naive())
            .or_default()
            .push(note);
    }
    groups
}

fn stash_timestamp(note: &CatalogNote) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(
        note.created_at
            .as_deref()
            .filter(|date| !date.is_empty())
            .unwrap_or(&note.modified_at),
    )
    .map_or(DateTime::UNIX_EPOCH, |date| date.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::library::note_search_text;

    fn note(id: &str, created: Option<&str>, modified: &str) -> CatalogNote {
        CatalogNote {
            id: id.into(),
            section: "stash".into(),
            section_label: "Stash".into(),
            relative_path: id.into(),
            source_file: format!("stash/{id}.md"),
            route: format!("/note/stash/{id}"),
            title: "Capture".into(),
            excerpt: "First line".into(),
            preview: Some("First line\nUnique phrase in the preview".into()),
            tags: Vec::new(),
            aliases: Vec::new(),
            status: String::new(),
            avatar_url: String::new(),
            created_at: created.map(str::to_owned),
            modified_at: modified.into(),
            content_path: String::new(),
            word_count: 7,
            reading_minutes: 1,
            pinned: false,
            sidebar: None,
        }
    }

    #[test]
    fn stash_uses_creation_time_then_modified_time_for_legacy_notes() {
        let created = note(
            "created",
            Some("2025-02-20T08:45:00Z"),
            "2026-03-01T10:00:00Z",
        );
        let later = note(
            "later",
            Some("2025-02-20T08:50:00Z"),
            "2026-03-01T10:00:00Z",
        );
        let legacy = note("legacy", None, "2024-12-10T00:00:00Z");
        let groups = group_by_day([&created, &legacy, &later].into_iter());
        let ids = groups
            .iter()
            .rev()
            .map(|(_, notes)| {
                notes
                    .iter()
                    .map(|note| note.id.as_str())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        assert_eq!(ids, vec![vec!["later", "created"], vec!["legacy"]]);
        assert!(note_search_text(&created).contains("unique phrase in the preview"));
    }

    #[test]
    fn stash_linkifies_web_links_and_recognizes_supported_youtube_urls() {
        assert!(web_url(" https://example.com/notes ").is_some());
        assert!(web_url("file:///var/report.md").is_none());
        assert!(web_url("javascript:alert(1)").is_none());
        assert!(web_url("https://example.com includes text").is_none());
        let id = "dQw4w9WgXcQ";
        for url in [
            format!("https://www.youtube.com/watch?v={id}"),
            format!("https://youtu.be/{id}"),
            format!("https://www.youtube-nocookie.com/embed/{id}"),
        ] {
            assert_eq!(youtube_link(&url).as_deref(), Some(id));
        }
        assert!(youtube_link(&format!("https://youtu.be.example.com/{id}")).is_none());
        assert!(youtube_link("https://www.youtube.com/watch?v=short").is_none());
    }

    #[test]
    fn keeps_an_embed_only_while_the_same_capture_and_video_are_on_the_page() {
        let newer = note("newer", None, "2025-02-20T08:50:00Z");
        let mut capture = note("capture", None, "2025-02-19T08:50:00Z");
        capture.preview = Some("https://youtu.be/dQw4w9WgXcQ".into());
        let groups = group_by_day([&newer, &capture].into_iter());
        assert!(stash_video_visible(&groups, 2, "capture", "dQw4w9WgXcQ"));
        assert!(!stash_video_visible(&groups, 1, "capture", "dQw4w9WgXcQ"));
        assert!(!stash_video_visible(&groups, 2, "capture", "abcde123456"));
        let filtered = group_by_day([&newer].into_iter());
        assert!(!stash_video_visible(&filtered, 2, "capture", "dQw4w9WgXcQ"));
    }
}
