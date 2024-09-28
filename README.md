# Real Lang

Simple toy language,
*please do not use this*.
[Syntax](./SYNTAX.md)

## TODO

Completely redesign codegen process. This will be done by compiling to cranelift instead.
The direction of the language will also change, the language will be more pythonic but typed and compiled but will embrace other modern features found in newer languages like swift.

A big rewrite is required in the ir. This compiler is poorly designed here is a good example of a language that compiles to assembly:
<https://github.com/adam-mcdaniel/sage/tree/main/src/lir>
and one for cranelift:
<https://github.com/Y-Nak/tiger-cranelift/tree/master>

I should be using this as an example on how to properly design the compiler and it should make this way easier.

- Aim to get on a similar usable level as C, then C++, then idk Swift or something between

- Add tests
- Store global values once using another hashmap in the codegen of the function and using the same method as strings storing to check if exists or not.
- Return
- Mut on let
- Optimizations
- Imports
- Builtins
- Data structures
- Classes implementation
- Enums
- Match
- Other cool language features
- Generics - should be much easier now
