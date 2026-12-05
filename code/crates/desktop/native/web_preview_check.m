// Standalone AppKit integration check. Compile this translation unit with -fobjc-arc,
// -framework AppKit and -framework WebKit, then run in a macOS GUI session.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

#import "web_preview.m"

@interface PreviewCheck : NSObject <NSApplicationDelegate>
@property(nonatomic, strong) NSURL *fixtures;
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic) int stage;
@property(nonatomic) int attempts;

@end

@implementation PreviewCheck
- (void)finish:(int)status {
    [self.window close];
    if (self.fixtures) [NSFileManager.defaultManager removeItemAtURL:self.fixtures error:nil];
    exit(status);
}
- (BOOL)write:(NSString *)text name:(NSString *)name {
    return [text writeToURL:[self.fixtures URLByAppendingPathComponent:name]
                 atomically:NO encoding:NSUTF8StringEncoding error:nil];
}
- (void)open {
    NSString *file = self.stage == 0 ? @"document.html" : @"示 例 &.css";
    NSURL *url = [self.fixtures URLByAppendingPathComponent:file];
    int result = titora_show_web_preview(url.fileSystemRepresentation, self.stage == 0);
    if (result) {
        NSLog(@"Preview failed to open: %d", result);
        [self finish:1];
        return;
    }
    self.window = NSApp.orderedWindows.firstObject;
    self.attempts = 0;
    [self poll];
}
- (void)clickLinkAtX:(CGFloat)x {
    NSPoint location = NSMakePoint(x, NSHeight(self.window.contentView.bounds) - 12);
    for (NSNumber *type in @[@(NSEventTypeLeftMouseDown), @(NSEventTypeLeftMouseUp)]) {
        NSEvent *event = [NSEvent mouseEventWithType:type.unsignedIntegerValue location:location
            modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
            windowNumber:self.window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
        NSView *hit = [self.window.contentView hitTest:location];
        if (event.type == NSEventTypeLeftMouseDown) [hit mouseDown:event];
        else [hit mouseUp:event];
    }
}
- (void)checkAnchor {
    WKWebView *view = (WKWebView *)self.window.contentView;
    if (![view.URL.fragment isEqual:@"section"]) {
        if (++self.attempts < 20) {
            [self performSelector:@selector(checkAnchor) withObject:nil afterDelay:.1];
        } else {
            NSLog(@"Same-page anchor failed (%@)", view.URL);
            [self finish:1];
        }
        return;
    }
    [self clickLinkAtX:150];
    [self performSelector:@selector(checkCrossPage) withObject:nil afterDelay:.4];
}
- (void)checkCrossPage {
    WKWebView *view = (WKWebView *)self.window.contentView;
    if (![view.URL.fragment isEqual:@"section"] || ![view.title isEqual:@"中文预览"]) {
        NSLog(@"Cross-page navigation was accepted");
        [self finish:1];
        return;
    }
    [self.window close];
    self.stage = 1;
    [self open];
}
- (void)poll {
    WKWebView *view = (WKWebView *)self.window.contentView;
    if (![view isKindOfClass:WKWebView.class]) {
        NSLog(@"Could not locate preview window");
        [self finish:1];
        return;
    }
    [view takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image, NSError *error) {
        NSBitmapImageRep *pixels = image ? [NSBitmapImageRep imageRepWithData:image.TIFFRepresentation] : nil;
        BOOL styled = NO, picture = NO;
        for (NSInteger y = 0; y < pixels.pixelsHigh; y += 8) {
            for (NSInteger x = 0; x < MIN(pixels.pixelsWide, 256); x += 8) {
                NSColor *c = [[pixels colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                styled |= c.redComponent < .06 && c.greenComponent > .94 && c.blueComponent < .06;
                picture |= c.redComponent > .8 && c.greenComponent < .4 && c.blueComponent > .8;
            }
        }
        if (styled && (self.stage != 0 || (picture && [view.title isEqual:@"中文预览"]))) {
            if (self.stage == 0) {
                [self clickLinkAtX:50];
                self.attempts = 0;
                [self checkAnchor];
            } else {
                [self finish:0];
            }
        } else if (++self.attempts >= 80) {
            NSLog(@"Preview check stage %d failed (%@, style=%d image=%d, %@)", self.stage, view.URL, styled, picture, error);
            [self finish:1];
        } else {
            [self performSelector:@selector(poll) withObject:nil afterDelay:0.1];
        }
    }];
}
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSFileManager *fm = NSFileManager.defaultManager;
    self.fixtures = [fm.temporaryDirectory URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
    NSString *html = @"<!doctype html><title>中文预览</title><link rel=stylesheet href='示 例 &amp;.css'>"
                      "<h1 class=样式>中文标题</h1><img id=inside src='picture.svg'><img id=outside src='alias.svg'>"
                      "<a href='#section' style='position:fixed;top:0;left:0;width:99px;height:24px'>目录</a>"
                      "<a href='other.html' style='position:fixed;top:0;left:100px;width:99px;height:24px'>另页</a>"
                      "<p style='margin-top:150vh' id='section'>目录项</p>"
                      "<script>document.body.hidden = true</script>";
    if (![fm createDirectoryAtURL:self.fixtures withIntermediateDirectories:NO attributes:nil error:nil] ||
        ![self write:html name:@"document.html"] ||
        ![self write:@"h1.样式 {background:lime} html:lang(zh-CN) h1 {background:white}"
                     "html:lang(zh-CN) body:has(h2):has(a):has(button):has(li):has(td) h1 {background:lime}" name:@"示 例 &.css"] ||
        ![self write:@"<svg xmlns='http://www.w3.org/2000/svg' width='64' height='64'><rect width='64' height='64' fill='magenta'/></svg>" name:@"picture.svg"] ||
        ![fm createSymbolicLinkAtURL:[self.fixtures URLByAppendingPathComponent:@"alias.svg"]
                  withDestinationURL:[self.fixtures URLByAppendingPathComponent:@"picture.svg"] error:nil]) {
        [self finish:1];
        return;
    }
    // Check both the initial stat and a file growing after a successful open.
    NSURL *large = [self.fixtures URLByAppendingPathComponent:@"large.css"];
    if (![self write:@"" name:@"large.css"]) { [self finish:1]; return; }
    int folder = open(self.fixtures.fileSystemRepresentation, O_RDONLY | O_DIRECTORY);
    int error = 0;
    int fd = openResource(folder, @[@"large.css"], &error);
    NSFileHandle *writer = [NSFileHandle fileHandleForWritingAtPath:large.path];
    BOOL valid = fd >= 0 && [writer truncateAtOffset:maxResourceBytes + 1 error:nil] &&
        readBounded(fd, &error) == nil && error == EFBIG &&
        titora_show_web_preview(large.fileSystemRepresentation, true) == EFBIG &&
        openResource(folder, @[@"alias.svg"], &error) < 0;
    if (fd >= 0) close(fd);
    close(folder);
    if (!valid) { NSLog(@"Resource bounds check failed"); [self finish:1]; return; }
    [self open];
}
@end

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        PreviewCheck *check = [PreviewCheck new];
        NSApp.delegate = check;
        [NSApp run];
        return 1;
    }
}
