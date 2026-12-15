// Build a delivery copy from selected pages. Keep annotation objects editable and
// translate local destinations to pages in the new document.
#import <PDFKit/PDFKit.h>

void *titora_empty_pdf(void) { return (__bridge_retained void *)[[PDFDocument alloc] init]; }

typedef struct { size_t start, count, offset; } TitoraPageSpan;
typedef struct { const TitoraPageSpan *spans; size_t length; } TitoraPagePlan;

static PDFDestination *mappedDestination(PDFDestination *original, PDFDocument *source, TitoraPagePlan plan,
                                         PDFDocument *output, NSUInteger offset) {
    if (!original.page || original.page.document != source)
        return nil;
    NSUInteger index = [source indexForPage:original.page];
    PDFPage *page = nil;
    for (size_t i = 0; i < plan.length; ++i) {
        TitoraPageSpan span = plan.spans[i];
        if (index >= span.start && index - span.start < span.count) {
            page = [output pageAtIndex:offset + span.offset + (index - span.start)];
            break;
        }
    }
    if (!page) return nil;
    PDFDestination *dest = [[PDFDestination alloc] initWithPage:page atPoint:original.point];
    dest.zoom = original.zoom;
    return dest;
}

static void copyOutline(PDFDocument *source, TitoraPagePlan plan, PDFDocument *output, NSUInteger offset) {
    PDFOutline *root = source.outlineRoot;
    if (!root.numberOfChildren)
        return;
    if (!output.outlineRoot)
        output.outlineRoot = [[PDFOutline alloc] init];
    NSMutableArray *pending = [NSMutableArray arrayWithObject:@[ root, output.outlineRoot ]];
    NSHashTable *seen = [NSHashTable hashTableWithOptions:NSPointerFunctionsObjectPointerPersonality];
    while (pending.count) {
        NSArray *pair = pending.lastObject;
        [pending removeLastObject];
        PDFOutline *node = pair[0], *parent = pair[1];
        if ([seen containsObject:node])
            continue;
        [seen addObject:node];
        if (node != root) {
            PDFDestination *dest = mappedDestination(node.destination, source, plan, output, offset);
            // If a target was excluded, promote any retained children to the nearest retained ancestor.
            if (dest || (!node.destination && (node.action || node.numberOfChildren))) {
                PDFOutline *copy = [[PDFOutline alloc] init];
                copy.label = node.label;
                [parent insertChild:copy atIndex:parent.numberOfChildren];
                if (dest)
                    copy.destination = dest;
                else
                    copy.action = [node.action copy];
                parent = copy;
            }
        }
        for (NSUInteger i = node.numberOfChildren; i > 0; --i) {
            PDFOutline *child = [node childAtIndex:i - 1];
            if (child)
                [pending addObject:@[ child, parent ]];
        }
    }
}

