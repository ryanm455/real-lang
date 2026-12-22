#include <inttypes.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

void *__real_malloc(size_t size);
void __real_free(void *ptr);

static uint64_t allocations, releases;

void *__wrap_malloc(size_t size) {
    void *ptr = __real_malloc(size);
    if (ptr != NULL) {
        allocations++;
    }
    return ptr;
}

void __wrap_free(void *ptr) {
    if (ptr != NULL) {
        releases++;
    }
    __real_free(ptr);
}

void reportAllocationCounts(void) {
    printf("%" PRIu64 " %" PRIu64 "\n", allocations, releases);
}
