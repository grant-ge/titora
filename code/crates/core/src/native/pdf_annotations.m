// The edit log is replayed into a private PDFKit document for rendering or saving.
#import <PDFKit/PDFKit.h>
#import <CoreGraphics/CoreGraphics.h>

static bool hasSignature(CGPDFArrayRef fields) {
    NSMutableArray<NSValue *> *pending = [NSMutableArray arrayWithObject:[NSValue valueWithPointer:fields]];
    NSMutableSet<NSValue *> *seen = [NSMutableSet set];
    while (pending.count) {
        NSValue *key = pending.lastObject;
        [pending removeLastObject];
        if ([seen containsObject:key])
            continue;
        [seen addObject:key];
        CGPDFArrayRef children = (CGPDFArrayRef)key.pointerValue;
        for (size_t i = 0; i < CGPDFArrayGetCount(children); ++i) {
            CGPDFDictionaryRef field = NULL;
            if (!CGPDFArrayGetDictionary(children, i, &field))
                continue;
            const char *type = NULL;
            if (CGPDFDictionaryGetName(field, "FT", &type) && strcmp(type, "Sig") == 0)
                return true;
            CGPDFArrayRef kids = NULL;
            if (CGPDFDictionaryGetArray(field, "Kids", &kids)) {
                [pending addObject:[NSValue valueWithPointer:kids]];
            }
        }
    }
    return false;
}

bool docone_annotations_allowed(void *reader) {
    @autoreleasepool {
        PDFDocument *doc = (__bridge PDFDocument *)reader;
        if (doc.isEncrypted || !doc.allowsCommenting || !doc.documentRef)
            return false;
        CGPDFDictionaryRef catalog = CGPDFDocumentGetCatalog(doc.documentRef), form = NULL;
        CGPDFObjectRef value = NULL;
        if (!catalog || CGPDFDictionaryGetObject(catalog, "Perms", &value))
            return false;
        if (CGPDFDictionaryGetDictionary(catalog, "AcroForm", &form)) {
            CGPDFArrayRef fields = NULL;
            if (CGPDFDictionaryGetObject(form, "XFA", &value) ||
                (CGPDFDictionaryGetArray(form, "Fields", &fields) && hasSignature(fields)))
                return false;
        }
        return true;
    }
}

// Display coordinates are fractions of the rotated crop box, measured from top left.
static CGPoint pagePoint(PDFPage *page, double x, double y) {
    CGRect box = [page boundsForBox:kPDFDisplayBoxCropBox];
    CGAffineTransform t = [page transformForBox:kPDFDisplayBoxCropBox];
    CGRect display = CGRectApplyAffineTransform(box, t);
    return CGPointApplyAffineTransform(CGPointMake(CGRectGetMinX(display) + x * display.size.width,
                                                   CGRectGetMaxY(display) - y * display.size.height),
                                       CGAffineTransformInvert(t));
}

