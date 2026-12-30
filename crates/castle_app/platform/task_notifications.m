#import <Foundation/Foundation.h>
#import <UserNotifications/UserNotifications.h>

static NSString *const category = @"castle.task";
static NSString *const snooze = @"castle.task.snooze";
typedef void (*CastleReminderCallback)(void *, int);

@interface CastleTaskNotifications : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation CastleTaskNotifications
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
    complete(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionSound);
}

- (void)userNotificationCenter:(UNUserNotificationCenter *)center
didReceiveNotificationResponse:(UNNotificationResponse *)response
         withCompletionHandler:(void (^)(void))complete {
    if (![response.actionIdentifier isEqualToString:snooze]) {
        complete();
        return;
    }
    UNNotificationRequest *old = response.notification.request;
    UNMutableNotificationContent *content = [old.content mutableCopy];
    NSMutableDictionary *info = [content.userInfo mutableCopy];
    info[@"snoozed"] = @YES;
    content.userInfo = info;
    UNTimeIntervalNotificationTrigger *trigger =
        [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:600 repeats:NO];
    UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:old.identifier
                                                                         content:content trigger:trigger];
    [center addNotificationRequest:request withCompletionHandler:^(NSError *error) {
        if (error) NSLog(@"Could not snooze the Castle task reminder: %@", error);
        complete();
    }];
}
@end

// The notification center holds its delegate weakly.
static CastleTaskNotifications *delegate;
static NSMutableDictionary<NSString *, NSUUID *> *latest;

void castle_install_task_notifications(void) {
    NSBundle *bundle = NSBundle.mainBundle;
    if (!bundle.bundleIdentifier.length || ![bundle.bundleURL.pathExtension isEqual:@"app"]) return;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    delegate = [CastleTaskNotifications new];
    latest = [NSMutableDictionary dictionary];
    center.delegate = delegate;
    UNNotificationAction *action = [UNNotificationAction actionWithIdentifier:snooze
        title:@"Snooze 10 minutes" options:UNNotificationActionOptionNone];
    UNNotificationCategory *tasks = [UNNotificationCategory categoryWithIdentifier:category
        actions:@[action] intentIdentifiers:@[] options:UNNotificationCategoryOptionNone];
    [center setNotificationCategories:[NSSet setWithObject:tasks]];
}

static BOOL sameSchedule(UNNotificationRequest *request, NSDictionary *item) {
    return item && [request.content.userInfo[@"at"] isEqual:item[@"at"]];
}

