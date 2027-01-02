//! An opt-in Apple Pencil stream for a drawing surface. Only a stroke
//! claimed on contact bypasses GPUI's normal tap and scroll recognizer.
use super::{IosWindowState, MetalView, touch_force, touch_id, touch_phase};
use gpui::{Pixels, PlatformInput, Point, TouchEvent, TouchId, TouchPhase, Window, point, px};
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::ProtocolObject,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSSet};
use objc2_ui_kit::{
    UIDevice, UIEvent, UIHoverGestureRecognizer, UIPencilHoverPose, UIPencilInteraction,
    UIPencilInteractionDelegate, UIPencilInteractionPhase, UIPencilInteractionSqueeze,
    UIPencilInteractionTap, UIPencilPreferredAction as Action, UISelectionFeedbackGenerator,
    UITouch, UITouchType, UIUserInterfaceIdiom, UIView,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

#[derive(Clone, Copy)]
pub struct Sample {
    pub position: Point<Pixels>,
    pub force: Option<f32>,
    /// Direction of the nib in view coordinates, including barrel roll.
    pub angle: f32,
    pub altitude: f32,
    pub index: Option<usize>,
}

impl Sample {
    fn new(touch: &UITouch, view: &UIView) -> Self {
        let p = touch.preciseLocationInView(Some(view));
        Self {
            position: point(px(p.x as f32), px(p.y as f32)),
            force: touch_force(touch),
            angle: (touch.azimuthAngleInView(Some(view)) + touch.rollAngle()) as f32,
            altitude: touch.altitudeAngle() as f32,
            index: touch
                .estimationUpdateIndex()
                .map(|n| n.unsignedIntegerValue()),
        }
    }
}

pub enum Event {
    Touch(TouchPhase, Sample),
    Correction(Sample),
    Hover(Option<Sample>),
    Action(Action, Option<Point<Pixels>>),
}

#[derive(Default)]
pub(super) struct Target(RefCell<Weak<Interaction>>);

type Squeeze = dyn Fn(TouchPhase, f64);

#[derive(Default)]
struct Listeners {
    drawing: RefCell<Weak<Handler>>,
    squeeze: RefCell<Option<Weak<Squeeze>>>,
}

impl Target {
    pub(super) fn get(&self) -> Option<Rc<Handler>> {
        self.0
            .borrow()
            .upgrade()?
            .delegate
            .ivars()
            .drawing
            .borrow()
            .upgrade()
    }
}

pub(super) struct Handler {
    claimed: Cell<Option<TouchId>>,
    finger: Cell<Option<TouchId>>,
    actions_enabled: Cell<bool>,
    send: Box<dyn Fn(Event) -> bool>,
}

impl Handler {
    pub(super) fn drawing(&self) -> bool {
        self.claimed.get().is_some()
    }

    /// Let the drawing surface own the nib preview over its page. Outside it
    /// the same Pencil can point at ordinary controls.
    pub(super) fn hover(&self, hover: &UIHoverGestureRecognizer, show: bool) -> bool {
        (self.send)(Event::Hover(show.then(|| {
            let view = hover.view();
            let p = hover.locationInView(view.as_deref());
            Sample {
                position: point(px(p.x as f32), px(p.y as f32)),
                angle: (hover.azimuthAngleInView(view.as_deref()) + hover.rollAngle()) as f32,
                altitude: hover.altitudeAngle() as f32,
                force: None,
                index: None,
            }
        })))
    }

    pub(super) fn handle(
        &self,
        window: &IosWindowState,
        touch: &UITouch,
        event: Option<&UIEvent>,
    ) -> bool {
        let phase = touch_phase(touch);
        let id = touch_id(touch);
        if touch.r#type() != UITouchType::Pencil {
            if self.claimed.get().is_some() {
                return true;
            }
            if phase == TouchPhase::Started && self.finger.get().is_none() {
                self.finger.set(Some(id));
            } else if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled)
                && self.finger.get() == Some(id)
            {
                self.finger.set(None);
            }
            return false;
        }
        let view = &window.view;
        if phase == TouchPhase::Started {
            // GPUI tracks a single primary touch. Cancel an earlier palm
            // contact before starting the stroke so its lift cannot end it.
            if let Some(finger) = self.finger.take() {
                let cancel = TouchEvent {
                    id: finger,
                    phase: TouchPhase::Cancelled,
                    position: window.mouse_position.get(),
                    ..TouchEvent::default()
                };
                window.handle_keyboard_dismiss_touch(&cancel);
                window
                    .input_callback
                    .with(|send| send(PlatformInput::Touch(cancel)));
            }
            if !(self.send)(Event::Touch(phase, Sample::new(touch, view))) {
                return false;
            }
            self.claimed.set(Some(id));
            return true;
        }
        if self.claimed.get() != Some(id) {
            return false;
        }
        if phase == TouchPhase::Moved
            && let Some(samples) = event.and_then(|e| e.coalescedTouchesForTouch(touch))
            && !samples.is_empty()
        {
            // The final sample already represents the original touch.
            for sample in &samples {
                (self.send)(Event::Touch(phase, Sample::new(&sample, view)));
            }
        } else {
            (self.send)(Event::Touch(phase, Sample::new(touch, view)));
        }
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.claimed.set(None);
        }
        true
    }

    pub(super) fn corrections(&self, view: &UIView, touches: &NSSet<UITouch>) {
        if self.claimed.get().is_some() {
            for touch in touches {
                if touch.r#type() == UITouchType::Pencil {
                    (self.send)(Event::Correction(Sample::new(&touch, view)));
                }
            }
        }
    }
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "GPUIPencilDelegate"]
    #[ivars = Listeners]
    struct Delegate;

    // SAFETY: UIKit delivers these delegate methods on the main thread.
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl UIPencilInteractionDelegate for Delegate {
        #[unsafe(method(pencilInteraction:didReceiveSqueeze:))]
        fn squeeze(&self, interaction: &UIPencilInteraction, squeeze: &UIPencilInteractionSqueeze) {
            let action = UIPencilInteraction::preferredSqueezeAction(self.mtm());
            let drawing = self
                .ivars()
                .drawing
                .borrow()
                .upgrade()
                .is_some_and(|handler| handler.actions_enabled.get());
            if drawing && squeeze.phase() == UIPencilInteractionPhase::Ended {
                self.act(interaction, action, squeeze.hoverPose());
            }
            let send = self
                .ivars()
                .squeeze
                .borrow()
                .as_ref()
                .and_then(Weak::upgrade);
            if let Some(send) = send {
                let phase = match squeeze.phase() {
                    UIPencilInteractionPhase::Changed => return,
                    // Drawing may have started while a squeeze was held.
                    _ if drawing
                        || matches!(action, Action::Ignore | Action::RunSystemShortcut) =>
                    {
                        TouchPhase::Cancelled
                    }
                    UIPencilInteractionPhase::Began => TouchPhase::Started,
                    UIPencilInteractionPhase::Ended => TouchPhase::Ended,
                    UIPencilInteractionPhase::Cancelled => TouchPhase::Cancelled,
                    _ => return,
                };
                send(phase, squeeze.timestamp());
            }
        }

        #[unsafe(method(pencilInteraction:didReceiveTap:))]
        fn tap(&self, interaction: &UIPencilInteraction, tap: &UIPencilInteractionTap) {
            self.act(
                interaction,
                UIPencilInteraction::preferredTapAction(self.mtm()),
                tap.hoverPose(),
            );
        }
    }
);

