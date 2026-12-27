#import <UIKit/UIKit.h>

// Phase 0 asks whether Castle can navigate. Only release (3) returns a
// signed departure offset, and only when navigation actually succeeded.
typedef double (*AppSwipe)(void *, int, double, double);

@interface CastleAppSwipe : NSObject <UIGestureRecognizerDelegate>
@property(nonatomic, strong) UIPanGestureRecognizer *pan;
@property(nonatomic, strong) UIView *snapshot;
@property(nonatomic) CGFloat barHeight;
@property(nonatomic) void *context;
@property(nonatomic) AppSwipe swipe;
@end

@implementation CastleAppSwipe
- (BOOL)gestureRecognizerShouldBegin:(UIPanGestureRecognizer *)pan {
    CGPoint delta = [pan translationInView:pan.view];
    return pan.numberOfTouches == 3 && fabs(delta.x) > 1.4 * fabs(delta.y)
        && self.swipe(self.context, 0, 0, 0);
}

- (void)handlePan:(UIPanGestureRecognizer *)pan {
    UIView *view = pan.view;
    CGFloat dx = [pan translationInView:view].x;
    switch (pan.state) {
        case UIGestureRecognizerStateBegan:
            // Keep the old Metal frame for departure without running two
            // live workspaces or reading pixels back from the GPU.
            if (!UIAccessibilityIsReduceMotionEnabled()) {
                self.snapshot = [view snapshotViewAfterScreenUpdates:NO];
            }
            self.swipe(self.context, 1, dx, 0);
            break;
        case UIGestureRecognizerStateChanged:
            self.swipe(self.context, 2, dx, 0);
            break;
        case UIGestureRecognizerStateEnded: {
            CGFloat speed = [pan velocityInView:view].x;
            CGFloat offset = self.swipe(self.context, 3, dx, speed);
            UIView *snapshot = self.snapshot;
            self.snapshot = nil;
            if (!offset || !snapshot || UIAccessibilityIsReduceMotionEnabled()) return;

            // Leave the live top bar and its selection indicator in place.
            CGRect frame = UIEdgeInsetsInsetRect(view.bounds, view.safeAreaInsets);
            frame.origin.y += self.barHeight;
            frame.size.height -= self.barHeight;
            UIView *outgoing = [[UIView alloc] initWithFrame:frame];
            outgoing.userInteractionEnabled = NO;
            outgoing.clipsToBounds = YES;
            snapshot.frame = CGRectOffset(view.bounds, -frame.origin.x, -frame.origin.y);
            [outgoing addSubview:snapshot];
            [view addSubview:outgoing];
            outgoing.transform = CGAffineTransformMakeTranslation(offset, 0);
            CGFloat end = copysign(view.bounds.size.width, offset);
            [UIView animateWithDuration:0.30 delay:0 usingSpringWithDamping:1
                initialSpringVelocity:MAX(0, speed / (end - offset))
                options:UIViewAnimationOptionAllowUserInteraction
                animations:^{ outgoing.transform = CGAffineTransformMakeTranslation(end, 0); }
                completion:^(__unused BOOL finished) { [outgoing removeFromSuperview]; }];
            break;
        }
        default:
            self.snapshot = nil;
            self.swipe(self.context, 4, dx, 0);
            break;
    }
}
@end

void *castle_app_swipe_start(UIView *view, double barHeight, void *context, AppSwipe swipe) {
    CastleAppSwipe *monitor = [CastleAppSwipe new];
    monitor.context = context;
    monitor.swipe = swipe;
    monitor.barHeight = barHeight;
    monitor.pan = [[UIPanGestureRecognizer alloc] initWithTarget:monitor action:@selector(handlePan:)];
    monitor.pan.minimumNumberOfTouches = 3;
    monitor.pan.maximumNumberOfTouches = 3;
    monitor.pan.allowedTouchTypes = @[ @(UITouchTypeDirect) ];
    monitor.pan.delegate = monitor;
    [view addGestureRecognizer:monitor.pan];
    return (__bridge_retained void *)monitor;
}

void castle_app_swipe_stop(void *pointer) {
    CastleAppSwipe *monitor = (__bridge_transfer CastleAppSwipe *)pointer;
    [monitor.pan removeTarget:monitor action:NULL];
    [monitor.pan.view removeGestureRecognizer:monitor.pan];
}
