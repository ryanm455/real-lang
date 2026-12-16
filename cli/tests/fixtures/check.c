#include <stdint.h>
#include <stdlib.h>

void check(int64_t sum, _Bool enabled) {
    if (sum != 43 || !enabled) {
        exit(1);
    }
}
