#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

typedef struct {
    double x, y, width, height;
} CastlePlayerRect;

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
@property(nonatomic) uint32_t status;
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
- (void)close {
    self.view.navigationDelegate = nil;
    self.view.UIDelegate = nil;
    [self.view stopLoading];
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
        ? self.status == 0 && action.navigationType == WKNavigationTypeOther &&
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
                       ? self.status == 0 && (isBlankURL(resource.URL) || [resource.URL isEqual:self.origin])
                       : isEmbeddedURL(resource.URL, self.origin));
    decision(allowed ? WKNavigationResponsePolicyAllow : WKNavigationResponsePolicyCancel);
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    if (navigation == self.navigation) {
        self.status = 1;
    }
}

- (void)webView:(WKWebView *)webView didFailProvisionalNavigation:(WKNavigation *)navigation
    withError:(NSError *)error {
    if (navigation == self.navigation) {
        self.status = 2;
    }
}

- (void)webView:(WKWebView *)webView didFailNavigation:(WKNavigation *)navigation
    withError:(NSError *)error {
    if (navigation == self.navigation) {
        self.status = 2;
    }
}

- (void)webViewWebContentProcessDidTerminate:(WKWebView *)webView {
    self.status = 2;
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

void *castle_playlist_web_player_open(const char *source) {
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
         "<iframe title=\"Video player\" src=\"%@\" sandbox=\"allow-scripts allow-same-origin allow-presentation\" "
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
    if (parent == NULL || visible.width <= 0 || visible.height <= 0 || player.status == 2) {
        player.clip.hidden = YES;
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
}

uint32_t castle_playlist_web_player_status(void *handle) {
    return ((__bridge CastlePlaylistWebPlayer *)handle).status;
}

void castle_playlist_web_player_close(void *handle) {
    [(__bridge CastlePlaylistWebPlayer *)handle close];
}

void castle_playlist_web_player_release(void *handle) {
    CastlePlaylistWebPlayer *player = (__bridge_transfer CastlePlaylistWebPlayer *)handle;
    [player close];
}
