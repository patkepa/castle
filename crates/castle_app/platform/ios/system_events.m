#import <Network/Network.h>
#import <UIKit/UIKit.h>

static bool constrained(void) {
    NSProcessInfo *info = NSProcessInfo.processInfo;
    return info.lowPowerModeEnabled || info.thermalState >= NSProcessInfoThermalStateSerious;
}

// The callbacks are static functions. All app state stays on the Rust side.
bool castle_observe_system(void (*clockChanged)(void), void (*powerChanged)(bool)) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        NSOperationQueue *main = NSOperationQueue.mainQueue;
        [center addObserverForName:UIApplicationSignificantTimeChangeNotification
                            object:nil queue:main usingBlock:^(NSNotification *note) {
            (void)note;
            clockChanged();
        }];
        for (NSNotificationName name in @[NSProcessInfoPowerStateDidChangeNotification,
                                           NSProcessInfoThermalStateDidChangeNotification]) {
            [center addObserverForName:name object:nil queue:main usingBlock:^(NSNotification *note) {
                (void)note;
                powerChanged(constrained());
            }];
        }
    });
    return constrained();
}

void castle_monitor_network(bool enabled, void (*networkChanged)(void)) {
    static nw_path_monitor_t monitor;
    if (enabled == (monitor != nil)) return;
    if (!enabled) {
        nw_path_monitor_cancel(monitor);
        monitor = nil;
        return;
    }
    monitor = nw_path_monitor_create();
    if (!monitor) return;
    // The initial path accompanies an already scheduled connect on open/resume.
    __block bool initial = true;
    nw_path_monitor_set_queue(monitor, dispatch_get_main_queue());
    nw_path_monitor_set_update_handler(monitor, ^(nw_path_t path) {
        if (!initial && nw_path_get_status(path) == nw_path_status_satisfied) {
            networkChanged();
        }
        initial = false;
    });
    nw_path_monitor_start(monitor);
}
