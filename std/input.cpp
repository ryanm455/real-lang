#include <stdio.h>
#include <string.h>

extern "C" char *__input()
{
    static char buf[1024];

    fgets(buf, 1024, stdin);
    buf[strcspn(buf, "\n")] = 0;

    return buf;
}