impl Delegate {
    fn act(
        &self,
        interaction: &UIPencilInteraction,
        action: Action,
        pose: Option<Retained<UIPencilHoverPose>>,
    ) {
        use objc2_ui_kit::UIInteraction;
        let Some(handler) = self.ivars().drawing.borrow().upgrade() else {
            return;
        };
        if !handler.actions_enabled.get()
            || handler.claimed.get().is_some()
            || matches!(action, Action::Ignore | Action::RunSystemShortcut)
        {
            return;
        }
        let location = pose.map(|pose| pose.location());
        let at = location.map(|p| point(px(p.x as f32), px(p.y as f32)));
        if (handler.send)(Event::Action(action, at))
            && let Some(view) = interaction.view()
        {
            let feedback = UISelectionFeedbackGenerator::feedbackGeneratorForView(&view);
            if let Some(p) = location {
                feedback.selectionChangedAtLocation(p);
            } else {
                feedback.selectionChanged();
            }
        }
    }
}

pub(in crate::ios) fn ipad() -> Option<objc2::MainThreadMarker> {
    let mtm = gpui_platform_apple::main_thread_marker()?;
    (UIDevice::currentDevice(mtm).userInterfaceIdiom() == UIUserInterfaceIdiom::Pad).then_some(mtm)
}

