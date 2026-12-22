# Writing Real Lang on the Cranelift branch

The examples below compile and run on Linux. The build embeds [the standard library](std/).

## Modules

Pass one entry file to the compiler. Its containing directory is the project root,
regardless of the working directory. The entry file runs its top-level statements:

```real-lang
// main.rl
import {sum, Pair} from maths::pair;
let p = new Pair { left: 20, right: 22 };
print(sum(p));
```

```real-lang
// maths/pair.rl
pub struct Pair { let left: Int; let right: Int; }
pub fn sum(value: Pair) -> Int { ret value.left + value.right; }
```

An import goes before all declarations and statements. Each `::` component
is a directory or the final file stem; `maths::pair` loads `maths/pair.rl`.
Paths are always relative to the entry root, and a symlink cannot lead outside it.
A module is loaded once, even if several files import it. Cycles are rejected.

Only top-level declarations marked `pub` can be imported. The import lists
names explicitly and binds them without a prefix; names are not re-exported.
Public functions, structs, enums, protocols and type aliases can cross file
boundaries, including generic declarations. Private source declarations can
reuse names in different modules, but each imported name must be unique in
the importing file. There are no wildcard imports or aliases for import names.
The embedded standard library remains available in each file; its intrinsics
cannot be named by any user source.

An imported file only declares functions with bodies, types and protocols.
Put executable top-level code, globals and foreign function declarations in
the entry file. Linking still starts at its generated entry point. [Package manifests](docs/PACKAGES.md) add local dependency namespaces without changing single-file builds.

## Functions, bindings and conditions

```real-lang
fn add_one(n: Int) -> Int {
    ret n + 1;
}

let answer: Int = add_one(41);
let ready: Bool = true;
if ready {
    let next = answer + 1;
}
```

Save this as `/tmp/demo.rl` and run it with the following commands.

```sh
cargo run -p cli -- /tmp/demo.rl -o /tmp/demo
/tmp/demo
```

Use `let` for a binding. The annotation after the name gives the expected type. In the example, the compiler infers the type of `next`. Function parameters have explicit types, `->` introduces the return type, and `ret` returns a value. Top-level statements run in a compiler-generated entry point.

Type names are case-sensitive. The bundled [Int](std/int.rl) defines integer arithmetic and comparisons. [Bool](std/bool.rl) defines equality and inequality. An operator token in the grammar alone does not guarantee an implementation for a given type.

### Loop exits and conditional values

`break;` exits the nearest loop. `continue;` starts its next iteration:
a `while` checks its condition again, while a three-part `for` runs its
increment first. Locals in the scopes being exited are destroyed in reverse
declaration order before either jump.

Write `if ready { 42 } else { 0 }` to select a value. Both arms must be
expressions of the same type (or convert to the expected type), and only
the selected arm runs. This does not change the statement form of `if`.
`a && b` skips `b` when `a` is false, and `a || b` skips `b` when
`a` is true. Both operands are checked as `Bool`.

## Numbers and booleans

`Int` is a signed, two's-complement 64-bit integer. Addition, subtraction,
multiplication and unary negation wrap modulo 2⁶⁴. `Int.minValue()` and
`Int.maxValue()` provide its bounds. Division truncates towards zero, and a
nonzero remainder has the sign of the dividend. Division by zero,
remainder by zero and `Int.minValue() / -1` trap; the corresponding
remainder by `-1` is zero.

Use `bitAnd`, `bitOr`, `bitXor`, and `bitNot` for bitwise operations.
`shiftLeft` discards bits shifted out; `shiftRight` fills with the sign
bit. Counts outside 0–63 trap. `checkedAbs()` returns `none` when the
positive magnitude would not fit in an `Int`. Booleans support `!`,
short-circuiting `&&` and `||`, and the eager method `xor`.

`Float` uses IEEE 754 binary64 (53 bits of precision, about 15–17 decimal
digits). Write decimal literals such as `0.125`, `1.25e2` or `5e-1`;
literals that overflow binary64 are rejected. Float arithmetic supports
`+`, `-`, `*` and `/`, with round-to-nearest, ties-to-even. Zero can be
positive or negative; the two compare equal. Division by zero produces
signed infinity for nonzero finite numerators and NaN for zero divided by
zero. `Float.nan()`, `Float.infinity()`, `isNaN()`, `isInfinite()` and
`isFinite()` expose exceptional values. NaN compares unequal to everything,
including itself; ordering comparisons involving NaN are false.

