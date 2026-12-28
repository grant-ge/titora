// Windows print backend. Rust lays out pages in points. Each native line owns its
// paragraph layout so the fonts and glyph clusters used for measuring also paint it.
#include "print_span.h"
#include <pango/pangocairo.h>
#include <cairo-pdf.h>
#ifndef __linux__
#include <turbojpeg.h>
#endif
#include <math.h>
#include <string.h>
#include <limits.h>

typedef struct { const unsigned char *data; size_t remaining; } Bytes;
static cairo_status_t read_png(void *closure, unsigned char *dst, unsigned int size) {
    Bytes *bytes = closure;
    if (size > bytes->remaining) return CAIRO_STATUS_READ_ERROR;
    memcpy(dst, bytes->data, size);
    bytes->data += size;
    bytes->remaining -= size;
    return CAIRO_STATUS_SUCCESS;
}

cairo_surface_t *titora_image(const unsigned char *data, size_t size) {
    cairo_surface_t *image = NULL;
    if (size >= 8 && memcmp(data, "\x89PNG\r\n\x1a\n", 8) == 0) {
        Bytes bytes = { data, size };
        image = cairo_image_surface_create_from_png_stream(read_png, &bytes);
#ifndef __linux__
    } else if (size >= 2 && data[0] == 0xff && data[1] == 0xd8) {
        tjhandle decoder = tj3Init(TJINIT_DECOMPRESS);
        if (!decoder) return NULL;
        tj3Set(decoder, TJPARAM_STOPONWARNING, 1);
        if (!tj3DecompressHeader(decoder, data, size)) {
            int w = tj3Get(decoder, TJPARAM_JPEGWIDTH), h = tj3Get(decoder, TJPARAM_JPEGHEIGHT);
            image = cairo_image_surface_create(CAIRO_FORMAT_RGB24, w, h);
            if (cairo_surface_status(image) == CAIRO_STATUS_SUCCESS &&
                tj3Decompress8(decoder, data, size, cairo_image_surface_get_data(image),
                               cairo_image_surface_get_stride(image), TJPF_BGRX)) {
                cairo_surface_destroy(image);
                image = NULL;
            }
            if (image) cairo_surface_mark_dirty(image);
        }
        tj3Destroy(decoder);
#endif
    }
    if (image && cairo_surface_status(image) != CAIRO_STATUS_SUCCESS) {
        cairo_surface_destroy(image);
        image = NULL;
    }
    return image;
}
size_t titora_image_width(cairo_surface_t *image) { return cairo_image_surface_get_width(image); }
size_t titora_image_height(cairo_surface_t *image) { return cairo_image_surface_get_height(image); }
void titora_image_release(cairo_surface_t *image) { cairo_surface_destroy(image); }

typedef struct {
    int start, end;
    char *link;
    cairo_surface_t *image;
    double width, height;
} Inline;
static void free_inline(gpointer ptr) {
    Inline *item = ptr;
    g_free(item->link);
    if (item->image) cairo_surface_destroy(item->image);
}

typedef struct {
    PangoLayout *layout;
    PangoLayoutLine *line;
    GArray *inlines;
    PangoRectangle bounds;
} Line;
void titora_line_release(Line *line) {
    g_object_unref(line->layout);
    g_array_unref(line->inlines);
    g_free(line);
}

static void attribute(PangoAttrList *list, PangoAttribute *attr, guint first, guint end) {
    attr->start_index = first;
    attr->end_index = end;
    pango_attr_list_insert(list, attr);
}
static gboolean units(double value, int *out) {
    if (!isfinite(value) || value <= 0 || value > (double)G_MAXINT / PANGO_SCALE)
        return FALSE;
    *out = (int)round(value * PANGO_SCALE);
    return *out > 0;
}

