// Rust owns pagination and the output file. Quartz embeds the glyphs used by Core Text.
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>

#include "print_span.h"

CGImageRef titora_image(const unsigned char *bytes,size_t length) {
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:length];
        CGImageSourceRef source=CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
        if (!source) return NULL;
        CFStringRef type=CGImageSourceGetType(source);
        CGImageRef image=NULL;
        if (type && (CFEqual(type,CFSTR("public.png")) || CFEqual(type,CFSTR("public.jpeg"))) &&
            CGImageSourceGetCount(source)==1 && CGImageSourceGetStatus(source)==kCGImageStatusComplete) {
            image=CGImageSourceCreateImageAtIndex(source,0,NULL);
        }
        CFRelease(source);
        return image;
    }
}
void titora_image_release(CGImageRef image) { CGImageRelease(image); }
typedef struct { CGImageRef image; CGFloat width, height; } InlinePicture;
static CGFloat picture_width(void *p) { return ((InlinePicture *)p)->width; }
static CGFloat picture_ascent(void *p) { return ((InlinePicture *)p)->height; }
static void picture_release(void *p) {
    CGImageRef image=((InlinePicture *)p)->image;
    if (image) CGImageRelease(image);
    free(p);
}
static NSAttributedString *attachment(const TitoraSpan *s) {
    InlinePicture *pic=malloc(sizeof(*pic));
    if (!pic) return nil;
    *pic=(InlinePicture){s->image ? CGImageRetain(s->image) : NULL,s->width,s->height};
    CTRunDelegateCallbacks callbacks={kCTRunDelegateCurrentVersion,picture_release,picture_ascent,NULL,picture_width};
    CTRunDelegateRef delegate=CTRunDelegateCreate(&callbacks,pic);
    if (!delegate) { picture_release(pic); return nil; }
    CGColorRef clear=CGColorCreateSRGB(0,0,0,0);
    NSMutableDictionary *attrs=[@{(__bridge NSString *)kCTRunDelegateAttributeName:(__bridge id)delegate,
                          (__bridge NSString *)kCTForegroundColorAttributeName:(__bridge id)clear} mutableCopy];
    if (s->link_length) {
        NSString *link = [[NSString alloc] initWithBytes:s->link length:s->link_length encoding:NSUTF8StringEncoding];
        if (link) attrs[@"DocOneLink"] = link;
    }
    CFRelease(delegate);
    CGColorRelease(clear);
    return [[NSAttributedString alloc] initWithString:@"\uFFFC" attributes:attrs];
}

// Quartz's embedded emoji font can map a composed glyph to just its base
// character. Keep the original grapheme, including selectors and joiners.
static bool sequence_candidate(NSString *source) {
    CFStringInlineBuffer buffer;
    CFStringInitInlineBuffer((__bridge CFStringRef)source,&buffer,CFRangeMake(0,source.length));
    for (NSUInteger i=0; i<source.length; i++) {
        UniChar c=CFStringGetCharacterFromInlineBuffer(&buffer,i);
        if (CFStringIsSurrogateHighCharacter(c) || c==0x200d || c==0x20e3 || c==0xfe0e || c==0xfe0f) return true;
    }
    return false;
}
// Only match graphemes whose emoji presentation can differ from their text.
static bool needs_sequence_mapping(NSString *part) {
    if (part.length < 2) return false;
    NSData *encoded=[part dataUsingEncoding:NSUTF32LittleEndianStringEncoding];
    NSUInteger count=encoded.length/sizeof(uint32_t);
    if (count < 2) return false;
    const uint32_t *scalars=encoded.bytes;
    bool joined=false;
    for (NSUInteger i=0; i<count; i++) {
        uint32_t c=scalars[i];
        if (c==0xfe0e || c==0xfe0f || c==0x20e3 || (c>=0x1f3fb && c<=0x1f3ff) ||
            (c>=0x1f1e6 && c<=0x1f1ff) || (c>=0xe0020 && c<=0xe007f)) return true;
        if (c==0x200d) joined=true;
    }
    if (!joined) return false;
    static NSRegularExpression *pictograph;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        pictograph=[[NSRegularExpression alloc] initWithPattern:@"\\p{Extended_Pictographic}" options:0 error:NULL];
    });
    return !pictograph || [pictograph firstMatchInString:part options:0 range:NSMakeRange(0,part.length)] != nil;
}
static void mark_sequences(NSMutableAttributedString *text) {
    NSString *source = text.string;
    if (!sequence_candidate(source)) return;
    [source enumerateSubstringsInRange:NSMakeRange(0, source.length)
        options:NSStringEnumerationByComposedCharacterSequences
        usingBlock:^(NSString *part, NSRange range, NSRange enclosing, BOOL *stop) {
            (void)enclosing; (void)stop;
            if (!sequence_candidate(part) || !needs_sequence_mapping(part)) return;
            [text addAttributes:@{@"DocOneSequence":part, @"DocOneSequenceStart":@(range.location)} range:range];
        }];
}