// Only touch identifiers from this project. A snoozed notification uses the
// original fire time as its identity, even after that time has passed.
static void reconcile(UNUserNotificationCenter *center, NSDictionary *plan, NSUUID *token,
                      BOOL granted, void (^finish)(int)) {
    NSString *prefix = plan[@"prefix"];
    NSDictionary *items = plan[@"items"];
    [center getDeliveredNotificationsWithCompletionHandler:^(NSArray<UNNotification *> *delivered) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (latest[prefix] != token) return;
            NSMutableArray *obsolete = [NSMutableArray array];
            for (UNNotification *notification in delivered) {
                UNNotificationRequest *request = notification.request;
                NSString *key = request.identifier;
                if ([key hasPrefix:prefix] && !sameSchedule(request, items[key])) [obsolete addObject:key];
            }
            if (obsolete.count) [center removeDeliveredNotificationsWithIdentifiers:obsolete];
        });
    }];
    [center getPendingNotificationRequestsWithCompletionHandler:^(NSArray<UNNotificationRequest *> *requests) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (latest[prefix] != token) { finish(0); return; }
            NSMutableArray *remove = [NSMutableArray array];
            NSMutableSet *keep = [NSMutableSet set];
            NSInteger room = 60;
            NSTimeInterval now = NSDate.date.timeIntervalSince1970;
            for (UNNotificationRequest *request in requests) {
                NSString *key = request.identifier;
                if (![key hasPrefix:prefix]) { room--; continue; }
                NSDictionary *item = items[key];
                BOOL same = sameSchedule(request, item);
                if (same && [request.content.userInfo[@"snoozed"] boolValue]) {
                    [keep addObject:key];
                    room--;
                } else if (same && [request.content.body isEqual:item[@"title"]]) {
                    [keep addObject:key];
                } else {
                    [remove addObject:key];
                }
            }
            NSArray *keys = [items keysSortedByValueUsingComparator:^NSComparisonResult(NSDictionary *a, NSDictionary *b) {
                return [a[@"at"] compare:b[@"at"]];
            }];
            NSMutableArray *add = [NSMutableArray array];
            __block int status = 0;
            for (NSString *key in keys) {
                NSDictionary *item = items[key];
                NSTimeInterval seconds = [item[@"at"] doubleValue] - now;
                if (seconds <= 0) continue;
                if (!granted) { status = 1; continue; }
                if (room-- <= 0) {
                    if ([keep containsObject:key]) [remove addObject:key];
                    status = 4;
                    continue;
                }
                if ([keep containsObject:key]) continue;
                UNMutableNotificationContent *content = [UNMutableNotificationContent new];
                content.title = [item[@"calendar"] boolValue] ? @"Calendar reminder" : @"Task reminder";
                content.body = item[@"title"];
                content.categoryIdentifier = category;
                content.userInfo = @{@"at":item[@"at"]};
                content.sound = UNNotificationSound.defaultSound;
                UNTimeIntervalNotificationTrigger *trigger =
                    [UNTimeIntervalNotificationTrigger triggerWithTimeInterval:MAX(1, seconds) repeats:NO];
                [add addObject:[UNNotificationRequest requestWithIdentifier:key content:content trigger:trigger]];
            }
            if (remove.count) [center removePendingNotificationRequestsWithIdentifiers:remove];
            dispatch_group_t group = dispatch_group_create();
            for (UNNotificationRequest *request in add) {
                dispatch_group_enter(group);
                [center addNotificationRequest:request withCompletionHandler:^(NSError *error) {
                    dispatch_async(dispatch_get_main_queue(), ^{
                        if (error) status = 3;
                        dispatch_group_leave(group);
                    });
                }];
            }
            dispatch_group_notify(group, dispatch_get_main_queue(), ^{ finish(status); });
        });
    }];
}

// Called on the GPUI thread. Copy the JSON before returning. Every path calls
// the Rust completion exactly once, including superseded requests.
void castle_update_task_notifications(const uint8_t *bytes, size_t length,
                                      void *context, CastleReminderCallback callback) {
    NSData *data = [NSData dataWithBytes:bytes length:length];
    NSDictionary *plan = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if (!plan) { callback(context, 3); return; }
    BOOL future = NO;
    for (NSDictionary *item in [plan[@"items"] allValues]) {
        if ([item[@"at"] doubleValue] > NSDate.date.timeIntervalSince1970) { future = YES; break; }
    }
    if (!delegate) { callback(context, future ? 2 : 0); return; }
    NSUUID *token = NSUUID.UUID;
    latest[plan[@"prefix"]] = token;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    void (^finish)(int) = ^(int result) { callback(context, result); };
    if (!future) {
        reconcile(center, plan, token, YES, finish);
        return;
    }
    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound
                          completionHandler:^(BOOL granted, NSError *error) {
        if (error) { finish(3); return; }
        reconcile(center, plan, token, granted, finish);
    }];
}

// Keep code, project names and prompts out of lock screen notifications.
void castle_code_notification(int status) {
    if (!delegate) return;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert completionHandler:^(BOOL granted, NSError *error) {
        if (!granted || error || status < 0) return;
        UNMutableNotificationContent *content = [UNMutableNotificationContent new];
        content.title = @"Castle Code";
        content.body = status == 2 ? @"A thread needs your input." :
                       status == 1 ? @"A turn stopped or failed." : @"A turn finished.";
        UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString
            content:content trigger:nil];
        [center addNotificationRequest:request withCompletionHandler:nil];
    }];
}
