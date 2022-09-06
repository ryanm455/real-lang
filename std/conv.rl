import "std/conv.cpp";

extern fn sprintf(args: ...str): str;

extern pub fn strtofloat(txt: str): float;

pub fn floattostr(num_str: float): str {
    let strs: [20]char = [];

    sprintf(strs, "%f", num_str);

    ret strs;
}

pub fn inttostr(num_str: int): str {
    let strs: [20]char = [];

    sprintf(strs, "%i", num_str);

    ret strs;
}