pub fn prefers_pencil_only() -> bool {
    ipad().is_some_and(UIPencilInteraction::prefersPencilOnlyDrawing)
}

// Share one UIKit interaction per view. Only the drawing subscription
// participates in touch, hover and correction delivery.
pub struct Subscription {
    _interaction: Rc<Interaction>,
    handler: Rc<Handler>,
}

impl Subscription {
    /// An idle surface can listen for hover and contact while leaving
    /// squeezes available to other interactions, such as dictation.
    pub fn set_actions_enabled(&self, enabled: bool) {
        self.handler.actions_enabled.set(enabled);
    }
}

pub struct SqueezeSubscription {
    _interaction: Rc<Interaction>,
    _send: Rc<Squeeze>,
}

struct Interaction {
    view: Retained<MetalView>,
    delegate: Retained<Delegate>,
    interaction: Retained<UIPencilInteraction>,
}

impl Drop for Interaction {
    fn drop(&mut self) {
        self.view
            .removeInteraction(ProtocolObject::from_ref(&*self.interaction));
    }
}

pub fn listen(window: &Window, send: impl Fn(Event) -> bool + 'static) -> Option<Subscription> {
    let interaction = interaction(window)?;
    let handler = Rc::new(Handler {
        claimed: Cell::new(None),
        finger: Cell::new(None),
        actions_enabled: Cell::new(true),
        send: Box::new(send),
    });
    interaction
        .delegate
        .ivars()
        .drawing
        .replace(Rc::downgrade(&handler));
    Some(Subscription {
        _interaction: interaction,
        handler,
    })
}

/// Delivers squeeze boundaries with UIKit timestamps in seconds outside drawing mode.
pub fn listen_squeeze(
    window: &Window,
    send: impl Fn(TouchPhase, f64) + 'static,
) -> Option<SqueezeSubscription> {
    let interaction = interaction(window)?;
    let send: Rc<Squeeze> = Rc::new(send);
    interaction
        .delegate
        .ivars()
        .squeeze
        .replace(Some(Rc::downgrade(&send)));
    Some(SqueezeSubscription {
        _interaction: interaction,
        _send: send,
    })
}

fn interaction(window: &Window) -> Option<Rc<Interaction>> {
    let mtm = ipad()?;
    let RawWindowHandle::UiKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    let mut result = None;
    super::super::application::current_platform()?
        .application
        .with_windows(|window| {
            if Retained::as_ptr(&window.view).cast_mut().cast() == handle.ui_view.as_ptr() {
                let existing = window.pencil.0.borrow().upgrade();
                result = Some(existing.unwrap_or_else(|| {
                    let interaction = Rc::new(attach(window.view.clone(), mtm));
                    window.pencil.0.replace(Rc::downgrade(&interaction));
                    interaction
                }));
            }
        });
    result
}

fn attach(view: Retained<MetalView>, mtm: objc2::MainThreadMarker) -> Interaction {
    let delegate = Delegate::alloc(mtm).set_ivars(Listeners::default());
    // SAFETY: The subclass inherits NSObject's initializer, with ivars already set.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    let interaction = UIPencilInteraction::initWithDelegate(
        UIPencilInteraction::alloc(mtm),
        ProtocolObject::from_ref(&*delegate),
    );
    view.addInteraction(ProtocolObject::from_ref(&*interaction));
    Interaction {
        view,
        delegate,
        interaction,
    }
}
