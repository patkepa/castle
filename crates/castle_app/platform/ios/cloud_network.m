#import <Network/Network.h>
#import <UIKit/UIKit.h>

// Castle has one iOS scene. The UI samples this counter on the main queue
// while a synced project is open. No app or project pointers outlive a session.
uint64_t castle_cloud_network_revision(void) {
    static dispatch_once_t once;
    static nw_path_monitor_t monitor;
    static uint64_t revision;
    dispatch_once(&once, ^{
        monitor = nw_path_monitor_create();
        if (monitor) {
            nw_path_monitor_set_queue(monitor, dispatch_get_main_queue());
            nw_path_monitor_set_update_handler(monitor, ^(nw_path_t path) {
                if (nw_path_get_status(path) == nw_path_status_satisfied) {
                    revision++;
                }
            });
            nw_path_monitor_start(monitor);
        }
        [NSNotificationCenter.defaultCenter
            addObserverForName:UISceneDidActivateNotification
                        object:nil
                         queue:NSOperationQueue.mainQueue
                    usingBlock:^(NSNotification *note) {
                        (void)note;
                        revision++;
                    }];
    });
    return revision;
}
