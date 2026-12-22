# Real Lang design

Real should feel familiar to someone who writes Python or TypeScript. They should be able to read a small program, predict which values change, and compile it to native code without learning how the runtime manages memory.

This document records the direction of the language. The [syntax guide](../SYNTAX.md) covers what runs today. The examples below illustrate proposals. As decisions are made, move them into the agreed section and record the reason.

## Agreed direction

- **Concise, readable code.** Infer obvious local types. Make mutation, public contracts and operations with surprising costs easy to spot. Judge syntax by how it reads in a complete program.
- **Static types and native compilation.** Catch invalid operations before execution. Diagnostics should describe the source expression and the expected type in the programmer's vocabulary.
- **A Swift-inspired standard library.** Write ordinary types such as `Int`, `Bool`, `String` and `Array<T>` in Real. Keep the compiler's `Builtin` interface small. Add an intrinsic when an operation needs compiler or target knowledge.
- **No tracing garbage collector.** Ordinary programs should manage memory automatically without a runtime that scans the object graph for unreachable allocations. Use deterministic cleanup, compile-time ownership checks and reference counting for shared buffers where needed.

## Proposed language surface

```real-lang
struct User {
    let name: String
    let age: Int
}

let users = [User("Ada", 36), User("Lin", 28)]
for user in users {
    print(user.name)
}
```

The reader can see the data shape and infer the element type from the constructors. There is no explicit entry point, allocation or cleanup. Constructor shorthand, optional semicolons, iteration and printing here are design sketches.

### Values and mutation

Prefer immutable bindings by default. Use one visible way to declare a mutable binding. The examples use `var`. The current parser accepts `let mut`. Decide the spelling separately from the rules for mutation.

Give structs, strings and arrays value semantics. Assigning a copyable value gives the destination an independent logical value. Passing an argument for reading should leave the caller's value usable. A function that mutates the caller's binding should make that visible at the call site.

### Protocols and generics

Keep ordinary protocols as named contracts with explicit conformance. The compiler infers the structural marker `Copyable` from stored fields. Combine constraints with `+`, as in `T: Named + Copyable`. A matching method name can be accidental. A type that declares conformance promises the intended behavior, and the compiler checks its signatures.

```real-lang
struct User: Describable {
    let name: String;
    pub fn describe(self: Self) -> String { ret self.name; }
}

fn display<T: Describable>(item: T) -> String {
    ret item.describe();
}
```