int titora_append_pages(void *out, void *in, const TitoraPageSpan *spans, size_t length, const void *context,
                        bool (*cancelled)(const void *)) {
    @autoreleasepool {
        PDFDocument *source = (__bridge PDFDocument *)in, *output = (__bridge PDFDocument *)out;
        if (!spans || !length || length > 128) return 0;
        size_t count = 0;
        for (size_t i = 0; i < length; ++i) {
            TitoraPageSpan span = spans[i];
            if (!span.count || span.offset != count || span.start >= source.pageCount ||
                span.count > source.pageCount - span.start || span.count > SIZE_MAX - count) return 0;
            count += span.count;
        }
        NSUInteger offset = output.pageCount;
        TitoraPagePlan plan = {spans, length};
        NSPredicate *primary = [NSPredicate predicateWithFormat:@"type != %@", @"Popup"];
        for (NSUInteger i = 0, k = 0; i < count; ++i) {
            if (k + 1 < length && i == spans[k + 1].offset) ++k;
            NSUInteger input = spans[k].start + (i - spans[k].offset);
            if (cancelled(context))
                return -2;
            @autoreleasepool {
                PDFPage *page = [source pageAtIndex:input];
                for (PDFAnnotation *a in page.annotations) {
                    // Widget field trees belong to the document catalog, not the page being copied.
                    if ([a.type isEqualToString:@"Widget"])
                        return -1;
                }
                PDFPage *copy = [page copy];
                if (!copy)
                    return 0;
                [output insertPage:copy atIndex:output.pageCount];
            }
        }
        for (NSUInteger i = 0, k = 0; i < count; ++i) {
            if (k + 1 < length && i == spans[k + 1].offset) ++k;
            NSUInteger input = spans[k].start + (i - spans[k].offset);
            if (cancelled(context))
                return -2;
            @autoreleasepool {
                NSArray<PDFAnnotation *> *before = [source pageAtIndex:input].annotations;
                PDFPage *copy = [output pageAtIndex:offset + i];
                NSArray<PDFAnnotation *> *after = copy.annotations;
                // PDFKit can materialize a note's implicit popup while copying.
                // Keep these children on the page and compare the primary annotations.
                if (after.count < before.count)
                    return 0;
                before = [before filteredArrayUsingPredicate:primary];
                after = [after filteredArrayUsingPredicate:primary];
                if (before.count != after.count)
                    return 0;
                for (NSUInteger j = 0; j < before.count; ++j) {
                    PDFAnnotation *a = before[j], *b = after[j];
                    if (![a.type isEqualToString:b.type])
                        return 0;
                    if (![a.type isEqualToString:@"Link"] || !a.destination)
                        continue;
                    PDFDestination *dest = mappedDestination(a.destination, source, plan, output, offset);
                    if (dest)
                        b.destination = dest;
                    else
                        [copy removeAnnotation:b];
                }
            }
        }
        copyOutline(source, plan, output, offset);
        return 1;
    }
}

// The standard writer regenerates fonts even when copying an unedited page.
// Most files have no DocOne text-layer fonts and use PDFKit directly.
bool titora_has_mapping_fonts(void *reader, const void *context, bool (*cancelled)(const void *)) {
    @autoreleasepool {
        CGPDFDocumentRef source = ((__bridge PDFDocument *)reader).documentRef;
        if (!source) return false;
        NSMutableSet<NSValue *> *seen = [NSMutableSet set];
        for (size_t n = 1; n <= CGPDFDocumentGetNumberOfPages(source); n++) {
            if (cancelled(context)) return false;
            CGPDFPageRef page = CGPDFDocumentGetPage(source, n);
            CGPDFDictionaryRef dict = CGPDFPageGetDictionary(page), resources = NULL, fonts = NULL;
            // DocOne's Quartz writer always writes the page's Resources directly.
            if (!CGPDFDictionaryGetDictionary(dict, "Resources", &resources) ||
                !CGPDFDictionaryGetDictionary(resources, "Font", &fonts)) continue;
            NSValue *key = [NSValue valueWithPointer:fonts];
            if ([seen containsObject:key]) continue;
            [seen addObject:key];
            __block bool found = false;
            CGPDFDictionaryApplyBlock(fonts, ^bool(const char *key, CGPDFObjectRef value, void *info) {
                (void)key; (void)info;
                CGPDFDictionaryRef font = NULL;
                const char *name = NULL;
                if (CGPDFObjectGetValue(value,kCGPDFObjectTypeDictionary,&font) &&
                    CGPDFDictionaryGetName(font,"BaseFont",&name) && strlen(name)==21 &&
                    (strncmp(name+6,"+TitoraText",11)==0 || strncmp(name+6,"+DocOneText",11)==0)) found=true;
                return !found;
            }, NULL);
            if (found) return true;
        }
        return false;
    }
}

