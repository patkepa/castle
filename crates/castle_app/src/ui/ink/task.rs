//! Prepare an editable task draft. Recognition is local and never edits ink.
use super::{Edit, Mark};
use crate::ui::CastleApp;
use gpui::{AppContext, Context, Window};

fn handwriting(marks: &[Mark]) -> Option<String> {
    let area = marks
        .iter()
        .map(Mark::bounds)
        .reduce(crate::ui::canvas::geometry::Rect::union)?;
    let (x, y, w, h) = (area.x - 12, area.y - 12, area.width + 24, area.height + 24);
    let scale = (1536. / w.max(h) as f64).min(4.);
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{x} {y} {w} {h}"><rect x="{x}" y="{y}" width="{w}" height="{h}" fill="white"/>"#,
        w as f64 * scale,
        h as f64 * scale
    );
    for mark in marks {
        mark.edited(&Edit::Recolor(0), (0., 0.), 1.)
            .write_svg(&mut svg);
    }
    svg.push_str("</svg>");
    Some(svg)
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
fn recognize(svg: String) -> Option<String> {
    unsafe extern "C" {
        fn castle_ink_text(png: *const u8, count: usize, out: *mut u8, capacity: usize) -> usize;
    }
    let png = crate::ui::media::svg::diagram_png(&svg).ok()?;
    let mut buffer = vec![0; 16384];
    // SAFETY: the synchronous bridge borrows the PNG, writes at most
    // capacity bytes of UTF-8 and retains neither pointer.
    let count =
        unsafe { castle_ink_text(png.as_ptr(), png.len(), buffer.as_mut_ptr(), buffer.len()) };
    String::from_utf8(buffer.get(..count)?.to_vec())
        .ok()
        .filter(|s| !s.trim().is_empty())
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
fn recognize(_: String) -> Option<String> {
    None
}

impl CastleApp {
    pub(in crate::ui::ink) fn task_from_ink(
        &mut self,
        marks: &[Mark],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(svg) = handwriting(marks) else {
            return;
        };
        let epoch = self.library_state.active_epoch();
        let route = self.route.clone();
        let text = cx.background_spawn(async move { recognize(svg) });
        self.show_context_feedback("Reading handwriting…", cx);
        cx.spawn_in(window, async move |view, cx| {
            let text = text.await;
            let _ = view.update_in(cx, |app, window, cx| {
                if app.library_state.active_epoch() != epoch || app.route != route {
                    return;
                }
                app.task_from_text(text.as_deref().unwrap_or_default(), "", window, cx);
                if text.is_none() {
                    app.show_context_feedback(
                        "Couldn’t read this handwriting. Enter a task title.",
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}
