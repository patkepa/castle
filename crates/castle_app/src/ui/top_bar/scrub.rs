//! A held finger can visit several apps in one pass. Let GPUI distinguish
//! the hold from a tap, a quick swipe or a scroll in Split View.

use super::{CastleApp, SidebarApp};
use gpui::{
    Context, Entity, HitboxBehavior, LongPressEvent, ScrollHandle, TouchPhase, canvas, prelude::*,
};

#[derive(Default)]
pub(super) struct Strip {
    pub(super) scroll: ScrollHandle,
    last: Option<SidebarApp>,
}

pub(super) fn target(
    app: SidebarApp,
    strip: Entity<Strip>,
    cx: &Context<CastleApp>,
) -> impl IntoElement + use<> {
    let owner = cx.entity();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hit, window, _| {
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                // Claim the hold before an icon's tooltip. Use the actual hit
                // targets, including the scroll clip and any covering panels.
                if !phase.capture() || !hit.is_hovered(window) {
                    return;
                }
                if event.phase == TouchPhase::Started {
                    if cx.has_active_drag() || !owner.read(cx).can_navigate_from_shell() {
                        return;
                    }
                    window.capture_long_press(&strip);
                    window.prevent_default();
                    cx.stop_propagation();
                    strip.update(cx, |strip, _| strip.last = Some(app));
                    return;
                }
                if !window.has_long_press_capture(&strip) {
                    return;
                }
                cx.stop_propagation();
                if event.phase == TouchPhase::Cancelled
                    || strip.read(cx).last.is_none_or(|last| last == app)
                {
                    return;
                }
                let accepted = owner.update(cx, |this, cx| {
                    this.can_navigate_from_shell()
                        && (SidebarApp::for_route(&this.route) == Some(app)
                            || this.open_app(app, window, cx))
                });
                // A save guard can refuse navigation. Don't send it more
                // destinations as the same finger keeps moving.
                strip.update(cx, |strip, _| strip.last = accepted.then_some(app));
            });
        },
    )
    .absolute()
    .inset_0()
}
