#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#include <math.h>

typedef struct {
    double x, y, width, height;
} CastlePlayerRect;

typedef struct {
    double position, duration;
    uint32_t status, completions;
} CastlePlayerSnapshot;

typedef NS_ENUM(uint32_t, CastlePlayerStatus) {
    CastlePlayerLoading,
    CastlePlayerReady,
    CastlePlayerFailed,
};

static NSString *const playbackChannel = @"castleYouTubePlayback";

@interface CastleYouTubePlayback : NSObject <WKScriptMessageHandler>
@property(nonatomic) CastlePlayerSnapshot snapshot;
@end

@implementation CastleYouTubePlayback
- (void)userContentController:(WKUserContentController *)controller
      didReceiveScriptMessage:(WKScriptMessage *)message {
    if (!message.frameInfo.isMainFrame || ![message.body isKindOfClass:NSDictionary.class]) {
        return;
    }
    NSDictionary *body = message.body;
    NSString *event = body[@"event"];
    if (![event isKindOfClass:NSString.class] || self.snapshot.status == CastlePlayerFailed) {
        return;
    }
    CastlePlayerSnapshot snapshot = self.snapshot;
    if ([event isEqualToString:@"ready"]) {
        snapshot.status = CastlePlayerReady;
    } else if ([event isEqualToString:@"error"]) {
        snapshot.status = CastlePlayerFailed;
    } else if ([event isEqualToString:@"progress"] || [event isEqualToString:@"ended"]) {
        NSNumber *position = body[@"position"];
        NSNumber *duration = body[@"duration"];
        if ([position isKindOfClass:NSNumber.class] && [duration isKindOfClass:NSNumber.class] &&
            isfinite(position.doubleValue) && isfinite(duration.doubleValue) &&
            position.doubleValue >= 0 && duration.doubleValue > 0) {
            snapshot.duration = duration.doubleValue;
            snapshot.position = MIN(position.doubleValue, snapshot.duration);
        }
        if ([event isEqualToString:@"ended"]) {
            snapshot.completions += 1;
            snapshot.position = snapshot.duration;
        }
    }
    self.snapshot = snapshot;
}
@end

@interface CastlePlayerClipView : NSView
@end
@implementation CastlePlayerClipView
- (BOOL)isFlipped {
    return YES;
}
@end

@interface CastlePlaylistWebPlayer : NSObject <WKNavigationDelegate, WKUIDelegate>
@property(nonatomic, strong) CastlePlayerClipView *clip;
@property(nonatomic, strong) WKWebView *view;
@property(nonatomic, strong) NSURL *origin;
@property(nonatomic, strong) WKNavigation *navigation;
@property(nonatomic, strong) CastleYouTubePlayback *youtube;
@property(nonatomic) CastlePlayerStatus navigationStatus;
@property(nonatomic) BOOL autoplayVisible;
- (CastlePlayerSnapshot)snapshot;
- (void)setAutoplayVisibility:(BOOL)visible;
- (void)close;
@end

static BOOL isWebURL(NSURL *url) {
    return url.host.length > 0 && url.user == nil && url.password == nil &&
           ([url.scheme isEqualToString:@"https"] || [url.scheme isEqualToString:@"http"]);
}

static BOOL isEmbeddedURL(NSURL *url, NSURL *origin) {
    return isWebURL(url) && ![url.host.lowercaseString isEqualToString:origin.host.lowercaseString];
}

static BOOL isBlankURL(NSURL *url) {
    return [url.absoluteString isEqualToString:@"about:blank"];
}

@implementation CastlePlaylistWebPlayer
- (void)publishAutoplayVisibility {
    if (self.youtube && self.navigationStatus == CastlePlayerReady) {
        NSString *script = self.autoplayVisible
            ? @"window.castleVideoVisible = true; window.castlePlayWhenReady?.();"
            : @"window.castleVideoVisible = false;";
        [self.view evaluateJavaScript:script completionHandler:nil];
    }
}

- (void)setAutoplayVisibility:(BOOL)visible {
    if (visible != self.autoplayVisible) {
        self.autoplayVisible = visible;
        [self publishAutoplayVisibility];
    }
}

- (CastlePlayerSnapshot)snapshot {
    CastlePlayerSnapshot snapshot = self.youtube ? self.youtube.snapshot : (CastlePlayerSnapshot){0};
    if (!self.youtube || self.navigationStatus == CastlePlayerFailed) {
        snapshot.status = self.navigationStatus;
    }
    return snapshot;
}

