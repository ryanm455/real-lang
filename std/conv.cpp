#include <iostream>

extern "C" double strtofloat(char *text)
{
    return std::stod(text);
}