// Some Pango backends reserve the advance of a trailing space and then hide
// its glyph when wrapping. Distribute that remainder among visible word spaces.
static void finish_justification(PangoLayoutLine *line, const char *text, int limit) {
    PangoRectangle logical;
    pango_layout_line_get_extents(line, NULL, &logical);
    int extra = limit - logical.width;
    if (extra <= 0) return;
    int first = line->start_index, end = first + line->length;
    while (first < end && text[first] == ' ') first++;
    while (end > first && text[end - 1] == ' ') end--;
    GPtrArray *spaces = g_ptr_array_new();
    for (GSList *r = line->runs; r; r = r->next) {
        PangoGlyphItem *item = r->data;
        for (int i = 0; i < item->glyphs->num_glyphs; i++) {
            int at = item->item->offset + item->glyphs->log_clusters[i];
            PangoGlyphGeometry *geometry = &item->glyphs->glyphs[i].geometry;
            if (at > first && at < end && text[at] == ' ' && geometry->width > 0)
                g_ptr_array_add(spaces, geometry);
        }
    }
    int used = 0;
    for (guint i = 0; i < spaces->len; i++) {
        int next = (int)((gint64)extra * (i + 1) / spaces->len);
        PangoGlyphGeometry *geometry = g_ptr_array_index(spaces, i);
        geometry->width += next - used;
        used = next;
    }
    g_ptr_array_unref(spaces);
}

int titora_shape(const TitoraSpan *spans, size_t count, double width, bool worksheet, TitoraJustification justify, void *output,
                  void (*emit)(void *, Line *, double, double, double, size_t)) {
    int limit = -1; // Pango uses -1 to keep only explicit line breaks.
    if (width != INFINITY && !units(width, &limit)) return false;
    PangoFontMap *fonts = pango_cairo_font_map_get_default();
    if (!fonts) return -1;
    PangoContext *ctx = pango_font_map_create_context(fonts);
    pango_cairo_context_set_resolution(ctx, 72);
    pango_context_set_round_glyph_positions(ctx, FALSE);
    pango_context_set_language(ctx, pango_language_from_string("zh-CN"));
    PangoLayout *layout = pango_layout_new(ctx);
    g_object_unref(ctx);
    PangoAttrList *attrs = pango_attr_list_new();
    GString *text = g_string_new(NULL);
    GArray *inlines = g_array_new(FALSE, FALSE, sizeof(Inline));
    g_array_set_clear_func(inlines, free_inline);
    int status = 0;
    for (size_t i = 0; i < count; i++) {
        const TitoraSpan *s = &spans[i];
        bool picture = s->width > 0;
        size_t n = picture ? 3 : s->length;
        if (n > (size_t)G_MAXINT - text->len) goto done;
        int first = (int)text->len, end = first + (int)n;
        if (picture) {
            PangoRectangle rect = {0};
            if (s->width > width + .01 || !units(s->width, &rect.width) ||
                !units(s->height, &rect.height)) goto done;
            rect.y = -rect.height;
            attribute(attrs, pango_attr_shape_new(&rect, &rect), first, end);
            g_string_append(text, "\xef\xbf\xbc");
        } else {
            int font_size;
            if (!units(s->font_size, &font_size)) goto done;
#ifdef _WIN32
            const char *name = s->mono ? "Consolas, Microsoft YaHei" : "Microsoft YaHei, Segoe UI";
#elif defined(__linux__)
            const char *name = s->mono ? "DejaVu Sans Mono, Noto Sans Mono CJK SC" : "DejaVu Sans, Noto Sans CJK SC";
#else
            const char *name = s->mono ? "Menlo" : worksheet ? "Hiragino Sans GB" : "PingFang SC";
#endif
            attribute(attrs, pango_attr_family_new(name), first, end);
            attribute(attrs, pango_attr_size_new_absolute(font_size), first, end);
            attribute(attrs, pango_attr_foreground_new(((s->rgb >> 16) & 255)*257,
                      ((s->rgb >> 8) & 255)*257, (s->rgb & 255)*257), first, end);
            if (s->bold) attribute(attrs, pango_attr_weight_new(PANGO_WEIGHT_BOLD), first, end);
            if (s->italic) attribute(attrs, pango_attr_style_new(PANGO_STYLE_ITALIC), first, end);
            if (s->strike) attribute(attrs, pango_attr_strikethrough_new(TRUE), first, end);
            g_string_append_len(text, (const char *)s->bytes, s->length);
        }
        if (s->image || s->link_length) {
            Inline item = {first, end, NULL, NULL, s->width, s->height};
            if (s->image) item.image = cairo_surface_reference(s->image);
            if (s->link_length) item.link = g_strndup((const char *)s->link, s->link_length);
            g_array_append_val(inlines, item);
        }
    }
    // Wrapping a cell must preserve the printed product code or identifier.
    if (worksheet) pango_attr_list_insert(attrs, pango_attr_insert_hyphens_new(FALSE));
    pango_layout_set_text(layout, text->str, (int)text->len);
    pango_layout_set_attributes(layout, attrs);
    pango_layout_set_width(layout, limit);
    pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
    pango_layout_set_justify(layout, justify != JustifyNone);
    pango_layout_set_justify_last_line(layout, justify == JustifyAllLines);
    if (pango_layout_get_unknown_glyphs_count(layout)) { status = -1; goto done; }
    GSList *lines = justify == JustifyNone ? pango_layout_get_lines_readonly(layout) : pango_layout_get_lines(layout);
    for (GSList *node = lines; node; node = node->next) {
        PangoLayoutLine *line = node->data;
        if (justify == JustifyAllLines || (justify == JustifyWrappedLines && node->next))
            finish_justification(line, text->str, limit);
        PangoRectangle bounds;
        pango_layout_line_get_extents(line, NULL, &bounds);
        if (limit >= 0 && bounds.width > (int64_t)limit + 10) goto done;
        Line *owned = g_new(Line, 1);
        *owned = (Line){g_object_ref(layout), line, g_array_ref(inlines), bounds};
        emit(output, owned, (double)bounds.width / PANGO_SCALE,
             ceil((double)bounds.height / PANGO_SCALE), -(double)bounds.y / PANGO_SCALE, (size_t)line->length);
    }
    status = 1;
done:
    g_array_unref(inlines);
    g_string_free(text, TRUE);
    pango_attr_list_unref(attrs);
    g_object_unref(layout);
    return status;
}