Use `abs()`, `sqrt()`, `floor()`, `ceil()`, `trunc()` and `round()`
on floats. `sqrt()` yields NaN on negative input except negative zero.
`round()` chooses the nearest integral float, ties to even. The rounding
functions preserve infinities and NaN. There are no implicit mixed
`Int`/`Float` operators: `Int.toFloat()` rounds as needed,
`Int.toFloatExact()` returns `none` if rounding would change the value,
and `Float.toInt()` truncates towards zero or returns `none` for an
out-of-range value, infinity or NaN.

## Generic structs

```real-lang
struct Box<T> {
    let value: T;
}

let number: Box<Int> = new Box::<Int> { value: 42 };
let flag: Box<Bool> = new Box::<Bool> { value: true };
let increment: Int = 1;
let sum: Int = number.value + increment;
let enabled: Bool = flag.value;
```

The declaration introduces `T`. In a type annotation write `Box<Int>`. In a constructor expression, `new Box { value: 42 }` infers `Box<Int>`. To specify the type explicitly, write `new Box::<Int>`. The extra `::` distinguishes explicit type arguments from comparisons. Read fields with `.`.

Try [the example](examples/box.rl) with `cargo run -p cli -- examples/box.rl -o /tmp/real-box`. The [integration test](cli/tests/generics.rs) appends a declaration for an external C function and calls it with the two computed values. The [C fixture](cli/tests/fixtures/check.c) checks for 43 and true. Run it with `cargo test -p cli --test generics`.

## Generic functions and protocol constraints

```real-lang
protocol Read {
    fn read(self: Self) -> Int;
}

struct Sample: Read {
    let n: Int;
    pub fn read(self: Sample) -> Int { ret self.n; }
}

fn read<T: Read>(value: T) -> Int {
    ret value.read();
}

let sample = new Sample { n: 43 };
let inferred = read(sample);
let explicit = read::<Sample>(sample);
```

Both calls use the same compiled function. The bound `T: Read` requires the type to declare conformance, as in `struct Sample: Read`. The compiler checks that the method signature matches the protocol. Structs can use the same bound, for example `struct Box<T: Read> { let item: T; }`.

