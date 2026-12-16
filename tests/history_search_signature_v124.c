/* Experimental SQLite signature functions; never loaded by Agent Chat. */
#include <sqlite3ext.h>
#include <stdint.h>
#include <string.h>
SQLITE_EXTENSION_INIT1

static uint32_t gram_hash(const unsigned char *p) {
    uint32_t h = ((uint32_t)p[0] << 16) | ((uint32_t)p[1] << 8) | p[2];
    h ^= h >> 16;
    h *= UINT32_C(0x7feb352d);
    h ^= h >> 15;
    h *= UINT32_C(0x846ca68b);
    return h ^ (h >> 16);
}

static void signature(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
    (void)argc;
    const unsigned char *s = sqlite3_value_text(argv[0]);
    int n = sqlite3_value_bytes(argv[0]);
    if (!s) { sqlite3_result_error(ctx, "Expected non-null search body", -1); return; }
    /* At most 2 KiB per row. Power-of-two capacities let a single hash
       serve every tier. A saturated signature remains correct. */
    unsigned bytes = 128;
    while (bytes < 2048 && bytes * 8 < (unsigned)n) bytes *= 2;
    unsigned char *out = sqlite3_malloc64(bytes);
    if (!out) { sqlite3_result_error_nomem(ctx); return; }
    memset(out, 0, bytes);
    for (int i = 0; i + 2 < n; ++i) {
        uint32_t bit = gram_hash(s + i) & (bytes * 8 - 1);
        out[bit >> 3] |= (unsigned char)(1u << (bit & 7));
    }
    sqlite3_result_blob(ctx, out, (int)bytes, sqlite3_free);
}

static void query_key(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
    (void)argc;
    const unsigned char *s = sqlite3_value_text(argv[0]);
    int n = sqlite3_value_bytes(argv[0]);
    if (!s) { sqlite3_result_error(ctx, "Expected non-null search phrase", -1); return; }
    uint32_t key[12];
    unsigned count = 0;
    if (n >= 3) {
        unsigned last = (unsigned)n - 3;
        unsigned steps = last < 11 ? last : 11;
        for (unsigned i = 0; i <= steps; ++i) {
            uint32_t h = gram_hash(s + (steps ? i * last / steps : 0));
            unsigned j = 0;
            while (j < count && key[j] != h) ++j;
            if (j == count) key[count++] = h;
        }
    }
    sqlite3_result_blob(ctx, key, (int)(count * sizeof(*key)), SQLITE_TRANSIENT);
}

static void may_contain(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
    (void)argc;
    const unsigned char *bits = sqlite3_value_blob(argv[0]);
    const unsigned char *key = sqlite3_value_blob(argv[1]);
    int bytes = sqlite3_value_bytes(argv[0]);
    int len = sqlite3_value_bytes(argv[1]);
    if (!bits || bytes < 128 || bytes > 2048 || (bytes & (bytes - 1)) || len < 0 || len > 48 || len % 4) {
        sqlite3_result_error(ctx, "Malformed search signature or query key", -1);
        return;
    }
    for (int i = 0; i < len; i += 4) {
        uint32_t h;
        memcpy(&h, key + i, sizeof(h));
        uint32_t bit = h & ((unsigned)bytes * 8 - 1);
        if (!(bits[bit >> 3] & (1u << (bit & 7)))) { sqlite3_result_int(ctx, 0); return; }
    }
    sqlite3_result_int(ctx, 1);
}


static uint32_t gram_hash5(const unsigned char *p) {
    uint64_t h = ((uint64_t)p[0] << 32) | ((uint64_t)p[1] << 24) |
                 ((uint64_t)p[2] << 16) | ((uint64_t)p[3] << 8) | p[4];
    h ^= UINT64_C(0x9e3779b97f4a7c15);
    h ^= h >> 30; h *= UINT64_C(0xbf58476d1ce4e5b9);
    h ^= h >> 27; h *= UINT64_C(0x94d049bb133111eb);
    h ^= h >> 31;
    return (uint32_t)(h ^ (h >> 32));
}

