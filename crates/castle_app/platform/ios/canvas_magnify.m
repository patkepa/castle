#import <UIKit/UIKit.h>
#import <objc/message.h>
#import <objc/runtime.h>

typedef bool (*CanvasMagnify)(void *, double, double, double, bool, bool);
// Finger position, movement (or release velocity), finger count and phase.
typedef bool (*CanvasPan)(void *, double, double, double, double, NSUInteger, int);

@interface CastleCanvasMagnify : NSObject <UIGestureRecognizerDelegate>
@property(nonatomic, weak) UIView *surface;
@property(nonatomic, strong) UIPinchGestureRecognizer *pinch;
@property(nonatomic, strong) UITapGestureRecognizer *zoomOut;
@property(nonatomic, strong) UIPanGestureRecognizer *pan;
@property(nonatomic) NSUInteger panTouches;
@property(nonatomic) void *context;
@property(nonatomic) CanvasMagnify magnify;
@property(nonatomic) CanvasPan panned;
@end

@implementation CastleCanvasMagnify
- (BOOL)gestureRecognizerShouldBegin:(UIGestureRecognizer *)recognizer {
    UIView *surface = self.surface;
    if (!surface) return NO;
    CGPoint point = [recognizer locationInView:surface];
    if (recognizer == self.pan) {
        return self.panned(self.context, point.x, point.y, 0, 0, recognizer.numberOfTouches, 0);
    }
    return self.magnify(self.context, point.x, point.y, 0, true, false);
}

// GPUI's own recognizers on the Metal view must not hold the zoom back.
- (BOOL)gestureRecognizer:(UIGestureRecognizer *)recognizer
    shouldRecognizeSimultaneouslyWithGestureRecognizer:(UIGestureRecognizer *)other {
    return YES;
}

// A two-finger tap zooms out around the fingers, as in Maps.
- (void)handleZoomOut:(UITapGestureRecognizer *)recognizer {
    UIView *surface = self.surface;
    if (!surface || recognizer.state != UIGestureRecognizerStateEnded) return;
    CGPoint point = [recognizer locationInView:surface];
    self.magnify(self.context, point.x, point.y, -1.0 / 3.0, true, true);
}

// Fingers pan in any direction, and with a pinch the pan follows their
// midpoint. Each step reports only the movement since the last, and a step
// where a finger lands or lifts moves nothing, so the midpoint jumping to the
// new set of fingers does not jump the surface.
- (void)handlePan:(UIPanGestureRecognizer *)recognizer {
    UIView *surface = self.surface;
    if (!surface) return;
    CGPoint point = [recognizer locationInView:surface];
    switch (recognizer.state) {
        case UIGestureRecognizerStateBegan:
        case UIGestureRecognizerStateChanged: {
            CGPoint moved = [recognizer translationInView:surface];
            [recognizer setTranslation:CGPointZero inView:surface];
            NSUInteger touches = recognizer.numberOfTouches;
            bool steady = recognizer.state == UIGestureRecognizerStateBegan
                || touches == self.panTouches;
            self.panTouches = touches;
            if (!steady) moved = CGPointZero;
            self.panned(self.context, point.x, point.y, moved.x, moved.y, touches, 1);
            break;
        }
        case UIGestureRecognizerStateEnded: {
            CGPoint velocity = [recognizer velocityInView:surface];
            self.panned(self.context, point.x, point.y, velocity.x, velocity.y, 0, 2);
            break;
        }
        default:
            self.panned(self.context, point.x, point.y, 0, 0, 0, 3);
            break;
    }
}

- (void)handlePinch:(UIPinchGestureRecognizer *)recognizer {
    UIView *surface = self.surface;
    if (!surface) return;
    CGPoint point = [recognizer locationInView:surface];
    UIGestureRecognizerState state = recognizer.state;
    bool ended = state == UIGestureRecognizerStateEnded
        || state == UIGestureRecognizerStateCancelled;
    self.magnify(self.context, point.x, point.y, recognizer.scale - 1, false, ended);
    recognizer.scale = 1;
}
@end

static IMP castle_metal_view_should_begin;

// UIKit asks every view under the touches, not only the recognizer's own
// view, whether a recognizer may begin. GPUI's Metal view answers with its
// back-swipe hook, which refuses anything no element claims as a back swipe,
// so it would veto the pinch. Castle's own recognizers skip that hook; their
// delegate still decides.
static BOOL castle_metal_view_gesture_should_begin(id self, SEL command,
    UIGestureRecognizer *recognizer) {
    if ([recognizer.delegate isKindOfClass:CastleCanvasMagnify.class]) return YES;
    return ((BOOL (*)(id, SEL, UIGestureRecognizer *))castle_metal_view_should_begin)(
        self, command, recognizer);
}

