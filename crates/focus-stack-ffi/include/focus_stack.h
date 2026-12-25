/* focus_stack.h: C ABI of focus-stack's streaming API (crates/focus-stack-ffi). Hand-written; keep in step with
 * src/lib.rs (tests/abi.rs and scripts/c-smoke.sh check it).
 *
 *   FSOptions o; fs_options_default(&o);
 *   FSStack *s = fs_begin(w, h, &o);
 *   do {
 *       for each frame, in focus order: fs_add_frame(s, pixels, bytes_per_row, FS_PIXEL_BGRA8);
 *   } while (fs_end_pass(s) == FS_AGAIN);         // FS_AGAIN: add the same frames again (dmap / hybrid / hl only)
 *   fs_finish(s, out, out_bytes_per_row, FS_PIXEL_BGRA8);
 *   fs_free(s);
 *
 * Each frame is aligned to the first and fused as it arrives; memory stays near 85 bytes per output pixel for pmax,
 * whatever the frame count. Calls on one FSStack must not overlap; the work inside a call runs on all cores.
 */
#ifndef FOCUS_STACK_H
#define FOCUS_STACK_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct FSStack FSStack;

/* FSOptions.method */
enum { FS_METHOD_PMAX = 0, FS_METHOD_DMAP = 1, FS_METHOD_HYBRID = 2, FS_METHOD_HL = 3 };
/* FSOptions.align */
enum { FS_ALIGN_NONE = 0, FS_ALIGN_SHIFT = 1, FS_ALIGN_ECC = 2 };
/* pixel formats. 8 bit: 4 bytes per pixel (alpha ignored in, 255 out) or 3.
 * 16 bit: 4 or 3 uint16_t samples per pixel (8 or 6 bytes), native byte order (little endian on Apple and x86 /
 * ARM Linux), alpha ignored in, 65535 out; the pointer is still passed as uint8_t *, must be 2-byte aligned, and the
 * stride is still in bytes (and even). Any format in, any format out: a 16-bit stack can finish to 8 bit and back. */
enum { FS_PIXEL_RGBA8 = 0, FS_PIXEL_BGRA8 = 1, FS_PIXEL_RGB8 = 2, FS_PIXEL_RGBA16 = 3, FS_PIXEL_RGB16 = 4 };
/* return codes */
enum {
    FS_OK = 0,
    FS_AGAIN = 1,           /* fs_end_pass: add the same frames again, in the same order */
    FS_ERR_ARGUMENT = -1,   /* NULL pointer, unknown format, buffer too small, odd 16-bit address / stride */
    FS_ERR_SIZE = -2,       /* frame size differs from fs_begin's */
    FS_ERR_ORDER = -3,      /* call out of order (no frames, finish before the second pass, after finish) */
    FS_ERR_FRAMES = -4,     /* second pass: different frame count, or a different frame */
    FS_ERR_INTERNAL = -5    /* a bug: see fs_last_error */
};

typedef struct {
    uint32_t method;        /* FS_METHOD_*, default PMAX */
    uint32_t levels;        /* pyramid levels, default 6 */
    float power;            /* soft-select power, default 1.5 */
    float blur;             /* sharpness blur sigma in px, default 1.2 */
    float hl_threshold;     /* HL: highlight = brighter than this x the 99.7th percentile, default 0.75 */
    uint32_t hl_rim;        /* HL: highlight grow, px, default 6 */
    uint32_t align;         /* FS_ALIGN_*, default ECC */
    uint32_t align_width;   /* fit the alignment on copies this wide, default 1600 */
    uint32_t srgb;          /* 1 (default): pixels (8 or 16 bit) are sRGB, stacked in linear light; 0: as they are */
} FSOptions;

void fs_options_default(FSOptions *options);
/* sizeof(FSOptions) as Rust sees it (ABI check) */
size_t fs_options_size(void);
/* "0.3.0" */
const char *fs_version(void);

/* NULL if width or height is 0 or an option is out of range. options may be NULL (defaults). */
FSStack *fs_begin(uint32_t width, uint32_t height, const FSOptions *options);
/* stride: bytes from one row to the next (>= width x bytes per pixel), for 16-bit formats too */
int32_t fs_add_frame(FSStack *stack, const uint8_t *pixels, size_t stride, uint32_t format);
/* FS_AGAIN or FS_OK (or an error) */
int32_t fs_end_pass(FSStack *stack);
/* writes width x height pixels; afterwards only fs_free is valid */
int32_t fs_finish(FSStack *stack, uint8_t *out, size_t stride, uint32_t format);
/* the last error on this stack, or "" (valid until the next call on it) */
const char *fs_last_error(const FSStack *stack);
void fs_free(FSStack *stack);

#ifdef __cplusplus
}
#endif

#endif
