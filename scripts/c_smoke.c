/* C caller of focus_stack.h: a two-frame BGRA bracket (left sharp in frame 0, right in frame 1) through every method. */
#include "focus_stack.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define W 160
#define H 120
#define STRIDE (W * 4 + 32)

static void frame(uint8_t *b, int k) {
    for (int y = 0; y < H; y++) for (int x = 0; x < W; x++) {
        int sharp = k == 0 ? x + 12 < W / 2 : x >= W / 2 + 12;
        uint8_t v = sharp ? (((x / 2 + y / 2) % 2) ? 30 : 230) : 130;
        uint8_t *p = b + y * STRIDE + 4 * x; p[0] = p[1] = p[2] = v; p[3] = 255;
    }
}

static int contrast(const uint8_t *o, int x0) {
    int s = 0;
    for (int y = 10; y < H - 10; y++) s += abs(o[y * STRIDE + 4 * x0] - o[y * STRIDE + 4 * (x0 + 2)]);
    return s / (H - 20);
}

int main(void) {
    if (fs_options_size() != sizeof(FSOptions)) { printf("FSOptions size: C %zu, Rust %zu\n", sizeof(FSOptions), fs_options_size()); return 1; }
    uint8_t *f[2] = { calloc(STRIDE * H, 1), calloc(STRIDE * H, 1) }, *out = calloc(STRIDE * H, 1);
    frame(f[0], 0); frame(f[1], 1);
    const char *names[] = { "pmax", "dmap", "hybrid", "hl" };
    for (uint32_t m = FS_METHOD_PMAX; m <= FS_METHOD_HL; m++) {
        FSOptions o; fs_options_default(&o);
        o.method = m;
        FSStack *s = fs_begin(W, H, &o);
        if (!s) { printf("fs_begin failed\n"); return 1; }
        int r, passes = 0;
        do {
            passes++;
            for (int k = 0; k < 2; k++) if ((r = fs_add_frame(s, f[k], STRIDE, FS_PIXEL_BGRA8)) != FS_OK) { printf("add %d: %s\n", r, fs_last_error(s)); return 1; }
        } while ((r = fs_end_pass(s)) == FS_AGAIN);
        if (r != FS_OK || (r = fs_finish(s, out, STRIDE, FS_PIXEL_BGRA8)) != FS_OK) { printf("%s: %d %s\n", names[m], r, fs_last_error(s)); return 1; }
        int cl = contrast(out, 30), cr = contrast(out, 120);
        printf("%-6s passes %d  contrast left %d right %d\n", names[m], passes, cl, cr);
        if (cl < 120 || cr < 120 || out[3] != 255) return 1;
        if (fs_finish(s, out, STRIDE, FS_PIXEL_BGRA8) != FS_ERR_ORDER) return 1;
        fs_free(s);
    }
    /* 16 bit: the same frames as RGBA16 (uint16_t samples, native byte order, the stride in bytes), RGBA16 out */
    size_t stride16 = W * 8 + 16;
    uint16_t *g[2] = { calloc(stride16 * H, 1), calloc(stride16 * H, 1) }, *out16 = calloc(stride16 * H, 1);
    for (int k = 0; k < 2; k++) for (int y = 0; y < H; y++) for (int x = 0; x < W; x++) for (int c = 0; c < 4; c++)
        g[k][y * stride16 / 2 + 4 * x + c] = f[k][y * STRIDE + 4 * x + c] * 257;
    FSStack *s = fs_begin(W, H, NULL);
    for (int k = 0; k < 2; k++) if (fs_add_frame(s, (const uint8_t *)g[k], stride16, FS_PIXEL_RGBA16) != FS_OK) { printf("add16: %s\n", fs_last_error(s)); return 1; }
    if (fs_end_pass(s) != FS_OK || fs_finish(s, (uint8_t *)out16, stride16, FS_PIXEL_RGBA16) != FS_OK) { printf("16 bit: %s\n", fs_last_error(s)); return 1; }
    fs_free(s);
    int c16 = 0;
    for (int y = 10; y < H - 10; y++) c16 += abs(out16[y * stride16 / 2 + 4 * 30] - out16[y * stride16 / 2 + 4 * 32]);
    c16 /= H - 20;
    printf("rgba16 contrast left %d (of 65535)\n", c16);
    if (c16 < 120 * 257 || out16[3] != 65535) return 1;
    free(g[0]); free(g[1]); free(out16);
    if (fs_begin(0, 1, NULL) != NULL) return 1;
    printf("focus-stack %s C ABI ok\n", fs_version());
    free(f[0]); free(f[1]); free(out);
    return 0;
}
