// This entry point runs only in the single-page worker. Keep Vision out of
// the main executable's static framework dependencies.
#import <Foundation/Foundation.h>
#import <Vision/Vision.h>
#import <ImageIO/ImageIO.h>

CFDataRef titora_recognize_page(const uint8_t *bytes, size_t size) {
    @autoreleasepool {
        if (!bytes || !size || size > 16 * 1024 * 1024) return NULL;
        NSBundle *vision = [NSBundle bundleWithPath:@"/System/Library/Frameworks/Vision.framework"];
        if (![vision load]) return NULL;
        NSData *png = [NSData dataWithBytesNoCopy:(void *)bytes length:size freeWhenDone:NO];
        CGImageSourceRef src = CGImageSourceCreateWithData((__bridge CFDataRef)png, NULL);
        if (!src) return NULL;
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src, 0, NULL));
        size_t width = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        size_t height = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        if (!width || !height || width > 2400 || height > 2400 || CGImageSourceGetCount(src) != 1) {
            CFRelease(src);
            return NULL;
        }
        CGImageRef image = CGImageSourceCreateImageAtIndex(src, 0, NULL);
        CFRelease(src);
        if (!image) return NULL;
        VNImageRequestHandler *handler = [[NSClassFromString(@"VNImageRequestHandler") alloc]
                                         initWithCGImage:image options:@{}];
        CGImageRelease(image);
        VNRecognizeTextRequest *request = [NSClassFromString(@"VNRecognizeTextRequest") new];
        if (!handler || !request) return NULL;
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        request.recognitionLanguages = @[@"zh-Hans", @"en-US"];
        request.usesLanguageCorrection = NO;
        if (![handler performRequests:@[request] error:NULL] || request.results.count > 4096) return NULL;
        NSMutableArray *lines = [NSMutableArray array];
        for (VNRecognizedTextObservation *obs in request.results) {
            VNRecognizedText *candidate = [obs topCandidates:1].firstObject;
            if (!candidate || !candidate.string.length) continue;
            CGRect b = obs.boundingBox;
            [lines addObject:@{@"text":candidate.string, @"confidence":@(candidate.confidence),
                @"rect":@[@(b.origin.x),@(1-CGRectGetMaxY(b)),@(b.size.width),@(b.size.height)]}];
        }
        NSData *result = [NSJSONSerialization dataWithJSONObject:lines options:0 error:NULL];
        return result.length <= 2 * 1024 * 1024 ? CFBridgingRetain(result) : NULL;
    }
}
