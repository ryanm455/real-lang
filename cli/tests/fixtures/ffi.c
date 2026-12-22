#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct { bool first; bool second; } Flags;
typedef struct { Flags flags; int64_t count; } Padded;
typedef struct { Flags flags; double value; } Reading;
typedef struct { double first; double second; } Doubles;
typedef struct { double first; int64_t second; } FloatInt;
typedef struct { int64_t first; double second; } IntFloat;

_Static_assert(sizeof(Flags) == 2 && offsetof(Flags, second) == 1, "mixed widths");
_Static_assert(sizeof(Padded) == 16 && offsetof(Padded, count) == 8, "integer padding");
_Static_assert(sizeof(Reading) == 16 && offsetof(Reading, value) == 8, "SSE padding");

typedef struct { double value; } SingleFloat;
typedef struct { bool value; } SingleBool;

extern SingleBool real_scalar_wrapper(SingleBool flag);

SingleFloat c_scalar_wrappers(SingleFloat value, SingleBool flag) {
    if (flag.value && !real_scalar_wrapper(flag).value) value.value *= 2.0;
    return value;
}

extern Reading real_raise_reading(Reading value, double delta);
extern IntFloat real_swap(FloatInt value);
extern Padded real_count(Padded value);

bool c_check_padded(Padded value) {
    return value.flags.first && !value.flags.second &&
           value.count == -INT64_C(9007199254740993);
}

Reading c_make_reading(double value) {
    return (Reading){{false, true}, value};
}

bool c_check_reading(Reading value) {
    return !value.flags.first && value.flags.second && value.value == 3.5;
}

bool c_spill_scalars(Reading value, int64_t a, int64_t b, int64_t c,
                     int64_t d, int64_t e, int64_t f, int64_t g) {
    return c_check_reading(value) &&
           a == 1 && b == 2 && c == 3 && d == 4 && e == 5 && f == 6 && g == 7;
}

Doubles c_shift_pair(Doubles value) {
    return (Doubles){value.second + 1.0, value.first - 1.0};
}

bool c_test_real_exports(void) {
    Reading reading = real_raise_reading((Reading){{true, false}, 5.25}, 1.5);
    IntFloat swapped = real_swap((FloatInt){2.25, 11});
    Padded counted = real_count((Padded){{false, true}, -11});
    return !reading.flags.first && reading.flags.second && reading.value == 6.75 &&
           swapped.first == 13 && swapped.second == 4.5 &&
           !counted.flags.first && counted.flags.second && counted.count == -8;
}