The standard library defines [equality, ordering and description](../SYNTAX.md#comparing-and-describing-values) as separate capabilities. An array can compare elements by borrowing them, so its equality implementation requires only `T: Equatable`.

Start with compile-time constraints and specialize generic code for concrete types. A function accepting a mixture of unrelated conforming types at runtime needs a separate representation and dispatch decision. Leave that for a concrete use case.

A collection chooses one element type through `type Element`. The [first element example](../examples/collection.rl) uses `C.Element` to express how the return type depends on the collection. Callers supply only the collection.

### Alternatives and absence

Use an enum for a closed set of alternatives and an exhaustive `match` to handle them. Adding a case should reveal each match that needs updating. The shorthand `T?` names the library enum `Optional<T>`. An empty optional is an ordinary typed value. Matching borrows a named subject by default, with `match consuming` for ownership transfer. See [enums and optionals](../SYNTAX.md#enums-optionals-and-matching).

Expected failures use the standard `Result<T, E>` enum. Propagation and error conversion are explicit through exhaustive matching; traps terminate rather than carrying recoverable information. See [recoverable errors](../SYNTAX.md#recoverable-errors).

### The boundary around unsafe operations

Keep raw pointer types, address-taking and dereferencing out of everyday syntax. Put allocation, typed loads and stores, and foreign memory access behind a restricted `Builtin` interface. A low-level library can expose explicit unsafe operations for systems code and C interop. Ordinary collection access should check bounds and preserve ownership.

The compiler must enforce this boundary. Merely putting functions in a namespace gives them a name, not an access restriction. The parser reserves the entire `Builtin` namespace and the internal `Builtin_` prefix for embedded library sources. User code works with the public value types. The analyzer also hides primitive and array storage.

## Agreed ownership direction

Use Swift-style value semantics for everyday code. Borrow Rust's distinction between reading, exclusive mutation and transferring ownership. Start by using those distinctions inside the compiler, with no lifetime annotations in ordinary programs.

| Operation | Observable rule | Possible implementation |
| --- | --- | --- |
| Read an argument | Caller can keep using it | Borrow for the call when the value cannot escape |
| Assign a copyable value | Subsequent changes are independent | Copy small values directly or share a buffer |
| Mutate an array | Only the selected array changes | Require exclusive access and detach shared storage before writing |
| Transfer a unique resource | The previous owner cannot use it again | Move ownership and suppress cleanup at the old location |
| Leave a scope or return early | Release each remaining owned resource exactly once | Insert cleanup on each exit and transfer returned values to the caller |

The compiler checks exclusivity by fixed field path for call arguments. Different fields of a record are independent, but a record overlaps all of its descendants. An element loan covers its containing array rather than an index; it cannot escape the expression. If a function needs to keep a value after returning, it must acquire ownership through a copy, retain or transfer. The exact rules for noncopyable resources such as file handles are still open.

### The array test

```real-lang
let a = [1, 2];
let mut b = a;
b.append(3);
```

After the append, `a` contains `[1, 2]` and `b` contains `[1, 2, 3]`. The [library](../std/array.rl) shares a reference-counted buffer on assignment. A write to a shared buffer detaches even when spare capacity exists. Once the buffer is unique, subsequent writes reuse storage until growth is necessary.

Copyability follows the stored values. A tuple or ordinary struct can be copied when all its elements or fields can be copied. Each inline string or array acquires a reference to its own buffer. An array can share only if its elements can be copied when the buffer detaches. Any user-defined `Drop` conformance makes its type move-only. A user-defined `clone` method never opts a type into implicit copying.

Counts are non-atomic under the current single-threaded execution model. This limited form of reference counting adds no general object ownership graph or tracing collector. Revisit synchronization and cycles before allowing shared mutable objects, threads or escaping captures.

## First milestone — a resource that survives a return

The [ownership tests](../cli/tests/ownership.rs) use a single-field resource whose destructor reports its ID to a [C fixture](../cli/tests/fixtures/ownership.c). This isolates ownership from allocation, generic specialization and multi-field layout.

| Case | Expected behavior |
| --- | --- |
| Last statement reads a local | The read completes before cleanup |
| Last statement creates a local | The initialized value is destroyed once at scope exit |
| A function returns an owned local | The caller can use it and eventually destroys it once |
| An early return exits nested scopes | Clean up all exited scopes, excluding the transferred result |
| A local is shadowed | Each binding gets its own cleanup, even when the names match |
| A transferred local is read again | Reject the program and identify where ownership moved |

### Current implementation

The [ownership pass](../semantic/src/ownership.rs) runs after desugaring. Explicit conformance to `Drop` marks a unique resource for now. A method named `drop` alone does not opt in. Plain parameters borrow resources. A `mut` parameter borrows exclusively and a `consuming` parameter takes ownership. Initializing another binding or returning a unique resource transfers ownership. A shared value normally acquires another reference. Returning a named shared local is an exception: the return transfers the reference already held by that local. A borrowed or captured value cannot transfer the caller’s reference.

Normal scope exit releases remaining owners in reverse declaration order. A return evaluates its result before cleanup. Reassignment evaluates the replacement before releasing the previous value. A moved mutable binding can be initialized again. The compiler reports both the move and the later use when a moved value is read.

A move on only some paths is allowed, but the joined binding cannot be read, borrowed or transferred until it is reinitialized. A generated live flag guards cleanup if ownership differs across incoming paths, including loop breaks, short-circuit operators and match arms. Loop back edges (normal fallthrough and `continue`) must restore the ownership state expected at the loop header. The compiler does not correlate later predicates with earlier moves. Implicit resource captures and partial moves out of aggregates remain rejected. A call can borrow a temporary through its return, after which the caller releases it. A call that returns a borrow still requires a named owner.

Run `cargo test -p cli --test ownership` from the repository root. On Linux this includes native execution tests for the cases above.

## Decisions to make before expanding the standard library

1. Decide whether conditional implementations need conditions on multiple parameters or deeper associated paths.
2. Keep `mut` on parameter declarations, rather than adding a second call-site marker for now. Callers pass a writable place and the compiler checks overlapping access.
3. Extend [aggregate layout and calling conventions](https://github.com/ryanm455/real-lang/issues/3) to foreign functions. Internal calls already use caller-owned storage for aggregate returns.
4. The [allocation tests](../cli/tests/driver.rs) still see one allocation and one final free for an array returned from a local and copied from a borrow. The matching lowered-IR fixture records the distinction: the local return no longer emits one retain and one release, while returning the borrowed parameter still retains. Non-terminal shared uses remain copies.
5. Decide which [generic constraints](https://github.com/ryanm455/real-lang/issues/4) the library actually needs. Keep decisions about classes, dynamic dispatch, public lifetime syntax and general reference counting open until there is a motivating example.

For every proposed feature, write a small program that benefits from it, a misuse the compiler should reject, and an explanation of what happens at runtime. If a library can provide the same behavior with clear diagnostics, prefer the library.
