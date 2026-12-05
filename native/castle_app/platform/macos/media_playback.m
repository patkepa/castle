#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#import <QuartzCore/QuartzCore.h>

typedef void (*CastleFrameCallback)(void *, const uint8_t *, uint32_t, uint32_t, size_t);

typedef struct {
    double position;
    double duration;
    uint32_t status;
    uint32_t playing;
    uint32_t ended;
} CastlePlaybackStatus;

@interface CastlePlayback : NSObject
@property(nonatomic, strong) AVPlayer *player;
@property(nonatomic, strong) AVPlayerItemVideoOutput *output;
@property(nonatomic, strong) id endObserver;
@property(nonatomic, assign) BOOL ended;
@property(nonatomic, assign) BOOL forceFrame;
@property(nonatomic, assign) NSUInteger command;
@end

@implementation CastlePlayback
- (void)dealloc {
    if (_endObserver != nil) {
        [NSNotificationCenter.defaultCenter removeObserver:_endObserver];
    }
}
@end

void *castle_playback_open(const char *source, bool video) {
    NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:source]];
    NSString *scheme = url.scheme.lowercaseString;
    if (url == nil || (!url.isFileURL && !(url.host.length > 0 &&
            ([scheme isEqualToString:@"http"] || [scheme isEqualToString:@"https"])))) {
        return NULL;
    }
    AVPlayerItem *item = [AVPlayerItem playerItemWithURL:url];
    if (item == nil) {
        return NULL;
    }
    CastlePlayback *session = [CastlePlayback new];
    if (video) {
        NSDictionary *settings = @{
            (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
            AVVideoAllowWideColorKey: @NO,
        };
        session.output = [[AVPlayerItemVideoOutput alloc] initWithOutputSettings:settings];
        [item addOutput:session.output];
    }
    session.player = [AVPlayer playerWithPlayerItem:item];
    session.forceFrame = YES;
    __weak CastlePlayback *weakSession = session;
    session.endObserver = [NSNotificationCenter.defaultCenter
        addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:item
        queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *notification) {
            (void)notification;
            weakSession.ended = YES;
        }];
    return (__bridge_retained void *)session;
}

void castle_playback_close(void *handle) {
    CastlePlayback *session = (__bridge_transfer CastlePlayback *)handle;
    [session.player pause];
    [session.player replaceCurrentItemWithPlayerItem:nil];
}

void castle_playback_play(void *handle, bool play) {
    CastlePlayback *session = (__bridge CastlePlayback *)handle;
    session.command += 1;
    if (play) {
        [session.player play];
    } else {
        [session.player pause];
    }
}

void castle_playback_mute(void *handle, bool mute) {
    CastlePlayback *session = (__bridge CastlePlayback *)handle;
    session.player.muted = mute;
}

void castle_playback_seek(void *handle, double seconds) {
    CastlePlayback *session = (__bridge CastlePlayback *)handle;
    session.command += 1;
    session.ended = NO;
    session.forceFrame = YES;
    [session.player seekToTime:CMTimeMakeWithSeconds(seconds, 600)
               toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
}

void castle_playback_resume(void *handle, double seconds) {
    CastlePlayback *session = (__bridge CastlePlayback *)handle;
    NSUInteger command = ++session.command;
    session.ended = NO;
    session.forceFrame = YES;
    __weak CastlePlayback *weakSession = session;
    [session.player seekToTime:CMTimeMakeWithSeconds(seconds, 600)
               toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero completionHandler:^(BOOL finished) {
        if (!finished) {
            return;
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            CastlePlayback *active = weakSession;
            if (active.command == command) {
                [active.player play];
            }
        });
    }];
}

void castle_playback_poll(
    void *handle, CastlePlaybackStatus *status, void *context, CastleFrameCallback frame
) {
    CastlePlayback *session = (__bridge CastlePlayback *)handle;
    AVPlayerItem *item = session.player.currentItem;
    *status = (CastlePlaybackStatus) {
        .position = CMTimeGetSeconds(session.player.currentTime),
        .duration = CMTimeGetSeconds(item.duration),
        .status = item.status == AVPlayerItemStatusReadyToPlay ? 1 :
                  (item.status == AVPlayerItemStatusFailed ? 2 : 0),
        .playing = session.player.timeControlStatus != AVPlayerTimeControlStatusPaused,
        .ended = session.ended,
    };
    if (status->status != 1 || session.output == nil) {
        return;
    }
    CMTime time = [session.output itemTimeForHostTime:CACurrentMediaTime()];
    if (!CMTIME_IS_NUMERIC(time)) {
        time = session.player.currentTime;
    }
    if (!session.forceFrame && ![session.output hasNewPixelBufferForItemTime:time]) {
        return;
    }
    CVPixelBufferRef buffer = [session.output copyPixelBufferForItemTime:time itemTimeForDisplay:NULL];
    if (buffer == NULL) {
        return;
    }
    session.forceFrame = NO;
    if (CVPixelBufferLockBaseAddress(buffer, kCVPixelBufferLock_ReadOnly) == kCVReturnSuccess) {
        const size_t width = CVPixelBufferGetWidth(buffer);
        const size_t height = CVPixelBufferGetHeight(buffer);
        const uint8_t *pixels = CVPixelBufferGetBaseAddress(buffer);
        if (pixels != NULL && width <= UINT32_MAX && height <= UINT32_MAX &&
                CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_32BGRA) {
            frame(context, pixels, (uint32_t)width, (uint32_t)height, CVPixelBufferGetBytesPerRow(buffer));
        }
        CVPixelBufferUnlockBaseAddress(buffer, kCVPixelBufferLock_ReadOnly);
    }
    CVPixelBufferRelease(buffer);
}
