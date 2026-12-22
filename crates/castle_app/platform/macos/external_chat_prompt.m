#import <AppKit/AppKit.h>

typedef void (*CastleChatPromptCallback)(void *, bool);

void castle_confirm_external_chat(
    void *hostView,
    const char *details,
    CastleChatPromptCallback callback,
    void *context
) {
    NSView *view = (__bridge NSView *)hostView;
    NSWindow *parent = view.window;
    NSString *message = [NSString stringWithUTF8String:details];
    if (!parent || !message) {
        callback(context, false);
        return;
    }

    NSAlert *alert = [[NSAlert alloc] init];
    alert.alertStyle = NSAlertStyleWarning;
    alert.messageText = @"Send this message to OpenAI Codex?";
    alert.informativeText = message;
    NSButton *send = [alert addButtonWithTitle:@"Send"];
    NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
    send.keyEquivalent = @"";
    cancel.keyEquivalent = @"\033";

    // Keep Send off the keyboard default even after AppKit applies its alert layout.
    NSWindow *sheet = alert.window;
    sheet.defaultButtonCell = (NSButtonCell *)cancel.cell;
    sheet.initialFirstResponder = cancel;
    [sheet makeFirstResponder:cancel];
    [alert beginSheetModalForWindow:parent completionHandler:^(NSModalResponse response) {
        callback(context, response == NSAlertFirstButtonReturn);
    }];
}
