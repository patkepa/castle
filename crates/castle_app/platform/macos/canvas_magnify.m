#import <AppKit/AppKit.h>

typedef bool (*CanvasMagnify)(void *, double, double, double, bool, bool);

void *castle_canvas_magnify_start(NSView *view, void *context, CanvasMagnify magnify) {
    __weak NSView *weakView = view;
    id monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskMagnify
        handler:^NSEvent *(NSEvent *event) {
            NSView *surface = weakView;
            if (surface && event.window == surface.window) {
                NSPoint point = [surface convertPoint:event.locationInWindow fromView:nil];
                CGFloat y = surface.isFlipped ? point.y : NSHeight(surface.bounds) - point.y;
                bool began = (event.phase & NSEventPhaseBegan) != 0;
                bool ended = (event.phase & (NSEventPhaseEnded | NSEventPhaseCancelled)) != 0;
                if (magnify(context, point.x, y, event.magnification, began, ended)) return nil;
            }
            return event;
        }];
    return (__bridge_retained void *)monitor;
}

void castle_canvas_magnify_stop(void *pointer) {
    if (pointer) [NSEvent removeMonitor:(__bridge_transfer id)pointer];
}
