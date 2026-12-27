//! Attrea lives in the window, outside the document, canvas and chat history.
mod player;

use std::{
    fs,
    mem::{Discriminant, discriminant},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};

use gpui::{
    AnyElement, App, Context, Div, Entity, FontWeight, Image, ImageFormat, Img, Window, div, img,
    prelude::*, px, rgb,
};
use gpui_kit::component::button::{Button, ButtonVariants};

use super::CastleApp;
use crate::{route::Route, theme::MUTED};
use live2d_portrait::{
    Player,
    attrea::{AVATAR_PNG, Clip},
};
use player::AttreaView;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scene {
    Visit(Discriminant<Route>, Clip),
    Welcome,
    Thinking,
    Speaking,
}

pub(super) struct Attrea {
    pub(super) enabled: bool,
    player: Option<Entity<AttreaView>>,
    last_visit: Option<Scene>,
}

fn preference(cache: &Path) -> PathBuf {
    cache.join("desktop-state").join("attrea")
}

impl Attrea {
    pub(super) fn new(cache: &Path) -> Self {
        Self {
            enabled: fs::read_to_string(preference(cache)).as_deref().ok() != Some("off"),
            player: None,
            last_visit: None,
        }
    }

    pub(super) fn visit(&self, cx: &App) -> Option<Entity<AttreaView>> {
        self.player
            .as_ref()
            .filter(|player| matches!(player.read(cx).scene, Scene::Visit(..)))
            .cloned()
    }

    pub(super) fn chat_face(&self, cx: &App) -> AnyElement {
        if let Some(player) = &self.player
            && matches!(player.read(cx).scene, Scene::Thinking | Scene::Speaking)
        {
            return div()
                .size(px(32.))
                .flex_none()
                .child(player.clone())
                .into_any_element();
        }
        portrait(30.).into_any_element()
    }

    pub(super) fn welcome(&self, hint: &'static str, cx: &App) -> Div {
        let face = if let Some(player) = &self.player
            && player.read(cx).scene == Scene::Welcome
        {
            let player = player.clone();
            Button::new("greet-attrea")
                .debug_selector(|| "greet-attrea".into())
                .accessibility_label("Greet Attrea")
                .tooltip("Greet Attrea")
                .ghost()
                .size(px(128.))
                .p_0()
                .rounded_full()
                .child(player.clone())
                .on_click(move |_, _, cx| player.update(cx, AttreaView::greet))
                .into_any_element()
        } else {
            static STILL: LazyLock<Arc<gpui::RenderImage>> = LazyLock::new(|| {
                super::media::svg::rendered_frame(
                    Player::new(Clip::Idle)
                        .render(Duration::ZERO, 320, None)
                        .expect("valid portrait size")
                        .expect("idle loops"),
                )
            });
            img(STILL.clone())
                .size(px(128.))
                .flex_none()
                .into_any_element()
        };
        div()
            .debug_selector(|| "attrea-welcome".into())
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap_2()
            .py_4()
            .child(face)
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Attrea"),
            )
            .child(
                div()
                    .max_w(px(280.))
                    .text_sm()
                    .text_center()
                    .text_color(rgb(MUTED))
                    .child(hint),
            )
    }
}

pub(super) fn portrait(side: f32) -> Img {
    static FACE: LazyLock<Arc<Image>> =
        LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, AVATAR_PNG.to_vec())));
    img(FACE.clone()).size(px(side)).flex_none()
}

impl CastleApp {
    pub(super) fn set_attrea(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let path = preference(self.launcher.cache_root());
        if let Err(error) = fs::create_dir_all(path.parent().unwrap())
            .and_then(|_| fs::write(path, if enabled { "on" } else { "off" }))
        {
            self.show_context_feedback(format!("Couldn't save Show Attrea: {error}"), cx);
        }
        self.attrea.enabled = enabled;
        self.attrea.last_visit = None;
        cx.notify();
    }

    fn attrea_scene(&self) -> Option<Scene> {
        if self.library_state.snapshot().is_none()
            || self.library_state.error().is_some()
            || self.switching_library
            || self.library_chooser_visible
            || self.search_palette.is_some()
            || self.view_settings.open
            || self.close_prompt_open
            || self.library_context.is_some()
            || self.breadcrumb_menu.is_some()
            || self.library_creation.is_some()
            || self.cloud.is_some()
            || self.trash.is_some()
            || self
                .phone
                .as_ref()
                .is_some_and(|phone| phone.hides_attrea())
        {
            return None;
        }
        if self.chat_visible() || self.route == Route::AgentsChat {
            return self.ai_chat.attrea_scene();
        }
        if self.editor.is_some() || self.note_history_open || self.document_tabs.dragging_link() {
            return None;
        }
        let first = match self.route {
            Route::Library { .. } => Clip::Perch,
            Route::Note(_) => Clip::Right,
            Route::Canvas if self.canvas_busy() => return None,
            Route::Canvas if !self.board_open() => Clip::Left,
            Route::Canvas => Clip::Ceiling,
            Route::Code if self.code_needs_input() => return None,
            Route::Code => Clip::Breach,
            Route::Tasks => Clip::Caught,
            Route::Calendar { .. } => Clip::Ceiling,
            Route::RelationshipGraph => Clip::Left,
            Route::KnowledgeInsights => Clip::Breach,
            Route::SheetLibrary(_) => Clip::Right,
            Route::Sheet(_) => Clip::Sill,
            Route::AgentsChat | Route::NotFound => return None,
        };
        Some(Scene::Visit(discriminant(&self.route), first))
    }

    pub(super) fn sync_attrea(
        &mut self,
        fullscreen: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let scene = (self.attrea.enabled
            && !fullscreen
            && !cx.reduce_motion()
            && window.is_window_active())
        .then(|| self.attrea_scene())
        .flatten();
        if self
            .attrea
            .player
            .as_ref()
            .map(|player| player.read(cx).scene)
            == scene
        {
            return;
        }
        // Closing a menu or putting down a pen shouldn't replay the entrance.
        self.attrea.player = scene.map(|scene| {
            let delay = if matches!(scene, Scene::Visit(..)) {
                let repeat = self.attrea.last_visit.replace(scene) == Some(scene);
                if repeat {
                    player::REST
                } else {
                    Duration::from_millis(450)
                }
            } else {
                Duration::ZERO
            };
            let edge = self.metrics().attrea_size;
            cx.new(|cx| AttreaView::new(scene, edge, delay, cx))
        });
    }
}