- (void)close {
    self.view.navigationDelegate = nil;
    self.view.UIDelegate = nil;
    [self.view stopLoading];
    [self.view.configuration.userContentController removeScriptMessageHandlerForName:playbackChannel];
    [self.view removeFromSuperview];
    [self.clip removeFromSuperview];
    self.view = nil;
    self.clip = nil;
}

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationAction:(WKNavigationAction *)action
    decisionHandler:(void (^)(WKNavigationActionPolicy))decision {
    NSURL *url = action.request.URL;
    BOOL allowed = action.targetFrame != nil && (action.targetFrame.isMainFrame
        ? self.navigationStatus == CastlePlayerLoading && action.navigationType == WKNavigationTypeOther &&
            (isBlankURL(url) || [url isEqual:self.origin])
        : isBlankURL(url) || isEmbeddedURL(url, self.origin));
    if (@available(macOS 11.3, *)) {
        allowed = allowed && !action.shouldPerformDownload;
    }
    decision(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationResponse:(WKNavigationResponse *)response
    decisionHandler:(void (^)(WKNavigationResponsePolicy))decision {
    NSURLResponse *resource = response.response;
    NSString *disposition = [resource isKindOfClass:NSHTTPURLResponse.class]
        ? [(NSHTTPURLResponse *)resource valueForHTTPHeaderField:@"Content-Disposition"] : nil;
    BOOL allowed = response.canShowMIMEType &&
                   ![disposition.lowercaseString hasPrefix:@"attachment"] &&
                   (response.isForMainFrame
                       ? self.navigationStatus == CastlePlayerLoading &&
                           (isBlankURL(resource.URL) || [resource.URL isEqual:self.origin])
                       : isEmbeddedURL(resource.URL, self.origin));
    decision(allowed ? WKNavigationResponsePolicyAllow : WKNavigationResponsePolicyCancel);
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    if (navigation == self.navigation) {
        self.navigationStatus = CastlePlayerReady;
        [self publishAutoplayVisibility];
    }
}

- (void)webView:(WKWebView *)webView didFailProvisionalNavigation:(WKNavigation *)navigation
    withError:(NSError *)error {
    if (navigation == self.navigation) {
        self.navigationStatus = CastlePlayerFailed;
    }
}

- (void)webView:(WKWebView *)webView didFailNavigation:(WKNavigation *)navigation
    withError:(NSError *)error {
    if (navigation == self.navigation) {
        self.navigationStatus = CastlePlayerFailed;
    }
}

- (void)webViewWebContentProcessDidTerminate:(WKWebView *)webView {
    self.navigationStatus = CastlePlayerFailed;
}

- (void)webView:(WKWebView *)webView requestMediaCapturePermissionForOrigin:(WKSecurityOrigin *)origin
    initiatedByFrame:(WKFrameInfo *)frame type:(WKMediaCaptureType)type
    decisionHandler:(void (^)(WKPermissionDecision))decision API_AVAILABLE(macos(12.0)) {
    decision(WKPermissionDecisionDeny);
}

#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 270000
- (void)webView:(WKWebView *)webView requestGeolocationPermissionForOrigin:(WKSecurityOrigin *)origin
    initiatedByFrame:(WKFrameInfo *)frame decisionHandler:(void (^)(WKPermissionDecision))decision
    API_AVAILABLE(macos(27.0)) {
    decision(WKPermissionDecisionDeny);
}
#endif
@end

void *castle_playlist_web_player_open(const char *source, const char *youtubeScript) {
    NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:source]];
    if (!isWebURL(url) || !NSThread.isMainThread) {
        return NULL;
    }
    NSString *bundleID = NSBundle.mainBundle.bundleIdentifier ?: @"app.castle.desktop";
    NSURL *origin = [NSURL URLWithString:[NSString stringWithFormat:@"https://%@/", bundleID]];
    if (!isEmbeddedURL(url, origin)) {
        return NULL;
    }
    WKWebViewConfiguration *configuration = [WKWebViewConfiguration new];
    configuration.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    configuration.mediaTypesRequiringUserActionForPlayback = WKAudiovisualMediaTypeNone;
    CastlePlaylistWebPlayer *player = [CastlePlaylistWebPlayer new];
    if (youtubeScript != NULL) {
        if (![url.scheme isEqualToString:@"https"] || ![url.host isEqualToString:@"www.youtube-nocookie.com"] ||
            url.port != nil || ![url.path hasPrefix:@"/embed/"]) {
            return NULL;
        }
        NSURLComponents *parts = [NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO];
        NSString *originValue = [NSString stringWithFormat:@"https://%@", origin.host];
        NSURLQueryItem *identity = [NSURLQueryItem queryItemWithName:@"origin" value:originValue];
        parts.queryItems = [(parts.queryItems ?: @[]) arrayByAddingObject:identity];
        url = parts.URL;
        player.youtube = [CastleYouTubePlayback new];
        [configuration.userContentController addScriptMessageHandler:player.youtube name:playbackChannel];
        WKUserScript *script = [[WKUserScript alloc] initWithSource:[NSString stringWithUTF8String:youtubeScript]
                                                   injectionTime:WKUserScriptInjectionTimeAtDocumentEnd
                                                forMainFrameOnly:YES];
        [configuration.userContentController addUserScript:script];
    }
    player.origin = origin;
    player.clip = [[CastlePlayerClipView alloc] initWithFrame:NSZeroRect];
    player.clip.hidden = YES;
    player.clip.wantsLayer = YES;
    player.clip.layer.masksToBounds = YES;
    player.view = [[WKWebView alloc] initWithFrame:NSZeroRect configuration:configuration];
    player.view.navigationDelegate = player;
    player.view.UIDelegate = player;
    [player.clip addSubview:player.view];

    NSString *escaped = [url.absoluteString stringByReplacingOccurrencesOfString:@"&" withString:@"&amp;"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@"\"" withString:@"&quot;"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@"<" withString:@"&lt;"];
    escaped = [escaped stringByReplacingOccurrencesOfString:@">" withString:@"&gt;"];
    NSString *html = [NSString stringWithFormat:
        @"<!doctype html><meta charset=utf-8>"
         "<style>html,body,iframe{width:100%%;height:100%%;margin:0;border:0;background:#000}"
         "iframe{display:block}</style>"
         "<iframe id=\"castle-video\" title=\"Video player\" src=\"%@\" "
         "sandbox=\"allow-scripts allow-same-origin allow-presentation\" "
         "allow=\"autoplay; encrypted-media; fullscreen; picture-in-picture\" allowfullscreen "
         "referrerpolicy=\"strict-origin-when-cross-origin\"></iframe>", escaped];
    player.navigation = [player.view loadHTMLString:html baseURL:origin];
    return (__bridge_retained void *)player;
}

