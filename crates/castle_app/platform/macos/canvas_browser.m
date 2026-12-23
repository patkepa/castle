#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

// Clip the native page without changing its layout viewport as it leaves the board.
@interface CastleBrowserClip : NSView
@end
@implementation CastleBrowserClip
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point {
    NSView *hit = [super hitTest:point];
    return hit == self ? nil : hit;
}
@end

void castle_browser_place(void *raw, double x, double y, double w, double h,
                          double cx, double cy, double cw, double ch,
                          double width, double height) {
    NSView *page = (__bridge NSView *)raw;
    NSView *clip = page.superview;
    if (![clip isKindOfClass:CastleBrowserClip.class]) {
        NSView *host = clip;
        clip = [[CastleBrowserClip alloc] initWithFrame:NSZeroRect];
        clip.autoresizesSubviews = NO;
        clip.wantsLayer = YES;
        clip.layer.masksToBounds = YES;
        clip.autoresizingMask = host.isFlipped ? NSViewMaxYMargin : NSViewMinYMargin;
        [host addSubview:clip];
        page.autoresizingMask = NSViewNotSizable;
        [clip addSubview:page];
    }
    NSView *host = clip.superview;
    clip.frame = NSMakeRect(cx, host.isFlipped ? cy : NSHeight(host.bounds) - cy - ch, cw, ch);
    // AppKit transforms both drawing and hit testing. Keep WebKit's layout
    // viewport unchanged even when only part of the card is on screen.
    CGFloat sx = width / w, sy = height / h;
    clip.bounds = NSMakeRect((cx - x) * sx, (cy - y) * sy, cw * sx, ch * sy);
    NSRect layout = NSMakeRect(0, 0, width, height);
    if (!NSEqualRects(page.frame, layout)) page.frame = layout;
}

void castle_browser_release_focus(void *raw) {
    NSView *page = (__bridge NSView *)raw;
    NSResponder *responder = page.window.firstResponder;
    if ([responder isKindOfClass:NSView.class] && [(NSView *)responder isDescendantOf:page]) {
        [page.window makeFirstResponder:page.superview.superview];
    }
}

void castle_browser_detach(void *raw) {
    NSView *page = (__bridge NSView *)raw;
    NSView *clip = page.superview;
    if ([clip isKindOfClass:CastleBrowserClip.class]) {
        [clip removeFromSuperview];
    }
}