The compiler checks the body even if nobody calls the function. Replacing `value.read()` with `value.n` fails because the protocol promises a method and says nothing about stored fields. See [declaration checking](docs/GENERICS_IMPLEMENTATION_PLAN.md#checking-a-generic-function-declaration).

Try [the example](examples/read.rl) with `cargo run -p cli -- --analyze-only examples/read.rl`. Remove `: Read` from the struct declaration to see the constraint error.

### Copying or transferring a generic value

```real-lang
fn duplicate<T: Copyable>(value: T) -> T {
    ret value;
}

fn transfer<T>(consuming value: T) -> T {
    ret value;
}
```

A plain parameter borrows its argument. Returning that argument as an owned value requires a copy. The compiler checks this when it reads the declaration, even if nobody calls it. Use `consuming` when the function should take and return ownership of a potentially unique value.

Combine bounds with `+`, as in `T: Named + Copyable`. Commas separate type parameters. The [working example](examples/copyable.rl) uses both a protocol method and a copy. Combined protocols must have distinct requirement names. The compiler infers `Copyable` from the stored fields, so omit it from struct conformance lists.

### Public literal initializers

The compiler reserves `Builtin` and the `Builtin_` prefix for the embedded standard library. Use public types for custom literal initializers.

```real-lang
struct Offset: ExpressibleByIntegerLiteral {
    let adjusted: Int;
    pub fn init(value: Int) -> Offset {
        ret new Offset { adjusted: value + 1 };
    }
}

let answer: Offset = 42;
```

Boolean literal initializers receive a `Bool`. For strings, use `len()` and `byte(i)` to read UTF-8 bytes.

## Updating a field

The [pair example](examples/pair.rl) declares `let mut left: A;` and updates a local copy with `copy.left = copy.left + 1;`. The original pair retains its value. Declare the binding and every struct field along the path with `let mut`. Parameters borrow for reading by default. Declare `mut self: Self` on a method that changes its receiver.

## Copying structs and tuples

```real-lang
struct Note {
    let mut title: String;
    let mut scores: Array<Int>;
}

let original = new Note { title: "Draft", scores: [41, 42] };
let mut edited = original;
edited.title = "Final";
edited.scores.append(43);

// The original still has its title and two scores.
let oldTitle = original.title;
let oldCount = original.scores.len();
```

A struct without a custom destructor is copyable when every stored field is copyable. The same rule applies to tuple elements. The [example](examples/copy.rl) copies the inline fields of `Note` and shares their buffers. Each array detaches independently when mutated. You can also copy these values from borrowed parameters, fields and array subscripts. Assignment never invokes a user-defined `clone()`.

A user type conforming to `Drop` is move-only. Wrapping it in a struct, tuple or array preserves that restriction. Generic instances follow their actual stored fields. A `Box<String>` can be copied while a `Box<Resource>` holding a unique resource moves.

## Generic instance methods

A method can use the struct’s type parameter and introduce another one of its own. `Self` refers to the enclosing specialization.

```real-lang
struct Box<T> {
    let item: T;

    pub fn replace<U>(self: Self, consuming value: U) -> Box<U> {
        ret new Box { item: value };
    }
}

let number = new Box { item: 43 };
let flag = number.replace(true);
let again = flag.replace::<Int>(43);
```

The receiver determines `T`. The argument determines `U` in the first call. The second call supplies `U` explicitly. A method can declare a bound such as `U: Read`.

## Associated types and subscripts

The standard [Collection protocol](std/protocol.rl) requires `type Element;` and a method named `[]`. This [constant collection](examples/collection.rl) returns the same value at every index.

```real-lang
struct Constant<T: Copyable>: Collection {
    let value: T;
    type Element = T;

    pub fn [](self: Constant<T>, index: Int) -> Element {
        ret self.value;
    }
}

fn first<C: Collection<Element: Copyable>>(items: C) -> C.Element {
    ret items[0];
}

let numbers = new Constant { value: 43 };
let flags = new Constant { value: true };
let number = first(numbers);
let flag = first(flags);
```

Inside the struct, `Element` and `Self.Element` name the same type. In `first`, the result depends on the caller’s collection. `Constant<Int>.Element` resolves to `Int` and `Constant<Bool>.Element` resolves to `Bool`. Each implementation defines which indices are valid.

## Associated requirements and conditional conformance

```real-lang
fn first<C: Collection<Element: Copyable>>(items: C) -> C.Element {
    ret items[0];
}
```

A collection may lend an element. Returning it by value requires proof that it can be copied. The caller must provide a nonempty collection. Combine element requirements with `+`, as in `Collection<Element: Score + Copyable>`. Forwarding a generic call must preserve those guarantees.

Place an `impl` block after the ordinary members of a generic struct to provide a protocol only for qualifying instances.

```real-lang
protocol Score { fn score(self: Self) -> Int; }
struct Box<T> {
    let value: T;
    impl Score where T: Score {
        pub fn score(self: Self) -> Int { ret self.value.score(); }
    }
}
```

The compiler checks the block under its declared condition even if unused. A block can constrain one enclosing parameter with one or more bounds. Its methods use the enclosing type parameters. They cannot introduce additional ones. Declare `Drop` unconditionally so generic code can determine ownership before specialization. See [the nested example](examples/constraints.rl).

## Comparing and describing values

The [standard protocols](std/protocol.rl) are independent. Use `T: Equatable + Comparable` when an algorithm needs both equality and ordering.

- `Equatable` requires `==` and its inverse `!=`. Equality must be reflexive, symmetric and transitive.
- `Comparable` requires a total order. `a > b` means `b < a`, and `a <= b` means `!(b < a)`. When both protocols apply, two values are equal exactly when neither is less than the other.
- `Describable` requires `describe(self: Self) -> String`. It borrows the receiver and returns an owned string.

| Type | Equality and order | Description |
| --- | --- | --- |
| `Int` | Signed numeric order | Decimal digits with a leading minus for negative values |
| `Bool` | `false` precedes `true` | `"false"` or `"true"` |
| `String` | Compare unsigned UTF-8 bytes lexicographically. A proper prefix comes first. No Unicode normalization. | The original text |

`Array<T>` conforms to `Equatable` when `T: Equatable`. Two arrays are equal when their lengths match and each pair of elements at the same index compares equal. Two empty arrays are equal. Comparison borrows the elements and stops at the first mismatch. See [generic comparisons](examples/comparison.rl) for nested arrays and associated type constraints.

## Enums, optionals and matching

An enum stores one case at a time. Each case has either no payload or one typed payload. Use a tuple or struct to carry several values together.

```real-lang
enum Lookup<T> {
    case found(T);
    case missing;
    case failed(String);
}

fn value<T: Copyable>(lookup: Lookup<T>) -> T? {
    ret match lookup {
        found(item) => Optional.some(item),
        missing => Optional.none(),
        failed(message) => Optional.none(),
    };
}

let user = Lookup.found("Zoë");
let name: String? = value(user);
print(match name {
    some(text) => "Hello, \(text)!",
    none => "Hello, stranger!",
});
```

`T?` expands to [Optional<T>](std/optional.rl). Construct a present value with `Optional.some(42)`. For an absent value, give the compiler a type through context, as in `let count: Int? = Optional.none();`, or write `Optional.none::<Int>()`. `Nil` means a function returns no value. It cannot be stored as an enum payload.

A `match` expression evaluates its subject once. Cover every case exactly once, in any order. A payload case requires a binding, visible only in its arm. All arms must produce a compatible result type. Only the selected expression runs. See the [runnable example](examples/enums.rl).

Matching a named value borrows it. Returning `item` in the example copies it, which requires `T: Copyable`. To move a unique payload out, take ownership of the enum and write `match consuming`.

```real-lang
enum Choice<T> {
    case first(T);
    case second(T);
}

fn take<T>(consuming choice: Choice<T>) -> T {
    ret match consuming choice {
        first(x) => x,
        second(y) => y,
    };
}
```

A temporary subject is consumed automatically. When an arm finishes, the compiler releases any owned payload that the arm did not move. An enum is copyable only if every possible payload is copyable, even when the current case is empty.

### Recoverable errors

[Result<T, E>](std/result.rl) is the standard enum for an operation that can fail in an expected way. `Result.ok(value)` carries a success of type `T`; `Result.err(error)` carries a failure of type `E`. Give an uninferrable type argument through the surrounding type (for example, `let r: Result<Int, String> = Result.ok(42);`) or write both arguments explicitly: `Result.ok::<Int, String>(42)`.

Handle both cases with an exhaustive `match`. To propagate a failure, return it from the `err` arm and do the next operation only in the `ok` arm:

```real-lang
fn narrow(input: Result<Int, String>) -> Result<Int, String> {
    ret match input {
        ok(value) => checkLimit(value),
        err(error) => Result.err(error),
    };
}
```

Here `checkLimit` is another fallible function with the same result type. Use explicit `try` when the current function should return the same error unchanged:

```real-lang
fn narrow(input: Result<Int, String>) -> Result<Int, String> {
    let value = try input;
    let limited = try checkLimit(value);
    ret Result.ok(limited);
}
```

`try` evaluates its operand once. On `ok`, it yields the success payload. On `err`, it returns `Result.err` from the enclosing function, running the usual scope cleanup. The operand and enclosing return must both be `Result` with the same error type; their success types can differ. `try` takes ownership as an ordinary consuming expression does. In particular, a result containing a move-only payload must be owned locally or passed in as a consuming parameter.

Use `try` as the complete initializer of a local binding or as a standalone statement when discarding a success value. For a nested expression such as a function argument, bind `let value = try step();` first, then use `value`. If the caller uses a different error type, use `match` and an ordinary conversion, such as `err(error) => Result.err(toPublicError(error))`. There is no automatic conversion between different result types or between `Result` and `Optional`, and no implicit propagation or exception handling.

Ordinary ownership rules apply. A named result is borrowed by default in a match. Take ownership and use `match consuming` to forward a move-only payload. An unused owned payload is cleaned up on either path. In the [port example](examples/result.rl), a missing or invalid port returns a failure value and the programme continues. A runtime trap, such as indexing an array out of bounds, terminates execution instead; it is not a `Result.err` and cannot be recovered with `match`.

## Arrays and strings

```real-lang
let empty: Array<Int> = [];
let xs = [41, 42];
let ys = xs.push(43);
let copy = ys.clone();
let last = copy[copy.len() - 1];

let text = "hello";
let bytes = text.len();
let first = text.byte(0);
```

Array literals use the expected element type when available. Otherwise the first element determines the type. An empty literal needs context. A negative index or an index at or beyond the length traps.

### Borrowing and mutation

```real-lang
fn extend(mut items: Array<String>, consuming word: String) {
    items.append(word);
}

let mut names = ["Ada"];
names.reserve(8);
extend(names, "Grace");
names[0] = "Lin";
let length = names[1].len();
let saved = names[1];
```

A plain parameter borrows for reading. A `mut` parameter requires exclusive access to a mutable binding or writable field for the call. A `consuming` parameter accepts ownership. These modifiers are on the declaration; there is no additional marker at the call. Different fixed fields may be borrowed independently. A whole record overlaps every field it holds, and a borrowed array element overlaps the containing array, whose contents or storage may change during mutation. A nested read such as `xs.append(xs[0])` for integers finishes before the append starts. A temporary borrowed by a call lives through that call; a borrowed result still requires a named owner.

A move-only local may be transferred on one branch without transferring it
on the other. After the branches join you must assign a new value before
using a binding that may have moved. Cleanup on exit drops the old value
only if it is still owned. A `break` contributes to the exit like another
branch; a `continue` or ordinary repeat must preserve or restore the ownership
state expected at the loop header. The compiler does not reason about
correlations between later conditions and prior moves.

### Copy-on-write storage

```real-lang
let mut a = [1, 2];
a.reserve(8);
let mut b = a;
b.append(3);
b[0] = 4;
// a contains [1, 2] and b contains [4, 2, 3].
```

Assignment and `clone()` share a buffer for strings and arrays of copyable elements. This includes arrays of strings and nested copyable arrays. The first write to a shared array copies its live elements into private storage, even when it has spare capacity. Copying an inner array or a string retains its buffer. Reads borrow without retaining unless you save the result as a separate value.

`append` doubles capacity when full, starting at one. `reserve(n)` requests unique storage for at least `n` elements, so it can detach a shared array without increasing its capacity. Neither operation shrinks storage. `capacity()` counts all slots. Reads and indexed writes check the length. Functional `push` returns an extended copy.

An array containing a unique resource moves on assignment. You can borrow an element to read its fields or call a read-only method. Moving it out by indexing, cloning the array and calling functional `push` are rejected. Indexed replacement drops the old value. The final owner releases live elements in reverse order.

`sizeOf::<T>()` returns the native inline size of a Real value, including
padding but excluding separately allocated storage. This internal layout is
not stable across targets or compiler versions. For example, Real's field
packing reduced `sizeOf::<(Bool, Int, Bool)>()` from 24 to 16 bytes on x86-64
Linux. Do not use that size or Real's internal field offsets as a C layout or
an on-disk format. Supported foreign calls use the separate
[native C ABI](docs/FOREIGN_ABI.md).

### Searching, editing and slicing arrays

```real-lang
let mut names = ["Ada", "Lin"];
names.insert(1, "Zoë");
let first = names.firstIndex("Lin"); // Optional.some(2)
let removed = names.remove(0);      // "Ada"
let tail = names.pop();             // Optional.some("Lin")
let snapshot = names.slice(0, 1);   // ["Zoë"]
```

- `contains(item)` and `firstIndex(item)` compare in order and require only
  `Element: Equatable`. An absent value returns `false` or `Optional.none()`,
  respectively. Indices are zero based.
- `insert(index, item)` accepts an index from zero to the length, inclusive,
  consumes the item, and shifts later elements right. `remove(index)` accepts
  only a live index, shifts later elements left, and returns the removed owned
  value. `pop()` returns the last owned value wrapped in `Optional.some`, or
  `Optional.none()` without mutating an empty array. Invalid indices trap.
- Mutations reuse unique storage with enough capacity. Shared buffers detach
  before mutation. Removal does not shrink capacity. Insert, remove and pop
  do not require `Copyable` or `Equatable`.
- `slice(start, end)` is half open and requires `Element: Copyable`. Valid
  endpoints satisfy `0 <= start <= end <= len()`; equal endpoints yield an
  empty array. The result owns a new outer buffer, so it can outlive the source
  and be written independently, with ordinary copy-on-write sharing of nested
  arrays and strings.

### Iteration

```real-lang
for item in [10, 20, 30] {
    print(item);
}

for index in range(0, 3) {
    print(index);
}
```

`range(start, end)` visits the integers from `start` up to but not including
`end`. If `end <= start`, iteration is empty. The for-in source is evaluated
once. The loop's immutable binding owns the value yielded for that iteration and
is not visible after the loop. Nested loops get independent iterator state.

`Array<T>` supports iteration when `T: Copyable`. Iteration takes a copy-on-write
snapshot of the array and copies each element as it is yielded. The original
array remains usable; mutating it in the body does not change what this loop
visits. Borrowed or consuming traversal of move-only array elements is not
supported by this interface.

A custom `Iterable` declares `Element` and `Iter` and makes an owned iterator
with `makeIterator()`. Its `Iterator` declares the yielded `Element` and provides
read-only `hasNext()` and mutating `next()`. The loop calls `next()` once per
successful `hasNext()`; calling it after exhaustion is outside the iterator
contract. Custom iterators can yield owned move-only values if their implementation
can produce one without moving a field out of a borrow. Generic traversal declares
the iterator constraint explicitly, as in `C: Iterable<Iter: Iterator>`.

## Strings, interpolation and output

```real-lang
let name = "Zoë";
let greeting = "Hello, " + name;
print("\(greeting)! Next year you'll be \(29 + 1).");
print("Use \\(name) for interpolation.");
```

The first line of output is `Hello, Zoë! Next year you'll be 30.` The second is `Use \(name) for interpolation.`

- Use `+` to join two strings. Neither operand changes. Equality compares the exact UTF-8 bytes.
- Write `\(expression)` to insert a value. Expressions run once from left to right and may contain calls or nested strings. JSON escapes still work, including `\n`, `\"`, `\\` and `\u00E9`. Write `\\(` for a literal backslash followed by an opening parenthesis.
- Both interpolation and `print(value)` use [stringify](std/print.rl), which calls `Describable.describe()`. The [greeting example](examples/greeting.rl) implements it for a user-defined type. `print` writes the UTF-8 text followed by one newline, even for an empty string.
- `len()` counts bytes. `byte(i)` returns a byte from 0 to 255 and traps outside the string. `scalars()` decodes the text into an `Array<Int>` of Unicode scalar values. For example, `"é"` has two bytes and one scalar (233). The visually similar `"e\u0301"` has two scalars (101 and 769). Neither operation counts grapheme clusters.

A borrowed argument such as `"a" + "b"` in `print("a" + "b")` stays alive until the call returns. The compiler then releases temporary arguments in reverse order. If the call lends part of the argument back to you, give the owner a name first, as in `let items = ["a"]; let first = items[0];`.

## Dictionaries and sets

```real-lang
let mut ages = dictionary::<String, Int>();
ages.insert("Zoë", 29);
ages.insert("Ada", 36);
let previous = ages.insert("Zoë", 30); // Optional.some(29)
let unknown = ages.get("Lin");         // Optional.none()
for entry in ages {
    print("\(entry.key): \(entry.value)");
}

let mut names = set::<String>();
names.insert("Zoë"); // true
names.insert("Zoë"); // false
names.remove("Ada"); // false
```

Keys need `Equatable`, `Hashable` and `Copyable`. `Int`, `Bool` and
`String` implement `hash() -> Int`. Equal keys must produce the same hash,
and neither hashing nor equality may change while the key is stored. Unequal
keys may collide; equality decides whether they are the same entry. String
hashing uses the same UTF-8 bytes that string equality compares. These are
non-cryptographic collection hashes.

- A dictionary's `insert(key, value)` consumes the value and returns
  the previous owned value, or `Optional.none()` for a new key.
  `remove(key)` similarly transfers ownership of the value, or returns
  none for an absent key. A replacement keeps the original key and position.
- `containsKey(key)`, `len()` and `keys()` work with move-only values.
  `get(key)` and direct `for entry in dictionary` require copyable values
  because they yield owned copies. Use the `keys()` snapshot to traverse
  keys without copying unique values.
- Set `insert(item)` and `remove(item)` return whether the membership
  changed. `contains(item)` tests membership; `len()` counts the unique
  elements.
- Enumeration follows insertion order. Removing and reinserting a key
  or element puts it at the end. Copies and iterators snapshot storage
  using copy-on-write; mutations do not change existing copies or
  snapshot iterators.
- The bucket table uses linear probing and grows as it fills. Removal
  shifts the dense entries and rebuilds the bucket table to preserve
  order and keep colliding keys reachable.

## Console input and text files

`readLine() -> Result<String?, IOError>` reads one line of UTF-8 from standard input. A newline is not part of the returned text: it removes the trailing LF and an adjacent CR, if present. A blank line is `ok(some(""))`, end-of-file before any bytes is `ok(none())`, and a final line without a newline is still returned. Malformed UTF-8 returns `err(invalidUtf8)` after consuming that line; the next call can read the following line. See [the native example](examples/io.rl).

`File.openRead(path)` opens an existing file, while `File.openWrite(path)` creates or truncates it. Open returns `Result<File, IOError>`. Paths are UTF-8 strings passed to the native filesystem; a path containing NUL is rejected rather than silently shortened. The handle is move-only and its storage cannot be accessed from user code.

These methods require a mutable binding because they change the open stream:

| Operation | Result |
| --- | --- |
| `file.readText()` | Remaining file contents as a valid UTF-8 `String`, or a read or encoding error. A file at EOF returns the empty string. |
| `file.writeText(text)` | Number of UTF-8 bytes accepted by the stream, or a write error. This is buffered; a failed operation can leave a partial write. |
| `file.close()` | `Result<FileClosed, IOError>`, reporting a flush or close error. The handle is closed even on failure and must not be reused. |

`IOError` cases are `invalidPath`, `openFailed`, `closed`, `wrongMode`, `readFailed`, `writeFailed`, `closeFailed` and `invalidUtf8`. Opening, reading or writing can fail without trapping. A still-open file is closed at scope exit, including an early return; this cleanup cannot report a flush error, so call `close()` explicitly when that can affect correctness. This is a synchronous text API; binary reads, appended writes, seeking and filesystem durability guarantees are outside it.

## Type inference

A binding such as `let flag = !false;` gets its type from the initializer. Parameters still need annotations. An omitted function result means `Nil`. For a declared result such as `-> Int`, all paths must return a compatible value. See the [inference rules](docs/TYPE_SYSTEM_GUIDE.md#inference-and-coercion-rules) for literal conversions and operators.

## Native tests

Run `real-lang test` from a package directory (or pass `--root PATH`). The runner
recursively discovers regular files named `test_*.rl` under `tests/`; other files
are helpers, not entries. Symbolic links are not followed. It runs entries in
package-relative path order. `--filter TEXT` selects paths containing a
case-sensitive substring. No matches is reported without failing the command.

If the package has a `real.json` manifest, tests use the same source roots and
local dependency graph as application builds. Pass `--manifest-path PATH` to
select a manifest explicitly instead of `--root`, and `--locked` to require an
up-to-date lock. Test runs do not write the lock file.

Each test file is a normal Real program and runs natively in a separate process,
with the package as its working directory and no standard input. Temporary
build files are removed after each test. Pass conditions to
`testAssert(condition, "explanation")`; a false condition prints the supplied
message and exits that test process immediately. An assertion failure is not a
recoverable `Result` and does not run the remaining Real cleanup for that process.

An unsuccessful build or nonzero process exit fails that case. The runner
reports the test's name and the compiler diagnostics or process output, then
continues with the remaining cases and exits nonzero if any failed.

## Reading older examples

Some historical fixtures use lowercase primitive names, pointer syntax and imports. They describe earlier versions of the language. For new programs, start with the examples above. Use `--parse-only` to check grammar and `--analyze-only` to check types and inspect desugaring. Native functions can pass and return tuples and multi-field records. Foreign calls use a separate [platform calling convention](docs/FOREIGN_ABI.md); only explicitly supported values can cross the boundary. See the [pipeline guide](docs/COMPILER_DESIGN_NOTES.md).

## Type aliases

`type Name = Type;` introduces another spelling for the same type; it does
not create a new representation or a new generic specialization. Declarations
in a scope may refer to aliases declared later in that scope. An inner alias
can shadow an outer name, but a previously declared alias still uses the names
from its declaration scope.

```real-lang
type Number = Int;
type Bag<T> = Array<T>;
type Pair<T> = (T, T);

struct Owner<T> {
    type Item = T;
    type With<U> = (Item, U);
    let value: Item;
}

let numbers: Bag<Number> = [1, 2];
let pair: Owner<Int>.With<Bool> = (1, true);
```

Alias parameters are unbounded names; any constraints on the target type
are checked when the alias is applied. Arguments are explicit when naming an
alias. An alias whose structure exposes a function type parameter (for example
`Bag<T>`) can participate in generic argument inference. The compiler does not
infer arguments by reversing associated type projections. Use the original type
name in a `new` expression.
## Higher-order Array methods

`values.map(transform)` returns a new array in input order, and its element
type can differ from the original array's.
`values.filter(predicate)` yields the retained values in that same order;
it is available for `Copyable` elements because it copies them into the result.
`values.reduce(initial, combine)` combines left to right and returns the
initial value unchanged if the input is empty. The initial value is consumed.

Callbacks borrow their inputs. `map` and `reduce` can traverse a borrowed
array of move-only elements as long as the callbacks do not move them.
None of the callbacks runs for empty input. A named function or a `fn`
expression can be used as a callback.

```real-lang
let values = [1, 2, 3];
let doubled = values.map(fn(value) { ret value * 2; });
let large = doubled.filter(fn(value) { ret value > 2; });
let total = large.reduce(0, fn(acc, value) { ret acc + value; });
print(total);
```

## Function values

A named, non-generic function with borrowed parameters can be used as a
value. The type `fn(Int) -> Int` describes its parameter and result types,
not the declaration name. A callback can be called, returned or passed to
another function. Use `Nil` for a function with no result.

```real-lang
fn double(x: Int) -> Int { ret x * 2; }
fn apply(f: fn(Int) -> Int, x: Int) -> Int { ret f(x); }
let transform: fn(Int) -> Int = double;
print("\(apply(transform, 5))");
```

Capturing local functions are currently callable by name only. This initial
callable ABI does not erase mutable or consuming argument modes into a
borrowed-parameter type.

An anonymous closure uses the same callable type. When argument and result
types are known from context, the compiler supplies omitted annotations.
If the result is not known, it is inferred from the first return and later
returns must match; a closure with no return produces `Nil`.
For a single expression, `fn(value) => expression` is shorthand for
`fn(value) { ret expression; }`. The whole expression on the right is
the result; use parentheses to call the closure itself immediately.

```real-lang
fn incrementBy(amount: Int) -> fn(Int) -> Int {
    ret fn(value) => value + amount;
}
let plusTwo = incrementBy(2);
print(plusTwo(4));
print((fn(value: Int) => value * 2)(3));
```

Closures capture local values by immutable snapshot. A capture must be
`Copyable`: an escaping closure owns its own copy, which may share a
reference-counted buffer, and never retains a borrow of a move-only resource.
Reassigning the original local does not change the capture. Named nested
functions can still borrow through direct calls. Capture records are released
with their final function value, including when a scope returns early.
