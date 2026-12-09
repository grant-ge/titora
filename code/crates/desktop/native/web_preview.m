#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

static NSString *const scheme = @"titora-preview";
static NSString *const origin = @"titora-preview://local/";

static NSString *resourceType(NSString *filename) {
    static NSDictionary *types;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        types = @{@"css": @"text/css; charset=utf-8", @"png": @"image/png", @"jpg": @"image/jpeg",
                  @"jpeg": @"image/jpeg", @"gif": @"image/gif", @"webp": @"image/webp",
                  @"avif": @"image/avif", @"svg": @"image/svg+xml", @"bmp": @"image/bmp",
                  @"ico": @"image/x-icon", @"tif": @"image/tiff", @"tiff": @"image/tiff"};
    });
    return types[filename.pathExtension.lowercaseString];
}

// Walk relative to an open directory. Reject symlinks at every step, including
// the final open, so renames cannot redirect a checked path outside the folder.
static const size_t maxResourceBytes = 16 * 1024 * 1024;

static int openResource(int folder, NSArray<NSString *> *parts, int *error) {
    int fd = dup(folder);
    for (NSUInteger i = 0; fd >= 0 && i < parts.count; ++i) {
        NSString *part = parts[i];
        const char *name = part.fileSystemRepresentation;
        if (!name || !*name || strchr(name, '/') || [part isEqual:@"."] || [part isEqual:@".."] ||
            [part rangeOfString:@"\0"].location != NSNotFound) {
            close(fd);
            *error = EACCES;
            return -1;
        }
        int flags = O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK;
        if (i + 1 < parts.count) flags |= O_DIRECTORY;
        int child = openat(fd, name, flags);
        int saved = errno;
        close(fd);
        fd = child;
        if (fd < 0) {
            *error = saved;
            return -1;
        }
    }
    if (fd < 0) {
        *error = errno;
        return -1;
    }
    struct stat info;
    if (fstat(fd, &info) < 0 || !S_ISREG(info.st_mode)) {
        close(fd);
        *error = EACCES;
        return -1;
    }
    if (info.st_size > (off_t)maxResourceBytes) {
        close(fd);
        *error = EFBIG;
        return -1;
    }
    return fd;
}

// fstat is only a preflight. Probe one byte beyond the remaining budget in
// case a writer extends the file while we are reading it.
static NSData *readBounded(int fd, int *error) {
    NSMutableData *data = [NSMutableData data];
    uint8_t buffer[64 * 1024];
    for (;;) {
        size_t remaining = maxResourceBytes - data.length;
        ssize_t n = read(fd, buffer, MIN(sizeof(buffer), remaining + 1));
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 || (size_t)n > remaining) {
            *error = n < 0 ? errno : EFBIG;
            return nil;
        }
        if (n == 0) return data;
        [data appendBytes:buffer length:(NSUInteger)n];
    }
}

static NSData *specimen(NSString *styleURL, BOOL english) {
    NSString *body = english ?
        @"<h1>Style preview</h1><h2>Typography</h2><p>A paragraph with <a href='#'>a link</a>.</p>"
         "<button type='button'>Button</button><ul><li>First item</li><li>Second item</li></ul>"
         "<table><thead><tr><th>Item</th><th>Quantity</th></tr></thead>"
         "<tbody><tr><td>Notebook</td><td>2</td></tr></tbody></table>" :
        @"<h1>样式预览</h1><h2>文字排版</h2><p>这是一段带有<a href='#'>链接</a>的文字。</p>"
         "<button type='button'>按钮</button><ul><li>第一项</li><li>第二项</li></ul>"
         "<table><thead><tr><th>物品</th><th>数量</th></tr></thead>"
         "<tbody><tr><td>笔记本</td><td>2</td></tr></tbody></table>";
    NSString *html = [NSString stringWithFormat:
        @"<!doctype html><html lang='%@'><head><meta charset='utf-8'><link rel='stylesheet' "
         "href='%@'></head><body>%@</body></html>", english ? @"en" : @"zh-CN", styleURL, body];
    return [html dataUsingEncoding:NSUTF8StringEncoding];
}

@interface TitoraPreviewView : WKWebView
@end
@implementation TitoraPreviewView
// Suppress WebKit's open-link, save-image and download menu actions.
- (NSMenu *)menuForEvent:(NSEvent *)event { return nil; }
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender { return NSDragOperationNone; }
@end

@interface TitoraPreview : NSObject <WKURLSchemeHandler, WKNavigationDelegate, WKUIDelegate, NSWindowDelegate>
@property(nonatomic) int folder;
@property(nonatomic, strong) NSURL *entry;
@property(nonatomic, strong) NSData *html;
@property(nonatomic, strong) NSURL *styleURL;
@property(nonatomic, copy) NSString *filename;
@property(nonatomic, strong) NSOperationQueue *reads;
@property(nonatomic, strong) NSMapTable *pending;
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic) BOOL awaitingEntry;
@end