bool docone_range_at_points(void *reader, size_t pageIndex, double x1, double y1, double x2, double y2,
                            size_t *start, size_t *length) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:pageIndex];
        PDFSelection *selection = [page selectionFromPoint:pagePoint(page, x1, y1)
                                                   toPoint:pagePoint(page, x2, y2)];
        if ([selection numberOfTextRangesOnPage:page] != 1)
            return false;
        NSRange range = [selection rangeAtIndex:0 onPage:page];
        if (range.location == NSNotFound || !range.length)
            return false;
        *start = range.location;
        *length = range.length;
        return true;
    }
}
static NSArray<PDFAnnotation *> *editableTypes(PDFPage *page) {
    NSMutableArray *out = [NSMutableArray array];
    for (PDFAnnotation *a in page.annotations) {
        if ([a.type isEqualToString:@"Highlight"] || [a.type isEqualToString:@"Text"])
            [out addObject:a];
    }
    return out;
}
static bool locked(PDFAnnotation *a) {
    unsigned flags = [[a valueForAnnotationKey:PDFAnnotationKeyFlags] unsignedIntValue];
    return (flags & (64 | 128 | 512)) != 0;
}
CFDataRef docone_annotations_list(void *reader, size_t pageIndex) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:pageIndex];
        NSMutableArray *items = [NSMutableArray array];
        for (PDFAnnotation *a in editableTypes(page)) {
            [items addObject:@{
                @"highlight" : @([a.type isEqualToString:@"Highlight"]),
                @"contents" : a.contents ?: @"",
                @"locked" : @(locked(a))
            }];
        }
        return CFBridgingRetain([NSJSONSerialization dataWithJSONObject:items options:0 error:NULL]);
    }
}
bool docone_annotation_highlight(void *reader, size_t pageIndex, size_t start, size_t length,
                                 const uint8_t *bytes, size_t size) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:pageIndex];
        NSUInteger count = page.numberOfCharacters;
        if (!length || start > count || length > count - start)
            return false;
        PDFSelection *selection = [page selectionForRange:NSMakeRange(start, length)];
        CGRect crop = [page boundsForBox:kPDFDisplayBoxCropBox];
        NSMutableArray<NSValue *> *lines = [NSMutableArray array];
        CGRect bounds = CGRectNull;
        for (PDFSelection *line in selection.selectionsByLine) {
            CGRect rect = CGRectIntersection([line boundsForPage:page], crop);
            if (CGRectIsEmpty(rect))
                continue;
            [lines addObject:[NSValue valueWithRect:rect]];
            bounds = CGRectUnion(bounds, rect);
        }
        if (lines.count == 0)
            return false;
        PDFAnnotation *a = [[PDFAnnotation alloc] initWithBounds:bounds
                                                         forType:PDFAnnotationSubtypeHighlight
                                                  withProperties:nil];
        NSMutableArray *quads = [NSMutableArray arrayWithCapacity:4 * lines.count];
        for (NSValue *line in lines) {
            CGRect rect = CGRectOffset(line.rectValue, -bounds.origin.x, -bounds.origin.y);
            CGFloat l = CGRectGetMinX(rect), r = CGRectGetMaxX(rect), t = CGRectGetMaxY(rect),
                    b = CGRectGetMinY(rect);
            for (NSValue *point in @[
                     [NSValue valueWithPoint:NSMakePoint(l, t)], [NSValue valueWithPoint:NSMakePoint(r, t)],
                     [NSValue valueWithPoint:NSMakePoint(l, b)], [NSValue valueWithPoint:NSMakePoint(r, b)]
                 ])
                [quads addObject:point];
        }
        a.quadrilateralPoints = quads;
        a.color = [NSColor colorWithSRGBRed:1 green:.82 blue:.12 alpha:.6];
        a.contents = [[NSString alloc] initWithBytes:bytes length:size encoding:NSUTF8StringEncoding];
        [page addAnnotation:a];
        return true;
    }
}
bool docone_annotation_note(void *reader, size_t pageIndex, double x, double y, const uint8_t *bytes,
                            size_t size) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:pageIndex];
        CGRect crop = [page boundsForBox:kPDFDisplayBoxCropBox];
        CGPoint p = pagePoint(page, x, y);
        CGFloat side = MIN(20., MIN(crop.size.width, crop.size.height));
        if (side <= 0.)
            return false;
        CGRect rect = CGRectMake(MAX(CGRectGetMinX(crop), MIN(p.x - side / 2., CGRectGetMaxX(crop) - side)),
                                 MAX(CGRectGetMinY(crop), MIN(p.y - side / 2., CGRectGetMaxY(crop) - side)),
                                 side, side);
        PDFAnnotation *a = [[PDFAnnotation alloc] initWithBounds:rect
                                                         forType:PDFAnnotationSubtypeText
                                                  withProperties:nil];
        a.iconType = kPDFTextAnnotationIconNote;
        a.color = NSColor.systemYellowColor;
        a.contents = [[NSString alloc] initWithBytes:bytes length:size encoding:NSUTF8StringEncoding];
        [page addAnnotation:a];
        return true;
    }
}
bool docone_annotation_update(void *reader, size_t pageIndex, size_t index, bool remove,
                              const uint8_t *bytes, size_t size) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:pageIndex];
        NSArray *annotations = editableTypes(page);
        if (index >= annotations.count)
            return false;
        PDFAnnotation *a = annotations[index];
        if (locked(a))
            return false;
        if (remove)
            [page removeAnnotation:a];
        else
            a.contents = [[NSString alloc] initWithBytes:bytes length:size encoding:NSUTF8StringEncoding];
        return true;
    }
}
bool docone_annotations_write(void *reader, const char *path) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        return [(__bridge PDFDocument *)reader writeToURL:url];
    }
}

bool docone_assembly_allowed(void *reader) {
    return [(__bridge PDFDocument *)reader allowsDocumentAssembly];
}

int docone_page_rotation(void *reader, size_t index) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:index];
        return (int)((page.rotation % 360 + 360) % 360);
    }
}

bool docone_rotate_page(void *reader, size_t index, bool clockwise) {
    @autoreleasepool {
        PDFPage *page = [(__bridge PDFDocument *)reader pageAtIndex:index];
        if (!page)
            return false;
        page.rotation = (docone_page_rotation(reader, index) + (clockwise ? 90 : 270)) % 360;
        return true;
    }
}

// Keep page objects in their owning document so local destinations follow the moved pages.
bool docone_order_pages(void *reader, const size_t *order, size_t count) {
    @autoreleasepool {
        PDFDocument *doc = (__bridge PDFDocument *)reader;
        if (count != doc.pageCount)
            return false;
        if (count > SIZE_MAX / sizeof(NSUInteger))
            return false;
        NSMutableData *identityStorage = [NSMutableData dataWithLength:count * sizeof(NSUInteger)];
        NSMutableData *indexStorage = [NSMutableData dataWithLength:count * sizeof(NSUInteger)];
        NSUInteger *at = identityStorage.mutableBytes, *where = indexStorage.mutableBytes;
        if (!at || !where)
            return false;
        for (NSUInteger i = 0; i < count; ++i)
            at[i] = where[i] = i;
        for (NSUInteger i = 0; i < count; ++i) {
            if (!order[i] || order[i] > count)
                return false;
            NSUInteger wanted = order[i] - 1, from = where[wanted];
            if (from == i)
                continue;
            if (from < i)
                return false;
            [doc exchangePageAtIndex:from withPageAtIndex:i];
            NSUInteger displaced = at[i];
            at[from] = displaced;
            where[displaced] = from;
            at[i] = wanted;
            where[wanted] = i;
        }
        return true;
    }
}
