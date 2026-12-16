#include <inttypes.h>
#include <stdio.h>

void observe(int64_t id) { printf("read%" PRId64 " ", id); }
void release(int64_t id) { printf("drop%" PRId64 " ", id); }