void castle_playlist_web_player_place(void *handle, void *parent, CastlePlayerRect full, CastlePlayerRect visible) {
    CastlePlaylistWebPlayer *player = (__bridge CastlePlaylistWebPlayer *)handle;
    if (player.clip == nil) {
        return;
    }
    BOOL enoughSpace = !player.youtube || (full.width >= 200 && full.height >= 200);
    if (parent == NULL || visible.width <= 0 || visible.height <= 0 || !enoughSpace ||
        player.snapshot.status == CastlePlayerFailed) {
        player.clip.hidden = YES;
        [player setAutoplayVisibility:NO];
        return;
    }
    NSView *host = (__bridge NSView *)parent;
    if (player.clip.superview != host) {
        [host addSubview:player.clip positioned:NSWindowAbove relativeTo:nil];
    }
    NSRect bounds = host.bounds;
    CGFloat y = host.isFlipped ? visible.y : NSHeight(bounds) - visible.y - visible.height;
    player.clip.frame = NSMakeRect(NSMinX(bounds) + visible.x, NSMinY(bounds) + y,
                                   visible.width, visible.height);
    player.view.frame = NSMakeRect(full.x - visible.x, full.y - visible.y, full.width, full.height);
    player.clip.hidden = NO;
    BOOL windowVisible = host.window.isVisible && !host.window.isMiniaturized;
    [player setAutoplayVisibility:windowVisible &&
        visible.width * visible.height > full.width * full.height / 2];
}

CastlePlayerSnapshot castle_playlist_web_player_snapshot(void *handle) {
    return [(__bridge CastlePlaylistWebPlayer *)handle snapshot];
}

void castle_playlist_web_player_close(void *handle) {
    [(__bridge CastlePlaylistWebPlayer *)handle close];
}

void castle_playlist_web_player_release(void *handle) {
    CastlePlaylistWebPlayer *player = (__bridge_transfer CastlePlaylistWebPlayer *)handle;
    [player close];
}