// Each emitted line has a +1 retain count, transferred to the Rust page model.
int titora_shape(const TitoraSpan *spans, size_t count, double width, bool worksheet, TitoraJustification justify, void *output,
                  void (*emit)(void *, CTLineRef, double, double, double, size_t)) {
    @autoreleasepool {
        NSMutableAttributedString *text = [[NSMutableAttributedString alloc] init];
        for (size_t i = 0; i < count; i++) {
            const TitoraSpan *s = spans+i;
            if (s->width > 0) {
                if (s->width > width+.01) return false;
                NSAttributedString *run=attachment(s);
                if (!run) return false;
                [text appendAttributedString:run];
                continue;
            }
            NSString *part = [[NSString alloc] initWithBytes:s->bytes length:s->length encoding:NSUTF8StringEncoding];
            if (!part) return false;
            CFStringRef name = worksheet
                ? (s->bold ? CFSTR("HiraginoSansGB-W6") : CFSTR("HiraginoSansGB-W3"))
                : (s->bold ? CFSTR("PingFangSC-Semibold") : CFSTR("PingFangSC-Regular"));
            if (s->mono) name = s->bold ? CFSTR("Menlo-Bold") : CFSTR("Menlo-Regular");
            CGAffineTransform slant = CGAffineTransformMake(1, 0, .20, 1, 0, 0);
            CTFontRef font = CTFontCreateWithName(name, s->font_size, s->italic ? &slant : NULL);
            CGColorRef ink = CGColorCreateSRGB(((s->rgb >> 16) & 255) / 255.,
                ((s->rgb >> 8) & 255) / 255., (s->rgb & 255) / 255., 1.);
            NSMutableDictionary *attrs = [@{ (__bridge NSString *)kCTFontAttributeName: (__bridge id)font,
                                     (__bridge NSString *)kCTForegroundColorAttributeName: (__bridge id)ink } mutableCopy];
            if (s->strike) attrs[@"DocOneStrike"] = @YES;
            if (s->link_length) {
                NSString *link = [[NSString alloc] initWithBytes:s->link length:s->link_length encoding:NSUTF8StringEncoding];
                if (link) attrs[@"DocOneLink"] = link;
            }
            CFRelease(font);
            CGColorRelease(ink);
            [text appendAttributedString:[[NSAttributedString alloc] initWithString:part attributes:attrs]];
        }
        mark_sequences(text);
        CTTypesetterRef setter = CTTypesetterCreateWithAttributedString((__bridge CFAttributedStringRef)text);
        CFIndex start = 0;
        while (start < (CFIndex)text.length) {
            CFIndex length = CTTypesetterSuggestLineBreak(setter, start, width == INFINITY ? CGFLOAT_MAX : width);
            if (length <= 0) { CFRelease(setter); return false; }
            CTLineRef line = CTTypesetterCreateLine(setter, CFRangeMake(start,length));
            if (justify == JustifyAllLines || (justify == JustifyWrappedLines && start + length < (CFIndex)text.length)) {
                CTLineRef adjusted = CTLineCreateJustifiedLine(line, 1., width);
                if (adjusted) { CFRelease(line); line = adjusted; }
            }
            CGFloat ascent, descent, leading;
            double advance = CTLineGetTypographicBounds(line, &ascent, &descent, &leading)
                             - CTLineGetTrailingWhitespaceWidth(line);
            if (advance > width + .01) { CFRelease(line); CFRelease(setter); return false; }
            CFIndex bytes = 0;
            CFStringGetBytes((__bridge CFStringRef)text.string, CFRangeMake(start,length),
                kCFStringEncodingUTF8, 0, false, NULL, 0, &bytes);
            emit(output, line, advance, ceil(ascent + descent + leading), ascent, (size_t)bytes);
            start += length;
        }
        CFRelease(setter);
        return true;
    }
}
void titora_line_release(CTLineRef line) { CFRelease(line); }

