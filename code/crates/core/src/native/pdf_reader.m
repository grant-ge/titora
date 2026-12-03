// PDFKit objects stay inside one worker. Rust shares only the immutable source file.
#import <PDFKit/PDFKit.h>
#import <ImageIO/ImageIO.h>
#import <math.h>

void *docone_reader_open(const char *path, size_t *count, bool *locked, bool *copyable) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        PDFDocument *document = [[PDFDocument alloc] initWithURL:url];
        if (!document) return NULL;
        *locked = document.isLocked;
        if (*locked || !document.pageCount) return NULL;
        *count = document.pageCount;
        *copyable = document.allowsCopying;
        return (__bridge_retained void *)document;
    }
}

CFDataRef docone_reader_text(void *reader, size_t index) {
    @autoreleasepool {
        PDFDocument *doc = (__bridge PDFDocument *)reader;
        PDFPage *page = [doc pageAtIndex:index];
        if (!page || !doc.allowsCopying) return NULL;
        return CFBridgingRetain([(page.string ?: @"") dataUsingEncoding:NSUTF8StringEncoding]);
    }
}

bool docone_reader_find(void *reader, size_t index, const uint8_t *bytes, size_t length,
                        bool *has_text, void *context, bool (*hit)(void *, size_t, size_t)) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:index];
        NSString *query = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        if (!page || !query.length) return false;
        NSString *text = page.string ?: @"";
        *has_text = text.length != 0;
        NSUInteger start = 0;
        while (start < text.length) {
            NSRange match = [text rangeOfString:query options:NSCaseInsensitiveSearch
                                          range:NSMakeRange(start, text.length-start)];
            if (match.location == NSNotFound || !match.length) break;
            if (!hit(context, match.location, match.length)) break;
            start = NSMaxRange(match);
        }
        return true;
    }
}

CFDataRef docone_reader_png(void *reader, size_t index, size_t edge, size_t start, size_t length,
                           size_t *pixel_width, size_t *pixel_height, bool *has_text,
                           const void *cancel, bool (*cancelled)(const void *)) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:index];
        if (cancelled(cancel) || !page || edge == 0 || edge > 4096) return NULL;
        CGRect box = [page boundsForBox:kPDFDisplayBoxCropBox];
        bool rotated = page.rotation % 180 != 0;
        double w = rotated ? box.size.height : box.size.width;
        double h = rotated ? box.size.width : box.size.height;
        if (!isfinite(w) || !isfinite(h) || w <= 0 || h <= 0) return NULL;
        double scale = edge / MAX(w,h);
        size_t width = MAX(1, (size_t)ceil(w*scale));
        size_t height = MAX(1, (size_t)ceil(h*scale));
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef ctx = CGBitmapContextCreate(NULL,width,height,8,0,space,(CGBitmapInfo)kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(space);
        if (!ctx) return NULL;
        CGContextSetRGBFillColor(ctx,1,1,1,1);
        CGContextFillRect(ctx,CGRectMake(0,0,width,height));
        CGContextScaleCTM(ctx,scale,scale);
        CGContextSaveGState(ctx);
        [page drawWithBox:kPDFDisplayBoxCropBox toContext:ctx];
        CGContextRestoreGState(ctx);
        if (cancelled(cancel)) {
            CGContextRelease(ctx);
            return NULL;
        }
        *has_text = page.numberOfCharacters != 0;
        if (length && start <= page.numberOfCharacters && length <= page.numberOfCharacters-start) {
            PDFSelection *selection = [page selectionForRange:NSMakeRange(start,length)];
            CGContextConcatCTM(ctx,[page transformForBox:kPDFDisplayBoxCropBox]);
            CGContextSetBlendMode(ctx,kCGBlendModeMultiply);
            CGContextSetRGBFillColor(ctx,1,.78,.10,.65);
            for (PDFSelection *line in selection.selectionsByLine) {
                CGContextFillRect(ctx,[line boundsForPage:page]);
            }
        }
        CGImageRef image = CGBitmapContextCreateImage(ctx);
        CGContextRelease(ctx);
        if (!image) return NULL;
        if (cancelled(cancel)) {
            CGImageRelease(image);
            return NULL;
        }
        NSMutableData *bytes = [NSMutableData data];
        CGImageDestinationRef dest = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)bytes,
                                                                       CFSTR("public.png"),1,NULL);
        bool ok = false;
        if (dest) {
            CGImageDestinationAddImage(dest,image,NULL);
            ok = CGImageDestinationFinalize(dest);
            CFRelease(dest);
        }
        CGImageRelease(image);
        if (!ok) return NULL;
        *pixel_width=width;
        *pixel_height=height;
        return CFBridgingRetain(bytes);
    }
}

// Enumerate local destinations only. External links remain inert in the outline.
bool docone_reader_outline(void *reader, void *ctx,
                            void (*emit)(void *, size_t, size_t, const uint8_t *, size_t)) {
    @autoreleasepool {
        PDFDocument *doc = (__bridge PDFDocument *)reader;
        PDFOutline *root = doc.outlineRoot;
        if (!root) return true;
        NSMutableArray<PDFOutline *> *parents = [NSMutableArray arrayWithObject:root];
        NSMutableArray<NSNumber *> *indices = [NSMutableArray arrayWithObject:@0];
        NSHashTable<PDFOutline *> *visited = [NSHashTable hashTableWithOptions:NSPointerFunctionsObjectPointerPersonality];
        [visited addObject:root];
        while (parents.count) {
            @autoreleasepool {
                PDFOutline *parent=parents.lastObject;
                NSUInteger i=indices.lastObject.unsignedIntegerValue;
                if (i>=parent.numberOfChildren) {
                    [parents removeLastObject];
                    [indices removeLastObject];
                    continue;
                }
                indices[indices.count-1]=@(i+1);
                PDFOutline *node=[parent childAtIndex:i];
                if (!node || [visited containsObject:node]) continue;
                [visited addObject:node];
                PDFPage *page=node.destination.page;
                NSUInteger number=page && page.document==doc ? [doc indexForPage:page] : NSNotFound;
                NSData *title=[(node.label ?: @"") dataUsingEncoding:NSUTF8StringEncoding];
                emit(ctx,parents.count-1,number==NSNotFound ? 0 : number+1,title.bytes,title.length);
                if (node.numberOfChildren) {
                    [parents addObject:node];
                    [indices addObject:@0];
                }
            }
        }
        return true;
    }
}
