# Real Lang - Experimental Compiled Language

**Real Lang** is an educational compiler project exploring modern language design. It is currently **not production-ready** and should only be used for experimental purposes.

This project has been in development for many years (on and off) with the language it compiles to changing from LLVM IR, C++ to now Cranelift.

[Syntax Documentation](./SYNTAX.md)

## Project Vision

A statically-typed, compiled language combining Python-like ergonomics with modern features from Swift/Rust. Current development priorities:

1. Achieve C-level functionality
2. Advance to C++-equivalent features
3. Implement Swift-inspired capabilities

## Current Status

The compiler is undergoing significant architectural changes:

- Transitioning to Cranelift-based code generation
- Redesigning core semantics and visibility systems (`pub`/`extern`)
- Major syntax refinements in progress
- Current progress in the language redesign can be seen in the compiler-tests crate with the currently passing and failing tests

### Immediate Priorities

- [✅] Fix control flow (if statements currently non-functional)
- [ ] Implement proper return semantics
- [ ] Redesign mutability system (`mut`/`let` interaction)
- [ ] Global value management optimization

### Planned Features

- **Core Systems**  
  [ ] Import resolution  
  [ ] Built-in functions  
  [ ] Optimizations pipeline  

- **Type System**  
  [ ] Advanced data structures  
  [ ] Class implementation
  [ ] Tuple types
  [ ] Enum types  
  [ ] Match expressions  
  [ ] Generics implementation  

- **Compiler Architecture**  
  [ ] Mid-level IR for semantic analysis  
  [ ] Builtin/high-level type lowering  
  [ ] Enhanced error diagnostics

## Contributing

This project is currently not accepting external contributions during core architecture redesign. The codebase may undergo radical changes.

---

> **Disclaimer**  
> Real Lang is a learning project. The syntax, semantics, and architecture are unstable and subject to dramatic changes. Not recommended for any production use.
