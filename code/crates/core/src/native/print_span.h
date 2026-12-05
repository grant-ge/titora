#pragma once
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>

typedef struct {
    const unsigned char *bytes;
    size_t length;
    double font_size;
    uint32_t rgb;
    bool bold, mono, strike, italic;
    const unsigned char *link;
    size_t link_length;
    // Pictures always have a positive frame; the bitmap may be NULL during measurement.
    void *image;
    double width, height;
} TitoraSpan;

typedef enum { JustifyNone, JustifyWrappedLines, JustifyAllLines } TitoraJustification;

typedef bool (*TitoraWrite)(void *, const unsigned char *, size_t);