// PDFPage's backing CGPDFPage still has the input encoding after a page copy
// or move. Once PDFKit serializes the page, the subset byte codes can differ.
static NSDictionary *sourceType1Font(CGPDFDictionaryRef font) {
    const char *subtype = NULL, *base = NULL;
    CGPDFStreamRef map = NULL, program = NULL;
    CGPDFDictionaryRef descriptor = NULL, encoding = NULL;
    CGPDFArrayRef differences = NULL;
    if (!CGPDFDictionaryGetName(font, "Subtype", &subtype) || strcmp(subtype, "Type1") ||
        !CGPDFDictionaryGetName(font, "BaseFont", &base) ||
        !CGPDFDictionaryGetDictionary(font, "FontDescriptor", &descriptor) ||
        (!CGPDFDictionaryGetStream(descriptor, "FontFile", &program) &&
         !(CGPDFDictionaryGetStream(descriptor, "FontFile3", &program) &&
           CGPDFDictionaryGetName(CGPDFStreamGetDictionary(program), "Subtype", &subtype) &&
           !strcmp(subtype, "Type1C"))) ||
        !CGPDFDictionaryGetDictionary(font, "Encoding", &encoding) ||
        !CGPDFDictionaryGetArray(encoding, "Differences", &differences) ||
        !CGPDFDictionaryGetStream(font, "ToUnicode", &map)) return nil;
    NSMutableDictionary *names = [NSMutableDictionary dictionary];
    CGPDFInteger code = -1;
    for (size_t i = 0; i < CGPDFArrayGetCount(differences); i++) {
        const char *name = NULL;
        if (CGPDFArrayGetInteger(differences, i, &code)) continue;
        if (code < 0 || code > 255 || !CGPDFArrayGetName(differences, i, &name)) return nil;
        NSString *glyph = [NSString stringWithUTF8String:name];
        if (!glyph) return nil;
        names[@(code++).stringValue] = glyph;
    }
    if (!names.count) return nil;
    CGPDFInteger length;
    if (!CGPDFDictionaryGetInteger(CGPDFStreamGetDictionary(map), "Length", &length) ||
        length < 1 || length > 1024*1024) return nil;
    NSData *bytes = CFBridgingRelease(CGPDFStreamCopyData(map, NULL));
    if (!bytes || bytes.length > 1024*1024) return nil;
    NSString *cmap = [[NSString alloc] initWithData:bytes encoding:NSASCIIStringEncoding];
    NSString *fontName = [NSString stringWithUTF8String:base];
    return (cmap && fontName) ? @{@"name":fontName, @"codes":names, @"cmap":cmap} : nil;
}

CFDataRef titora_source_type1_fonts(void *reader, const void *context, bool (*cancelled)(const void *)) {
    @autoreleasepool {
        PDFDocument *doc = (__bridge PDFDocument *)reader;
        NSMutableArray *fonts = [NSMutableArray array];
        NSMutableDictionary *indices = [NSMutableDictionary dictionary], *pages = [NSMutableDictionary dictionary];
        for (NSUInteger n=0; n<doc.pageCount; n++) {
            if (cancelled(context)) return NULL;
            @autoreleasepool {
                CGPDFPageRef page = [doc pageAtIndex:n].pageRef;
                if (!page) continue;
                CGPDFDictionaryRef dict=CGPDFPageGetDictionary(page), resources=NULL, available=NULL;
                for (unsigned depth=0; dict && depth<128; depth++) {
                    if (CGPDFDictionaryGetDictionary(dict,"Resources",&resources)) break;
                    if (!CGPDFDictionaryGetDictionary(dict,"Parent",&dict)) break;
                }
                if (!resources || !CGPDFDictionaryGetDictionary(resources,"Font",&available)) continue;
                NSMutableOrderedSet *used = [NSMutableOrderedSet orderedSet];
                CGPDFDictionaryApplyBlock(available, ^bool(const char *key, CGPDFObjectRef obj, void *info){
                    (void)key; (void)info;
                    CGPDFDictionaryRef font = NULL;
                    if (!CGPDFObjectGetValue(obj,kCGPDFObjectTypeDictionary,&font)) return true;
                    NSValue *identity = [NSValue valueWithPointer:font];
                    NSNumber *index = indices[identity];
                    if (!index) {
                        NSDictionary *entry=sourceType1Font(font);
                        index=entry ? @(fonts.count) : @(-1);
                        indices[identity]=index;
                        if (entry) [fonts addObject:entry];
                    }
                    if (index.integerValue>=0) [used addObject:index];
                    return true;
                },NULL);
                if (used.count) pages[@(n).stringValue] = used.array;
            }
        }
        return CFBridgingRetain([NSJSONSerialization dataWithJSONObject:@{@"fonts":fonts,@"pages":pages}
                                                               options:0 error:NULL]);
    }
}
