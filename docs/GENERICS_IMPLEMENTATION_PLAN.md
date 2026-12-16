# Generic specialization

The current approach is monomorphization. A use of a generic struct requests a concrete version of its declaration. The native backend receives concrete types. The working baseline is [Box with Int and Bool](../examples/box.rl).

## Trace one specialization

For `let number: Box<Int> = new Box::<Int> { value: 42 };` the declaration and constructor refer to the same specialization.

1. [The grammar](../syntax/src/grammar.lalrpop) parses parameters on the declaration, type arguments in annotations, and explicit arguments after `::` in expressions.
2. [The analyzer](../semantic/src/analyzer.rs) registers the template in the symbol table and removes it from the ordinary statement passes. Its body remains available through the composite definition.
3. `instantiate_struct` checks the parameter count, resolves the arguments and looks up their immutable type keys in the cache. On a miss it creates a concrete declaration. It substitutes `Int` for `T`, registers the resulting definition and caches it before populating its members.
4. The analyzer checks field initializers against the specialized fields and queues concrete declarations for analysis. [Desugaring](../semantic/src/desugar.rs) collects struct definitions before rewriting constructors, so the definition can appear after its first use.
5. The [native integration test](../cli/tests/generics.rs) checks both integer and boolean results in one process. The negative fixtures exercise [wrong arity](../cli/tests/fixtures/wrong_arity.rl) and [a wrong field type](../cli/tests/fixtures/wrong_field.rl).

The [type identity tests](../cli/tests/type_identity.rs) cover repeated annotations and constructors with tuple arguments such as `Box<(Int, Bool)>`.

## Inferring struct arguments

For `struct Box<T> { let item: T; }`, both `new Box { item: 42 }` and `new Box::<Int> { item: 42 }` produce a `Box<Int>` without other context. An annotation such as `Box<Offset>` supplies the argument first, so the literal can invoke `Offset.init`. Assignments, returns, call arguments and field initializers can all provide that context.

Inference looks for fields declared directly as `T`. It prefers a concrete value over a literal when several fields share a parameter, then checks every field against the specialization. Use explicit arguments when a parameter appears only inside another type or has no initializer to infer from. Generic functions remain separate work.

## Next experiments

| Experiment | What it would establish |
| --- | --- |
| Call `identity::<Int>(42)` and `identity::<Bool>(true)` | Function signatures and bodies specialize independently ([#4](https://github.com/ryanm455/real-lang/issues/4)) |
| Return a two-field generic pair from a function | Layout and lifetime rules work across a call boundary ([#3](https://github.com/ryanm455/real-lang/issues/3)) |
| Instantiate `Array<Int>` and read an element | Associated types, bounds checks and storage operations work together ([#5](https://github.com/ryanm455/real-lang/issues/5)) |

## Reproducing the array blocker

```sh
printf 'let a: Array<Int>;\n' > /tmp/real-array.rl
cargo run -p cli -- --analyze-only /tmp/real-array.rl
```

Expect diagnostics. [Array](../std/array.rl) declares `type Element = T;`, refers to an undeclared array literal protocol, and calls memory builtins that the compiler does not yet provide. Resolve the associated type in isolation first. That gives a smaller test than debugging collection protocols, allocation and generic methods in one program.
