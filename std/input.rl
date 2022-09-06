import "std/input.cpp";

extern fn getchar(): char;
extern fn tolower(str_: char): char;
extern fn __input(): str;

pub fn input(prompt: str): str {
    printf("%s", prompt);
    ret __input();
}

pub fn alert(prompt: str) {
    printf("%s [Enter]", prompt);
    __input();
}

pub fn confirm(prompt: str): bool {
    printf("%s [y/N] ", prompt);

    let option: char = getchar();

    if option == '\n' {
        option = getchar();
    }

    ret tolower(option) == 'y';
}