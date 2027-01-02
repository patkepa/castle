#import <EventKit/EventKit.h>
#import <Foundation/Foundation.h>

// Each read owns its store. EventKit resolves recurrences, exceptions, and the
// account's time zone. Only local wall times leave this bridge.
typedef void (*CastleCalendarsCallback)(void *, const uint8_t *, size_t);

static NSString *accessState(void) {
    EKAuthorizationStatus status = [EKEventStore authorizationStatusForEntityType:EKEntityTypeEvent];
    if (status == EKAuthorizationStatusNotDetermined) return @"ask";
    if (status == EKAuthorizationStatusRestricted) return @"restricted";
    if (@available(macOS 14, iOS 17, *)) {
        if (status == EKAuthorizationStatusFullAccess) return @"granted";
        if (status == EKAuthorizationStatusWriteOnly) return @"ask";
    }
#if TARGET_OS_OSX
    else if (status == EKAuthorizationStatusAuthorized) {
        return @"granted";
    }
#endif
    return @"denied";
}

// Keep the hue of the system calendar in Castle's five-color palette.
static NSString *calendarColor(CGColorRef color) {
    if (!color || CGColorGetNumberOfComponents(color) != 4) return @"blue";
    const CGFloat *rgb = CGColorGetComponents(color);
    CGFloat r = rgb[0], g = rgb[1], b = rgb[2];
    CGFloat hi = MAX(r, MAX(g, b)), range = hi - MIN(r, MIN(g, b));
    if (range < 0.01) return @"blue";
    CGFloat hue = hi == r ? (g - b) / range : hi == g ? 2 + (b - r) / range : 4 + (r - g) / range;
    if (hue < 0) hue += 6;
    if (hue < 0.4 || hue >= 5.5) return @"red";
    if (hue < 1.4) return @"amber";
    if (hue < 3.1) return @"green";
    return hue < 4.2 ? @"blue" : @"violet";
}

static NSDictionary *readCalendars(EKEventStore *store, NSDictionary *request) {
    NSSet *ids = [NSSet setWithArray:request[@"ids"]];
    NSMutableArray *calendars = [NSMutableArray array];
    NSMutableArray *selected = [NSMutableArray array];
    for (EKCalendar *calendar in [store calendarsForEntityType:EKEntityTypeEvent]) {
        if (!calendar.calendarIdentifier.length) continue;
        [calendars addObject:@{
            @"id": calendar.calendarIdentifier,
            @"title": calendar.title.length ? calendar.title : @"Calendar",
            @"account": calendar.source.title ?: @"",
            @"color": calendarColor(calendar.CGColor)
        }];
        if ([ids containsObject:calendar.calendarIdentifier]) [selected addObject:calendar];
    }
    NSMutableArray *events = [NSMutableArray array];
    // An empty predicate can mean every calendar. Never issue one without a selection.
    if (selected.count) {
        NSDateFormatter *local = [NSDateFormatter new];
        local.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        local.timeZone = NSTimeZone.localTimeZone;
        local.dateFormat = @"yyyy-MM-dd'T'HH:mm:ss";
        for (NSArray *span in request[@"spans"]) {
            NSDate *start = [local dateFromString:[span[0] stringByAppendingString:@"T00:00:00"]];
            NSDate *end = [local dateFromString:[span[1] stringByAppendingString:@"T00:00:00"]];
            if (!start || !end) continue;
            NSPredicate *query = [store predicateForEventsWithStartDate:start endDate:end calendars:selected];
            for (EKEvent *event in [store eventsMatchingPredicate:query]) {
                if (event.status == EKEventStatusCanceled || !event.startDate || !event.endDate) continue;
                NSString *calendar = event.calendar.calendarIdentifier;
                if (![ids containsObject:calendar]) continue;
                [events addObject:@{
                    @"calendar": calendar,
                    @"id": event.calendarItemIdentifier ?: event.eventIdentifier ?: @"",
                    @"occurrence": @((event.occurrenceDate ?: event.startDate).timeIntervalSince1970),
                    @"title": event.title.length ? event.title : @"Busy",
                    @"start": [local stringFromDate:event.startDate],
                    @"end": [local stringFromDate:event.endDate],
                    @"all_day": @(event.allDay),
                    @"location": event.location ?: @"",
                    @"url": event.URL.absoluteString ?: @"",
                    @"notes": event.notes ?: @""
                }];
            }
        }
    }
    return @{@"access": accessState(), @"calendars": calendars, @"events": events};
}

// Copy the request before returning to GPUI. The callback consumes the reply
// synchronously and is called once, even if the user closed the picker.
void castle_read_calendars(const uint8_t *bytes, size_t length, BOOL prompt,
                           void *context, CastleCalendarsCallback callback) {
    NSData *data = [NSData dataWithBytes:bytes length:length];
    void (^finish)(NSDictionary *) = ^(NSDictionary *response) {
        NSData *json = [NSJSONSerialization dataWithJSONObject:response options:0 error:NULL];
        callback(context, json.bytes, json.length);
    };
    void (^fetch)(void) = ^{
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            @autoreleasepool {
                NSString *access = accessState();
                if (![access isEqual:@"granted"]) {
                    finish(@{@"access": access});
                    return;
                }
                NSDictionary *request = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
                finish(request ? readCalendars([EKEventStore new], request) : @{@"access": @"error"});
            }
        });
    };
    if (prompt && [accessState() isEqual:@"ask"]) {
        EKEventStore *store = [EKEventStore new];
        EKEventStoreRequestAccessCompletionHandler complete = ^(BOOL granted, NSError *error) {
            if (!granted && error && [accessState() isEqual:@"ask"]) {
                finish(@{@"access": @"error"});
            } else {
                fetch();
            }
        };
        if (@available(macOS 14, iOS 17, *)) {
            [store requestFullAccessToEventsWithCompletion:complete];
        }
#if TARGET_OS_OSX
        else {
            [store requestAccessToEntityType:EKEntityTypeEvent completion:complete];
        }
#endif
    } else {
        fetch();
    }
}
