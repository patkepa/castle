// Run on macOS with clang -fobjc-arc -framework AppKit tests/keyboard_focus.m -o /tmp/focus-test
#import "../platform/macos/keyboard_focus.m"
#include <assert.h>

@interface FocusSurface : NSView
@property NSUInteger keys;
@end
@implementation FocusSurface
- (BOOL)acceptsFirstResponder { return YES; }
- (void)keyDown:(NSEvent *)event { self.keys++; }
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSRect frame = NSMakeRect(0, 0, 300, 240);
        NSWindow *window = [[NSWindow alloc] initWithContentRect:frame
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        FocusSurface *surface = [[FocusSurface alloc] initWithFrame:frame];
        window.contentView = surface;
        [window setFrameOrigin:NSMakePoint(-10000, -10000)];
        [window makeKeyAndOrderFront:nil];
        FocusSurface *child = [[FocusSurface alloc] initWithFrame:NSMakeRect(0, 0, 80, 80)];
        [surface addSubview:child];
        NSEvent *key = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:0 timestamp:0 windowNumber:window.windowNumber context:nil
            characters:@"a" charactersIgnoringModifiers:@"a" isARepeat:NO keyCode:0];
        NSEvent *(^click)(CGFloat) = ^(CGFloat x) {
            return [NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:NSMakePoint(x, 30)
                modifierFlags:0 timestamp:0 windowNumber:window.windowNumber context:nil
                eventNumber:1 clickCount:1 pressure:1];
        };
        [window makeFirstResponder:nil];
        assert(window.firstResponder == window);
        void *monitor = castle_keyboard_focus_start(surface);
        [NSApp sendEvent:key];
        assert(window.firstResponder == surface && surface.keys == 1);
        [window makeFirstResponder:child];
        [NSApp sendEvent:key];
        assert(window.firstResponder == child && child.keys == 1);
        restoreKeyboardFocus(surface, click(30));
        assert(window.firstResponder == child);
        restoreKeyboardFocus(surface, click(150));
        assert(window.firstResponder == surface);
        castle_keyboard_focus_stop(monitor);
    }
}