size_t titora_image_width(CGImageRef image) { return CGImageGetWidth(image); }
size_t titora_image_height(CGImageRef image) { return CGImageGetHeight(image); }

typedef struct { CGContextRef ctx; void *output; TitoraWrite write; CFMutableDictionaryRef fonts; bool failed, tagged; } DocOnePDF;
static size_t write_bytes(void *info, const void *bytes, size_t len) {
    DocOnePDF *pdf = info;
    if (!pdf->write(pdf->output, bytes, len)) { pdf->failed = true; return 0; }
    return len;
}
DocOnePDF *titora_pdf_create(void *output, TitoraWrite write) {
    DocOnePDF *pdf = calloc(1, sizeof(*pdf));
    if (!pdf) return NULL;
    pdf->output = output;
    pdf->write = write;
    CGDataConsumerCallbacks callbacks = { .putBytes = write_bytes };
    CGDataConsumerRef consumer = CGDataConsumerCreate(pdf, &callbacks);
    if (consumer) {
        pdf->ctx = CGPDFContextCreate(consumer, NULL, NULL);
        CGDataConsumerRelease(consumer);
    }
    if (!pdf->ctx) { free(pdf); return NULL; }
    return pdf;
}
void titora_pdf_page(DocOnePDF *pdf, double width, double height, double scale) {
    CGRect box = CGRectMake(0, 0, width, height);
    CGContextBeginPage(pdf->ctx, &box);
    CGContextScaleCTM(pdf->ctx, scale, scale);
    CGContextSetTextMatrix(pdf->ctx, CGAffineTransformIdentity);
}
void titora_pdf_end_page(DocOnePDF *pdf) { CGContextEndPage(pdf->ctx); }
void titora_pdf_fill(DocOnePDF *pdf, double x, double bottom, double w, double h, uint32_t rgb) {
    CGContextSetRGBFillColor(pdf->ctx, ((rgb>>16)&255)/255., ((rgb>>8)&255)/255., (rgb&255)/255., 1.);
    CGContextFillRect(pdf->ctx, CGRectMake(x,bottom,w,h));
}
void titora_pdf_cell(DocOnePDF *pdf, double x, double bottom, double w, double h) {
    CGContextSetLineWidth(pdf->ctx, .5);
    CGContextSetGrayStrokeColor(pdf->ctx, .60, 1);
    CGContextStrokeRect(pdf->ctx, CGRectMake(x, bottom, w, h));
}
void titora_pdf_destination(DocOnePDF *pdf, const unsigned char *bytes, size_t length, double x, double y) {
    @autoreleasepool {
        NSString *name = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        if (name) CGPDFContextAddDestinationAtPoint(pdf->ctx, (__bridge CFStringRef)name, CGPointMake(x,y));
    }
}

static void decorate_run(DocOnePDF *pdf, CTRunRef run, double x, double baseline) {
    NSDictionary *attrs = (__bridge NSDictionary *)CTRunGetAttributes(run);
    NSString *link = attrs[@"DocOneLink"];
    if ((!link && !attrs[@"DocOneStrike"]) || !CTRunGetGlyphCount(run)) return;
    CGFloat ascent, descent;
    double width = CTRunGetTypographicBounds(run, CFRangeMake(0,0), &ascent, &descent, NULL);
    CGPoint pos;
    CTRunGetPositions(run, CFRangeMake(0,1), &pos);
    CGRect box = CGRectMake(x+pos.x, baseline+pos.y-descent, width, ascent+descent);
    if (attrs[@"DocOneStrike"]) {
        CGColorRef ink = (__bridge CGColorRef)attrs[(__bridge NSString *)kCTForegroundColorAttributeName];
        if (ink) CGContextSetFillColorWithColor(pdf->ctx, ink);
        CGContextFillRect(pdf->ctx, CGRectMake(box.origin.x, baseline+pos.y+ascent*.32, width, .65));
    }
    if ([link hasPrefix:@"#"]) {
        CGPDFContextSetDestinationForRect(pdf->ctx, (__bridge CFStringRef)[link substringFromIndex:1], box);
    } else if (link) {
        NSURL *url = [NSURL URLWithString:link];
        if (url) CGPDFContextSetURLForRect(pdf->ctx, (__bridge CFURLRef)url, box);
    }
}
extern CGFontRef titora_mapping_font(uint32_t block);
CGFontRef titora_copy_graphics_font(const uint8_t *data, size_t len) {
    CFDataRef bytes=CFDataCreate(NULL,data,len);
    if (!bytes) return NULL;
    CGDataProviderRef provider=CGDataProviderCreateWithCFData(bytes);
    CGFontRef font=provider ? CGFontCreateWithDataProvider(provider) : NULL;
    if (provider) CGDataProviderRelease(provider);
    CFRelease(bytes);
    return font;
}

