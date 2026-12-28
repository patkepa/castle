#import <Foundation/Foundation.h>
#import <IOKit/hid/IOHIDManager.h>
#import <IOKit/hidsystem/IOHIDLib.h>

// Each Puck presents four independent controller interfaces, even when empty.
// Match the vendor collection, not the primary usage (often a mouse), and
// exclude the Puck's own management interface, which has usage 2.
typedef void (*DeviceCallback)(void *, uintptr_t, uint32_t, bool);
typedef void (*ReportCallback)(void *, uintptr_t, const uint8_t *, size_t);

@interface CastleSteamMonitor : NSObject {
@public
    IOHIDManagerRef manager;
    NSMapTable<id, NSMutableData *> *buffers;
    void *context;
    DeviceCallback deviceChanged;
    ReportCallback input;
    bool capture;
}
@end

@implementation CastleSteamMonitor
@end

bool castle_steam_has_access(void) {
    return IOHIDCheckAccess(kIOHIDRequestTypeListenEvent) == kIOHIDAccessTypeGranted;
}

void castle_steam_request_access(void) {
    if (IOHIDCheckAccess(kIOHIDRequestTypeListenEvent) == kIOHIDAccessTypeUnknown)
        IOHIDRequestAccess(kIOHIDRequestTypeListenEvent);
}

static void report(void *ctx, IOReturn result, void *sender, IOHIDReportType type,
                   uint32_t reportID, uint8_t *bytes, CFIndex length) {
    if (result != kIOReturnSuccess || type != kIOHIDReportTypeInput ||
        length <= 0 || bytes[0] != reportID) return;
    // Ignore desktop emulation reports on this composite device.
    if (reportID != 0x42 && reportID != 0x45 && reportID != 0x47 &&
        reportID != 0x46 && reportID != 0x79) return;
    CastleSteamMonitor *monitor = (__bridge CastleSteamMonitor *)ctx;
    monitor->input(monitor->context, (uintptr_t)sender, bytes, length);
}

static void added(void *ctx, IOReturn result, void *sender, IOHIDDeviceRef device) {
    (void)sender;
    if (result != kIOReturnSuccess) return;
    CastleSteamMonitor *monitor = (__bridge CastleSteamMonitor *)ctx;
    NSNumber *product = (__bridge NSNumber *)IOHIDDeviceGetProperty(device, CFSTR(kIOHIDProductIDKey));
    // Open only during an opted-in, foreground session. Exclusive access
    // prevents a single press also typing into a document via desktop mode.
    // Closing restores normal behavior without writing any device settings.
    bool opened = monitor->capture &&
        IOHIDDeviceOpen(device, kIOHIDOptionsTypeSeizeDevice) == kIOReturnSuccess;
    if (opened) {
        NSMutableData *buffer = [NSMutableData dataWithLength:64];
        [monitor->buffers setObject:buffer forKey:(__bridge id)device];
        IOHIDDeviceRegisterInputReportCallback(device, buffer.mutableBytes, buffer.length, report, ctx);
        IOHIDDeviceScheduleWithRunLoop(device, CFRunLoopGetMain(), kCFRunLoopCommonModes);
    }
    monitor->deviceChanged(monitor->context, (uintptr_t)device, product.unsignedIntValue, opened);
}

static void closeSlot(CastleSteamMonitor *monitor, IOHIDDeviceRef device) {
    if (![monitor->buffers objectForKey:(__bridge id)device]) return;
    IOHIDDeviceUnscheduleFromRunLoop(device, CFRunLoopGetMain(), kCFRunLoopCommonModes);
    IOHIDDeviceClose(device, kIOHIDOptionsTypeSeizeDevice);
    [monitor->buffers removeObjectForKey:(__bridge id)device];
}

static void removed(void *ctx, IOReturn result, void *sender, IOHIDDeviceRef device) {
    (void)result;
    (void)sender;
    CastleSteamMonitor *monitor = (__bridge CastleSteamMonitor *)ctx;
    closeSlot(monitor, device);
    monitor->deviceChanged(monitor->context, (uintptr_t)device, 0, false);
}

void *castle_steam_start(bool capture, void *context, DeviceCallback changed, ReportCallback input) {
    CastleSteamMonitor *monitor = [CastleSteamMonitor new];
    monitor->manager = IOHIDManagerCreate(NULL, kIOHIDManagerOptionIndependentDevices);
    if (!monitor->manager) return NULL;
    monitor->buffers = [NSMapTable strongToStrongObjectsMapTable];
    monitor->capture = capture;
    monitor->context = context;
    monitor->deviceChanged = changed;
    monitor->input = input;

    NSMutableArray *matches = [NSMutableArray array];
    for (NSNumber *product in @[@0x1302, @0x1303, @0x1304, @0x1305]) {
        [matches addObject:@{
            @kIOHIDVendorIDKey: @0x28de, @kIOHIDProductIDKey: product,
            @kIOHIDDeviceUsagePageKey: @0xff00, @kIOHIDDeviceUsageKey: @1,
        }];
    }
    void *ctx = (__bridge void *)monitor;
    IOHIDManagerSetDeviceMatchingMultiple(monitor->manager, (__bridge CFArrayRef)matches);
    IOHIDManagerRegisterDeviceMatchingCallback(monitor->manager, added, ctx);
    IOHIDManagerRegisterDeviceRemovalCallback(monitor->manager, removed, ctx);
    IOHIDManagerScheduleWithRunLoop(monitor->manager, CFRunLoopGetMain(), kCFRunLoopCommonModes);
    return (__bridge_retained void *)monitor;
}

void castle_steam_stop(void *handle) {
    CastleSteamMonitor *monitor = (__bridge_transfer CastleSteamMonitor *)handle;
    IOHIDManagerUnscheduleFromRunLoop(monitor->manager, CFRunLoopGetMain(), kCFRunLoopCommonModes);
    for (id device in monitor->buffers.keyEnumerator.allObjects)
        closeSlot(monitor, (__bridge IOHIDDeviceRef)device);
    CFRelease(monitor->manager);
}
