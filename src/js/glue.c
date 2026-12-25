/* Jembatan kecil antara QuickJS dan Rust. JavaScript hanya melihat satu fungsi asli, __h(op, a, b, c, s, t);
 * semua kemampuan halaman dibangun di atasnya (lihat dom.js dan mod.rs). */
#include <stdlib.h>
#include <string.h>
#include "quickjs.h"

/* Disediakan Rust. Nilai balik: 0 = null, 1 = angka (*num), 2 = teks (*out, *outlen), 3 = galat (teks). */
extern int rb_js_host(void *opaque, int op, double a, double b, double c, const char *s, size_t sl, const char *t, size_t tl,
                      double *num, const char **out, size_t *outlen);
extern int rb_js_interrupt(void *opaque);

typedef struct {
    JSRuntime *rt;
    JSContext *ctx;
} RbJs;

static int on_interrupt(JSContext *ctx, void *opaque) {
    (void)ctx;
    return rb_js_interrupt(opaque);
}

static JSValue host(JSContext *ctx, JSValueConst self, int argc, JSValueConst *argv) {
    (void)self;
    double n[4] = {0, 0, 0, 0};
    const char *str[2] = {NULL, NULL};
    size_t len[2] = {0, 0};
    JSValue ret = JS_EXCEPTION;
    for (int i = 0; i < 4 && i < argc; i++) {
        if (JS_IsUndefined(argv[i]) || JS_IsNull(argv[i]))
            continue;
        if (JS_ToFloat64(ctx, &n[i], argv[i]))
            return JS_EXCEPTION;
    }
    for (int i = 0; i < 2 && i + 4 < argc; i++) {
        if (JS_IsUndefined(argv[i + 4]) || JS_IsNull(argv[i + 4]))
            continue;
        str[i] = JS_ToCStringLen(ctx, &len[i], argv[i + 4]);
        if (!str[i])
            goto done;
    }
    double num = 0;
    const char *out = NULL;
    size_t outlen = 0;
    switch (rb_js_host(JS_GetRuntimeOpaque(JS_GetRuntime(ctx)), (int)n[0], n[1], n[2], n[3], str[0], len[0], str[1], len[1], &num, &out, &outlen)) {
    case 1: ret = JS_NewFloat64(ctx, num); break;
    case 2: ret = JS_NewStringLen(ctx, out, outlen); break;
    case 3: ret = JS_ThrowTypeError(ctx, "%.*s", (int)outlen, out); break;
    default: ret = JS_NULL;
    }
done:
    for (int i = 0; i < 2; i++)
        if (str[i])
            JS_FreeCString(ctx, str[i]);
    return ret;
}

RbJs *rb_js_new(void *opaque, size_t mem, size_t stack) {
    RbJs *j = calloc(1, sizeof *j);
    if (!j)
        return NULL;
    j->rt = JS_NewRuntime();
    if (!j->rt) {
        free(j);
        return NULL;
    }
    JS_SetMemoryLimit(j->rt, mem);
    JS_SetMaxStackSize(j->rt, stack);
    JS_SetRuntimeOpaque(j->rt, opaque);
    JS_SetInterruptHandler(j->rt, on_interrupt, opaque);
    j->ctx = JS_NewContext(j->rt);
    if (!j->ctx) {
        JS_FreeRuntime(j->rt);
        free(j);
        return NULL;
    }
    JSValue g = JS_GetGlobalObject(j->ctx);
    JS_SetPropertyStr(j->ctx, g, "__h", JS_NewCFunction(j->ctx, host, "__h", 6));
    JS_FreeValue(j->ctx, g);
    return j;
}

/* Jalankan skrip. 0 = berhasil. *res berisi hasil atau pesan galat sebagai teks (bebaskan dengan rb_js_free_str). */
int rb_js_eval(RbJs *j, const char *src, size_t len, const char *name, char **res) {
    JSContext *ctx = j->ctx;
    int rc = 0;
    *res = NULL;
    JSValue v = JS_Eval(ctx, src, len, name, JS_EVAL_TYPE_GLOBAL);
    if (JS_IsException(v)) {
        rc = 1;
        v = JS_GetException(ctx);
    }
    if (rc || !JS_IsUndefined(v)) {
        const char *s = JS_ToCString(ctx, v);
        if (s) {
            *res = strdup(s);
            JS_FreeCString(ctx, s);
        } else {
            JS_FreeValue(ctx, JS_GetException(ctx));
        }
    }
    JS_FreeValue(ctx, v);
    return rc;
}

/* Jalankan antrean Promise. Mengembalikan jumlah pekerjaan yang gagal. */
int rb_js_jobs(RbJs *j) {
    JSContext *c;
    int bad = 0, r;
    while ((r = JS_ExecutePendingJob(j->rt, &c)) != 0) {
        if (r < 0) {
            JS_FreeValue(j->ctx, JS_GetException(j->ctx));
            if (++bad > 100 || rb_js_interrupt(JS_GetRuntimeOpaque(j->rt)))
                break;
        }
    }
    return bad;
}

size_t rb_js_mem(RbJs *j) {
    JSMemoryUsage u;
    JS_ComputeMemoryUsage(j->rt, &u);
    return (size_t)u.malloc_size;
}

void rb_js_free_str(char *s) { free(s); }

void rb_js_free(RbJs *j) {
    JS_FreeContext(j->ctx);
    JS_FreeRuntime(j->rt);
    free(j);
}