static void castle_let_magnify_begin(UIView *view) {
    if (castle_metal_view_should_begin) return;
    Method method = class_getInstanceMethod(object_getClass(view),
        @selector(gestureRecognizerShouldBegin:));
    castle_metal_view_should_begin = method_setImplementation(method,
        (IMP)castle_metal_view_gesture_should_begin);
}

void *castle_canvas_magnify_start(UIView *view, void *context, CanvasMagnify magnify,
    CanvasPan pan) {
    UIWindow *window = view.window;
    if (!window) return NULL;
    castle_let_magnify_begin(view);

    CastleCanvasMagnify *monitor = [CastleCanvasMagnify new];
    monitor.surface = view;
    monitor.context = context;
    monitor.magnify = magnify;
    monitor.panned = pan;
    monitor.pinch = [[UIPinchGestureRecognizer alloc] initWithTarget:monitor
        action:@selector(handlePinch:)];
    monitor.pinch.delegate = monitor;
    [window addGestureRecognizer:monitor.pinch];
    monitor.zoomOut = [[UITapGestureRecognizer alloc] initWithTarget:monitor
        action:@selector(handleZoomOut:)];
    monitor.zoomOut.numberOfTouchesRequired = 2;
    monitor.zoomOut.delegate = monitor;
    [window addGestureRecognizer:monitor.zoomOut];
    monitor.pan = [[UIPanGestureRecognizer alloc] initWithTarget:monitor
        action:@selector(handlePan:)];
    monitor.pan.maximumNumberOfTouches = 2;
    // Fingers only: a pointer on iPad keeps dragging cards and selections.
    monitor.pan.allowedTouchTypes = @[ @(UITouchTypeDirect) ];
    monitor.pan.delegate = monitor;
    [window addGestureRecognizer:monitor.pan];
    return (__bridge_retained void *)monitor;
}

void castle_canvas_magnify_stop(void *pointer) {
    if (!pointer) return;
    CastleCanvasMagnify *monitor = (__bridge_transfer CastleCanvasMagnify *)pointer;
    [monitor.pinch.view removeGestureRecognizer:monitor.pinch];
    [monitor.zoomOut.view removeGestureRecognizer:monitor.zoomOut];
    [monitor.pan.view removeGestureRecognizer:monitor.pan];
}

bool castle_is_phone(void) {
    return UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPhone;
}

// Which edge of the interface the phone's physical bottom edge lies along:
// 0 the bottom, 1 the left, 2 the right. The tab bar stays on that edge.
int castle_tab_bar_edge(void) {
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]) continue;
        switch (((UIWindowScene *)scene).effectiveGeometry.interfaceOrientation) {
            // The home button, or the home indicator, sits on the left.
            case UIInterfaceOrientationLandscapeLeft: return 1;
            case UIInterfaceOrientationLandscapeRight: return 2;
            default: return 0;
        }
    }
    return 0;
}

static Class castle_rotating_controller;

// Turns the interface without UIKit's animation, so the phone's tab bar and
// orb, which stay on its physical bottom edge, do not swing as it turns.
static void castle_turn_without_animation(id self, SEL command, CGSize size,
    id<UIViewControllerTransitionCoordinator> coordinator) {
    struct objc_super parent = {self, class_getSuperclass(castle_rotating_controller)};
    ((void (*)(struct objc_super *, SEL, CGSize, id))objc_msgSendSuper)(
        &parent, command, size, coordinator);
    [UIView setAnimationsEnabled:NO];
    [coordinator animateAlongsideTransition:nil
        completion:^(id<UIViewControllerTransitionCoordinatorContext> context) {
            [UIView setAnimationsEnabled:YES];
        }];
}

void castle_turn_without_animation_start(void) {
    if (castle_rotating_controller) return;
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]) continue;
        UIViewController *root = ((UIWindowScene *)scene).keyWindow.rootViewController;
        if (!root) continue;
        Class controller = object_getClass(root);
        SEL selector = @selector(viewWillTransitionToSize:withTransitionCoordinator:);
        Method inherited = class_getInstanceMethod(controller, selector);
        castle_rotating_controller = controller;
        class_addMethod(controller, selector, (IMP)castle_turn_without_animation,
            method_getTypeEncoding(inherited));
        return;
    }
}