// Cairo can emit a color glyph as an image and omit its text cluster in PDF.
// A Cairo color user font embeds the original drawing in a Type 3 glyph, so the
// PDF text operation carries both the color artwork and its UTF-8 cluster.
typedef void (*ClusterLabel)(void *, const char *, size_t);
typedef struct {
    PangoRenderer parent;
    void *label_context;
    ClusterLabel label;
    cairo_t *cr;
    GHashTable *color_faces;
    GHashTable *rtl_faces;
    bool failed;
} PrintRenderer;
typedef PangoRendererClass PrintRendererClass;
G_DEFINE_TYPE(PrintRenderer, print_renderer, PANGO_TYPE_RENDERER)

static bool has_color(const PangoGlyphString *glyphs) {
    for (int i = 0; i < glyphs->num_glyphs; i++)
        if (glyphs->glyphs[i].attr.is_color) return true;
    return false;
}
// A sliced face has its own glyph indices, allocated on first use.
typedef struct { guint glyph, scalar, count, position; gint advance; } ColorSlice;
typedef struct {
    GHashTable *slice_ids;
    GArray *slices;
    cairo_scaled_font_t *native;
    double em, x_unit;
} ColorFont;
// Cairo's scaled-font cache can deadlock when two PDF surfaces instantiate
// or finalize user fonts concurrently. Guard only operations using these faces.
G_LOCK_DEFINE_STATIC(color_pdf_fonts);
static cairo_user_data_key_t color_font_key;
static ColorFont *color_font(cairo_scaled_font_t *font) {
    return cairo_font_face_get_user_data(cairo_scaled_font_get_font_face(font), &color_font_key);
}
static void free_color_font(void *data) {
    ColorFont *f = data;
    if (f->slices) { g_hash_table_unref(f->slice_ids); g_array_unref(f->slices); }
    cairo_scaled_font_destroy(f->native);
    g_free(f);
}
static cairo_status_t color_metrics(cairo_scaled_font_t *font, cairo_t *cr, cairo_font_extents_t *out) {
    (void)cr;
    ColorFont *f = color_font(font);
    cairo_font_extents_t e;
    cairo_scaled_font_extents(f->native, &e);
    *out = (cairo_font_extents_t){e.ascent/f->em, e.descent/f->em, e.height/f->em,
                                  e.max_x_advance/f->x_unit, e.max_y_advance/f->em};
    return CAIRO_STATUS_SUCCESS;
}
static cairo_status_t paint_color_glyph(cairo_scaled_font_t *font, unsigned long index,
                                        cairo_t *cr, cairo_text_extents_t *out) {
    ColorFont *f = color_font(font);
    const ColorSlice *slice = NULL;
    if (f->slices && index != 0) {
        if (index > f->slices->len) return CAIRO_STATUS_USER_FONT_ERROR;
        slice = &g_array_index(f->slices, ColorSlice, index-1);
        index = slice->glyph;
    }
    cairo_glyph_t glyph = {index, 0, 0};
    cairo_text_extents_t e;
    cairo_scaled_font_glyph_extents(f->native, &glyph, 1, &e);
    *out = (cairo_text_extents_t){e.x_bearing/f->x_unit, e.y_bearing/f->em, e.width/f->x_unit,
                                 e.height/f->em, e.x_advance/f->x_unit, e.y_advance/f->em};
    cairo_scale(cr, 1/f->x_unit, 1/f->em);
    if (slice) {
        double advance = slice->advance / (double)PANGO_SCALE;
        double step = advance / slice->count;
        double origin = step * slice->position;
        double left = slice->position ? origin : fmin(0., e.x_bearing);
        double right = slice->position + 1 < slice->count ? origin + step
                          : fmax(advance, e.x_bearing + e.width);
        out->x_bearing = (left - origin) / f->x_unit;
        out->width = (right - left) / f->x_unit;
        out->x_advance = step / f->x_unit;
        cairo_translate(cr, -origin, 0);
        cairo_rectangle(cr, left, e.y_bearing, right-left, e.height);
        cairo_clip(cr);
    }
    cairo_set_source(cr, cairo_user_scaled_font_get_foreground_marker(font));
    cairo_set_scaled_font(cr, f->native);
    cairo_show_glyphs(cr, &glyph, 1);
    return cairo_status(cr);
}
static bool use_color_font(PrintRenderer *renderer, cairo_scaled_font_t *native, unsigned long index, double slice_width) {
    GHashTable *faces = slice_width > 0 ? renderer->rtl_faces : renderer->color_faces;
    cairo_font_face_t *face = g_hash_table_lookup(faces, native);
    cairo_matrix_t matrix;
    cairo_scaled_font_get_font_matrix(native, &matrix);
    double em = hypot(matrix.xx, matrix.yx);
    if (!face) {
        ColorFont *f = g_new(ColorFont, 1);
        // Type 3 readers infer point size from a subset glyph's horizontal
        // advance. Express its advance as half a unit and scale the x axis
        // back when painting, preserving the shaped artwork and cursor positions.
        cairo_glyph_t first = {index, 0, 0};
        cairo_text_extents_t extents;
        cairo_scaled_font_glyph_extents(native, &first, 1, &extents);
        *f = (ColorFont){NULL, NULL, cairo_scaled_font_reference(native), em,
                         slice_width > 0 ? 2 * slice_width : (extents.x_advance > 0 ? 2 * extents.x_advance : em)};
        face = cairo_user_font_face_create();
        if (cairo_font_face_set_user_data(face, &color_font_key, f, free_color_font) != CAIRO_STATUS_SUCCESS) {
            free_color_font(f);
            cairo_font_face_destroy(face);
            renderer->failed = true;
            return false;
        }
        cairo_user_font_face_set_init_func(face, color_metrics);
        cairo_user_font_face_set_render_color_glyph_func(face, paint_color_glyph);
        g_hash_table_insert(faces, native, face);
    }
    cairo_set_font_face(renderer->cr, face);
    ColorFont *metrics = cairo_font_face_get_user_data(face, &color_font_key);
    cairo_matrix_init_scale(&matrix, metrics->x_unit, metrics->em);
    cairo_set_font_matrix(renderer->cr, &matrix);
    return true;
}
static void destroy_face(gpointer face) { cairo_font_face_destroy(face); }
static void print_renderer_init(PrintRenderer *renderer) {
    renderer->rtl_faces = g_hash_table_new_full(g_direct_hash, g_direct_equal, NULL, destroy_face);
    renderer->color_faces = g_hash_table_new_full(g_direct_hash, g_direct_equal, NULL, destroy_face);
}
static void renderer_finalize(GObject *object) {
    g_hash_table_unref(((PrintRenderer *)object)->color_faces);
    g_hash_table_unref(((PrintRenderer *)object)->rtl_faces);
    G_OBJECT_CLASS(print_renderer_parent_class)->finalize(object);
}
static void set_ink(PangoRenderer *renderer, PangoRenderPart part) {
    PangoColor *c = pango_renderer_get_color(renderer, part);
    cairo_set_source_rgb(((PrintRenderer *)renderer)->cr,
        c ? c->red / 65535. : 0, c ? c->green / 65535. : 0, c ? c->blue / 65535. : 0);
}
static void draw_decoration(PangoRenderer *renderer, PangoRenderPart part,
                            int x, int y, int width, int height) {
    cairo_t *cr = ((PrintRenderer *)renderer)->cr;
    set_ink(renderer, part);
    cairo_rectangle(cr, x / (double)PANGO_SCALE, y / (double)PANGO_SCALE,
                    width / (double)PANGO_SCALE, height / (double)PANGO_SCALE);
    cairo_fill(cr);
}
static guint slice_id(ColorFont *font, ColorSlice slice) {
    if (!font->slices) {
        font->slices = g_array_new(FALSE, FALSE, sizeof(ColorSlice));
        font->slice_ids = g_hash_table_new_full(g_bytes_hash, g_bytes_equal, (GDestroyNotify)g_bytes_unref, NULL);
    }
    GBytes *key = g_bytes_new(&slice, sizeof(slice));
    gpointer found = g_hash_table_lookup(font->slice_ids, key);
    if (found) {
        g_bytes_unref(key);
        return GPOINTER_TO_UINT(found);
    }
    guint id = font->slices->len+1;
    g_array_append_val(font->slices, slice);
    g_hash_table_insert(font->slice_ids, key, GUINT_TO_POINTER(id));
    return id;
}

