#import <UIKit/UIKit.h>

typedef bool (*CanvasMagnify)(void *, double, double, double, bool, bool);

@interface CastleCanvasMagnify : NSObject <UIGestureRecognizerDelegate>
@property(nonatomic, weak) UIView *surface;
@property(nonatomic, strong) UIPinchGestureRecognizer *pinch;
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
    return (__bridge_retained void *)monitor;
}

void castle_canvas_magnify_stop(void *pointer) {
    if (!pointer) return;
    CastleCanvasMagnify *monitor = (__bridge_transfer CastleCanvasMagnify *)pointer;
    [monitor.pinch.view removeGestureRecognizer:monitor.pinch];
}

bool castle_is_phone(void) {
    return UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPhone;
}
