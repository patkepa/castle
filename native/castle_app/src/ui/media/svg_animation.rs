use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, Entity, ObjectFit, Pixels, RenderImage, StyledImage, Task, Window, canvas,
    div, img, prelude::*,
};

use super::{image_decode::DecodedImage, web_snapshot::open_svg};

const MAX_ACTIVE: usize = 3;
const MAX_CAPTURE_EDGE: u32 = 768;
const FRAME_INTERVAL: Duration = Duration::from_millis(67);
const UNCHANGED_INTERVAL: Duration = Duration::from_millis(200);
const VISIBILITY_TIMEOUT: Duration = Duration::from_millis(750);

thread_local! {
    static ACTIVE: Cell<usize> = const { Cell::new(0) };
}

struct CapturePermit;

impl CapturePermit {
    fn acquire() -> Option<Self> {
        ACTIVE.with(|active| {
            let count = active.get();
            if count >= MAX_ACTIVE {
                return None;
            }
            active.set(count + 1);
            Some(Self)
        })
    }
}

impl Drop for CapturePermit {
    fn drop(&mut self) {
        ACTIVE.with(|active| active.set(active.get() - 1));
    }
}

struct Animation {
    last_visible: Rc<Cell<Instant>>,
    frame: Option<Arc<RenderImage>>,
    running: bool,
    failed: bool,
    _task: Option<Task<()>>,
}

pub(super) fn render(
    image: &Arc<DecodedImage>,
    max_height: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let still = image.first();
    let resting = img(still.clone())
        .max_w_full()
        .when_some(max_height, |image, height| image.max_h(height));
    let Some(svg) = image.svg.as_ref().filter(|_| !cx.reduce_motion()) else {
        return resting.into_any_element();
    };
    let now = cx.background_executor().now();
    let state = window.use_keyed_state(("svg-animation", still.id.0), cx, |_, cx| {
        cx.on_release(|state: &mut Animation, cx| {
            if let Some(frame) = state.frame.take() {
                cx.drop_image(frame, None);
            }
        })
        .detach();
        Animation {
            last_visible: Rc::new(Cell::new(now)),
            frame: None,
            running: false,
            failed: false,
            _task: None,
        }
    });
    let animation = state.read(cx);
    if animation.failed {
        return resting.into_any_element();
    }

    let frame = animation.frame.clone();
    let visibility = animation.last_visible.clone();
    let should_start = !animation.running;
    let svg = svg.clone();
    let size = still.size(0);
    let (width, height) = capture_size(size.width.into(), size.height.into());
    let state = state.downgrade();
    // The still image supplies the layout so lowering the capture resolution never moves the note.
    div()
        .flex()
        .min_w_0()
        .max_w_full()
        .items_start()
        .child(
            div()
                .relative()
                .min_w_0()
                .max_w_full()
                .child(resting.when(frame.is_some(), |image| image.opacity(0.)))
                .when_some(frame, |container, frame| {
                    container.child(
                        img(frame)
                            .absolute()
                            .inset_0()
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    )
                })
                .child(
                    canvas(
                        move |bounds, window, cx| {
                            if !window.is_window_active()
                                || !window.content_mask().bounds.intersects(&bounds)
                            {
                                return;
                            }
                            visibility.set(cx.background_executor().now());
                            if should_start {
                                window.defer(cx, move |window, cx| {
                                    if let Some(state) = state.upgrade() {
                                        start(&state, svg, width, height, window, cx);
                                    }
                                });
                            }
                        },
                        |_, (), _, _| (),
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                ),
        )
        .into_any_element()
}

fn capture_size(width: u32, height: u32) -> (u32, u32) {
    let longest = width.max(height).max(MAX_CAPTURE_EDGE);
    (
        (width * MAX_CAPTURE_EDGE / longest).max(1),
        (height * MAX_CAPTURE_EDGE / longest).max(1),
    )
}

fn start(
    state: &Entity<Animation>,
    svg: Arc<[u8]>,
    width: u32,
    height: u32,
    window: &mut Window,
    cx: &mut App,
) {
    state.update(cx, |animation, cx| {
        if animation.running || animation.failed {
            return;
        }
        let Some(permit) = CapturePermit::acquire() else {
            return;
        };
        let state = cx.weak_entity();
        let last_visible = animation.last_visible.clone();
        let clock = cx.background_executor().clone();
        animation.running = true;
        animation._task = Some(window.spawn(cx, async move |cx| {
            let failed = if let Some((job, first)) = open_svg(&svg, width, height, &clock).await {
                let mut next = first;
                loop {
                    if clock.now().saturating_duration_since(last_visible.get())
                        > VISIBILITY_TIMEOUT
                    {
                        break false;
                    }
                    let delay = cx.update(|window, cx| {
                        state.update(cx, |state, cx| {
                            let changed = state
                                .frame
                                .as_ref()
                                .is_none_or(|frame| frame.as_bytes(0) != next.as_bytes(0));
                            if changed && let Some(previous) = state.frame.replace(next) {
                                cx.drop_image(previous, Some(window));
                            }
                            cx.notify();
                            if changed {
                                FRAME_INTERVAL
                            } else {
                                UNCHANGED_INTERVAL
                            }
                        })
                    });
                    let Ok(Ok(delay)) = delay else { break false };
                    clock.timer(delay).await;
                    if clock.now().saturating_duration_since(last_visible.get())
                        > VISIBILITY_TIMEOUT
                    {
                        break false;
                    }
                    let Some(frame) = job.frame(&clock).await else {
                        break true;
                    };
                    next = frame;
                }
            } else {
                true
            };
            drop(permit);
            let _ = cx.update(|window, cx| {
                state.update(cx, |state, cx| {
                    state.running = false;
                    state.failed = failed;
                    if let Some(frame) = state.frame.take() {
                        cx.drop_image(frame, Some(window));
                    }
                    cx.notify();
                })
            });
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_at_intrinsic_size_until_the_capture_limit() {
        assert_eq!(capture_size(320, 200), (320, 200));
        assert_eq!(capture_size(1600, 800), (768, 384));
        assert_eq!(capture_size(1, 2000), (1, 768));
    }

    #[test]
    fn caps_live_web_views_and_releases_capacity_on_drop() {
        let active = (0..MAX_ACTIVE)
            .map(|_| CapturePermit::acquire().unwrap())
            .collect::<Vec<_>>();
        assert!(CapturePermit::acquire().is_none());
        drop(active);
        assert!(CapturePermit::acquire().is_some());
    }
}
