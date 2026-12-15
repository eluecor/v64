/* Prueba diferencial de pixman (la usan Xorg/XRender/cairo): imprime "nombre hash" por prueba.
 * Compilar: gcc -O1 -static pixtest.c -lpixman-1 -lm -o pixtest
 * PIXMAN_DISABLE="sse2 ssse3 avx2" fuerza las rutas genericas para aislar fallos. */
#include <pixman.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define W 61
#define H 47

static uint64_t seed = 0x1234567;
static uint32_t rnd(void) { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; return (uint32_t)seed; }

static uint64_t hash_buf(const uint32_t *b, int n) {
    uint64_t h = 1469598103934665603ull;
    for (int i = 0; i < n; i++) { h ^= b[i]; h *= 1099511628211ull; }
    return h;
}

static pixman_image_t *mk(pixman_format_code_t f, uint32_t *buf, int fill) {
    for (int i = 0; i < W * H; i++) buf[i] = fill ? rnd() : 0;
    return pixman_image_create_bits(f, W, H, buf, W * 4);
}

static const pixman_op_t ops[] = { PIXMAN_OP_SRC, PIXMAN_OP_OVER, PIXMAN_OP_IN, PIXMAN_OP_OUT, PIXMAN_OP_ATOP,
    PIXMAN_OP_XOR, PIXMAN_OP_ADD, PIXMAN_OP_OVER_REVERSE, PIXMAN_OP_MULTIPLY, PIXMAN_OP_SCREEN, PIXMAN_OP_DARKEN,
    PIXMAN_OP_SATURATE };
static const pixman_format_code_t fmts[] = { PIXMAN_a8r8g8b8, PIXMAN_x8r8g8b8, PIXMAN_r5g6b5, PIXMAN_a8, PIXMAN_a8b8g8r8 };

