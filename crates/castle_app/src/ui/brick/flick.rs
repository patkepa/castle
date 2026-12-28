//! A changed heading runs briefly through the Castle typefaces. Keep its
//! original text layout, including line breaks and the accessible text.

use std::time::Duration;

use gpui::{
    App, FontWeight, IntoElement, RenderOnce, SharedString, StyledText, TextAlign, Window, canvas,
    div, prelude::*,
};
use unicode_segmentation::UnicodeSegmentation;

use super::Glitch;
use crate::theme::{TITLE_FONT, UI_FONT};

const BEAT: Duration = Duration::from_millis(42);

#[derive(IntoElement)]
pub(in crate::ui) struct Heading(SharedString);

pub(in crate::ui) fn heading(text: impl Into<SharedString>) -> Heading {
    Heading(text.into())
}

// Each letter settles a little later than the previous one.
fn face(index: usize, total: usize, t: f32, beat: usize) -> Option<(&'static str, FontWeight)> {
    let end = 0.25 + 0.75 * (index + 1) as f32 / total as f32;
    if t >= end {
        return None;
    }
    match (index * 7 + beat * 3 + index * beat + 1) % 5 {
        0 => None,
        1 => Some((UI_FONT, FontWeight::NORMAL)),
        2 => Some((UI_FONT, FontWeight::MEDIUM)),
        3 => Some((UI_FONT, FontWeight::SEMIBOLD)),
        _ => Some((TITLE_FONT, FontWeight::BOLD)),
    }
}

impl RenderOnce for Heading {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = self.0;
        let amount = Glitch::current(cx).amount();
        let now = cx.background_executor().now();
        let enabled = amount > 0. && window.is_window_active();
        let start =
            window.use_keyed_state((text.clone(), 0usize), cx, |_, _| enabled.then_some(now));
        let Some(start) = *start.read(cx) else {
            return text.into_any_element();
        };
        let elapsed = now.duration_since(start);
        // Finish with the white's short trip between neighboring rows.
        let t = elapsed.as_secs_f32() / (0.12 + 0.08 * amount);
        if !enabled || t >= 1. {
            return text.into_any_element();
        }
        let beat = (elapsed.as_millis() / BEAT.as_millis()) as usize;
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let letters = text.grapheme_indices(true).take(64).collect::<Vec<_>>();
        let mut runs = Vec::new();
        let mut changed = Vec::new();
        let mut from = 0;
        for (i, &(offset, letter)) in letters.iter().enumerate() {
            // Keep complex shaping, joined scripts and emoji intact.
            if !letter
                .chars()
                .all(|c| c.is_alphanumeric() && c <= '\u{024f}')
            {
                continue;
            }
            let Some((family, weight)) = face(i, letters.len(), t, beat) else {
                continue;
            };
            if from < offset {
                runs.push(style.to_run(offset - from));
            }
            let mut slot = style.to_run(letter.len());
            slot.color = gpui::transparent_black();
            runs.push(slot);
            from = offset + letter.len();
            let mut run = style.to_run(letter.len());
            run.font = gpui::font(family);
            run.font.weight = weight;
            changed.push((offset, SharedString::from(letter.to_owned()), run));
        }
        if changed.is_empty() {
            return text.into_any_element();
        }
        if from < text.len() {
            runs.push(style.to_run(text.len() - from));
        }
        window.request_animation_frame();
        let original = StyledText::new(text).with_runs(runs);
        let layout = original.layout().clone();
        let overlay = canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                for (offset, letter, run) in changed {
                    if let Some(at) = layout.position_for_index(offset) {
                        let line = window.text_system().shape_line(letter, size, &[run], None);
                        let _ =
                            line.paint(at, layout.line_height(), TextAlign::Left, None, window, cx);
                    }
                }
            },
        );
        div()
            .relative()
            .child(original)
            .child(overlay.absolute().inset_0())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn heading_returns_to_its_original_face_from_left_to_right() {
        assert!(face(0, 10, 0.5, 1).is_none());
        assert!(face(9, 10, 0.5, 2).is_some());
        assert!((0..10).all(|i| face(i, 10, 1., 7).is_none()));
    }
}
