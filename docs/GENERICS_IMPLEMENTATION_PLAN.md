# Generic specialization

The current approach is monomorphization. A use of a generic struct, instance method or top-level function requests a concrete version of its declaration. The native backend receives concrete types. The working baseline is [Box with Int and Bool](../examples/box.rl).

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

The [declaration checker](../semantic/src/analyzer/generics.rs) runs the ordinary analyzer on copies of the declarations with an isolated type store and specialization caches. It checks signatures, expressions, return types and reachable fallthrough. The same ownership pass checks the isolated bodies with unconstrained parameters treated as potentially unique. Concrete specializations determine native layout and which buffers require a retain. No abstract bodies reach native code.

## Specializing a function

In [the Read example](../examples/read.rl), `read(sample)` and `read::<Sample>(sample)` both request `read<Sample>`. The [analyzer](../semantic/src/analyzer/generics.rs) uses the function declaration and the resolved type arguments as its cache key. It records the concrete signature before checking the body so recursive calls can reuse it.

Explicit type arguments take priority. An expected result can supply all type arguments, as in `let x: Offset = identity(42);`. Otherwise the analyzer matches argument types against parameters such as `T`, `Box<T>` and tuples. Typed arguments take priority over bare literals. Each value must still match the concrete signature.

A parameter can carry several bounds joined by `+`. Each ordinary protocol requires declared conformance and contributes its methods and associated types. The compiler rejects duplicate bounds and ambiguous member names. Calls use static dispatch.

[Copyable](../examples/copyable.rl) is a structural constraint. Borrowing or transferring a unique value needs no such bound. Returning a borrowed parameter by value requires proof of copyability. The compiler checks explicit arguments, inferred arguments and calls forwarded from another generic declaration. It defers checks on forward-referenced signatures until all stored fields in the declaration group are resolved.

Generic static methods and passing an unspecialized function as a value remain open. The analyzer stops after 64 rounds of queued specializations to catch expanding recursion.

Run `cargo test -p cli --test inference` for [native calls and diagnostics](../cli/tests/inference.rs).

## Methods and associated types

The declaration checker instantiates a generic struct with distinct abstract arguments, then checks its fields, methods, return paths and protocol conformance. A method declaring its own parameters becomes a function template with the receiver as its first argument. For `Box<Int>.replace<Bool>`, the specialization key includes both `Int` and `Bool`.

The analyzer registers nested type names before resolving member signatures. A conforming struct must define each required associated type once. Its method signatures must agree with that definition. During declaration checking, `C.Element` has a distinct identity for each collection parameter. Once a caller supplies a concrete collection, its alias determines the result type.

Run `cargo run -p cli -- --analyze-only examples/collection.rl` to inspect the two concrete versions of `first`. Each call to `items[0]` becomes a call to the receiver’s `[]` method. The [native test](../cli/tests/inference.rs) checks both results in one executable.

The [pair example](../examples/pair.rl) constructs a two-field value, updates a copy, and reverses the field types in a method result. The [native tests](../cli/tests/inference.rs) check both copies after the functions return.

## Associated requirements and conditional witnesses

A bound such as `C: Collection<Element: Copyable>` gives the abstract associated type its own requirements. Each call checks the concrete witness or the forwarded abstract proof. A conditional `impl Score where T: Score` is checked separately with the stronger bounds. Only matching specializations receive its methods and conformance. See [constraints](../examples/constraints.rl).

## Next experiments

| Experiment | What it would establish |
| --- | --- |
| Pass a pair through a foreign function | The target ABI agrees with C on argument and return conventions ([#3](https://github.com/ryanm455/real-lang/issues/3)) |

## Array storage

The [working library](../std/array.rl) implements `Collection`, `Drop` and `ExpressibleByArrayLiteral`. The literal protocol requires an associated `Element`. Literal construction currently targets the bundled `Array<T>` with exactly one slot per initialized element. Custom literal builders remain open.

[Semantic analysis](../semantic/src/analyzer/arrays.rs) checks the signatures of the private buffer operations. The typed call carries its element type to [native lowering](../codegen/src/func_translator/buffers.rs). Allocation and copy use the padded element size. A checked index becomes a byte offset only after the unsigned bounds comparison succeeds. The compiler traps on impossible allocation sizes and allocation failure.

The [array example](../examples/array.rl) exercises empty construction, push, cloning, return and indexing. Each push allocates an independent buffer and copies the previous elements, so repeated functional pushes take quadratic time. Use `append` for amortized constant-time growth of a unique array. A shared buffer detaches before mutation, combining growth and detachment into a single allocation. The [string implementation](../std/string.rl) uses the same allocation and destruction path for UTF-8 bytes.
