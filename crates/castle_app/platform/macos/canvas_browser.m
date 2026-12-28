#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>

// A sibling of the web view, outside the page's DOM and its snapshots.
// Only its bounds change while scrolling. Clicks pass through to WebKit.
@interface CastleBrowserInk : NSView
@property(nonatomic, copy) NSArray<NSDictionary *> *strokes;
@end

static CGPoint inkPoint(NSArray<NSNumber *> *pair) {
    return CGPointMake(pair[0].doubleValue, pair[1].doubleValue);
}

static CGPoint toward(CGPoint p, CGPoint q, CGFloat width) {
    CGFloat dx = q.x - p.x, dy = q.y - p.y;
    CGFloat scale = fmin(0.5, width / hypot(dx, dy));
    return CGPointMake(p.x + dx * scale, p.y + dy * scale);
}

@implementation CastleBrowserInk
- (BOOL)isFlipped { return YES; }
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (void)drawRect:(NSRect)dirty {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGContextSetLineCap(ctx, kCGLineCapRound);
    CGContextSetLineJoin(ctx, kCGLineJoinRound);
    for (NSDictionary *stroke in self.strokes) {
        NSArray *points = stroke[@"points"];
        NSUInteger color = [stroke[@"color"] unsignedIntegerValue];
        CGFloat width = [stroke[@"width"] doubleValue];
        NSColor *ink = [NSColor colorWithSRGBRed:((color >> 16) & 255) / 255.
                                           green:((color >> 8) & 255) / 255.
                                            blue:(color & 255) / 255.
                                           alpha:[stroke[@"alpha"] doubleValue]];
        [ink set];
        NSArray *contours = stroke[@"contours"];
        if (contours.count) {
            CGContextBeginPath(ctx);
            for (NSArray *ring in contours) {
                CGPoint first = inkPoint(ring.firstObject);
                CGContextMoveToPoint(ctx, first.x, first.y);
                for (NSUInteger i = 1; i < ring.count; ++i) {
                    CGPoint p = inkPoint(ring[i]);
                    CGContextAddLineToPoint(ctx, p.x, p.y);
                }
                CGContextClosePath(ctx);
            }
            CGContextEOFillPath(ctx);
            continue;
        }
        if (points.count == 0) continue;
        CGPoint start = inkPoint(points.firstObject);
        if (points.count == 1) {
            CGContextFillEllipseInRect(ctx, CGRectMake(start.x - width / 2., start.y - width / 2., width, width));
            continue;
        }
        CGContextSetLineWidth(ctx, width);
        CGContextBeginPath(ctx);
        CGContextMoveToPoint(ctx, start.x, start.y);
        for (NSUInteger i = 1; i + 1 < points.count; ++i) {
            CGPoint center = inkPoint(points[i]);
            CGPoint a = toward(center, inkPoint(points[i-1]), width);
            CGPoint b = toward(center, inkPoint(points[i+1]), width);
            CGContextAddLineToPoint(ctx, a.x, a.y);
            CGContextAddQuadCurveToPoint(ctx, center.x, center.y, b.x, b.y);
        }
        CGPoint end = inkPoint(points.lastObject);
        CGContextAddLineToPoint(ctx, end.x, end.y);
        if ([stroke[@"head"] isKindOfClass:NSArray.class]) {
            NSArray *head = stroke[@"head"];
            CGPoint a = inkPoint(head[0]), b = inkPoint(head[2]);
            CGContextMoveToPoint(ctx, a.x, a.y);
            CGContextAddLineToPoint(ctx, end.x, end.y);
            CGContextAddLineToPoint(ctx, b.x, b.y);
        }
        CGContextStrokePath(ctx);
    }
}
@end

// Clip the native page without changing its layout viewport as it leaves the board.
@interface CastleBrowserClip : NSView
@property(nonatomic, strong) CastleBrowserInk *ink;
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
    clip.hidden = NO;
    clip.frame = NSMakeRect(cx, host.isFlipped ? cy : NSHeight(host.bounds) - cy - ch, cw, ch);
    // AppKit transforms both drawing and hit testing. Keep WebKit's layout
    // viewport unchanged even when only part of the card is on screen.
    CGFloat sx = width / w, sy = height / h;
    clip.bounds = NSMakeRect((cx - x) * sx, (cy - y) * sy, cw * sx, ch * sy);
    NSRect layout = NSMakeRect(0, 0, width, height);
    if (!NSEqualRects(page.frame, layout)) page.frame = layout;
}

void castle_browser_ink(void *raw, double x, double y, double width, double height,
                        const uint8_t *bytes, size_t length) {
    NSView *page = (__bridge NSView *)raw;
    CastleBrowserClip *clip = (CastleBrowserClip *)page.superview;
    if (![clip isKindOfClass:CastleBrowserClip.class]) return;
    if (length) {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        NSArray *strokes = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
        if (!strokes.count) {
            [clip.ink removeFromSuperview];
            clip.ink = nil;
            return;
        }
        if (!clip.ink) {
            clip.ink = [[CastleBrowserInk alloc] initWithFrame:page.frame];
            clip.ink.wantsLayer = YES;
            [clip addSubview:clip.ink positioned:NSWindowAbove relativeTo:page];
        }
        clip.ink.strokes = strokes;
        clip.ink.needsDisplay = YES;
    }
    NSRect bounds = NSMakeRect(x, y, width, height);
    if (clip.ink && (!NSEqualRects(clip.ink.bounds, bounds) || !NSEqualRects(clip.ink.frame, page.frame))) {
        clip.ink.frame = page.frame;
        clip.ink.bounds = bounds;
        clip.ink.needsDisplay = YES;
    }
}

void castle_browser_release_focus(void *raw) {
    NSView *page = (__bridge NSView *)raw;
    if ([page.superview isKindOfClass:CastleBrowserClip.class]) page.superview.hidden = YES;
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