static void multi_signature(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
    (void)argc;
    const unsigned char *s = sqlite3_value_text(argv[0]);
    int n = sqlite3_value_bytes(argv[0]);
    if (!s) { sqlite3_result_error(ctx, "Expected non-null search body", -1); return; }
    /* 1792 B fits two typical rowid-table records per 4 KiB page.
       Folding at integer factors of two preserves all hashed bits. */
    unsigned bytes = 112;
    while (bytes < 1792 && bytes * 4 < (unsigned)n) bytes *= 2;
    unsigned char *out = sqlite3_malloc64(bytes);
    if (!out) { sqlite3_result_error_nomem(ctx); return; }
    memset(out, 0, bytes);
    unsigned modulo = bytes * 8;
    for (int i = 0; i + 2 < n; ++i) {
        uint32_t bit = gram_hash(s + i) % modulo;
        out[bit >> 3] |= (unsigned char)(1u << (bit & 7));
        if (i + 4 < n) {
            bit = gram_hash5(s + i) % modulo;
            out[bit >> 3] |= (unsigned char)(1u << (bit & 7));
        }
    }
    unsigned char folded[896];
    while (bytes > 112) {
        unsigned half = bytes / 2, pop = 0;
        for (unsigned i = 0; i < half; ++i) {
            folded[i] = out[i] | out[i + half];
            pop += (unsigned)__builtin_popcount((unsigned)folded[i]);
        }
        if (pop > half * 2) break; /* 25% occupancy threshold */
        memcpy(out, folded, half);
        bytes = half;
    }
    sqlite3_result_blob(ctx, out, (int)bytes, sqlite3_free);
}

static void multi_query_key(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
    (void)argc;
    const unsigned char *s = sqlite3_value_text(argv[0]);
    int n = sqlite3_value_bytes(argv[0]);
    if (!s) { sqlite3_result_error(ctx, "Expected non-null search phrase", -1); return; }
    uint32_t key[24];
    unsigned count = 0;
    /* Test the more selective long grams first; every tested bit is a
       necessary condition, not evidence of a complete substring. */
    for (int width = 5; width >= 3; width -= 2) {
        if (n < width) continue;
        unsigned last = (unsigned)(n - width);
        unsigned steps = last < 11 ? last : 11;
        for (unsigned i = 0; i <= steps; ++i) {
            const unsigned char *p = s + (steps ? i * last / steps : 0);
            uint32_t h = width == 5 ? gram_hash5(p) : gram_hash(p);
            unsigned j = 0;
            while (j < count && key[j] != h) ++j;
            if (j == count) key[count++] = h;
        }
    }
    sqlite3_result_blob(ctx, key, (int)(count * sizeof(*key)), SQLITE_TRANSIENT);
}

static void multi_may_contain(sqlite3_context *ctx, int argc, sqlite3_value **argv) {
    (void)argc;
    const unsigned char *bits = sqlite3_value_blob(argv[0]);
    const unsigned char *key = sqlite3_value_blob(argv[1]);
    int bytes = sqlite3_value_bytes(argv[0]), len = sqlite3_value_bytes(argv[1]);
    if (!bits || (bytes != 112 && bytes != 224 && bytes != 448 && bytes != 896 && bytes != 1792) || len < 0 || len > 96 || len % 4) {
        sqlite3_result_error(ctx, "Malformed multi-scale search signature or query key", -1);
        return;
    }
    for (int i = 0; i < len; i += 4) {
        uint32_t h;
        memcpy(&h, key + i, sizeof(h));
        uint32_t bit = h % ((unsigned)bytes * 8);
        if (!(bits[bit >> 3] & (1u << (bit & 7)))) { sqlite3_result_int(ctx, 0); return; }
    }
    sqlite3_result_int(ctx, 1);
}

int sqlite3_acsignature_init(sqlite3 *db, char **error, const sqlite3_api_routines *api) {
    (void)error;
    SQLITE_EXTENSION_INIT2(api);
    const int flags = SQLITE_UTF8 | SQLITE_DETERMINISTIC | SQLITE_INNOCUOUS;
    int rc = sqlite3_create_function_v2(db, "ac_signature", 1, flags, 0, signature, 0, 0, 0);
    if (rc == SQLITE_OK) rc = sqlite3_create_function_v2(db, "ac_query_key", 1, flags, 0, query_key, 0, 0, 0);
    if (rc == SQLITE_OK) rc = sqlite3_create_function_v2(db, "ac_may_contain", 2, flags, 0, may_contain, 0, 0, 0);
    if (rc == SQLITE_OK) rc = sqlite3_create_function_v2(db, "ac_multi_signature", 1, flags, 0, multi_signature, 0, 0, 0);
    if (rc == SQLITE_OK) rc = sqlite3_create_function_v2(db, "ac_multi_query_key", 1, flags, 0, multi_query_key, 0, 0, 0);
    if (rc == SQLITE_OK) rc = sqlite3_create_function_v2(db, "ac_multi_may_contain", 2, flags, 0, multi_may_contain, 0, 0, 0);
    return rc;
}