// Position scalars in visual order; clip the original art to their adjacent
// cells, so each selectable glyph carries ink without duplicating the image.
static void show_rtl_color_cluster(cairo_t *cr, const char *text, int length,
                                   cairo_glyph_t glyph, double advance, guint count) {
    ColorFont *font = cairo_font_face_get_user_data(cairo_get_font_face(cr), &color_font_key);
    const char *end = text + length;
    for (guint i = 0; i < count; i++) {
        const char *start = g_utf8_prev_char(end);
        ColorSlice slice = {(guint)glyph.index, g_utf8_get_char(start), count, i, (gint)llround(advance * PANGO_SCALE)};
        cairo_glyph_t slot = {slice_id(font, slice), glyph.x + i * advance / count, glyph.y};
        cairo_text_cluster_t cluster = {(int)(end - start), 1};
        cairo_show_text_glyphs(cr, start, cluster.num_bytes, &slot, 1, &cluster, 1, 0);
        end = start;
    }
}

static void draw_glyph_item(PangoRenderer *renderer, const char *text, PangoGlyphItem *run, int x, int y) {
    PrintRenderer *printer = (PrintRenderer *)renderer;
    cairo_t *cr = printer->cr;
    double left = x / (double)PANGO_SCALE, baseline = y / (double)PANGO_SCALE;
    set_ink(renderer, PANGO_RENDER_PART_FOREGROUND);
    if (!has_color(run->glyphs)) {
        cairo_move_to(cr, left, baseline);
        pango_cairo_show_glyph_item(cr, text, run);
        return;
    }
    PangoFont *font = run->item->analysis.font;
    cairo_scaled_font_t *scaled = pango_cairo_font_get_scaled_font(PANGO_CAIRO_FONT(font));
    bool rtl = (run->item->analysis.level & 1) != 0;
    PangoGlyphItemIter iter;
    gboolean valid = rtl ? pango_glyph_item_iter_init_end(&iter, run, text)
                         : pango_glyph_item_iter_init_start(&iter, run, text);
    for (; valid; valid = rtl ? pango_glyph_item_iter_prev_cluster(&iter)
                              : pango_glyph_item_iter_next_cluster(&iter)) {
        int first = rtl ? iter.end_glyph + 1 : iter.start_glyph;
        int end = rtl ? iter.start_glyph + 1 : iter.end_glyph;
        double origin = left;
        int count = 0;
        bool color = false;
        cairo_glyph_t *glyphs = g_new(cairo_glyph_t, end - first);
        for (int i = first; i < end; i++) {
            const PangoGlyphInfo *g = &run->glyphs->glyphs[i];
            if (g->glyph != PANGO_GLYPH_EMPTY) {
                glyphs[count++] = (cairo_glyph_t){g->glyph,
                    left + g->geometry.x_offset / (double)PANGO_SCALE,
                    baseline + g->geometry.y_offset / (double)PANGO_SCALE};
                color |= g->attr.is_color;
            }
            left += g->geometry.width / (double)PANGO_SCALE;
        }
        const char *bytes = text + iter.start_index;
        int length = iter.end_index - iter.start_index;
        cairo_text_cluster_t cluster = {length, count};
        if (count) {
            guint scalars = rtl && color && count == 1 ? (guint)g_utf8_strlen(bytes, length) : 0;
            double slice_width = scalars > 1 ? (left-origin)/scalars : 0;
            if (color && !use_color_font(printer, scaled, glyphs[0].index, slice_width)) {
                g_free(glyphs);
                return;
            }
            if (!color) cairo_set_scaled_font(cr, scaled);
            bool compound = color && g_utf8_next_char(bytes) < bytes + length;
            if (compound) {
                cairo_tag_begin(cr, "Span", NULL);
                printer->label(printer->label_context, bytes, length);
            }
            if (slice_width > 0)
                show_rtl_color_cluster(cr, bytes, length, glyphs[0], left - origin, scalars);
            else
                cairo_show_text_glyphs(cr, bytes, length, glyphs, count, &cluster, 1,
                                       rtl ? CAIRO_TEXT_CLUSTER_FLAG_BACKWARD : 0);
            if (compound) cairo_tag_end(cr, "Span");
        }
        g_free(glyphs);
    }
}
static void print_renderer_class_init(PrintRendererClass *klass) {
    G_OBJECT_CLASS(klass)->finalize = renderer_finalize;
    klass->draw_glyph_item = draw_glyph_item;
    klass->draw_rectangle = draw_decoration;
}