int main(void) {
    static uint32_t s[W * H], m[W * H], d[W * H];
    printf("PIXTEST-BEGIN\n");
    for (unsigned oi = 0; oi < sizeof ops / sizeof ops[0]; oi++)
        for (unsigned sf = 0; sf < 5; sf++)
            for (unsigned df = 0; df < 5; df++)
                for (int mask = 0; mask < 2; mask++) {
                    if (getenv("ONLY_OP") && (int)oi != atoi(getenv("ONLY_OP"))) { for (int i = 0; i < W * H * 3; i++) rnd(); if (mask) for (int i = 0; i < W * H; i++) rnd(); continue; }
                    pixman_image_t *si = mk(fmts[sf], s, 1), *di = mk(fmts[df], d, 1);
                    pixman_image_t *mi = mask ? mk(PIXMAN_a8, m, 1) : NULL;
                    pixman_image_composite32(ops[oi], si, mi, di, 1, 2, 3, 1, 2, 1, W - 5, H - 4);
                    printf("comp_%u_%u_%u_%d %016llx\n", oi, sf, df, mask, (unsigned long long)hash_buf(d, W * H));
                    pixman_image_unref(si); pixman_image_unref(di); if (mi) pixman_image_unref(mi);
                }
    /* color solido + mascara a8 (texto/antialiasing) */
    for (int k = 0; k < 20; k++) {
        pixman_color_t c = { rnd() & 0xffff, rnd() & 0xffff, rnd() & 0xffff, rnd() & 0xffff };
        pixman_image_t *so = pixman_image_create_solid_fill(&c), *mi = mk(PIXMAN_a8, m, 1), *di = mk(PIXMAN_x8r8g8b8, d, 1);
        pixman_image_composite32(PIXMAN_OP_OVER, so, mi, di, 0, 0, 0, 0, 0, 0, W, H);
        printf("solid_mask_%d %016llx\n", k, (unsigned long long)hash_buf(d, W * H));
        pixman_image_unref(so); pixman_image_unref(mi); pixman_image_unref(di);
    }
    /* trapecios / poligonos antialiased (agujas de xclock) */
    for (int k = 0; k < 40; k++) {
        pixman_image_t *di = mk(PIXMAN_a8, d, 0);
        pixman_trapezoid_t t;
        t.top = pixman_int_to_fixed(rnd() % 10); t.bottom = pixman_int_to_fixed(20 + rnd() % 25);
        t.left.p1.x = (rnd() % (W << 16)); t.left.p1.y = t.top - 0x10000;
        t.left.p2.x = (rnd() % (W << 16)); t.left.p2.y = t.bottom + 0x8000;
        t.right.p1.x = t.left.p1.x + (rnd() % (30 << 16)); t.right.p1.y = t.top;
        t.right.p2.x = t.left.p2.x + (rnd() % (30 << 16)); t.right.p2.y = t.bottom;
        pixman_add_trapezoids(di, 0, 0, 1, &t);
        printf("traps_%d %016llx\n", k, (unsigned long long)hash_buf(d, W * H / 4));
        pixman_image_unref(di);
        pixman_triangle_t tr = { { rnd() % (W << 16), rnd() % (H << 16) }, { rnd() % (W << 16), rnd() % (H << 16) }, { rnd() % (W << 16), rnd() % (H << 16) } };
        pixman_color_t c = { 0xffff, 0x8000, 0x1000, 0xffff };
        pixman_image_t *so = pixman_image_create_solid_fill(&c);
        di = mk(PIXMAN_a8r8g8b8, d, 1);
        pixman_composite_triangles(PIXMAN_OP_OVER, so, di, PIXMAN_a8, 0, 0, 0, 0, 1, &tr);
        printf("tri_%d %016llx\n", k, (unsigned long long)hash_buf(d, W * H));
        pixman_image_unref(so); pixman_image_unref(di);
    }
    /* escalado / transformaciones con filtros */
    for (int k = 0; k < 24; k++) {
        pixman_image_t *si = mk(PIXMAN_a8r8g8b8, s, 1), *di = mk(PIXMAN_a8r8g8b8, d, 1);
        pixman_transform_t tf;
        pixman_transform_init_identity(&tf);
        pixman_transform_scale(&tf, NULL, pixman_double_to_fixed(0.6 + k * 0.07), pixman_double_to_fixed(1.4 - k * 0.03));
        if (k & 4) pixman_transform_rotate(&tf, NULL, pixman_double_to_fixed(0.8), pixman_double_to_fixed(0.6));
        pixman_image_set_transform(si, &tf);
        pixman_image_set_filter(si, (k & 1) ? PIXMAN_FILTER_BILINEAR : PIXMAN_FILTER_NEAREST, NULL, 0);
        pixman_image_set_repeat(si, (k & 2) ? PIXMAN_REPEAT_NORMAL : PIXMAN_REPEAT_PAD);
        pixman_image_composite32((k & 8) ? PIXMAN_OP_SRC : PIXMAN_OP_OVER, si, NULL, di, 0, 0, 0, 0, 0, 0, W, H);
        printf("scale_%d %016llx\n", k, (unsigned long long)hash_buf(d, W * H));
        pixman_image_unref(si); pixman_image_unref(di);
    }
    /* degradados */
    for (int k = 0; k < 6; k++) {
        pixman_gradient_stop_t st[3] = { { 0, { 0xffff, 0, 0, 0xffff } }, { 0x8000, { 0, 0xffff, 0, 0x8000 } }, { 0x10000, { 0, 0, 0xffff, 0xffff } } };
        pixman_point_fixed_t p1 = { 0, 0 }, p2 = { pixman_int_to_fixed(W - k), pixman_int_to_fixed(H / (k + 1)) };
        pixman_image_t *g = pixman_image_create_linear_gradient(&p1, &p2, st, 3), *di = mk(PIXMAN_a8r8g8b8, d, 1);
        pixman_image_composite32(PIXMAN_OP_OVER, g, NULL, di, 0, 0, 0, 0, 0, 0, W, H);
        printf("grad_%d %016llx\n", k, (unsigned long long)hash_buf(d, W * H));
        pixman_image_unref(g); pixman_image_unref(di);
    }
    /* blt / fill */
    for (int k = 0; k < 10; k++) {
        mk(PIXMAN_a8r8g8b8, s, 1); mk(PIXMAN_a8r8g8b8, d, 1);
        pixman_blt(s, d, W, W, 32, 32, k, k + 1, 2 * k, k, W - 2 * k - 1, H - k - 2);
        pixman_fill(d, W, 32, k + 3, 2, W - k - 4, 5, rnd());
        printf("blt_fill_%d %016llx\n", k, (unsigned long long)hash_buf(d, W * H));
    }
    printf("PIXTEST-END\n");
    return 0;
}
