#import <Foundation/Foundation.h>
#import <Vision/Vision.h>

// The caller owns both buffers. Only a rendering of the selected ink reaches
// Vision. The rest of the page and the document are never captured.
size_t castle_ink_text(const uint8_t *png, size_t count, char *out, size_t capacity) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)png length:count freeWhenDone:NO];
        VNImageRequestHandler *reader = [[VNImageRequestHandler alloc] initWithData:data options:@{}];
        VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] init];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        request.usesLanguageCorrection = YES;
        if (@available(macOS 13, iOS 16, *)) {
            request.automaticallyDetectsLanguage = YES;
        }
        if (![reader performRequests:@[request] error:nil]) return 0;
        NSMutableArray<NSString *> *lines = [NSMutableArray array];
        for (VNRecognizedTextObservation *line in request.results) {
            NSString *text = [line topCandidates:1].firstObject.string;
            if (text.length) [lines addObject:text];
        }
        NSString *text = [lines componentsJoinedByString:@"\n"];
        if (![text getCString:out maxLength:capacity encoding:NSUTF8StringEncoding]) return 0;
        return [text lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    }
}
