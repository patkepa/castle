#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

typedef void (*CastlePreviewCallback)(void *, const uint8_t *, size_t);

static BOOL isWebURL(NSURL *url) {
    return url.host.length > 0 &&
           ([url.scheme.lowercaseString isEqualToString:@"http"] ||
            [url.scheme.lowercaseString isEqualToString:@"https"]);
}

@interface CastleCanvasWebPreview : NSObject <WKNavigationDelegate, WKUIDelegate>
@property(nonatomic, strong) WKWebView *view;
@property(nonatomic) CastlePreviewCallback callback;
@property(nonatomic) void *context;
@property(nonatomic) BOOL capturing;
@property(nonatomic) NSUInteger generation;
- (void)captureFrame;
- (void)finishWithImage:(NSData *)png;
- (void)failAfterDecision;
@end

@implementation CastleCanvasWebPreview

- (void)finishWithImage:(NSData *)png {
    CastlePreviewCallback callback = self.callback;
    if (callback == NULL) {
        return;
    }
    self.callback = NULL;
    self.capturing = NO;
    self.generation++;
    callback(self.context, png.bytes, png.length);
    self.context = NULL;
}

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationAction:(WKNavigationAction *)action
    decisionHandler:(void (^)(WKNavigationActionPolicy))decision {
    // A nil target frame is a popup. It has no destination inside a preview.
    BOOL allowed = action.targetFrame != nil && isWebURL(action.request.URL);
    if (@available(macOS 11.3, *)) {
        allowed = allowed && !action.shouldPerformDownload;
    }
    if (!allowed && action.targetFrame.isMainFrame) {
        [self failAfterDecision];
    }
    decision(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}

- (void)webView:(WKWebView *)webView
    decidePolicyForNavigationResponse:(WKNavigationResponse *)response
    decisionHandler:(void (^)(WKNavigationResponsePolicy))decision {
    NSURLResponse *resource = response.response;
    NSString *disposition = [resource isKindOfClass:NSHTTPURLResponse.class]
        ? [(NSHTTPURLResponse *)resource valueForHTTPHeaderField:@"Content-Disposition"] : nil;
    BOOL allowed = isWebURL(resource.URL) && response.canShowMIMEType &&
                   ![disposition.lowercaseString hasPrefix:@"attachment"];
    if (!allowed && response.isForMainFrame) {
        [self failAfterDecision];
    }
    decision(allowed ? WKNavigationResponsePolicyAllow : WKNavigationResponsePolicyCancel);
}

- (void)failAfterDecision {
    __weak CastleCanvasWebPreview *preview = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        [preview finishWithImage:nil];
    });
}

- (void)webView:(WKWebView *)webView didFailProvisionalNavigation:(WKNavigation *)navigation
    withError:(NSError *)error {
    if (![error.domain isEqualToString:NSURLErrorDomain] || error.code != NSURLErrorCancelled) {
        [self finishWithImage:nil];
    }
}

- (void)webView:(WKWebView *)webView didFailNavigation:(WKNavigation *)navigation
    withError:(NSError *)error {
    [self finishWithImage:nil];
}

- (void)webViewWebContentProcessDidTerminate:(WKWebView *)webView {
    [self finishWithImage:nil];
}

- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    [self captureFrame];
}

- (void)captureFrame {
    if (self.capturing || !self.callback) {
        return;
    }
    self.capturing = YES;
    __weak CastleCanvasWebPreview *preview = self;
    [self.view takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image, NSError *error) {
        NSData *tiff = error == nil ? image.TIFFRepresentation : nil;
        NSBitmapImageRep *bitmap = tiff ? [NSBitmapImageRep imageRepWithData:tiff] : nil;
        NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        [preview finishWithImage:png];
    }];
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

void *castle_canvas_web_preview_start(
    const char *address, uint32_t width, uint32_t height, void *context, CastlePreviewCallback callback
) {
    NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:address]];
    if (!isWebURL(url)) {
        callback(context, NULL, 0);
        return NULL;
    }
    WKWebViewConfiguration *configuration = [WKWebViewConfiguration new];
    configuration.websiteDataStore = [WKWebsiteDataStore nonPersistentDataStore];
    configuration.preferences.javaScriptCanOpenWindowsAutomatically = NO;
    configuration.mediaTypesRequiringUserActionForPlayback = WKAudiovisualMediaTypeAll;
    configuration.allowsAirPlayForMediaPlayback = NO;

    CastleCanvasWebPreview *preview = [CastleCanvasWebPreview new];
    preview.callback = callback;
    preview.context = context;
    preview.view = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, width, height)
                                      configuration:configuration];
    preview.view.navigationDelegate = preview;
    preview.view.UIDelegate = preview;
    NSURLRequest *request = [NSURLRequest requestWithURL:url
                                            cachePolicy:NSURLRequestReloadIgnoringLocalCacheData
                                        timeoutInterval:15];
    if ([preview.view loadRequest:request] == nil) {
        [preview finishWithImage:nil];
        return NULL;
    }
    NSUInteger generation = preview.generation;
    __weak CastleCanvasWebPreview *weakPreview = preview;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        if (weakPreview.generation == generation) [weakPreview finishWithImage:nil];
    });
    return (__bridge_retained void *)preview;
}

void castle_canvas_web_preview_frame(void *job, void *context, CastlePreviewCallback callback) {
    CastleCanvasWebPreview *preview = (__bridge CastleCanvasWebPreview *)job;
    if (!preview || preview.callback) {
        callback(context, NULL, 0);
        return;
    }
    preview.context = context;
    preview.callback = callback;
    [preview captureFrame];
}

void castle_canvas_web_preview_stop(void *job) {
    if (job != NULL) {
        CastleCanvasWebPreview *preview = (__bridge_transfer CastleCanvasWebPreview *)job;
        preview.view.navigationDelegate = nil;
        preview.view.UIDelegate = nil;
        [preview.view stopLoading];
        [preview finishWithImage:nil];
    }
}
