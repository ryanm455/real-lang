#include <stdint.h>
#include <stdlib.h>

void *__real_malloc(size_t size);
void __real_free(void *ptr);

static int64_t allocations, releases;

void *__wrap_malloc(size_t size) {
    allocations++;
    return __real_malloc(size);
}

void __wrap_free(void *ptr) {
    releases++;
    __real_free(ptr);
}

void counts(int64_t expected_allocations, int64_t expected_releases) {
    if (allocations != expected_allocations || releases != expected_releases) {
        abort();
    }
}
