/* Load the actual shared object in a separate process without linking Rust. */
#include "motu_flag.h"
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static __typeof__(&RunMotuFlag) run;
static __typeof__(&FreeMotuFlagBytes) release;

static void require(int ok, const char *message) {
    if (!ok) {
        fprintf(stderr, "Native flag test failed: %s\n", message);
        exit(EXIT_FAILURE);
    }
}

static void load_symbol(void *library, const char *name, void *dest, size_t size) {
    void *address = dlsym(library, name);
    require(address != NULL, name);
    require(size == sizeof(address), "unexpected function pointer size");
    memcpy(dest, &address, size);
}

static MotuFlagBytes text(const char *value) {
    return (MotuFlagBytes){(const uint8_t *)value, strlen(value)};
}

static int contains(MotuFlagBytes bytes, const char *needle) {
    size_t len = strlen(needle);
    for (size_t i = 0; i + len <= bytes.len; ++i) {
        if (!memcmp(bytes.data + i, needle, len)) return 1;
    }
    return 0;
}

static void clear(MotuFlagBytes *owned) {
    release(owned);
    require(!owned->data && !owned->len, "release must clear the descriptor");
    release(owned);
}

static MotuFlagBytes invoke(const char *command, MotuFlagBytes payload) {
    MotuFlagBytes result;
    int32_t status = run(text(command), payload, &result);
    if (status != MOTU_FLAG_OK) {
        fprintf(stderr, "Command failed with status %d: ", status);
        if (result.data) fwrite(result.data, 1, result.len, stderr);
        fputc('\n', stderr);
        clear(&result);
        exit(EXIT_FAILURE);
    }
    require(result.data && result.len, "empty success");
    return result;
}

static void invalid(MotuFlagBytes request, MotuFlagBytes payload) {
    MotuFlagBytes error;
    require(run(request, payload, &error) == MOTU_FLAG_INVALID, "expected invalid input");
    require(contains(error, "\"error\":"), "expected a JSON error message");
    clear(&error);
}

static void check_errors(void) {
    const MotuFlagBytes empty = {0};
    require(run(empty, empty, NULL) == MOTU_FLAG_BAD_OUTPUT, "missing output");
    release(NULL);
    invalid(empty, empty);
    invalid(text("\xff"), empty);
    invalid(text("{\"op\":\"unknown\"}"), empty);
    invalid((MotuFlagBytes){NULL, 1}, empty);
    invalid(text("{\"op\":\"svg\"}"), (MotuFlagBytes){NULL, 1});
}

static void check_limits(void) {
    const char command[] = "{\"op\":\"catalogue\"}";
    size_t cap = MOTU_FLAG_REQUEST_LIMIT;
    uint8_t *json = malloc(cap + 1);
    require(json != NULL, "request allocation");
    memset(json, ' ', cap + 1);
    memcpy(json, command, sizeof(command) - 1);
    MotuFlagBytes result;
    require(run((MotuFlagBytes){json, cap}, (MotuFlagBytes){0}, &result) == MOTU_FLAG_OK,
            "valid large request rejected");
    clear(&result);
    invalid((MotuFlagBytes){json, cap + 1}, (MotuFlagBytes){0});
    invalid(text(command), (MotuFlagBytes){json, MOTU_FLAG_PAYLOAD_LIMIT + 1});
    free(json);
}

static uint32_t big_endian(const uint8_t *p) {
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
}

static void check_texture(MotuFlagBytes design, int expect_alpha) {
    MotuFlagBytes png = invoke("{\"op\":\"png\",\"profile\":\"explorer\",\"width\":1440}", design);
    require(png.len > 25 && !memcmp(png.data, "\x89PNG\r\n\032\n", 8), "PNG signature");
    require(big_endian(png.data + 16) == 1440 && big_endian(png.data + 20) == 800, "ship dimensions");
    require(png.data[25] == (expect_alpha ? 6 : 2), "unexpected PNG colour type");
    clear(&png);
}

static void check_import(void) {
    const char *command = "{\"op\":\"import\",\"mode\":\"flag\",\"name\":\"Mariner\"}";
    char art[] = "<svg xmlns='http://www.w3.org/2000/svg' width='900' height='600'>"
                 "<rect width='900' height='600' fill='#773399'/></svg>";
    MotuFlagBytes design = invoke(command, text(art));
    memset(art, 0, sizeof(art)); /* input lifetime ended when invoke returned */
    require(contains(design, "Mariner"), "imported design name");
    check_texture(design, 1);
    clear(&design);
    invalid(text(command), text("<svg>"));
}

typedef struct {
    MotuFlagBytes design;
    MotuFlagBytes reference;
} Comparison;

/* Shared inputs stay alive and immutable until every worker has returned. */
static void *repeat_svg(void *context) {
    const Comparison *test = context;
    for (int i = 0; i < 16; ++i) {
        MotuFlagBytes svg = invoke("{\"op\":\"svg\"}", test->design);
        invalid(text("{"), (MotuFlagBytes){0});
        require(svg.len == test->reference.len &&
                !memcmp(svg.data, test->reference.data, svg.len), "unstable SVG result");
        clear(&svg);
    }
    return NULL;
}

static void check_concurrency(MotuFlagBytes design) {
    pthread_t workers[4];
    Comparison test = {design, invoke("{\"op\":\"svg\"}", design)};
    require(contains(test.reference, "<svg") && contains(test.reference, "viewBox"), "expected SVG");
    for (int i = 0; i < 4; ++i)
        require(!pthread_create(&workers[i], NULL, repeat_svg, &test), "pthread_create");
    for (int i = 0; i < 4; ++i)
        require(!pthread_join(workers[i], NULL), "pthread_join");
    clear(&test.reference);
}

int main(int argc, char **argv) {
    require(argc == 2, "supply the full path to libmotu_flag");
    void *library = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!library) {
        fprintf(stderr, "dlopen: %s\n", dlerror());
        return EXIT_FAILURE;
    }
    __typeof__(&GetMotuFlagApiVersion) version;
    load_symbol(library, "GetMotuFlagApiVersion", &version, sizeof(version));
    require(version() == MOTU_FLAG_API_VERSION, "incompatible API version");
    load_symbol(library, "RunMotuFlag", &run, sizeof(run));
    load_symbol(library, "FreeMotuFlagBytes", &release, sizeof(release));
    check_errors();
    check_limits();
    check_import();
    MotuFlagBytes design = invoke("{\"op\":\"generate\",\"request\":{\"seed\":104,\"country\":\"Orra\"}}",
                                  (MotuFlagBytes){0});
    require(contains(design, "\"layers\""), "expected a resolved design");
    check_texture(design, 0);
    check_concurrency(design);
    clear(&design);
    design = invoke("{\"op\":\"generate\",\"request\":{\"seed\":104,\"country\":\"Orra\",\"role\":\"naval\"}}",
                    (MotuFlagBytes){0});
    check_texture(design, 1);
    clear(&design);
    require(!dlclose(library), "dlclose");
    puts("PASS: C ABI v1, errors, import, generation, 1440x800 PNG, 64 concurrent SVG comparisons and release");
    return EXIT_SUCCESS;
}