@implementation TitoraPreview
- (instancetype)init {
    if ((self = [super init])) {
        _folder = -1;
        _reads = [NSOperationQueue new];
        _reads.maxConcurrentOperationCount = 1;
        _pending = [NSMapTable strongToStrongObjectsMapTable];
    }
    return self;
}
- (void)dealloc {
    if (_folder >= 0) close(_folder);
}

- (void)respond:(id<WKURLSchemeTask>)task data:(NSData *)data mime:(NSString *)mime {
    NSURL *url = task.request.URL;
    if (!data) {
        [task didFailWithError:[NSError errorWithDomain:NSURLErrorDomain
                                                   code:NSURLErrorResourceUnavailable userInfo:nil]];
        return;
    }
    NSDictionary *headers = @{
        @"Content-Type": mime,
        @"X-Content-Type-Options": @"nosniff",
        @"X-DNS-Prefetch-Control": @"off",
        @"Content-Security-Policy":
            @"default-src 'none'; style-src titora-preview: 'unsafe-inline'; "
             "img-src titora-preview: data:; base-uri 'none'; form-action 'none'; sandbox allow-same-origin"
    };
    [task didReceiveResponse:[[NSHTTPURLResponse alloc] initWithURL:url statusCode:200
                                                       HTTPVersion:@"HTTP/1.1" headerFields:headers]];
    [task didReceiveData:data];
    [task didFinish];
}
- (void)webView:(WKWebView *)view startURLSchemeTask:(id<WKURLSchemeTask>)task {
    NSURL *url = task.request.URL;
    NSString *mime = nil;
    NSArray *parts = nil;
    if ([url isEqual:self.entry]) {
        mime = @"text/html; charset=utf-8";
        if (self.html) {
            [self respond:task data:self.html mime:mime];
            return;
        }
        parts = @[self.filename];
    } else if ([url isEqual:self.styleURL]) {
        mime = @"text/css; charset=utf-8";
        parts = @[self.filename];
    } else if ([url.scheme isEqual:scheme] && [url.host isEqual:@"local"] &&
               [task.request.HTTPMethod isEqual:@"GET"] && [url.path hasPrefix:@"/"]) {
        mime = resourceType(url.lastPathComponent);
        parts = [[url.path substringFromIndex:1] componentsSeparatedByString:@"/"];
    }
    if (!mime || !parts) {
        [self respond:task data:nil mime:nil];
        return;
    }
    NSBlockOperation *operation = [NSBlockOperation blockOperationWithBlock:^{
        int error;
        int fd = openResource(self.folder, parts, &error);
        NSData *data = fd >= 0 ? readBounded(fd, &error) : nil;
        if (fd >= 0) close(fd);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (![self.pending objectForKey:task]) return;
            [self.pending removeObjectForKey:task];
            [self respond:task data:data mime:mime];
        });
    }];
    [self.pending setObject:operation forKey:task];
    [self.reads addOperation:operation];
}
- (void)webView:(WKWebView *)view stopURLSchemeTask:(id<WKURLSchemeTask>)task {
    [[self.pending objectForKey:task] cancel];
    [self.pending removeObjectForKey:task];
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action
 decisionHandler:(void (^)(WKNavigationActionPolicy))decide {
    BOOL allow = self.awaitingEntry && action.targetFrame.mainFrame &&
        action.navigationType == WKNavigationTypeOther && [action.request.URL isEqual:self.entry];
    if (allow) self.awaitingEntry = NO;
    if (!allow && action.navigationType == WKNavigationTypeLinkActivated &&
        action.targetFrame.mainFrame && action.sourceFrame.mainFrame &&
        action.request.URL.fragment != nil && !action.shouldPerformDownload) {
        NSURLComponents *target = [NSURLComponents componentsWithURL:action.request.URL resolvingAgainstBaseURL:NO];
        target.fragment = nil;
        allow = [target.URL isEqual:self.entry];
    }
    decide(allow ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)webView:(WKWebView *)view runOpenPanelWithParameters:(WKOpenPanelParameters *)parameters
 initiatedByFrame:(WKFrameInfo *)frame completionHandler:(void (^)(NSArray<NSURL *> *))completion {
    completion(nil);
}
- (void)windowWillClose:(NSNotification *)note {
    WKWebView *view = (WKWebView *)self.window.contentView;
    [self.reads cancelAllOperations];
    [self.pending removeAllObjects];
    [view stopLoading];
    view.navigationDelegate = nil;
    view.UIDelegate = nil;
    // Break the window -> web view -> scheme handler ownership cycle.
    self.window = nil;
}
@end

int titora_show_web_preview(const char *path, bool english) {
    if (![NSThread isMainThread]) return EPERM;
    @autoreleasepool {
        NSString *file = [NSFileManager.defaultManager stringWithFileSystemRepresentation:path length:strlen(path)];
        if (!file.length) return EINVAL;
        NSString *name = file.lastPathComponent;
        NSString *ext = name.pathExtension.lowercaseString;
        BOOL css = [ext isEqual:@"css"];
        if (!css && ![ext isEqual:@"html"] && ![ext isEqual:@"htm"]) return EINVAL;
        TitoraPreview *preview = [TitoraPreview new];
        NSString *parent = file.stringByDeletingLastPathComponent;
        preview.folder = open(parent.length ? parent.fileSystemRepresentation : ".", O_RDONLY | O_DIRECTORY | O_CLOEXEC);
        if (preview.folder < 0) return errno;
        int error;
        int fd = openResource(preview.folder, @[name], &error);
        if (fd < 0) return error;
        close(fd);
        preview.filename = name;
        NSString *encoded = [name stringByAddingPercentEncodingWithAllowedCharacters:
                             NSCharacterSet.alphanumericCharacterSet];
        NSURL *url = [NSURL URLWithString:[origin stringByAppendingString:encoded]];
        preview.entry = css ? [NSURL URLWithString:origin] : url;
        preview.html = css ? specimen(encoded, english) : nil;
        if (css) {
            preview.styleURL = url;
        }
        WKWebViewConfiguration *config = [WKWebViewConfiguration new];
        config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
        config.defaultWebpagePreferences.allowsContentJavaScript = NO;
        config.preferences.javaScriptCanOpenWindowsAutomatically = NO;
        [config setURLSchemeHandler:preview forURLScheme:scheme];

        NSRect rect = NSMakeRect(0, 0, 840, 620);
        WKWebView *view = [[TitoraPreviewView alloc] initWithFrame:rect configuration:config];
        view.navigationDelegate = preview;
        view.UIDelegate = preview;
        NSWindow *window = [[NSWindow alloc] initWithContentRect:rect
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                      NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.title = [NSString stringWithFormat:english ? @"Preview — %@" : @"预览 — %@", name];
        window.contentView = view;
        window.delegate = preview;
        preview.window = window;
        [window center];
        [window makeKeyAndOrderFront:nil];

        // Install the network block before parsing any document or stylesheet.
        NSString *rules =
            @"[{\"trigger\":{\"url-filter\":\".*\"},\"action\":{\"type\":\"block\"}},"
             "{\"trigger\":{\"url-filter\":\"^titora-preview://local/\"},\"action\":{\"type\":\"ignore-previous-rules\"}},"
             "{\"trigger\":{\"url-filter\":\"^data:image/\"},\"action\":{\"type\":\"ignore-previous-rules\"}}]";
        [WKContentRuleListStore.defaultStore compileContentRuleListForIdentifier:@"TitoraOfflinePreview"
            encodedContentRuleList:rules completionHandler:^(WKContentRuleList *list, NSError *failure) {
                if (!preview.window) return;
                if (!list) {
                    NSTextField *message = [NSTextField wrappingLabelWithString:
                        english ? @"Unable to initialize offline preview." : @"无法初始化离线预览。"];
                    // The scheme handler owns the window through its web view.
                    [view addSubview:message];
                    message.frame = NSInsetRect(view.bounds, 20, 20);
                    return;
                }
                [view.configuration.userContentController addContentRuleList:list];
                preview.awaitingEntry = YES;
                [view loadRequest:[NSURLRequest requestWithURL:preview.entry]];
            }];
        return 0;
    }
}

#import <Quartz/Quartz.h>

// The view holds the immutable snapshot, including after its Titora tab closes.
@interface TitoraSlideView : QLPreviewView
@property(nonatomic) void *lease;
@property(nonatomic) void (*releaseLease)(void *);
@end
@implementation TitoraSlideView
- (void)dealloc { if (_lease) _releaseLease(_lease); }
@end

int titora_show_slides(const char *path, const char *title, void *lease, void (*release)(void *)) {
    if (![NSThread isMainThread]) return EPERM;
    NSRect rect = NSMakeRect(0, 0, 900, 640);
    TitoraSlideView *view = [[TitoraSlideView alloc] initWithFrame:rect style:QLPreviewViewStyleNormal];
    if (!view) return ENOTSUP;
    // NSWindowController owns the window until close; the close observer releases the controller.
    NSWindow *window = [[NSWindow alloc] initWithContentRect:rect
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    if (!window) return ENOMEM;
    window.releasedWhenClosed = NO;
    window.title = [NSString stringWithUTF8String:title];
    window.contentView = view;
    view.lease = lease;
    view.releaseLease = release;
    view.shouldCloseWithWindow = YES;
    view.previewItem = [NSURL fileURLWithPath:[NSFileManager.defaultManager stringWithFileSystemRepresentation:path length:strlen(path)]];
    __block NSWindowController *owner = [[NSWindowController alloc] initWithWindow:window];
    __block id token;
    token = [NSNotificationCenter.defaultCenter addObserverForName:NSWindowWillCloseNotification object:window queue:nil
        usingBlock:^(NSNotification *note) {
            [NSNotificationCenter.defaultCenter removeObserver:token];
            token = nil;
            owner.window = nil;
            owner = nil;
        }];
    [window center];
    [owner showWindow:nil];
    return 0;
}
