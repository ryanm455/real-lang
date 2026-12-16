# Generic specialization

The current approach is monomorphization. A use of a generic struct or top-level function requests a concrete version of its declaration. The native backend receives concrete types. The working baseline is [Box with Int and Bool](../examples/box.rl).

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

Inference looks for fields declared directly as `T`. It prefers a concrete value over a literal when several fields share a parameter, then checks every field against the specialization. Use explicit arguments when a parameter appears only inside another type or has no initializer to infer from.

## Checking a generic function declaration

The compiler checks every top-level generic function, including ones that have no callers. For example, this declaration fails even if the only caller passes two integers.

```real-lang
fn add<T>(x: T, y: T) -> T { ret x + y; }
```

The diagnostic says that `add.T` has no declared requirement for `+`. Give the operator a protocol requirement to make the declaration valid.

```real-lang
protocol Add {
    fn +(self: Self, other: Self) -> Self;
}

fn add<T: Add>(x: T, y: T) -> T { ret x + y; }
```

A caller must supply a type that explicitly conforms to `Add`. The bundled `Int` implements addition but currently declares only integer literal conformance. See the [native test](../cli/tests/inference.rs) for a conforming `Count`.

Each parameter gets a distinct abstract type with no fields and exactly the methods of its bound. In `fn f<T: Add, U: Add>`, a method on `T` that expects `Self` needs another `T`. A `U` cannot take its place. Calling another generic function also requires enough bounds to satisfy its signature.

The [declaration checker](../semantic/src/analyzer/generics.rs) runs the ordinary analyzer on copies of the declarations with an isolated type store and specialization caches. It checks signatures, expressions, return types and reachable fallthrough. Only concrete calls request emitted code. Ownership and native layout checks still run on concrete specializations.

## Specializing a function

In [the Read example](../examples/read.rl), `read(sample)` and `read::<Sample>(sample)` both request `read<Sample>`. The [analyzer](../semantic/src/analyzer/generics.rs) uses the function declaration and the resolved type arguments as its cache key. It records the concrete signature before checking the body so recursive calls can reuse it.

Explicit type arguments take priority. An expected result can supply all type arguments, as in `let x: Offset = identity(42);`. Otherwise the analyzer matches argument types against parameters such as `T`, `Box<T>` and tuples. Typed arguments take priority over bare literals. Each value must still match the concrete signature.

A parameter can carry one named protocol bound. The compiler resolves the protocol when registering the template, checks declared conformance at each specialization and checks method signatures on the conforming struct. This uses static dispatch. A matching method alone cannot satisfy a bound.

Generic struct bodies are still checked when specialized. Generic methods, passing an unspecialized function as a value and combining multiple bounds on one parameter remain open. The analyzer stops after 64 rounds of queued specializations to catch expanding recursion.

Run `cargo test -p cli --test inference` for [native calls and diagnostics](../cli/tests/inference.rs).

## Next experiments

| Experiment | What it would establish |
| --- | --- |
| Check methods of generic structs at declaration time | Method bodies can rely on the bounds of the enclosing struct ([#4](https://github.com/ryanm455/real-lang/issues/4)) |
| Return a two-field generic pair from a function | Layout and lifetime rules work across a call boundary ([#3](https://github.com/ryanm455/real-lang/issues/3)) |
| Instantiate `Array<Int>` and read an element | Associated types, bounds checks and storage operations work together ([#5](https://github.com/ryanm455/real-lang/issues/5)) |

## Reproducing the array blocker

```sh
printf 'let a: Array<Int>;\n' > /tmp/real-array.rl
cargo run -p cli -- --analyze-only /tmp/real-array.rl
```

Expect diagnostics. [Array](../std/array.rl) declares `type Element = T;`, refers to an undeclared array literal protocol, and calls memory builtins that the compiler does not yet provide. Resolve the associated type in isolation first. That gives a smaller test than debugging collection protocols, allocation and generic methods in one program.