// Quartz normally paints color glyphs as images and adds its own text layer.
// Render only this cluster's artwork before placing the original Unicode below it.
static bool draw_sequence_art(CGContextRef ctx, CTRunRef run, double x, double baseline) {
    CGRect box = CTRunGetImageBounds(run, NULL, CFRangeMake(0,0));
    if (CGRectIsEmpty(box)) return true;
    box = CGRectInset(box, -1, -1);
    CTFontRef font=CFDictionaryGetValue(CTRunGetAttributes(run),kCTFontAttributeName);
    double scale=MIN(MAX(8.,160./CTFontGetSize(font)),2048./MAX(box.size.width,box.size.height));
    size_t w=ceil(box.size.width*scale), h=ceil(box.size.height*scale);
    CGColorSpaceRef space=CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    if (!space) return false;
    CGContextRef image=CGBitmapContextCreate(NULL,w,h,8,0,space,(CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    if (!image) return false;
    CGContextScaleCTM(image,w/box.size.width,h/box.size.height);
    CGContextTranslateCTM(image,-box.origin.x,-box.origin.y);
    CGContextSetTextMatrix(image,CGAffineTransformIdentity);
    CGContextSetTextPosition(image,0,0);
    CTRunDraw(run,image,CFRangeMake(0,0));
    CGImageRef pixels=CGBitmapContextCreateImage(image);
    CGContextRelease(image);
    if (!pixels) return false;
    CGContextDrawImage(ctx,CGRectOffset(box,x,baseline),pixels);
    CGImageRelease(pixels);
    return true;
}

static bool sequence_text(DocOnePDF *pdf, NSString *sequence, double x, double y, double width, double height, bool rtl, bool tagged) {
    NSData *encoded=[sequence dataUsingEncoding:NSUTF32LittleEndianStringEncoding];
    NSUInteger count=encoded.length / sizeof(uint32_t);
    if (!count || height <= 0) return false;
    const uint32_t *scalars=encoded.bytes;
    tagged = tagged && count > 1;
    if (!pdf->fonts)
        pdf->fonts=CFDictionaryCreateMutable(NULL,0,&kCFTypeDictionaryKeyCallBacks,&kCFTypeDictionaryValueCallBacks);
    if (!pdf->fonts) return false;
    if (tagged) {
        NSDictionary *properties=@{(__bridge NSString *)kCGPDFTagPropertyActualText:sequence};
        CGPDFContextBeginTag(pdf->ctx,CGPDFTagTypeSpan,(__bridge CFDictionaryRef)properties);
        pdf->tagged=true;
    }
    double advance=MAX(width,1./64.)/count;
    CGAffineTransform matrix=CGAffineTransformMakeScale(advance/height,1);
    CGContextSaveGState(pdf->ctx);
    CGContextSetTextPosition(pdf->ctx,0,0);
    CGContextSetTextDrawingMode(pdf->ctx,kCGTextInvisible);
    bool ok=true;
    for (NSUInteger i=0; i<count; i++) {
        uint32_t scalar=scalars[rtl ? count-1-i : i];
        uint32_t block=scalar >> 8;
        NSNumber *key=@(block);
        CGFontRef font=(CGFontRef)CFDictionaryGetValue(pdf->fonts,(__bridge CFNumberRef)key);
        if (!font) {
            font=titora_mapping_font(block);
            if (!font) { ok=false; break; }
            CFDictionarySetValue(pdf->fonts,(__bridge CFNumberRef)key,font);
            CGFontRelease(font);
        }
        CTFontRef sized=CTFontCreateWithGraphicsFont(font,height,&matrix,NULL);
        if (!sized) { ok=false; break; }
        CGGlyph glyph=1+(scalar & 255);
        CGPoint point=CGPointMake(x+i*advance,y);
        CTFontDrawGlyphs(sized,&glyph,&point,1,pdf->ctx);
        CFRelease(sized);
    }
    CGContextRestoreGState(pdf->ctx);
    if (tagged) CGPDFContextEndTag(pdf->ctx);
    return ok;
}

// At directional boundaries the two logical caret offsets need not enclose the glyph.
static CGRect run_extent(CTRunRef run) {
    if (!CTRunGetGlyphCount(run)) return CGRectNull;
    CGPoint point;
    CTRunGetPositions(run,CFRangeMake(0,1),&point);
    double width=CTRunGetTypographicBounds(run,CFRangeMake(0,0),NULL,NULL,NULL);
    return CGRectMake(point.x,point.y,width,1);
}

void titora_pdf_text(DocOnePDF *pdf, CTLineRef line, double x, double baseline,
                     double clip_x, double clip_y, double clip_width, double clip_height) {
    CGContextSaveGState(pdf->ctx);
    if (clip_height > 0.) {
        CGContextClipToRect(pdf->ctx, CGRectMake(clip_x,clip_y,clip_width,clip_height));
    }
    CGContextSetTextPosition(pdf->ctx, x, baseline);
    CFArrayRef runs=CTLineGetGlyphRuns(line);
    bool mixed=false;
    for (CFIndex i=0; i<CFArrayGetCount(runs); i++) {
        CTRunRef run=CFArrayGetValueAtIndex(runs,i);
        if (CTRunGetStatus(run) & kCTRunStatusRightToLeft) { mixed=true; break; }
    }
    for (CFIndex i=0;i<CFArrayGetCount(runs);i++) {
        CTRunRef run=CFArrayGetValueAtIndex(runs,i);
        CTRunDelegateRef delegate=CFDictionaryGetValue(CTRunGetAttributes(run),kCTRunDelegateAttributeName);
        if (!delegate) {
            CGContextSetTextPosition(pdf->ctx,x,baseline);
            NSDictionary *attrs=(__bridge NSDictionary *)CTRunGetAttributes(run);
            NSString *sequence=attrs[@"DocOneSequence"];
            if (sequence) {
                @autoreleasepool {
                    if (!draw_sequence_art(pdf->ctx,run,x,baseline)) pdf->failed=true;
                    CFIndex start=[attrs[@"DocOneSequenceStart"] integerValue];
                    if (CTRunGetStringRange(run).location == start) {
                        CGRect extent=run_extent(run);
                        if (CTRunGetStringRange(run).length < (CFIndex)sequence.length) {
                            for (CFIndex j=0; j<CFArrayGetCount(runs); j++) {
                                if (i==j) continue;
                                CTRunRef other=CFArrayGetValueAtIndex(runs,j);
                                NSDictionary *otherAttrs=(__bridge NSDictionary *)CTRunGetAttributes(other);
                                if ([attrs[@"DocOneSequenceStart"] isEqual:otherAttrs[@"DocOneSequenceStart"]])
                                    extent=CGRectUnion(extent,run_extent(other));
                            }
                        }
                        if (CGRectIsNull(extent)) extent=CGRectMake(CTLineGetOffsetForStringIndex(line,start,NULL),0,0,1);
                        CTFontRef font=(__bridge CTFontRef)attrs[(__bridge NSString *)kCTFontAttributeName];
                        if (!sequence_text(pdf,sequence,x+extent.origin.x,baseline+extent.origin.y,
                                           extent.size.width,CTFontGetSize(font),
                                           CTRunGetStatus(run) & kCTRunStatusRightToLeft, mixed)) pdf->failed=true;
                    }
                }
            } else {
                CTRunDraw(run,pdf->ctx,CFRangeMake(0,0));
            }
            @autoreleasepool { decorate_run(pdf,run,x,baseline); }
            continue;
        }
        if (CTRunGetGlyphCount(run)==0) continue;
        InlinePicture *pic=CTRunDelegateGetRefCon(delegate);
        CGPoint position;
        CTRunGetPositions(run,CFRangeMake(0,1),&position);
        if (!pic->image) { pdf->failed=true; continue; }
        CGContextDrawImage(pdf->ctx,CGRectMake(x+position.x,baseline+position.y,pic->width,pic->height),pic->image);
        @autoreleasepool { decorate_run(pdf,run,x,baseline); }
    }
    CGContextRestoreGState(pdf->ctx);
}
bool titora_pdf_has_mapping_fonts(DocOnePDF *pdf) { return pdf->fonts != NULL; }
bool titora_pdf_has_tags(DocOnePDF *pdf) { return pdf->tagged; }
bool titora_pdf_close(DocOnePDF *pdf) {
    CGPDFContextClose(pdf->ctx);
    CGContextRelease(pdf->ctx);
    if (pdf->fonts) CFRelease(pdf->fonts);
    bool success = !pdf->failed;
    free(pdf);
    return success;
}
