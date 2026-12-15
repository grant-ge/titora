// Inspect or fill one page of a private PDFKit document. No PDF actions are invoked.
#import <PDFKit/PDFKit.h>

static BOOL supportedForm(PDFDocument *doc) {
    if (!doc.allowsFormFieldEntry || !doc.allowsCopying || doc.isEncrypted || !doc.documentRef) return NO;
    CGPDFDictionaryRef catalog = CGPDFDocumentGetCatalog(doc.documentRef), form = NULL, names = NULL;
    CGPDFObjectRef value = NULL;
    if (!catalog || !CGPDFDictionaryGetDictionary(catalog, "AcroForm", &form) ||
        CGPDFDictionaryGetObject(catalog, "Perms", &value) ||
        CGPDFDictionaryGetObject(catalog, "AA", &value) ||
        CGPDFDictionaryGetObject(catalog, "OpenAction", &value) ||
        CGPDFDictionaryGetObject(form, "XFA", &value) ||
        CGPDFDictionaryGetObject(form, "CO", &value) ||
        CGPDFDictionaryGetObject(form, "SigFlags", &value) ||
        (CGPDFDictionaryGetDictionary(catalog, "Names", &names) &&
         CGPDFDictionaryGetObject(names, "JavaScript", &value))) return NO;
    return YES;
}

CFDataRef titora_form_page(void *reader, size_t pageIndex, const uint8_t *json, size_t size) {
    @autoreleasepool {
        @try {
            PDFDocument *doc = (__bridge PDFDocument *)reader;
            if (!supportedForm(doc)) return NULL;
            PDFPage *page = [doc pageAtIndex:pageIndex];
            if (!page) return NULL;
            NSArray *changes = nil;
            if (size) {
                changes = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:json length:size]
                                                         options:0 error:nil];
                if (![changes isKindOfClass:NSArray.class]) return NULL;
            }
            NSMutableArray *fields = [NSMutableArray array];
            for (PDFAnnotation *a in page.annotations) {
                if (![a.type isEqualToString:@"Widget"] && ![a.type isEqualToString:PDFAnnotationSubtypeWidget]) continue;
                NSString *name = a.fieldName;
                if (!name.length || name.length > 256 || fields.count >= 64 ||
                    [a valueForAnnotationKey:PDFAnnotationKeyAction] ||
                    [a valueForAnnotationKey:PDFAnnotationKeyAdditionalActions]) return NULL;
                NSUInteger flags = [[a valueForAnnotationKey:PDFAnnotationKeyWidgetFieldFlags] unsignedIntegerValue];
                BOOL locked = a.isReadOnly || (flags & 1) != 0;
                NSString *kind = nil, *option = @"", *value = nil;
                NSString *update = nil;
                if (changes) {
                    if (changes.count <= fields.count) return NULL;
                    update = changes[fields.count];
                    if (![update isKindOfClass:NSString.class] || update.length > 4096) return NULL;
                }
                if ([a.widgetFieldType isEqualToString:PDFAnnotationWidgetSubtypeText]) {
                    if (a.isPasswordField || a.isMultiline || (flags & ((1u<<20)|(1u<<24)|(1u<<25)))) return NULL;
                    kind = @"text";
                    if (update && !locked && ![update isEqualToString:a.widgetStringValue ?: @""]) {
                        if (a.maximumLength > 0 && update.length > (NSUInteger)a.maximumLength) return NULL;
                        a.widgetStringValue = update;
                    }
                    value = a.widgetStringValue ?: @"";
                } else if ([a.widgetFieldType isEqualToString:PDFAnnotationWidgetSubtypeButton]) {
                    if (a.widgetControlType == kPDFWidgetRadioButtonControl) kind = @"radio";
                    else if (a.widgetControlType == kPDFWidgetCheckBoxControl) kind = @"check";
                    else return NULL;
                    option = a.buttonWidgetStateString ?: @"";
                    if (option.length > 256) return NULL;
                    if (update && !locked) a.buttonWidgetState = [update isEqualToString:@"1"] ? kPDFWidgetOnState : kPDFWidgetOffState;
                    value = a.buttonWidgetState == kPDFWidgetOnState ? @"1" : @"0";
                } else return NULL;
                if (value.length > 4096) return NULL;
                [fields addObject:@{@"page":@(pageIndex+1),@"name":name,@"kind":kind,@"option":option,
                                    @"value":value,@"locked":@(locked),@"required":@((BOOL)((flags & 2) != 0))}];
            }
            if (changes && changes.count != fields.count) return NULL;
            NSData *data = [NSJSONSerialization dataWithJSONObject:fields options:0 error:nil];
            return data ? CFBridgingRetain(data) : NULL;
        } @catch (NSException *exception) {
            return NULL;
        }
    }
}