typedef struct {
    void *output;
    TitoraWrite write;
    cairo_surface_t *surface;
    cairo_t *cr;
    double height;
    bool started;
    PrintRenderer *renderer;
    void *label_context;
    ClusterLabel label;
} PDF;
static cairo_status_t write_pdf(void *closure, const unsigned char *bytes, unsigned int length) {
    PDF *pdf = closure;
    return pdf->write(pdf->output, bytes, length) ? CAIRO_STATUS_SUCCESS : CAIRO_STATUS_WRITE_ERROR;
}
PDF *titora_pdf_create(void *output, TitoraWrite write) {
    PDF *pdf = g_new0(PDF, 1);
    pdf->output = output;
    pdf->write = write;
    pdf->surface = cairo_pdf_surface_create_for_stream(write_pdf, pdf, 612, 792);
    pdf->cr = cairo_create(pdf->surface);
    return pdf;
}
void titora_pdf_page(PDF *pdf, double width, double height, double scale) {
    if (pdf->started) {
        if (pdf->renderer) G_LOCK(color_pdf_fonts);
        cairo_show_page(pdf->cr);
        if (pdf->renderer) G_UNLOCK(color_pdf_fonts);
    }
    cairo_pdf_surface_set_size(pdf->surface, width, height);
    if (!pdf->started) {
        cairo_tag_begin(pdf->cr, "Document", NULL);
        pdf->started = true;
    }
    cairo_identity_matrix(pdf->cr);
    cairo_scale(pdf->cr, scale, scale);
    pdf->height = height / scale;
    cairo_tag_begin(pdf->cr, "Sect", NULL);
}
void titora_pdf_fill(PDF *pdf, double x, double bottom, double w, double h, uint32_t rgb) {
    cairo_set_source_rgb(pdf->cr, ((rgb>>16)&255)/255., ((rgb>>8)&255)/255., (rgb&255)/255.);
    cairo_rectangle(pdf->cr, x, pdf->height - bottom - h, w, h);
    cairo_fill(pdf->cr);
}
void titora_pdf_cell(PDF *pdf, double x, double bottom, double w, double h) {
    cairo_set_line_width(pdf->cr, .5);
    cairo_set_source_rgb(pdf->cr, .6, .6, .6);
    cairo_rectangle(pdf->cr, x, pdf->height - bottom - h, w, h);
    cairo_stroke(pdf->cr);
}

