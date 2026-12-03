#import <UIKit/UIKit.h>

typedef bool (*CanvasMagnify)(void *, double, double, double, bool, bool);

@interface CastleCanvasMagnify : NSObject <UIGestureRecognizerDelegate>
@property(nonatomic, weak) UIView *surface;
@property(nonatomic, strong) UIPinchGestureRecognizer *pinch;
@property(nonatomic, strong) UITapGestureRecognizer *zoomOut;
@property(nonatomic) void *context;
@property(nonatomic) CanvasMagnify magnify;
@end

@implementation CastleCanvasMagnify
- (BOOL)gestureRecognizerShouldBegin:(UIGestureRecognizer *)recognizer {
    UIView *surface = self.surface;
    if (!surface) return NO;
    CGPoint point = [recognizer locationInView:surface];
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

void *castle_canvas_magnify_start(UIView *view, void *context, CanvasMagnify magnify) {
    UIWindow *window = view.window;
    if (!window) return NULL;

    CastleCanvasMagnify *monitor = [CastleCanvasMagnify new];
    monitor.surface = view;
    monitor.context = context;
    monitor.magnify = magnify;
    monitor.pinch = [[UIPinchGestureRecognizer alloc] initWithTarget:monitor
        action:@selector(handlePinch:)];
    monitor.pinch.delegate = monitor;
    // GPUI's Metal view uses gestureRecognizerShouldBegin: for its edge swipe.
    // Attach to the window so that view hook does not reject the pinch.
    [window addGestureRecognizer:monitor.pinch];
    monitor.zoomOut = [[UITapGestureRecognizer alloc] initWithTarget:monitor
        action:@selector(handleZoomOut:)];
    monitor.zoomOut.numberOfTouchesRequired = 2;
    monitor.zoomOut.delegate = monitor;
    [window addGestureRecognizer:monitor.zoomOut];
    return (__bridge_retained void *)monitor;
}

void castle_canvas_magnify_stop(void *pointer) {
    if (!pointer) return;
    CastleCanvasMagnify *monitor = (__bridge_transfer CastleCanvasMagnify *)pointer;
    [monitor.pinch.view removeGestureRecognizer:monitor.pinch];
    [monitor.zoomOut.view removeGestureRecognizer:monitor.zoomOut];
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

#import <objc/message.h>
#import <objc/runtime.h>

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
