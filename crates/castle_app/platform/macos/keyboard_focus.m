#import <AppKit/AppKit.h>

// GPUI tracks focus inside one NSView. AppKit can leave the window itself
// as first responder even while GPUI still shows a caret and handles Cmd-V.
static void restoreKeyboardFocus(NSView *surface, NSEvent *event) {
    NSWindow *window = surface.window;
    if (!window || event.window != window || window.attachedSheet) return;
    NSResponder *current = window.firstResponder;
    if (current == surface) return;

    if (event.type == NSEventTypeLeftMouseDown) {
        // A click in WebKit or the title bar must keep its native behavior.
        NSPoint point = [surface.superview convertPoint:event.locationInWindow fromView:nil];
        if ([surface hitTest:point] != surface) return;
    } else if (current && current != window) {
        // Never redirect typing from a visible native control.
        if (![current isKindOfClass:NSView.class] ||
            ![(NSView *)current isHiddenOrHasHiddenAncestor]) return;
    }
    [window makeFirstResponder:surface];
}

void *castle_keyboard_focus_start(NSView *surface) {
    __weak NSView *weakSurface = surface;
    id monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown | NSEventMaskKeyDown
        handler:^NSEvent *(NSEvent *event) {
            restoreKeyboardFocus(weakSurface, event);
            return event;
        }];
    return (__bridge_retained void *)monitor;
}

void castle_keyboard_focus_stop(void *monitor) {
    if (monitor) [NSEvent removeMonitor:(__bridge_transfer id)monitor];
}