// Cairo's tag language uses single-quoted strings and ASCII decimal points.
static GString *string_attr(const char *key, const char *value, size_t len) {
    GString *s = g_string_new(key);
    g_string_append(s, "='");
    for (size_t i = 0; i < len; i++) {
        if (value[i] == '\'' || value[i] == '\\') g_string_append_c(s, '\\');
        g_string_append_c(s, value[i]);
    }
    g_string_append_c(s, '\'');
    return s;
}
static void number(GString *out, const char *prefix, double n) {
    char buf[G_ASCII_DTOSTR_BUF_SIZE];
    g_string_append(out, prefix);
    g_string_append(out, g_ascii_dtostr(buf, sizeof(buf), n));
}
void titora_pdf_destination(PDF *pdf, const unsigned char *name, size_t size, double x, double y) {
    GString *s = string_attr("name", (const char *)name, size);
    number(s, " x=", x); number(s, " y=", pdf->height - y);
    cairo_tag_begin(pdf->cr, CAIRO_TAG_DEST, s->str);
    cairo_tag_end(pdf->cr, CAIRO_TAG_DEST);
    g_string_free(s, TRUE);
}
static void link_rect(cairo_t *cr, const char *link, double x, double y, double w, double h) {
    bool local = link[0] == '#';
    const char *value = local ? link + 1 : link;
    GString *s = string_attr(local ? "dest" : "uri", value, strlen(value));
    number(s, " rect=[", x); number(s, " ", y); number(s, " ", w); number(s, " ", h);
    g_string_append_c(s, ']');
    cairo_tag_begin(cr, CAIRO_TAG_LINK, s->str);
    cairo_tag_end(cr, CAIRO_TAG_LINK);
    g_string_free(s, TRUE);
}
void titora_pdf_cluster_labels(PDF *pdf, void *context, ClusterLabel label) {
    pdf->label_context = context;
    pdf->label = label;
}
void titora_pdf_text(PDF *pdf, Line *row, double x, double baseline, double clip_x, double clip_y,
                     double clip_width, double clip_height) {
    cairo_t *cr = pdf->cr;
    double y = pdf->height - baseline;
    cairo_save(cr);
    if (clip_height > 0) {
        cairo_rectangle(cr, clip_x, pdf->height - clip_y - clip_height, clip_width, clip_height);
        cairo_clip(cr);
    }
    cairo_set_source_rgb(cr, 0, 0, 0);
    cairo_move_to(cr, x, y);
    bool color = false;
    for (GSList *node = row->line->runs; node && !color; node = node->next)
        color = has_color(((PangoGlyphItem *)node->data)->glyphs);
    cairo_tag_begin(cr, "P", NULL);
    if (color) {
        G_LOCK(color_pdf_fonts);
        if (!pdf->renderer) pdf->renderer = g_object_new(print_renderer_get_type(), NULL);
        pdf->renderer->label_context = pdf->label_context;
        pdf->renderer->label = pdf->label;
        pdf->renderer->cr = cr;
        cairo_save(cr);
        cairo_translate(cr, x, y);
        pango_renderer_draw_layout_line(PANGO_RENDERER(pdf->renderer), row->line, 0, 0);
        cairo_restore(cr);
        G_UNLOCK(color_pdf_fonts);
    } else {
        pango_cairo_show_layout_line(cr, row->line);
    }
    int line_start = row->line->start_index;
    int line_end = line_start + row->line->length;
    for (guint i = 0; i < row->inlines->len; i++) {
        Inline *item = &g_array_index(row->inlines, Inline, i);
        int start = MAX(item->start, line_start), end = MIN(item->end, line_end);
        if (start >= end) continue;
        int *ranges = NULL, n = 0;
        pango_layout_line_get_x_ranges(row->line, start, end, &ranges, &n);
        for (int j = 0; j < n; j++) {
            double left = x + (double)ranges[2*j] / PANGO_SCALE;
            double width = (double)(ranges[2*j+1] - ranges[2*j]) / PANGO_SCALE;
            if (item->image) {
                cairo_save(cr);
                cairo_translate(cr, left, y - item->height);
                cairo_scale(cr, item->width / titora_image_width(item->image),
                                item->height / titora_image_height(item->image));
                cairo_set_source_surface(cr, item->image, 0, 0);
                cairo_rectangle(cr, 0, 0, titora_image_width(item->image), titora_image_height(item->image));
                cairo_fill(cr);
                cairo_restore(cr);
            }
            if (item->link) {
                double top = y + (double)row->bounds.y / PANGO_SCALE;
                double bottom = top + (double)row->bounds.height / PANGO_SCALE;
                if (clip_height > 0) {
                    top = MAX(top, pdf->height - clip_y - clip_height);
                    bottom = MIN(bottom, pdf->height - clip_y);
                }
                if (width > 0 && bottom > top) link_rect(cr, item->link, left, top, width, bottom-top);
            }
        }
        g_free(ranges);
    }
    cairo_tag_end(cr, "P");
    cairo_restore(cr);
}
void titora_pdf_end_page(PDF *pdf) {
    cairo_tag_end(pdf->cr, "Sect");
}
bool titora_pdf_close(PDF *pdf) {
    bool color = pdf->renderer != NULL;
    if (color) G_LOCK(color_pdf_fonts);
    if (pdf->started) {
        cairo_tag_end(pdf->cr, "Document");
        cairo_show_page(pdf->cr);
    }
    cairo_surface_finish(pdf->surface);
    bool ok = cairo_surface_status(pdf->surface) == CAIRO_STATUS_SUCCESS && cairo_status(pdf->cr) == CAIRO_STATUS_SUCCESS;
    if (pdf->renderer && pdf->renderer->failed) ok = false;
    g_clear_object(&pdf->renderer);
    cairo_destroy(pdf->cr);
    cairo_surface_destroy(pdf->surface);
    if (color) G_UNLOCK(color_pdf_fonts);
    g_free(pdf);
    return ok;
}
