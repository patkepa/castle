#import <AppKit/AppKit.h>

void castle_set_app_icon(const unsigned char *bytes, size_t length) {
    NSData *data = [NSData dataWithBytes:bytes length:length];
    NSImage *icon = [[NSImage alloc] initWithData:data];
    if (icon != nil) {
        NSApplication.sharedApplication.applicationIconImage = icon;
    }
}
