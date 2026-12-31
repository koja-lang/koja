# Koja Language Reference

> This reference follows the `main` branch. It can describe changes that are not in a published version of Koja. For the newest published version, read the [language reference](https://kojalang.org/language/) on kojalang.org.

Koja is a statically typed, compiled language targeting native binaries via LLVM, with no garbage collector. It combines a Rust-inspired type system, Swift-style value semantics, an Erlang-style concurrency model, and Ruby-inspired syntax. The compiler itself is implemented as a Rust workspace.

---

## Table of Contents

- [Lexical Structure](#lexical-structure): Comments, Identifiers, Keywords, Operators, Numeric Literals, Line Continuation
- [Variables and Constants](#variables-and-constants): Assignment, Type Annotations, Compound Assignment, Constants
- [Value Semantics](#value-semantics): Rules, Copy Cost
- [Functions](#functions): Named Functions, Closures, Function Types, Function Values
- [Control Flow](#control-flow): `if`/`else`, `while`, `loop`/`break`, `for`...`in`, Ternary, `cond`, Definite Assignment
- [Types](#types): Primitives, Builtin Declarations, Numeric Widening, Arithmetic Faults, Unit, Strings, Structs, Enums, Nested Types, Union Types, Tuples, Generics
- [Pattern Matching](#pattern-matching): `match`, OR Patterns
- [Error Handling](#error-handling): `! E` Signatures, `try`, `fail`, `rescue`, Error Unions, Errors in a Closure
- [Protocols](#protocols): Behavioral Contracts, Impl Blocks, Static Dispatch
- [Packages](#packages): Transparent Files, Visibility, Aliases, Dependencies
- [Concurrency](#concurrency): `Task`, Processes, Lifecycle, `Ref`, `ReplyTo`, `spawn`/`receive`, Process Context, Tracing, Logging, Runtime Observability
- [Testing](#testing): `test` Blocks, `assert`, `Test.Failure`, Setup and Skips, Panics, Running Tests
- [Annotations](#annotations): `@deprecated`, `@doc`
- [C FFI](#c-ffi): `@extern "C"`, `CPtr<T>`, `CString`
- [Standard Library](#standard-library): Core Types, Collections, String Functions, Binary/Bits, File I/O, Parsing, URI, Base, Path, Protocols
- [Tooling](#tooling): CLI Commands, Custom Tasks, LSP, Formatter

---

## Lexical Structure

### Comments

Line comments start with `#` and extend to the end of the line. There are no block comments.

```koja
# This is a comment
x = 42 # inline comment
```

### Identifiers

- **Values** use `snake_case`: variables, functions, parameters, fields.
- **Types** use `PascalCase`: structs, enums, protocols, type parameters, primitives.
- Identifiers may contain `?` (conventionally for boolean-returning functions like `empty?()`, `some?()`).

### Keywords

```
after, alias, assert, break, builtin, cond, const, def, else, end,
enum, extend, fail, false, fn, for, if, impl, in, loop, match, not,
priv, protocol, receive, rescue, return, self, spawn, struct, test,
true, try, type, unless, when, while
```

`unless` was removed in 0.19 but stays reserved, so the compiler can point an old `unless cond` at its replacement `if not cond`.

`and` and `or` are operator-identifiers, not reserved keywords. They act as infix boolean operators in expressions (`a and b`, `x or y`) but can also be used as function or field names (for example, `option.or(default)`).

### Operators

Precedence from lowest to highest:

| Precedence | Operators                   |
| ---------- | --------------------------- |
| 1          | `rescue`                    |
| 2          | `or`                        |
| 3          | `and`                       |
| 4          | `not` (prefix)              |
| 5          | `==` `!=` `<` `>` `<=` `>=` |
| 6          | `+` `-` `<>`                |
| 7          | `*` `/` `%`                 |
| 8          | `-` (unary negation)        |
| 9          | `.field` `.fn()` `()`       |

`and` and `or` evaluate left to right and short-circuit. `a and b`
evaluates `b` only when `a` is `true`. `a or b` evaluates `b` only when
`a` is `false`. Both operands are still typechecked as `Bool`.

`<>` concatenates `String`, `Binary`, and `Bits` values. Both operands must be the same type, with no cross-type mixing.

Assignment operators: `=`, `+=`, `-=`, `*=`, `/=`.

### Numeric Literals

```koja
42 # decimal integer
3.14 # floating point
0xFF # hexadecimal
0b1010 # binary
1_000_000 # underscore separators (ignored)
0xFF_FF # underscores in hex
```

Numeric literals coerce to any same-category type annotation. Integer literals coerce to any integer type (`x: UInt8 = 4`). Float literals coerce to any float type (`f: Float32 = 3.14`). Cross-category coercion (int to float or vice versa) is an error. Non-literal sized values widen implicitly into `Int` / `Float`. See [Numeric Widening](#numeric-widening).

A literal must fit its type. An integer literal outside the target's range is a compile-time error, and so is a float literal whose magnitude is too large for a 64-bit float (one that would round to infinity). `Float` values are always finite (see [Arithmetic Faults](#arithmetic-faults)).

### Line Continuation

Newlines terminate statements. Line continuation is implicit after binary operators, `.`, and `,`. A line starting with `and`, `or`, `rescue`, or the ternary `?` also continues the previous expression, so wrapped conditions lead each continuation line with the operator.

```koja
if request.valid? and request.authorized? and request.body.present?
  and request.rate_limit_ok?

  handle(request)
end
```

---

## Variables and Constants

Assignment creates a variable or rebinds an existing variable. There are no `let`, `var`, or `mut` keywords. See [Value Semantics](#value-semantics) for copy behavior.

```koja
x = 42
name = "koja"
```

A variable must be assigned before it is read. See [Definite Assignment](#definite-assignment) for control-flow rules.

Assigning to `_` evaluates the right-hand side and discards the value. `_` binds nothing, so one body can discard values of different types and `_` can never be read.

```koja
_ = conn.close()
_ = try setup(conn)
```

### Type Annotations

Optional type annotations follow the variable name with a colon:

```koja
x: Int32 = 42
z: Option<Int32> = Option.None
list: List<Int32> = List.new()
```

Annotations are required when no surrounding context determines the type,
such as a bare `Option.None` assignment.

### Compound Assignment

```koja
x += 1
x -= 2
x *= 3
x /= 4
```

### Constants

Package-level constants are declared with `const`. A constant value takes the same grammar as a field default (see [Default Field Values](#default-field-values)) except named function references: literals, negated numerics, enum variants, binary literals, other constants, and struct, list, map, or set literals of those:

```koja
const MAX = 100
const PI = 3.14
const NAME = "koja"
const DEBUG = false
const SYNC = <<0x53::8, 4::32>>
const HEADING = Direction.North
const ORIGIN = Point{x: 0, y: 0}
const PRIMES = [2, 3, 5, 7]
const PORTS = ["http": 80, "https": 443]
const DEFAULT = Config{name: "web", ports: [80, 443]}
```

An optional type annotation is supported for generic inference and for set literals, which share the list literal syntax:

```koja
const EMPTY: Option<Int> = Option.None
const TAGS: Set<String> = ["web", "api"]
```

A constant may read another constant declared anywhere in the program, in any source order. A constant that depends on itself, directly or through other constants, is a compile error.

How a constant reaches its use sites depends on its value. Scalars (int, float, bool) are inlined at every read. Strings, binaries, enum variants, and struct literals of those are pooled once per program. Collections, values that widen into a union type, and any value that contains one of those, are built once at program start. Each read borrows the shared value, and a binding clones it like any other list, so appending to a binding never changes the constant.

Within a package, constants are read by bare name (`MAX`). Constants from the auto-imported `Global` package also resolve bare (`STDOUT`). Public constants in other packages are read through the package namespace (`Mathlib.PI`).

A struct, enum, or builtin can own constants. Declare the constant inside the owner's body, or at the top level with a qualified name. The two forms are equivalent:

```koja
struct Duration
  unit: Duration.Unit
  value: Int

  enum Unit
    Nanoseconds
    Seconds
  end

  const ZERO = Duration{unit: Duration.Unit.Nanoseconds, value: 0}
end

const Duration.MAX_SECONDS = 9223372036854775807
```

A nested constant is always read by its qualified name, `Duration.ZERO`, even inside the owner's own body. It can be a field default:

```koja
struct Summary
  elapsed: Duration = Duration.ZERO
end
```

A nested constant shares the owner's member namespace, so it cannot take the name of a method or an enum variant. The stdlib uses this form for `Int.MAX`, `Int.MIN`, `Duration.ZERO`, `Timestamp.UNIX_EPOCH`, and `IPAddress.LOOPBACK`.

---

## Value Semantics

Koja uses value semantics. Every binding, parameter, return, and field is an independent value, with memory managed automatically by the runtime. There are no moves, borrows, or lifetimes. Using a value never invalidates it.

### Rules

1. Assignment copies.
2. Function parameters are passed by value.
3. There is no aliasing. Mutating one binding never affects another.
4. A value is usable for as long as it is in scope.

> Memory note: heap-backed values (strings, collections, composites) are reclaimed by reference counting. Blocks are shared while live and freed deterministically at scope exit when the last owner drops. This is scope-bound, not a garbage collector. There are no pauses and no background collector. See the README for production-readiness status.

### Copy Cost

All types copy on assignment, and the result is always an independent value. What a copy costs depends on the representation:

- Numeric primitives, `Bool`, `()`, and function pointers copy bit-for-bit.
- `String`, `Binary`, and `Bits` share one reference-counted buffer, so a copy costs nothing regardless of size. Both backends grow the buffer in place when the old value provably dies at a `<>` and no other binding shares it. Thus, `s = s <> piece` rebind loops and interpolation accumulators build a string in linear time.
- Structs and enums copy their top-level fields, and each heap-backed field follows these same rules. Recursive constituents live in reference-counted boxes that copies share, so copying a persistent tree touches only the root and an update touches only the changed path, never the whole structure.
- `List`, `Map`, and `Set` copy their backing buffer, so a collection copy is O(n) today. The LLVM backend skips the copy when the old value provably dies at the mutation site. Thus, compiled `xs = xs.append(x)` rebind loops build a collection in linear time. The interpreter does the same for these rebind loops, and copies in shapes where it cannot prove the old value dead.

None of this is observable in behavior. Mutation always builds the mutated binding's own value, no binding ever observes another's changes, and a copy is always an independent value:

```koja
a = 42
b = a # b is an independent copy
```

---

## Functions

A function has two forms. A named function is a declaration that starts with `def`. A closure is an anonymous function that is written in place. Both forms have a [function type](#function-types), and either one can be passed as a [function value](#function-values).

### Named Functions

Functions are declared with `def`. The last expression is the implicit return value.

```koja
def add(a: Int32, b: Int32) -> Int32
  a + b
end
```

Functions without a return type return `()`. Parameters require explicit types. Return type annotation is required if the function returns a value.

A fallible function declares an error type after `!`, as in `-> Int ! ParseError`. This is notation for returning `Result<Int, ParseError>`. See [Error Handling](#error-handling).

A compiled program's entry point is a type implementing the `Process` protocol, named by `entry` in `koja.toml`. There is no `main` function. Scripts (`.kojs`) execute top-level statements directly. Functions may be declared at the top level or inside struct, enum, and `impl` bodies. See [Structs](#structs), [Protocols](#protocols), and [Static Functions](#static-functions).

#### Parameters

Parameters are passed by value. The callee receives its own independent copy of each argument.

```koja
def describe(c: Config) -> String
  c.name # operates on the callee's own copy
end
```

There is no parameter-passing modifier. Every parameter is a value.

#### Default Parameters

A parameter can declare a default value with `=`. Required parameters must come before defaulted ones.

```koja
def greet(name: String, punctuation: String = "!") -> String
  name <> punctuation
end

greet("Koja").print()
greet("Koja", "?").print()
```

A function with defaults is callable at every arity from its required parameter count through its total parameter count. The compiler builds adapter functions for omitted trailing arguments.

Default expressions are independent callee-scope expressions. They cannot refer to `self` or any parameter in the same declaration. Each omitted default evaluates at every call.

Protocol declarations own defaults. Implementations inherit the callable arities and cannot repeat or redefine them.

Two declarations with the same qualified name collide when they share an arity, even if the parameter types differ. Separate declarations may share a name only when their arities differ, and their default arity ranges must not overlap.

```koja
def pick(x: Int) -> Int
  x
end

def pick(x: Int, y: Int) -> Int
  x + y
end
```

#### `return`

Explicit `return` is available for early exits.

```koja
def find(items: List<Int32>, target: Int32) -> Bool
  for item in items
    if item == target
      return true
    end
  end

  false
end
```

`return` is a statement. It cannot appear inside another expression. It can be the last statement of a named function or a closure.

Every explicit `return` is typechecked against the declared return type with the same rules as the trailing expression, including numeric literal coercion (`return 5` in a `-> Int8` function produces an `Int8`). A bare `return` in a function that declares a return type is an error, and `return <value>` in a function that returns `Unit` is an error. A `return` whose value diverges (such as `return Kernel.panic("boom")`) is accepted in any function. A closure declares no return type, so it checks each `return` against the type of its body (see [Block Closures](#block-closures)).

Scripts (`.kojs`) have no return channel. A bare `return` at the top level ends the script early as a normal exit (exit code 0), while `return <value>` is a compile error. Use `Kernel.exit(code)` to set an exit code, or print the value.

```koja
if args.empty?()
  IO.puts("nothing to do")
  return
end
```

### Closures

A closure is an anonymous function. It has a block form and a short form. To call a closure, use `.apply(...)` (see [Calling a Function Value](#calling-a-function-value)).

A closure that uses `try` or `fail` has an error channel, and it returns a `Result`. See [Errors in a Closure](#errors-in-a-closure).

#### Block Closures

A block closure is `fn params -> body end`. The arrow ends the head, and the body holds one or more statements.

```koja
double: (Int32 -> Int32) = fn x -> x * 2 end

add = fn (a: Int32, b: Int32) -> a + b end

scale =
  fn (n: Int32) ->
    doubled = n * 2
    # the last expression is the return value
    doubled + 1
  end
```

One parameter with no type takes no parentheses, as in `fn x ->` and `fn _ ->`. A parameter with a type, or more than one parameter, takes parentheses. A closure with no parameters is `fn -> 42 end`.

A parameter with no type takes its type from the place the closure goes, such as a call argument or a binding with a function type.

A closure takes the type of its last expression, and each `return` in its body must give that type. A body that ends with a `return` takes the type of its first `return`. A body with no last expression, such as one that ends with an assignment, returns unit.

When the place the closure goes gives a return type, the last expression and each `return` widen into that type, as they do in a named function.

```koja
adopt: (Cat -> Pet) = fn cat -> cat end
```

When that return type is unit, the closure discards the value of its last expression, as a named function with no return type does.

A body that ends with a call that never returns, such as `Kernel.panic`, also takes that return type.

```koja
positive: (Int -> Int) = fn n ->
  if n > 0
    return n
  end
  Kernel.panic("not positive")
end
```

A closure states no return type. To state the type, annotate the binding, as in `double` above, or pass a named function with `&name/arity`.

A named function starts with `def`, so `fn` always makes a closure. A function body can start with one.

```koja
def adder(n: Int) -> (Int -> Int)
  fn x -> x + n end
end
```

#### Short Closures

A short closure is `param -> expr`. It is valid only as a call argument, and the call gives the parameter types.

```koja
option.map(x -> x + 1)
list.filter(n -> n > 3)
names.map(name -> name.upcase())
```

A closure with more than one parameter puts the parameters in parentheses.

```koja
list.reduce(0, (acc, x) -> acc + x)
```

A parameter in parentheses can carry a type. Add one when the call does not give the type. The parameters of one list are all typed or all untyped, and `_` can carry a type too.

```koja
list.map((x: Int) -> x + 5)
list.reduce(0, (acc: Int, x: Int) -> acc + x)
list.reduce(0, (acc: Int, _: Int) -> acc + 1)
```

A closure with no parameters writes `()` on the left of the arrow.

```koja
Task.async(() -> compute())
assert Test.crashes(() -> list.get(5).unwrap())
```

Any call argument accepts the short form, including an argument to a generic function.

Use the block form outside a call argument, or when the closure needs more than one statement. A short closure in any other place is a compile error.

```koja
double: (Int -> Int) = fn x -> x * 2 end

hooks = Hooks{each: fn x -> x + 1 end}
```

#### Capture Semantics

Closures capture variables from their enclosing scope by value. Each captured variable is copied into the closure's environment when the closure is created, so later rebinding does not affect the closure's copy.

```koja
multiplier = 3

triple =
  fn (x: Int) ->
    x * multiplier # captures a copy of multiplier
  end

multiplier = 10 # does not affect triple
triple.apply(5).print() # 15
```

A captured variable is also a copy inside the closure body. An assignment in the body changes that copy. The outer variable keeps its value, and each call starts from the captured value.

```koja
total = 10

add =
  fn (n: Int) ->
    total = total + n # changes the copy inside the closure
    total
  end

add.apply(2).print() # 12
add.apply(2).print() # 12
total.print()        # 10
```

To change the outer variable, assign the result of the call, as in `total = add.apply(2)`.

Captured closures use heap-allocated environment structs.

### Function Types

A function type has the parameter types, an arrow, and the return type, all inside one pair of parentheses.

```koja
def transform(x: Int32, f: (Int32 -> Int32)) -> Int32
  f.apply(x)
end

transform(5, (n: Int32) -> n * 2).print()
```

The parameter types go before the arrow with commas between them.

- `(Int -> Bool)` takes one parameter.
- `(Int, String -> Bool)` takes two parameters.
- `(-> Int)` takes no parameters.
- `((Int, Bool) -> Int)` takes one parameter that is a tuple.
- `(String -> ())` returns unit.

A `!` after the return type gives the function type an error type, as in a function signature. `(String -> Int ! ParseError)` is the same type as `(String -> Result<Int, ParseError>)`, and the error type can be a union. With no return type before the `!`, the success type is unit, as in `(String -> ! WriteError)`.

```koja
def parse_or_zero(text: String, parse: (String -> Int ! ParseError)) -> Int
  match parse.apply(text)
    Result.Ok(n) -> n
    Result.Err(_) -> 0
  end
end
```

### Function Values

A function value is a function in a variable, a field, or an argument. A closure is a function value from the start, and `&name/arity` makes one from a named function.

#### Named Functions as Values

A named function reference uses `&name/arity`. The arity includes `self`.

```koja
def double(x: Int) -> Int
  x * 2
end

f = &double/1 # same package
g = &Mathlib.square/1 # another package
h = &Counter.increment/2 # unbound instance function: (Counter, Int -> Counter)
t = &Point.translate/3 # static method: (Point, Int, Int -> Point)
transform(5, f).print()
```

Every named function value uses mandatory `&name/arity`, including a single-arity function. A bare function name is not a function value.

The arity selects one exact overload, including an adapter for default parameters. Generic functions cannot be referenced directly because there is no call site to infer their type arguments. Wrap a generic or adapted call in a closure.

#### Calling a Function Value

`.apply(...)` calls a function value. The value can be in a variable or a field, or it can come from a call.

```koja
struct Button
  on_click: (Int -> String)
end

def add(a: Int) -> (Int -> Int)
  fn b -> a + b end
end

inc = fn (x: Int) -> x + 1 end
answer = fn -> 42 end
button = Button{on_click: fn count -> "clicked #{count}" end}

inc.apply(1).print()             # 2
answer.apply().print()           # 42
button.on_click.apply(5).print() # "clicked 5"
add(1).apply(2).print()          # 3
```

`name(...)` always calls a named function, and `value.name(...)` always calls a method. So `inc(1)`, `button.on_click(5)`, and `add(1)(2)` are compile errors.

A variable can share its name with a named function. To call the function where the variable is in scope, write its full name, as in `App.double(4)` for the package `App`.

---

## Control Flow

### `if` / `else`

```koja
if x > 3
  "greater".print()
else
  "not greater".print()
end
```

`if`/`else` can be used as value-producing expressions when both branches produce values.

There is no `else if`. For multi-way branching, use [`cond`](#cond).

Guard clauses negate the condition with `not`. `not` binds tighter than `and` and `or`, so a compound condition needs parentheses: `if not (a and b)`.

```koja
if not ready?
  "not ready".print()
end
```

### `while`

```koja
i = 0

while i < 10
  i.print()
  i += 1
end
```

### `loop` / `break`

```koja
i = 0

loop
  if i >= 5
    break
  end

  i += 1
end
```

`break` is a statement. It cannot appear inside another expression. An arm of an `if`, `cond`, `match`, or `receive` can end in `break`. That arm gives no value, so the other arms set the type.

### `for` ... `in`

Iterates over any type that implements `Enumeration<T, Cursor>`:

```koja
list: List<Int32> = List.new()
list = list.append(1)
list = list.append(2)
list = list.append(3)

for item in list
  item.print()
end
```

The loop variable binds directly to each element. The source stays unchanged while a separate cursor advances.

`for` requires a declared `Enumeration` conformance. Functions named `cursor` and `next` do not provide structural conformance.

### Ternary

```koja
y = x > 2 ? "big" : "small"
```

Nested ternaries are disallowed.

### `cond`

Multi-branch conditional. Koja has no `else if`, so `cond` is the idiomatic way to chain conditions. Requires an `else` arm:

```koja
def classify(n: Int32) -> String
  cond
    n > 100 -> "big"
    n > 10 -> "medium"
    else -> "small"
  end
end
```

`cond` is value-producing when all arms (including `else`) produce values.

Arms can use any boolean expression, including function calls:

```koja
cond
  c.digit?() -> handle_digit(c)
  c.whitespace?() -> skip_whitespace()
  c == "+" -> handle_plus()
  else -> handle_unknown(c)
end
```

### Definite Assignment

A variable must be assigned before it is read on every path. Assignment in a loop does not guarantee a value because the loop might not run:

```koja
def last_doubled(limit: Int) -> Int
  i = 0

  while i < limit
    doubled = i * 2
    i += 1
  end

  doubled # error when `limit` is zero or negative
end
```

Assignment in every branch does guarantee a value:

```koja
def choose(flag: Bool) -> Int
  if flag
    choice = 1
  else
    choice = 2
  end

  choice
end
```

A branch that always exits early (`return`, `break`, `Kernel.panic`) does not count against the other branches. Only reads are checked, so assigning to the variable again after the branch or loop is always valid. When a value depends on a branch, assign a default first or use the expression form.

---

## Types

### Primitive Types

| Type      | Description                                        |
| --------- | -------------------------------------------------- |
| `Int`     | 64-bit signed integer (alias for `Int64`)          |
| `Int8`    | 8-bit signed integer                               |
| `Int16`   | 16-bit signed integer                              |
| `Int32`   | 32-bit signed integer                              |
| `Int64`   | 64-bit signed integer (same as `Int`)              |
| `UInt8`   | 8-bit unsigned integer                             |
| `UInt16`  | 16-bit unsigned integer                            |
| `UInt32`  | 32-bit unsigned integer                            |
| `UInt64`  | 64-bit unsigned integer                            |
| `Float`   | 64-bit IEEE 754, finite-only (alias for `Float64`) |
| `Float32` | 32-bit IEEE 754, finite-only                       |
| `Bool`    | `true` or `false`                                  |
| `String`  | UTF-8 string                                       |
| `Binary`  | Arbitrary byte sequence                            |
| `Bits`    | Arbitrary bit sequence                             |
| `()`      | Unit type (empty value)                            |

Every `String` is valid UTF-8 and carries an authoritative byte length.
U+0000 is a valid character. Trailing NUL storage is never used to
determine a string's contents.

Every `Float` and `Float32` is finite. NaN and the infinities are not
representable in Koja. Every operation that would produce one traps
instead (see [Arithmetic Faults](#arithmetic-faults)), the same way
every `String` is valid UTF-8 by construction. Float equality is
therefore a true equivalence relation, and comparisons are total.

All types follow the same [value semantics](#value-semantics). Their representations affect copy cost, not behavior.

### Builtin Declarations

The compiler owns the representation of the primitive types and the
core collections (`List<T>`, `Map<K, V>`, `Set<T>`, `CPtr<T>`). The
stdlib declares each one with the `builtin` keyword, which anchors its
`@doc` comment and its functions:

```koja
@doc """
A UTF-8 string.
"""
builtin String
  @intrinsic
  def length(self) -> Int
end
```

A `builtin` body admits only functions, never fields or nested type
bodies. Builtin types are always public, and they cannot be
constructed with struct-literal syntax. Declaring a builtin name the
compiler does not provide is a compile error, so user code cannot
mint new builtins. `impl` and `extend` blocks target builtins the
same way they target structs and enums.

### Numeric Widening

Sized numeric values widen implicitly into their hub type, and only into their hub type. `Int8`, `Int16`, `Int32`, `UInt8`, `UInt16`, and `UInt32` widen to `Int` (signed sources sign-extend, unsigned sources zero-extend). `Float32` widens to `Float`. The conversion is always lossless.

```koja
def count(n: Int) -> Int
  n
end

small: Int32 = -7
count(small) # Int32 widens to Int, value stays -7
```

Widening applies wherever a value flows into a typed slot: call arguments, struct fields, enum payloads, return values, annotated bindings, and constant initializers. It does **not** apply to:

- **Binary operators**: operands must be the same width. `Int32 + Int` is an error. Widen explicitly first.
- **Sideways conversions**: `Int8` does not widen to `Int16`, `UInt8` does not widen to `UInt16`. Each source type has exactly one implicit target.
- **`UInt64`**: it does not fit in `Int`. Use the checked `to_int` function.
- **Generic inference**: `T` binds to the actual type. `identity(small)` infers `T = Int32`, not `Int`.
- **Narrowing or cross-category conversion**: `Int` never implicitly becomes `Int32`, and ints never become floats.

The inverse direction is explicit and checked. `Int` provides `to_int8`, `to_int16`, `to_int32`, `to_uint8`, `to_uint16`, `to_uint32`, and `to_uint64`, each declared `-> TargetType ! NumericConversionError` and failing with `NumericConversionError.OutOfRange` when the value does not fit. `UInt64.to_int` is the checked bridge back to the hub, and `Float.to_float32` rounds to the nearest representable value, with `OutOfRange` for magnitudes too large for a 32-bit float:

```koja
match 300.to_int8()
  Result.Ok(v) -> v.print()
  Result.Err(e) -> "does not fit".print() # 300 > Int8.max
end
```

Sized-to-sized conversions route through `Int`: widen up implicitly, then narrow down explicitly.

### Arithmetic Faults

Arithmetic never wraps, saturates, or produces a non-finite float. An operation without a representable result panics with an `ArithmeticError` (Erlang's `badarith`, not C's undefined behavior). The panic is identical on both backends and in `--release` builds, and it follows the standard crash path. The faulting process crashes (`ExitReason.Crashed`), and a fault in the root process exits the program non-zero.

| Operation                  | Fault                                        |
| -------------------------- | -------------------------------------------- |
| Int `+` `-` `*`, unary `-` | result does not fit the operand type's width |
| Int `/` `%`                | zero divisor, or `MIN / -1`                  |
| `bsl` / `bsr`              | shift count outside `0 <= n < bit width`     |
| Float `+` `-` `*` `/` `%`  | IEEE result is non-finite (NaN or infinity)  |

Integer faults are checked at the operand's declared width and signedness. `UInt8` arithmetic traps past 255, not past `Int.max`. Comparisons never fault.

The float row is what makes the finite-only invariant airtight. `1.0 / 0.0` and `0.0 / 0.0` trap instead of minting `inf` / `NaN`. The remaining boundaries are closed to match. Float literals that would round to infinity are compile-time errors, `Float.parse` classifies them as `OutOfRange`, `Float.to_float32` is checked, and a non-finite float returned by an `@extern "C"` call traps at the call site.

```koja
a = 9223372036854775807
a + 1 # panics: integer overflow in +

b = 0.0
1.0 / b # panics: non-finite float result in /
```

### Unit Expression

`()` is the unit value. Use `else -> ()` in `cond` for side-effect-only fallthrough.

### Strings

#### Single-Line Strings

```koja
"hello world"
"tab:\there"
"quote: \"yes\""
"backslash: \\"
```

Escape sequences: `\"`, `\\`, `\n`, `\r`, `\t`, `\#`.

#### String Interpolation

```koja
name = "koja"
"hello #{name}".print()
"1 + 2 = #{1 + 2}".print()
```

Interpolation expressions are enclosed in `#{}` and can contain any expression.

#### Multiline Strings

Triple-quoted strings with automatic dedent based on closing delimiter position:

```koja
msg =
  """
  first line
  second line
  """
```

Content must start on the line after the opening `"""`. The closing `"""` must
be the first non-whitespace token on its line, but other syntax can follow it.
The closing delimiter's column sets the dedent width. In a direct assignment,
the opener can follow `=` or start on the next line. The formatter preserves
that choice:

```koja
x =
  """
  example text
  """

y = """
example text
"""
```

Multiline strings support the same escape sequences and interpolation as single-line strings.

### Structs

#### Declaration

```koja
struct Point
  x: Int32
  y: Int32
end
```

The header can also declare protocol conformances (`struct Point: Display, Hash`). See [Protocols](#protocols).

#### Construction

```koja
p = Point{x: 1, y: 2}
```

Short structs format inline. Long structs break across lines with trailing commas:

```koja
config = Config{
  name: "production",
  region: "us-east-1",
  port: 8080,
  debug: false,
  verbose: true,
}
```

#### Default Field Values

A field can declare a default value. A construction that omits the field uses the default:

```koja
struct Config
  host: String = "localhost"
  port: Int = 5432
  name: String
end

c = Config{name: "app"} # host and port fill from the defaults
Config{} # error: `name` has no default
```

Default values are limited to side-effect-free expressions: literals (no interpolation), negated numerics, enum variants, binary literals, constants (`LIMIT`, `Duration.ZERO`), named function references (`&name/arity`), and struct, list, map, or set literals of those. The compiler checks each default against the field type at the declaration. A default resolves in its declaring file, so it can name a type through a dotted path (`IO.Reader.Options{}`) or through one of that file's aliases. A public struct's default can name only public items (see [Visibility](#visibility)).

A field with a function type can default to a named function reference but not a closure literal, which has a body and possible captures.

```koja
def plain_error(code: Int, message: String) -> String
  "#{code}: #{message}"
end

struct Config
  error_response: (Int, String -> String) = &plain_error/2
  handler: (Request -> Response)
end

Config{handler: &route/1} # error_response fills with &plain_error/2
```

The default expression evaluates at each construction that omits the field. This makes generic defaults work: a `List<T>` field can default to `[]` and an `Option<T>` field to `Option.None`:

```koja
struct Stack<T>
  items: List<T> = []
  top: Option<T> = Option.None
end

s: Stack<Int> = Stack{}
```

Struct variants of enums take defaults the same way:

```koja
enum Shape
  Rect{width: Int, height: Int = 2}
end

Shape.Rect{width: 4} # height fills with 2
```

#### Field Access

Field access reads an independent field value:

```koja
p.x.print()
p.y.print()
```

This rule also applies to chained access and function calls:

```koja
c.name.length()
```

Field assignment transforms the current field value and writes the result back:

```koja
c.name = c.name.upcase()
```

#### Inline Functions

Functions can be defined directly inside `struct` bodies alongside fields:

```koja
struct Point
  x: Int32
  y: Int32

  def distance_squared(self) -> Int32
    self.x * self.x + self.y * self.y
  end

  def origin -> Self
    Point{x: 0, y: 0}
  end
end

p = Point{x: 3, y: 4}
p.distance_squared().print()
Point.origin().x.print()
```

Functions receive `self` by value. A "mutating" function does not change the receiver in place. It computes a new value and returns it, and the caller rebinds:

```koja
struct Counter
  value: Int

  def increment(self) -> Self
    Counter{value: self.value + 1}
  end
end

c = Counter{value: 0}
c = c.increment() # rebind to the returned value
```

`Self` is a shorthand for the enclosing type in return positions. Use it instead of repeating the type name.

#### Extend Blocks

`extend` blocks attach additional inherent functions to an existing type, analogous to Swift extensions. Use `extend` for adding functions from outside the type's own declaration. `impl` is reserved for protocol conformance (`impl Protocol for Type`).

```koja
extend Point
  def translate(self, dx: Int32, dy: Int32) -> Self
    self.x += dx
    self.y += dy
    self
  end
end
```

Functions declared in an `extend` block have ambient visibility. They're callable from any package that can name the target type. Collisions on the same function name across `extend` blocks targeting the same type are a compile error.

#### Static Functions

Functions without `self` (either inline or in `extend` blocks) are called on the type directly:

```koja
struct Config
  port: Int

  def default -> Self
    Config{port: 8080}
  end
end

config = Config.default()
```

#### Concrete Extend Specialization

`extend` blocks can target a specific instantiation of a generic type. Functions defined in a specialized extend are only available when the type argument matches:

```koja
extend CPtr<UInt8>
  def to_cstring(self) -> CString
    CString{ptr: self, len: strlen(self)}
  end
end
```

`to_cstring` is only available on `CPtr<UInt8>`, not on `CPtr<Int32>` or other instantiations. Calling a specialized function on the wrong type argument produces a compile error with a hint showing which specialization provides the function.

This pointer conversion is distinct from checked
`String.to_cstring()`. It assumes a readable NUL-terminated C buffer
and computes `CString.len` with `strlen`.

Mixing concrete types and type parameters in the same `extend` block is not allowed:

```koja
# Error: mixes concrete types and type parameters
extend Map<String, V>
  def lookup(self, key: String) -> Option<V>
    self.get(key)
  end
end
```

### Enums

#### Variants

Enums support unit, tuple, and struct variants:

```koja
enum Direction
  North
  South
  East
  West
end

enum Shape
  Circle(Int32)
  Rect(Int32, Int32)
end
```

#### Construction

```koja
d = Direction.North
s = Shape.Circle(5)
```

Struct-variant fields can declare default values. See [Default Field Values](#default-field-values).

Within a `match` arm on the same enum, the type prefix can be omitted for unit variants:

```koja
def opposite(dir: Direction) -> String
  match dir
    North -> "south"
    South -> "north"
    East -> "west"
    West -> "east"
  end
end
```

#### Inline Functions

Enums can also define functions directly in their body:

```koja
enum Direction
  North
  South
  East
  West

  def label(self) -> String
    match self
      Direction.North -> "north"
      Direction.South -> "south"
      Direction.East -> "east"
      Direction.West -> "west"
    end
  end
end
```

#### Recursive Enums

Enums can reference themselves through generic containers like `List<T>`:

```koja
enum Expr
  Num(Int)
  Add(Expr, Expr)
  Mul(List<Expr>)
end
```

### Nested Types

A struct or enum can own other types and protocols. Declare the nested item inside the owner's body, or at the top level with a qualified name. The two forms are equivalent:

```koja
struct Supervisor
  strategy: Supervisor.Strategy

  enum Strategy
    OneForAll
    OneForOne
    RestForOne
  end
end
```

The equivalent qualified top-level form (declare one or the other, not both):

```koja
struct Supervisor
  strategy: Supervisor.Strategy
end

enum Supervisor.Strategy
  OneForAll
  OneForOne
  RestForOne
end
```

The nested type is always referenced by its qualified name, `Supervisor.Strategy`, even inside the owner's own body. Construction, pattern matching, generics, `extend` blocks, and protocol impls all work on nested types:

```koja
s = Supervisor{strategy: Supervisor.Strategy.OneForOne}

match s.strategy
  Supervisor.Strategy.OneForOne -> "one for one".print()
  _ -> "other".print()
end
```

Nesting is a namespacing device only. The nested type does not inherit the owner's type parameters, and `priv` on a nested type means package-private as usual.

A protocol nests the same way. This lets several types each own a protocol with the same leaf name, and one type can implement all of them:

```koja
struct Date
  day: Int

  protocol Format
    def format_date(self, date: Date) -> String
  end
end

struct Time
  hour: Int
end

protocol Time.Format
  def format_time(self, time: Time) -> String
end

enum ISO8601
  Extended
end

impl Date.Format for ISO8601
  def format_date(self, date: Date) -> String
    "day #{date.day}"
  end
end

impl Time.Format for ISO8601
  def format_time(self, time: Time) -> String
    "hour #{time.hour}"
  end
end

def render<F: Date.Format>(date: Date, formatter: F) -> String
  formatter.format_date(date)
end
```

The protocol is always referenced as `Date.Format`, in `impl` headers, generic bounds, and conformance lists alike.

Constants nest the same way, and a `builtin` body can own them too. See [Constants](#constants).

### Union Types

A value that can be one of several types. Use `|` between types:

```koja
def display(item: Post | Comment | Ad) -> String
  match item
    _ -> "an item"
  end
end
```

Use `type` to name a union:

```koja
type Pet = Cat | Dog | Fish
```

Order doesn't matter. `Post | Comment` and `Comment | Post` are the same type.

#### Widening

A member type widens to the union automatically:

```koja
c = Cat{name: "Whiskers"}
pet: Pet = c
```

So does a union whose members all belong to the target. A `Cat | Dog` value flows into a `Pet` slot, and a function that fails with `ParseError | NetError` can be called with `try` from one that fails with `ParseError | NetError | AuthError`.

The arms of an `if`, a `cond`, a `match`, a `receive`, or a `?:` can yield different members when the position expects the union. Each arm widens to that union:

```koja
def adopt(wants_cat: Bool) -> Pet
  wants_cat ? Cat{name: "Whiskers"} : Dog{name: "Rex"}
end
```

In a position that expects no union, the arms must have the same type.

#### Functions and Protocol Bounds

A union has no functions of its own. To call a function, `match` on the value and call it on the member:

```koja
match pet
  cat: Cat -> cat.name
  dog: Dog -> dog.name
  fish: Fish -> fish.species
end
```

A binding can also name a union of some of the members. The arm runs for each of those members, and the binding has that smaller union type:

```koja
match pet
  cat: Cat -> cat.name
  other: Dog | Fish -> other.format()
end
```

When the arm does not use the value, write `_` in place of the name:

```koja
match pet
  _: Cat -> "cat"
  _: Dog | Fish -> "not a cat"
end
```

A struct pattern or an enum variant pattern also matches one member. The type in the pattern names the member, so the arm needs no binding first:

```koja
match pet
  Cat{name: n} -> n
  Dog{name: n} -> n
  fish: Fish -> fish.species
end
```

A union satisfies a [trait bound](#trait-bounds) when every member implements the protocol. A call through the bound runs the function of the member the value holds:

```koja
def introduce<T: Greeter>(animal: T) -> String
  animal.greet()
end

introduce(pet) # works when Cat, Dog, and Fish all implement Greeter
```

This works only for a protocol whose functions all take `self` and name `Self` in no other position. A protocol with a static function, a `Self` parameter, or a `Self` result cannot pick one member from a value, so a union does not satisfy it. `Debug`, `Equality`, and `Hash` are the exceptions. A union gets `format()`, `print()`, `==`, and `hash()` when its members have them.

#### Equality

`==` and `!=` also compare a union with one of its members, on either side. The result is `true` when the union holds that member and the two values are equal. A narrower union compares with a wider one the same way.

```koja
pet: Pet = Cat{name: "Whiskers"}
c = Cat{name: "Whiskers"}

pet == c # true
c == pet # true
pet == Dog{name: "Rex"} # false, pet holds a Cat
```

#### Union Literals

A literal in a position that expects a union builds one member. The member that is the default type of the literal wins, so `"text"` is a `String` and `true` is a `Bool` when the union has those members. Without that member, the literal goes to the one member that implements its [literal protocol](#literal-protocols). It is an error when two members do.

```koja
type Setting = Bool | String | Count # Count implements IntLiteral

a: Setting = "auto" # a String
b: Setting = 3 # a Count, through Count.from_int
```

#### Recursive Unions

A `type` alias of a union can name itself in a type argument of `List`, `Map`, `Set`, or a generic struct or enum:

```koja
type Value = Bool | Int | String | List<Value> | Map<String, Value>

def count(value: Value) -> Int
  match value
    items: List<Value> -> items.reduce(0, (sum, item) -> sum + count(item))
    fields: Map<String, Value> -> fields.length()
    _ -> 1
  end
end

config: Value = ["name": "koja", "tags": ["fast", "small"]]
count([1, [2, [3, true]]]) # 4
```

Two aliases can name each other the same way. An alias cannot name itself as a direct member, as in `type Chain = Int | Chain`, or through a tuple, a function type, or a `CPtr`. Only a union alias can be recursive, so `type Rows = List<Rows>` is an error.

A type declaration also cannot be a member of a union inside its own definition, as in `type Tree = Int | List<Float | Tree>`. Give that union a type declaration of its own:

```koja
type Tree = Int | List<Item>
type Item = Float | Tree
```

A recursive alias is a type of its own. Two recursive aliases with the same members are different types, and a value of one does not flow into a position that expects the other.

### Tuples

An anonymous, fixed-size grouping of values. Tuples are structural. Two tuple types are the same type exactly when their element types match, position by position.

```koja
point = (3, 9)
entry: (String, Int) = ("alice", 42)
nested = (1, (2.5, false))
```

Tuples need at least two elements. `()` is the unit value, and `(x)` is a parenthesized expression, not a tuple. Trailing commas are not allowed.

There is no positional access (`t.0`). Take a tuple apart with a destructuring assignment:

```koja
(name, score) = entry
(_, score) = entry # wildcard skips an element
(a, (b, c)) = nested # nesting works
```

Every element pattern must be irrefutable: a binding, a wildcard, or a nested tuple of those. Each name follows the same rules as plain assignment. A name that already exists in scope is rebound and must keep its type, and a new name is declared. This makes `(conn, result) = conn.execute(query)` inside a loop body update the enclosing `conn`.

Use `match` for refutable patterns:

```koja
match point
  (0, 0) -> "origin"
  (x, 0) when x > 0 -> "positive x axis"
  (_, y) -> "somewhere at y = #{y}"
end
```

Tuples support `==`/`!=` (element-wise, when every element does), `format()`, `print()`, and string interpolation:

```koja
(1, "one").print() # (1, "one")
```

Function and union elements compare like any other value (see the `Equality` protocol). A tuple satisfies a `T: Equality` bound when every element does. `format()` and `print()` render function elements as `"..."` and union elements as their current member.

Tuples work as function returns, generic type arguments, struct fields, and union members:

```koja
def lookup(key: String) -> (Int, String) | NotFound
  # ...
end

match lookup("a")
  hit: (Int, String) ->
    (n, name) = hit
    name

  missing: NotFound ->
    missing.key
end
```

### Generics

#### Generic Functions

```koja
def identity<T>(x: T) -> T
  x
end

identity(42).print()
identity("hello").print()
```

Type arguments are inferred at call sites from arguments, type annotations, and protocol bounds.

#### Generic Structs

```koja
struct Entry<K, V>
  key: K
  value: V
end

entry = Entry{key: "answer", value: 42}
```

Generic struct literals like `Entry{key: k, value: v}` infer their type parameters from the field values when each type parameter appears in at least one field. A type annotation on the binding is only required when no field uniquely binds a parameter, for example a struct that only mentions some of its parameters in its fields' types.

#### Generic Enums

```koja
enum Option<T>
  Some(T)
  None
end
```

Generic enum unit variants infer from an enclosing expected type. Expected
types come from annotations, function returns, control-flow
arms, struct fields, variant payloads, generic call returns, and the other
operand of `==`:

```koja
z: Option<Int32> = Option.None

def empty_label -> (Int, Option<String>)
  (1, Option.None)
end

found = Option.Some(3) != Option.None
```

The arms of a `match`, `if`, `cond`, or `?:` bound to an unannotated
variable also fill each other's gaps. `Result.Ok(true)` in one arm and
`Result.Err("nope")` in another give the binding type
`Result<Bool, String>`:

```koja
r = match flag
  true -> Result.Ok(true)
  false -> Result.Err("nope")
end
```

A context-free unit variant still requires an annotation.

#### Annotation-Driven Inference

Type annotations on variables drive generic type inference:

```koja
list: List<Int32> = List.new() # infers T = Int32
```

An expected type gives the parts it knows, also when one part is not known
yet. The field type below is `(-> Result<T, String>)`. The closure body reads
the error type `String` from it and gives `Int` for `T`:

```koja
struct Config<T>
  create: (-> Result<T, String>)
end

config = Config{create: fn -> Result.Ok(7) end} # infers T = Int
```

#### Implementation

Generics compile via monomorphization. The compiler generates specialized native code for each concrete type instantiation. Unused instantiations produce no binary output.

---

## Pattern Matching

### `match`

Pattern matching with exhaustiveness checking:

```koja
result =
  match x
    1 -> "one"
    2 -> "two"
    _ -> "other"
  end
```

Patterns: literals (integers, floats, booleans, strings), wildcards (`_`), variable bindings, typed bindings (`name: Type` or `_: Type`), nested patterns, enum and struct destructuring. Guards use `when`:

```koja
match x
  Option.Some(v) when v > 5 -> "big"
  Option.Some(_) -> "small"
  Option.None -> "none"
end
```

Coverage is structural. Enum variants, `Bool`, tuples, structs and union
members each split into their constructors, and nested payload arms
combine, so `Option.Some(Color.Red)`, `Option.Some(Color.Green)` and
`Option.None` exhaust an `Option<Color>` with two colors. A subject of
any other type, such as `Int` or `String`, needs a wildcard or binding
arm. A non-exhaustive match reports a pattern it does not cover, and an
arm that earlier arms already cover gets a warning.

Struct destructuring works for both plain structs and enum-struct variants. Field syntax is always `name: pattern`. There is no shorthand form. To bind a field under its own name, write `x: x`. Unlisted fields are implicit wildcards, and an empty `{}` matches any value of that type:

```koja
struct Point
  x: Int
  y: Int
end

match p
  Point{x: 0, y: 0} -> "origin"
  Point{x: 5} -> "x is five" # y is unconstrained
  Point{x: x, y: y} -> "(#{x}, #{y})"
end

# Enum-struct variants follow the same rules.
match shape
  Shape.Rect{width: w, height: h} -> w * h
  Shape.Circle{radius: r} -> r * r * 314 / 100
end
```

String literals can be used as patterns:

```koja
def classify(c: String) -> String
  match c
    "0" -> "zero"
    "1" -> "one"
    _ -> "other"
  end
end
```

OR patterns combine multiple patterns in a single arm with `|`:

```koja
match n
  1 | 2 | 3 -> "small"
  4 | 5 | 6 -> "medium"
  _ -> "large"
end
```

Variable bindings inside OR patterns are disallowed.

`match` is value-producing when all arms produce values.

Matching only reads the subject. The matched variable can be used inside arms and after the `match` expression like any other binding.

---

## Error Handling

Recoverable errors are values. A fallible function returns [`Result<T, E>`](#resultt-e). The error channel notation is sugar over that type, not a second mechanism. Bugs are a separate channel entirely. They crash the process (see [Concurrency](#concurrency)) and are never catchable in-process.

### `! E` Signatures

`-> T ! E` declares a function that produces a `T` or fails with an `E`. It is pure notation for `-> Result<T, E>`, and callers see an ordinary `Result`.

```koja
def parse_port(raw: String) -> Int ! ParseError
  # ...
end

outcome = parse_port("8080") # outcome: Result<Int, ParseError>
```

Inside a `!`-spelled function, success values are unwrapped. `return value` and the trailing expression check against `T` and wrap in `Result.Ok` automatically. Writing `Result.Ok(...)` by hand in return position is a compile error pointing at the auto-wrap rule.

A fallible function with no meaningful return value omits the return type, just like its infallible counterpart. A bare `! E` declares a unit success (`Result<(), E>`), and the body returns `Result.Ok(())` when it falls off the end.

```koja
def log_line(message: String) ! WriteError
  try append(message)
end
```

The `!` spelling is opt-in per declaration. A function declared `-> Result<T, E>` keeps its explicit `Result.Ok` / `Result.Err` returns and compiles exactly as before.

### `try`

`try expr` unwraps a `Result`. An `Ok` value flows through, and an `Err` propagates out of the enclosing function.

```koja
def load(path: String) -> Server ! ConfigError
  config = try read_config(path)
  port = try parse_port(config.port) # error type must fit the declared `E`
  Server{config: config, port: port}
end
```

The subject must produce a `Result`, and the enclosing function must declare an error type for the propagated error to fit into, under either spelling. A `try` in a closure propagates out of the closure (see [Errors in a Closure](#errors-in-a-closure)). For an `Option`, name the error first, as in `try option.or_err(error)`.

### `fail`

`fail expr` exits the function with an error. It is sugar for `return Result.Err(expr)` and goes anywhere `return` does. It is a statement of its own, a match arm tail, or a `rescue` handler, and it is never embedded in a larger expression.

```koja
def read_config(path: String) -> Config ! ConfigError
  if not File.exists?(path)
    fail ConfigError.Missing(path)
  end
  # ...
end
```

### `rescue`

`expr rescue e -> handler end` handles one expression's error inline. The `Ok` value flows through. The handler receives the error and must produce the same success type or leave with `return`, `break`, `fail`, or a panic.

```koja
port = parse_port(raw) rescue _ -> 8080 end

socket = TCPSocket.connect(host, port)
  rescue e -> fail Error.ConnectFailed(e.message()) end

limits = fetch_limits(url)
  rescue e -> Kernel.panic("config unavailable: #{e}") end
```

Every handler closes with `end`. A handler on the line of the arrow is one statement, and `end` goes on the line where that statement ends. A handler that starts on the next line is a block of statements.

```koja
dst_cs = path_cstring(destination) rescue error ->
  src_cs.free()
  fail error
end
```

A handler is a `match` with one arm. A `return` or a `fail` in a handler leaves the nearest `def` or `fn`, and a `break` leaves the nearest loop.

```koja
def exists?(path: String) -> Bool
  cs = path_cstring(path) rescue _ -> return false end
  probe(cs)
end
```

`rescue` works on any `Result` regardless of the enclosing function's spelling. It binds looser than any operator, so the whole chain to its left is the subject. The expression can go on after `end`, as in `parse(raw) rescue _ -> 0 end + 1`. Parentheses make the subject clear, as in `(lookup(id) rescue _ -> default_user() end).name`. Use `_` to ignore the error.

### Error Unions

Errors compose with ordinary [union types](#union-types). A function calling into two error domains declares the union, and each propagated or failed error widens into it without conversion ceremony.

```koja
def fetch_user(id: Int)
  -> User ! HTTP.Error | Net.Socket.Error | IO.Error | Net.TLSError | ParseError

  response = try HTTP.get(user_url(id)) # the four client errors widen
  try parse_user(response.body) # ParseError widens
end
```

A `type` alias names a recurring union, as in `type AppError = HTTP.Error | ParseError`. Callers match on the union member to route errors (see [Union Types](#union-types)).

A variant pattern inside `Result.Err` routes on one error of the union, and a typed binding takes the rest of a member.

```koja
match fetch_user(id)
  Result.Ok(user) -> show(user)
  Result.Err(ParseError.Empty) -> retry(id)
  Result.Err(parse_error: ParseError) -> report(parse_error)
  Result.Err(_) -> offline()
end
```

### Errors in a Closure

A `try` or a `fail` in a closure belongs to the closure and never reaches the enclosing function. A closure that uses one has an error channel, and its body reads like the body of a `!`-spelled function. The body ends in the plain value, and the closure returns a `Result`.

```koja
# The type is (String -> Int ! ParseError).
parse_plus =
  fn (s: String) ->
    n = try parse(s)
    n + offset
  end
```

The types of the channel come from the place the closure goes, when that place gives a return type. With no such place, the first `try` or `fail` gives the error type, and each later one must fit it. To fail with more than one type, give the closure a destination that names the union.

```koja
port_of: (String -> Int ! ConfigError | ParseError) =
  fn path ->
    config = try read_config(path)
    try parse_port(config.port)
  end
```

Three shapes are compile errors.

- A `try` or a `fail` in a closure that goes where the function type has no `!`. Handle the error in the body with `rescue`.
- A second error type in a closure that takes its error type from its body.
- A body with a channel that ends in a `Result`. End in the plain value, or add `try` to forward the `Result`.

A closure that uses neither `try` nor `fail` has no channel. It returns its last expression as written, so a `Result` there is a value like any other.

```koja
Command{name: "count", run: fn args -> Result.Ok(args.length()) end}
issue = try with_retry(3, attempt -> fetch(token, attempt))
```

An `assert` counts as a `fail` of `Test.Failure`.

Both closure forms follow these rules.

### Combinators

`try` / `fail` / `rescue` are the control-flow surface. `Result`'s functions remain for outcomes treated as data, results held in collections, returned by `Task.await`, or stored in fields, where propagation cannot reach. See [`Result<T, E>`](#resultt-e).

---

## Protocols

Protocols define behavioral contracts. A struct or enum lists its protocols after a colon in its header, and the functions in its body satisfy the contract:

```koja
protocol Greeter
  def greet(self) -> String
end

struct Cat: Greeter, Description
  name: String

  def greet(self) -> String
    "meow, I'm #{self.name}"
  end

  def describe(self) -> String
    "a cat named #{self.name}"
  end
end
```

The compiler checks completeness and signature compatibility, and synthesizes any default-bodied functions the type omits. If the body has a function whose name is a near miss of an omitted default, the compiler warns about the likely typo. Protocol methods may declare default parameters. Implementations inherit those callable arities and cannot repeat the defaults. Entry processes are declared this way (`struct App: Process<(), (), ()>`, see [Packages](#packages)). Protocol declarations accept `@doc` and `@deprecated`.

`Debug` and `Equality` are auto-derived for every type, so listing one is only an override. It suppresses the derived implementation, and the body must supply `format` / `equals?`. Derived `Equality` compares every field and payload, including function and union fields.

```koja
struct Token: Debug
  secret: String

  def format(self) -> String
    "Token(redacted)"
  end
end
```

`Self` inside a protocol is sugar for an implicit first type parameter, filled in by each conforming type. A function signature that mentions `Self` resolves it to the concrete implementer. User-declared protocol type parameters (e.g. `protocol Eq<T>`) follow the `Self` slot, and the name `Self` cannot be declared explicitly.

### Impl Blocks

A conformance can also live in a separate `impl Protocol for Type` block:

```koja
impl Greeter for Cat
  def greet(self) -> String
    "meow, I'm #{self.name}"
  end
end
```

The two forms are equivalent and check identically. Declaring the same conformance in both is a duplicate-conformance error.

The impl block is the isolated-contract form. It rejects public functions the protocol does not declare (`priv def` helpers are allowed). Use it when a conformance's functions would crowd the type body.

The protocol and the type can both come from other packages. A serialization package can implement its own `Encodable` for `String`, and your application can implement that same `Encodable` for a struct that a third-party package defines.

```koja
protocol Encodable
  def to_wire(self) -> String
end

impl Encodable for String
  def to_wire(self) -> String
    self
  end
end
```

The compiler checks the whole program for conflicts. If two packages implement the same protocol for the same type, or give one type two functions with the same name, the build fails with an error at the conflicting declaration.

A protocol can also be implemented for one concrete instantiation of a generic type, even a generic type from another package:

```koja
impl Encodable for List<Int>
  def to_wire(self) -> String
    "#{self.length()} ints"
  end
end
```

The conformance covers `List<Int>` only. A bound like `T: Encodable` accepts `List<Int>` and rejects `List<String>`. A generic type can carry at most one impl per protocol, because every instantiation shares one set of function names.

An impl can also keep the target's type parameters open, with an optional condition on each. The condition uses the same inline bound syntax as function generics:

```koja
impl Encodable for List<T: Encodable>
  def to_wire(self) -> String
    result = "["

    for item in self
      result = result <> item.to_wire()
    end

    result <> "]"
  end
end
```

The conformance covers every `List` whose element type is itself `Encodable`, at any nesting depth. `List<Int>` qualifies once `Int` does, and so does `List<List<Int>>`. Inside the body, the condition is in force, so `item.to_wire()` dispatches through it. Without a condition (`impl Encodable for List<T>`), the conformance covers every instantiation. Conditions attach to the target's own type parameters, so a concrete argument cannot carry one (`impl Encodable for List<Int: Encodable>` is an error).

### Trait Bounds

Generic type parameters can be constrained to types implementing specific protocols using `:` syntax:

```koja
def say_hello<T: Greeter>(animal: T) -> String
  animal.greet()
end
```

Multiple bounds use `&`. It is valid only in bound lists, not in general type positions:

```koja
def describe_and_greet<T: Greeter & Description>(animal: T) -> String
  animal.describe() <> " says " <> animal.greet()
end
```

Generic protocol bounds can include type arguments. The arguments can use other type parameters from the same declaration:

```koja
def count_items<T, Cursor, E: Enumeration<T, Cursor>>(source: E) -> Int
  count = 0

  for _ in source
    count += 1
  end

  count
end
```

A type parameter that appears only in a bound's arguments is inferred from the bounded type's conformance. `count_items([1, 2, 3])` fills `E` from the argument, then `T` and `Cursor` from the `Enumeration<Int, Int>` conformance of `List<Int>`.

Bounds are verified at call sites. If a concrete type doesn't implement a required protocol, the compiler emits an error:

```
type `Cat` does not implement protocol `Description` (required by type parameter `T` in `myapp.describe_and_greet`)
```

Inside the function body, protocol functions can be called directly on bounded type parameters. The compiler resolves the function through the protocol's signature.

Unbounded type parameters (`<T>`) remain valid and backwards compatible.

### Dispatch

Protocol dispatch is static via monomorphization. No vtables, no dynamic dispatch. A [union](#union-types) that satisfies a bound is the one case with a choice at run time. The call reads which member the value holds and calls the function of that member.

---

## Packages

A package is the unit of code organization, defined by a `koja.toml` manifest. Files within a package are transparent. They share one namespace, and every top-level declaration (type, function, constant) is visible from every other file in the package. Files carry no namespace of their own, and there are no imports:

```koja
# src/helper.koja
def add(a: Int, b: Int) -> Int
  a + b
end

# src/app.koja
alias Process.Step
alias Process.StopReason

struct App: Process<(), (), ()>
  def start(config: ()) -> Self ! StopReason
    App{}
  end

  def handle(self, msg: (), from: Option<ReplyTo<()>>) -> Step<Self>
    Step.Continue(self)
  end

  def run(self) -> StopReason
    add(3, 4).print()
    StopReason.Normal
  end
end
```

Other packages (the qualified standard library and dependencies) are reached through their package namespace: `JSON.decode(...)`, `Net.TCPSocket`, `HTTP.get(...)`, `Mathlib.PI`.

A package has two names. The manifest `name` is its lowercase snake_case identity, used for the `deps/` directory, dependency keys, lockfile entries, and the default binary name. Its **namespace** is the PascalCase name code uses for qualified access, derived from `name` (`my_app` -> `MyApp`). When the derivation isn't right (acronyms, unusual casing), declare it explicitly:

```toml
[project]
name = "http"
namespace = "HTTP"
version = "0.1.0"
```

### Manifest Constants

Every project and dependency package declares two constants from its `koja.toml`. `PACKAGE_NAME` holds the manifest `name` and `PACKAGE_VERSION` holds its `version`. Inside the package they read bare. From another package they read through its namespace, like any other constant. Standard library packages do not declare them. For the toolchain version, call `Koja.version()`:

```koja
IO.puts("#{PACKAGE_NAME} #{PACKAGE_VERSION}")  # my_app 1.2.0
IO.puts(Mathx.PACKAGE_VERSION)                 # 0.4.0
IO.puts(Koja.version())                        # 0.22.0
```

### Visibility

Access control is at the declaration level (`priv`), not the file level.

- A top-level `priv` declaration (`def`, `struct`, `enum`, `const`, `type`,
  `protocol`) is **package-private**. It is usable from any file in the same
  package and rejected from other packages.
- `priv def` declared inside a `struct`, `enum`, `extend`, or `impl` body
  is **type-private**. It is callable from any other function on the same target
  type (across the decl block and any `extend` or `impl Protocol for Type`
  block on that type) and rejected everywhere else.

```koja
priv def helper(x: Int32) -> Int32 # package-private
  x * 2
end

priv const RETRY_LIMIT: Int32 = 3 # package-private

priv struct Bucket # package-private
  count: Int32
end

struct Counter
  value: Int32

  def increment(self) -> Counter
    Counter{value: self.tick()} # ok: same type
  end

  priv def tick(self) -> Int32 # type-private to Counter
    self.value + 1
  end
end
```

A public declaration cannot leak a private item through its header. A public function whose parameter or return type names a private type, or a public struct field, enum variant payload, type alias, or protocol function that mentions one, is a compile error. So is a public struct or enum variant whose field default names a private constant or function. Callers outside the package could see the name but never use it, so the compiler rejects the leak at the declaration site.

`@doc` on a private declaration is also a compile error. Private items never appear in generated documentation, so use regular `#` comments instead.

### Aliases

When using types from qualified standard library packages or dependency packages, `alias` creates a file-private shorthand:

```koja
alias Net.TCPSocket
alias JSON.Value

conn = TCPSocket.connect("example.com", 80)
```

`alias Net.TCPSocket` makes `TCPSocket` available as a local name. `alias JSON.Value` makes `Value` available as a local name. Aliases are scoped to the declaring file and don't affect other files.

An alias can also name a package-level function or constant. A function alias binds every arity of the function, so both the call and the `&name/arity` reference work through it:

```koja
alias Test.require
alias JSON.decode as parse
alias Config.DEFAULT_PORT

conn = try require(connect())
value = try parse(text)
decoder = &parse/1
port = DEFAULT_PORT
```

The local name keeps the case of its target. A function alias is lowercase and a type or constant alias is uppercase, so `alias JSON.decode as Parse` is an error. A type alias can name a nested type at any depth, as in `alias IO.Reader.Options as ReaderOptions`. A function or constant alias can name only a package-level declaration. To reach a method or a constant that a type owns, alias the type and call through it. An alias of an owner also reaches its nested types, so `alias Net.TCPServer` makes `TCPServer.Config` available.

Qualified syntax still works with no alias:

```koja
response = HTTP.get("https://example.com")
```

### Standard library visibility

The auto-imported `Global` package provides core types (`Option`, `Result`, `List`, `Map`, `Set`, `Process`, `IO`, `File`, `URI`, `Base`, `Path`, etc.) with no alias needed. Domain-specific packages require qualified access:

- **`Crypto`**: `SHA1`, `SHA256`, `SHA384`, `SHA512`, `HMAC`, `Certificate`, `PrivateKey`, `PEMError`
- **`HTTP`**: `Request`, `Response`, `Status`, `Method`, `Version`, `Headers`, `Header`, `Error`, `Parser`, `delete`, `get`, `head`, `options`, `patch`, `post`, `put`, `request`
- **`JSON`**: `Value`, `Null`, `NULL`, `Number`, `Object`, `Encoding`, `EncodeOptions`, `encode`, `decode`, `get`
- **`Net`**: `TCPSocket`, `TCPListener`, `UDPSocket`, `Socket`, `IPAddress`, `Socket.Address`, `Socket.Kind`, `Socket.Error`, `TLSSession`, `TLSConfig`, `TLSIdentity`, `TrustStore`, `TLSError`, `VerificationError`

Use `alias Crypto.SHA256` or `alias Net.TCPSocket` to access them.

### Dependencies

Packages declare dependencies in `koja.toml`, by local path or by git repository pinned to an exact ref:

```toml
[dependencies]
postgres = { github = "koja-lang/postgres", tag = "v0.1.0" }
vendored = { git = "https://git.example.com/vendored.git", branch = "main" }
greeter = { path = "libs/greeter" }
```

Each dependency declares exactly one of `path`, `git`, or `github` (an `owner/repo` shorthand for `https://github.com/owner/repo`). Git dependencies accept at most one of `tag`, `branch`, or `rev`. With none, the remote's default branch is used. There is no version solver. A ref resolves to a commit, and one version of a package name exists per build.

`koja deps get` is the only command that touches the network. It resolves each ref to a commit SHA, records the pin in `koja.lock` (committed, so builds are reproducible), caches a mirror clone under `~/.koja/cache`, and copies the pinned tree into the project's `deps/` directory (gitignored and read-only, always regenerable). Dependencies of dependencies resolve transitively, and the root project's lockfile is the only one consulted.

Every other command is offline. `build`, `check`, `run`, `test`, and `doc` verify `koja.lock` against the manifest and re-materialize `deps/` from the local cache when needed. A manifest edit that outdates the lock, or a pin missing from the cache, is a hard error naming the fix rather than a silent fetch:

```
error: dependency `postgres` is not pinned in koja.lock (koja.toml changed?), run `koja deps get`
```

`koja deps` prints each dependency with its pin and local state. `koja deps update [name]` re-resolves refs against their remotes (moving a `branch` pin forward). `koja deps outdated` reads each remote and lists what is newer than the pin. A `tag` pin is compared against the remote's `X.Y.Z` tags and prints `tz 2026.3.0 -> 2026.4.0`, and any other pin is compared against the remote head. It exits 1 when anything is outdated and never writes `koja.lock`. `koja deps clean` removes `deps/`. With `--cache` it also purges the global mirror cache.

Private repositories work through the ambient git configuration: SSH agents for `git@` URLs, credential helpers for https, and `insteadOf` rewrites in CI. Credentials never appear in `koja.toml` or `koja.lock`.

---

## Concurrency

Koja uses a message-passing actor model inspired by Erlang/Elixir. Processes have isolated memory and communicate exclusively through typed messages. Messages are passed by value (each process receives its own copy), so there is no shared mutable state.

Process timeout and delay values are measured in milliseconds. Negative
values behave as zero.

### `Task<R>`

The simplest way to run concurrent work. Wraps a closure, runs it in a spawned process, and returns the result:

```koja
ref = Task.async(() -> expensive_computation())
result = Task.await(ref) # Result<Int, Process.CallError>, times out after 5000ms
```

`Task.async(fn)` spawns the closure and returns a `Ref<(), R>`. `Task.await(ref)` sends a unit message and waits for the reply.

### `Process<C, M, R>` Protocol

For stateful, long-lived processes, implement the `Process` protocol. `C` is the config type, `M` is the message type, `R` is the reply type.

```koja
protocol Process<C, M, R>
  def start(config: C) -> Self ! Process.StopReason

  def handle(self, msg: M, from: Option<ReplyTo<R>>) -> Process.Step<Self>

  def handle_signal(self, event: Process.Lifecycle) -> Process.Step<Self>

  def run(self) -> Process.StopReason
end
```

The helper types are nested under `Process` (`Process.Step`, `Process.StopReason`, `Process.Lifecycle`, `Process.CallError`). Idiomatic code shortens them with file-local aliases (`alias Process.Step`), which the examples below assume.

`start` builds the initial state from config in the child process context, before the receive loop begins. Return the state to begin running, or `fail reason` to abort startup.

`handle` returns `Step<Self>`. Return `Step.Continue(self)` to keep running with updated state, or `Step.Done(reason)` (with a `StopReason` of `Normal` or `Shutdown`) to stop.

`handle_signal` has a default implementation that stops on `Shutdown`/`Interrupt` and continues on `Reload`. Override it for graceful drain or hot config reload.

`run` has a default implementation that enters a receive loop, dispatching business messages to `handle` and lifecycle events to `handle_signal`, and stopping when either returns `Step.Done`:

```koja
def run(self) -> StopReason
  receive
    envelope: (M, Option<ReplyTo<R>>) ->
      (msg, from) = envelope

      match self.handle(msg, from)
        Step.Continue(next) -> next.run()
        Step.Done(reason) -> reason
      end

    event: Lifecycle ->
      match self.handle_signal(event)
        Step.Continue(next) -> next.run()
        Step.Done(reason) -> reason
      end
  end
end
```

A complete process example:

```koja
alias Process.Step
alias Process.StopReason

enum CounterMsg
  Increment
  Decrement
end

struct Counter: Process<Counter, CounterMsg, Int>
  count: Int

  def start(config: Counter) -> Self ! StopReason
    config
  end

  def handle(self, msg: CounterMsg, from: Option<ReplyTo<Int>>) -> Step<Self>
    next_count =
      match msg
        CounterMsg.Increment -> self.count + 1
        CounterMsg.Decrement -> self.count - 1
      end

    ReplyTo.reply(from, next_count)
    Step.Continue(Counter{count: next_count})
  end
end

ref = spawn Counter.start(Counter{count: 0})
ref.cast(CounterMsg.Increment)
count = ref.call(CounterMsg.Increment, 5000)
```

### Lifecycle and StopReason

`Process.Lifecycle` abstracts OS signals into a platform-agnostic enum:

```koja
enum Process.Lifecycle
  Shutdown # SIGTERM
  Interrupt # SIGINT
  Reload # SIGHUP
end
```

`Process.StopReason` represents intentional process termination:

```koja
enum Process.StopReason
  Normal # process finished its work
  Shutdown # process was told to stop
end
```

The runtime maps the entry process's final `StopReason` to the OS exit code: `Normal` exits 0, `Shutdown` exits 1.

`Process.ExitReason` is what a monitoring process sees when a watched process stops:

```koja
enum Process.ExitReason
  Normal
  Shutdown
  Killed
  Crashed(Process.CrashInfo) # CrashInfo carries the panic message and backtrace
end
```

### `Ref<M, R>`

`spawn` returns a typed handle to the running process. `M` is the message type the process accepts, and `R` is the reply type.

```koja
struct Ref<M, R>
  id: Int
end
```

Operations on a process handle:

- `cast(msg: M)`: fire-and-forget. The handler receives `from = Option.None`.
- `call(msg: M, timeout: Int) -> Result<R, Process.CallError>`: sends a message and blocks up to `timeout` milliseconds for a reply. Returns `Result.Ok(reply)` on success, `Result.Err(CallError.Timeout)` if the process didn't reply in time, or `Result.Err(CallError.ProcessDown)` if the process is dead. A dead callee resolves the call promptly, even when it dies mid-wait, without waiting out the timeout.
- `signal(event: Process.Lifecycle)`: sends a lifecycle signal to the process (e.g. `Lifecycle.Shutdown`). Delivered to `handle_signal`.
- `kill()`: immediately terminates the process. No signal is sent.
- `alive?() -> Bool`: returns `true` if the process is still running.
- `send_after(msg: M, delay_ms: Int)`: schedules `msg` for delivery after `delay_ms` milliseconds. The message is copied immediately. Delivery happens asynchronously when the timer fires. Useful for periodic ticks and timeouts inside a process loop.

`Ref.self_ref()` returns a typed handle to the current process. It must be called from within a running process (inside `start`, `handle`, or `handle_signal`). The type parameters are inferred from the binding's annotation:

```koja
me: Ref<TickMsg, String> = Ref.self_ref()
me.send_after(TickMsg.Tick, 1000)
```

```koja
ref.cast(CounterMsg.Increment)
result = ref.call(CounterMsg.Increment, 5000)
ref.signal(Process.Lifecycle.Shutdown)
```

### `ReplyTo<R>` and `reply`

When a process receives a `call`, the handler gets a `ReplyTo<R>` channel to send the response back. The type `R` is enforced at compile time. The channel carries the caller's process id plus a correlation token minted per call, so stale replies from earlier timed-out calls are discarded instead of delivered to the next call.

```koja
struct ReplyTo<R>
  id: Int
  token: Int
end
```

- `send(reply: R) -> ReplyTo.Delivery`: sends the reply back to the caller. Returns `Delivered`, or `Expired` if the caller already gave up on its `call`. The result is advisory and most handlers ignore it.

`ReplyTo.reply(from, value)` is a convenience on `ReplyTo<R>` that handles the common pattern of replying only when a caller is present (skips silently for `cast` messages):

```koja
extend ReplyTo<R>
  def reply(from: Option<ReplyTo<R>>, value: R) -> Option<ReplyTo.Delivery>
end
```

Call it with the handler's `from` parameter directly:

```koja
ReplyTo.reply(from, self.count)
```

### `spawn` and `receive`

The underlying keywords that power the process model. `spawn` creates a new lightweight process and returns a `Ref`. `receive` blocks the current process until a message arrives:

```koja
receive
  envelope: (M, Option<ReplyTo<R>>) ->
    # unpack, then handle the message
    (msg, from) = envelope
end
```

An optional `after` clause bounds the wait. If no message arrives within the timeout (in milliseconds), the `after` body runs instead. The timeout is any `Int` expression:

```koja
receive
  envelope: (M, Option<ReplyTo<R>>) ->
    # unpack, then handle the message
    (msg, from) = envelope
after 5000
  # no message within 5 seconds
end
```

In most cases you won't use `receive` directly. The `Process` protocol's default `run` implementation handles it for you.

### Process Context

`Process.Context` and `Process.context` are [`@experimental`](#experimental). A use warns until the project sets `experimental = true` in `koja.toml`, and the API can change in a later release.

Every process carries a `Process.Context`, a 32-byte request context that follows the work. The runtime copies it into each child at `spawn`, stamps it onto every `cast`, `call`, and `send_after` message, and installs the message's copy on the receiver when the message is dequeued. A reply installs nothing, so a `call` leaves the caller's context as it was. Lifecycle signals and exit signals carry no context.

```koja
context = Process.context()
context.sampled?()   # Bool, true inside a sampled trace
context.trace_id()   # Binary, 16 bytes, all zero outside a trace
context.span_id()    # Binary, 8 bytes, all zero outside a span
```

A process nobody traced carries `Process.Context.ZERO`. `Trace` fills the context in and is the only way to start one. User code reads the context and passes it along, it does not build one or write it, and it does not read the struct fields directly. The fields are the runtime layout and can grow.

The context changes at each business message dequeue and keeps the last installed value between messages. Handlers written on the `Process` protocol never see the gap. A hand-written `receive` loop that must return to its own context wraps the wait in `Trace.span`.

### Tracing

`Trace` and its types are [`@experimental`](#experimental). A use warns until the project sets `experimental = true` in `koja.toml`, and the API can change in a later release.

`Trace` opens spans as closures over `Process.context`. `Trace.root` starts a trace at a boundary and `Trace.span` opens a child of whatever context the calling process carries. Both install the span's context for the closure and put back what they found when it returns. Every `cast`, `call`, and `send_after` inside the closure carries the span's context to its receiver, so code below the boundary needs no parent argument.

```koja
response = Trace.root(
  "GET /entities",
  Trace.RootOptions{kind: Trace.SpanKind.Server},
  fn (span: Trace.Span) ->
    response = router.dispatch(request)
    span.attribute("http.response.status_code", response.status.code)
    response
  end,
)

rows = Trace.span("db.query", span -> db.query(sql))
```

The `Trace.Span` inside the closure is a handle to a record the runtime holds, not a value. `span.attribute(key, value)` and `span.status(status)` write through to that record. Under an unsampled context the handle records nothing and `recording?()` is `false`.

The two differ in where the parent comes from. `span` parents to the context the process carries, for work caused by a message. `root` parents to the `parent` in its `Trace.RootOptions` and ignores the context the process carries, for work caused by something outside the runtime such as a socket, a timer, or a boot. The defaults, `Internal` and no parent, start a new sampled trace, and `Trace.root(name, work)` is the short form for them. A trace that arrived from another service continues through a `Trace.Parent`. A codec package decodes the ids off the wire and builds one with `Trace.Parent.new(trace_id, span_id, sampled)`, which fails with `Trace.Error` when an id has the wrong length. The root then keeps the parent's trace id and sampled flag and names the parent's span as its parent. The stdlib ships no wire codec, so `traceparent` and its relatives live in packages.

```koja
parent = try Trace.Parent.new(trace_id, span_id, sampled)
options = Trace.RootOptions{kind: Trace.SpanKind.Server, parent: Option.Some(parent)}
response = Trace.root("GET /entities", options, span -> router.dispatch(request))
```

When the closure returns, the finished `Trace.SpanRecord` joins a queue that holds at most 4096 records. An exporter package drains it with `Trace.Export.pop()` and reports `Trace.Export.dropped()`, the count of records a full queue refused. The stdlib ships no exporter.

### Logging

`Log` and its types are [`@experimental`](#experimental). A use warns until the project sets `experimental = true` in `koja.toml`, and the API can change in a later release.

`Log` writes structured records. A call names a level, a message, and a map of attributes. The runtime adds the calling process's `Process.Context` and a timestamp, so a record under a span carries the trace and span ids without a parameter.

```koja
Log.info("request handled", ["status": 200, "path": Log.Attribute.from(request.uri.path)])
Log.warn("retrying", ["attempt": Log.Attribute.from(attempt)])
```

A `Log.Config` names the handlers that take each record and the level floor. `Log.configure` installs it in the calling process. Every process the caller spawns from then on starts with a copy, so one call at the entry point configures the whole tree below it. A process spawned before the call keeps what it had. A process nobody configured writes `Info` and above to stdout through `Log.Text`.

```koja
Log.configure(
  Log.Config{
    handlers: [Log.Stdout.new(Log.Text{}).to_fn()],
    level: Log.Level.Debug,
  },
)
```

A record below the floor is dropped before it is built, so a `Log.debug` under the default floor costs one comparison after its arguments are evaluated. `Log.with(attributes)` returns a `Log.Logger` that merges its attributes into every record it writes. An attribute named at the call wins over the bound one.

```koja
log = Log.with(["request_id": Log.Attribute.from(request.id)])
log.info("lookup", ["table": "users"])
```

A handler is a type that implements `Log.Handler` or a plain `(Log.Record -> ! Log.Error)`. `to_fn` turns the first into the second. The `Log.Handler` protocol has one method, `handle_log`, which fails with a `Log.Error` when the record did not land. `Log` drops a handler that fails for the rest of that emit and writes one `Warn` record named `log handler failed` through the handlers that remain. A handler that logs does not recurse, since each process emits one record at a time and drops a record it would emit while another is on its way out.

`Log.Formatter<T>` renders a record to a `T`. `Log.Text` is the stdlib formatter, which writes the timestamp in UTC, the level, the message, and the attributes as `key=value` pairs. `Log.Stdout` is the stdlib handler, which writes a formatter's `String` to stdout. A test replaces them with `Log.Capture`, a process that holds every record until `take` returns them.

```koja
capture = Log.Capture.start()
Log.configure(Log.Config{handlers: [capture.handler()], level: Log.Level.Debug})

work()

records = capture.take()
assert records.length() == 1
```

### Runtime Observability

The `Runtime` struct answers questions about the runtime as a whole. Two instance functions on `Pid` answer questions about one process:

```koja
Runtime.process_count()                       # live processes
Runtime.process_count(Process.State.Blocked)  # live processes in one state
Runtime.scheduler_count()                     # scheduler threads
Runtime.mailbox_depth()                       # the calling process's own queue

pid.state()          # Option<Process.State>
pid.mailbox_depth()  # Option<Int>
```

`Process.State` names the scheduler lifecycle: `Blocked`, `Created`, `Runnable`, `Running`, `WaitingIO`. A dead process has no state, so the `Pid` functions return `Option.None` for a dead or unknown pid. `Runtime.process_count(Process.State.Runnable)` is the run-queue depth, the count of processes ready to run that wait for a scheduler. `Runtime.process_count()` counts every live process, including the entry process and the caller. `Runtime.scheduler_count()` is the saturation denominator, since the runtime is saturated when the `Running` count reaches it. It is always 1 on the interpreter backend.

Every value is a point-in-time gauge. The runtime keeps scheduling while you read, so two reads can disagree, and no read can fail. There is no process enumeration. You observe the pids you own or receive, and a supervisor that wants visibility over its workers holds their refs.

#### The overload contract

Mailboxes are unbounded, and the two send primitives sit on opposite sides of that fact:

- `call` is the built-in backpressure. The sender blocks until the reply arrives or the timeout fires, so a slow service slows its callers instead of accumulating a backlog.
- `cast` never blocks and gives the sender no feedback. A service that only receives casts has chosen unboundedness, and its mailbox absorbs any rate mismatch.

`Runtime.mailbox_depth()` is the detector for the second case. A cast-driven service polls its own depth inside `handle` and sheds load before the backlog becomes a problem:

```koja
def handle(self, msg: Msg, from: Option<ReplyTo<Reply>>) -> Step<Self>
  if Runtime.mailbox_depth() > 1000
    # Shed load. Drop stale work, switch to batch mode, or stop.
  end
  # ...
end
```

Shedding means receiving and discarding. There is no selective drop, so the handler itself must get cheap when the queue is deep. The depth count covers queued system and business messages and excludes the reply slot that `Ref.call` uses.

---

## Testing

A test is a `test` block. `koja test` finds every block in `src/` and `test/`, runs each one in its own process, and reports the result.

```koja
test "greet builds a greeting message"
  assert greet("Koja") == "Hello, Koja!"
end
```

### `test` Blocks

A `test` block takes a required string description and a body. The body has no parameters and no `self`. Reaching `end` passes the test. An `assert` that is false, a `fail`, or a `try` that propagates an error fails it.

A block goes at the top level of a file or inside a `struct`, `enum`, `impl`, `extend`, or `builtin` body. A member block becomes a method on that type, so it can reach the type's `priv` functions and fields. A `protocol` body rejects `test`, since a protocol has no concrete type to call. Its tests belong in the `impl` block of a conforming type.

```koja
struct Stack
  items: List<Int>

  def push(self, item: Int) -> Stack
    Stack{items: self.items.append(item)}
  end

  test "push grows the stack"
    stack = Stack{items: List.new()}
    assert stack.push(1).items.length() == 1
  end
end
```

Blocks compile only under `koja test` and `koja check`. Every other command drops them before type checking, so a block in `src/` never reaches a build. Two blocks in one scope may share a description. The runner tells them apart by line.

The runner groups a test by its owner. A top-level block groups under its file path, a `struct`, `enum`, or `builtin` block under the type path, an `impl` block under `Type: Protocol`, and an `extend` block under the target type. Nested types give a hierarchy, so `ParserTest.Literals` is a group inside `ParserTest`.

### `assert`

`assert` is a statement, like `fail`. It is valid where `Test.Failure` is on the enclosing error channel, which means a `test` body or a helper that declares `! Test.Failure`. Anywhere else it is a compile error.

```koja
assert cond
assert cond, "message"
```

When `cond` is false the statement fails the test with the source text of the condition, the file, the line, and the column. The message is any `String` expression and is evaluated only on failure. Assertions are hard. The first failure ends the test.

The compiler recognizes the six comparison forms, `==`, `!=`, `<`, `<=`, `>`, and `>=`, binds each operand once, and records both values rendered through `Debug`. A failure then shows what was compared:

```
failure: assertion failed
   ╭─ test/stack_test.koja:23:12
   │
23 │     assert popped == 3
   │            ──────────
   │            left:  2
   │            right: 3
```

In a comparison the right operand takes the left operand's type, so `assert count == 0` checks against a `UInt32` and `assert stack.peek() == Option.None` infers the `Option` argument. Any other condition records its source text only.

A helper that asserts declares `! Test.Failure` and is called with `try`:

```koja
priv def assert_route(path: String, expected: String) ! Test.Failure
  assert Router.match(path) == expected, "route for #{path}"
end

test "matches static paths"
  try assert_route("/health", "health")
  try assert_route("/", "root")
end
```

### `Test.Failure`

`Test.Failure` is the one error type on a test's channel. It is an enum in the `Test` package:

```koja
enum Failure
  Assertion(Assertion)   # from assert
  Error(String)          # a domain error or a message
  Skipped(String)        # from Test.skip
end
```

`Test.Failure` conforms to `StringLiteral`, so `fail "message"` inside a test produces `Failure.Error("message")` through the ordinary literal rule. Interpolated strings convert the same way. A `String` variable does not, and `fail Test.Failure.Error(message)` is the explicit form for that case.

The `Test` package links only for `koja test` and `koja check`. A build cannot name `Test.Failure`, so it cannot put it on a channel, so an `assert` cannot survive in application code. `Kernel.panic` stays the crash verb outside tests.

### Setup and Skips

`Test.require` unwraps a `Result` that must succeed before the claim under test. An `Err` fails the test with the error's `Debug` rendering:

```koja
test "decodes a payload"
  conn = try Test.require(connect())
  row = try Test.require(conn.query_one("SELECT 1"))
  assert row.cell(0) == Option.Some("1")
end
```

There is no `Option` form. A claim about an `Option` is an `assert`, a gate on it is `Test.skip`, and a fixture bug is `unwrap`, which panics in the test's own process.

An expected error needs no helper, because `Result` answers the question as a value and `assert` renders it:

```koja
test "rejects malformed input"
  assert Base.decode64("Zm9v!GFy") == Result.Err(Base.Error.InvalidCharacter("!"))
end
```

`Test.skip` ends the test as skipped with a reason. It is a call from the body, so the condition runs on every run. A known failure is `try Test.skip("#214: returns the wrong sign")` as the first line. The summary lists every skip, which keeps it from being forgotten.

```koja
test "round-trips through a live database"
  if System.get_env("DATABASE_URL").none?()
    try Test.skip("DATABASE_URL is not set")
  end
  # ...
end
```

### Panics

`Test.crashes` takes a closure, runs it in a child process, and returns `true` on an abnormal exit. A body that returns is `false`. A body that returns a `Result.Err` is also `false`, because an error on the channel is not a crash.

```koja
test "rejects an index past the end"
  assert Test.crashes(() -> list.get(5).unwrap())
end
```

A panic in the test body itself is contained the same way. The runner reports that test as crashed with the panic message and continues with the next one.

### Running Tests

`koja test` runs on the interpreter by default and compiles through LLVM when the project declares a C extern the interpreter cannot resolve. `--backend {interpreter,llvm}` picks one explicitly.

| Flag                | Effect                                                                       |
| ------------------- | ---------------------------------------------------------------------------- |
| `--reporter <name>` | `dots` (default), `trace`, or `json`                                         |
| `--trace`           | Same as `--reporter trace`, a group header and one line per test with timing |
| `--out <path>`      | Write the `json` stream to a file instead of stderr                          |
| `--timeout <ms>`    | Deadline per test, default 60000. A test that misses it is killed            |

The `dots` and `trace` reporters follow the compiler's diagnostics style, so `--diagnostics`, `KOJA_DIAGNOSTICS`, `--no-color`, and `NO_COLOR` apply. The pretty style draws the source snippet above. The short style prints one line per failure:

```
test/stack_test.koja:23:12: failure: assert popped == 3 (left: 2, right: 3)
```

The `json` reporter writes one event per line for CI and editors. Its shapes are part of the `Test` package's public surface.

The exit status is 1 when any test fails, crashes, or times out, and 0 otherwise. Skipped tests do not affect it.

---

## Annotations

An annotation is `@name` with an optional payload, placed before a
declaration. Payloads are strings (single-line `"..."` or multiline
`"""..."""`, interchangeable) or the literal `false`. By convention,
annotations that carry prose (`@deprecated`, `@doc`) use the multiline form,
and short labels like `@link` library names stay on one line.

The FFI annotations `@extern` and `@link` are covered in [C FFI](#c-ffi).

`@test` was removed in 0.20. The compiler points an old annotation at its
replacement, the [`test` block](#testing).

### `@deprecated`

Marks a declaration as deprecated. Every use produces a compile warning:

```koja
@deprecated """
Use `checksum32` instead. It handles inputs longer than 64 KiB.
"""
def checksum(data: Binary) -> Int32
  # ...
end
```

```
warning: `checksum` is deprecated: Use `checksum32` instead. It handles inputs longer than 64 KiB.
```

The message is required and should tell the caller what to use instead. Bare
`@deprecated` is a compile error.

`@deprecated` is accepted on functions (top-level, inline, and `impl`/`extend`
members), structs, enums, constants, type aliases, and protocols, including
`priv` declarations. Warnings fire at every resolved use site (calls, type
positions, construction, patterns, constant reads). Reading a constant a
deprecated type owns, such as `Old.ZERO`, warns for the type. Warnings do not
fire inside the deprecated declaration itself, inside a declaration nested in
it, or inside `impl`/`extend` blocks whose target is deprecated, so
deprecating a type does not flag its own functions or constants.

### `@experimental`

Marks a declaration as unstable. It stays documented and callable, and
every use produces a compile warning:

```koja
@experimental """
The export record shape is not final.
"""
struct Trace.Export
  # ...
end
```

```
warning: `Trace.Export` is experimental and may change in a later release. The export record shape is not final. (hint: set `experimental = true` under `[project]` in koja.toml to accept this)
```

The message is optional. Bare `@experimental` warns with the fixed sentence
alone. This differs from `@deprecated`, where the message must name the
replacement. An empty message is a compile error.

`@experimental` is accepted on the same declarations as `@deprecated` and
suppresses warnings at the same places, inside the tagged declaration and
inside `impl`/`extend` blocks whose target is tagged. A declaration can carry
both tags, and a use then produces both warnings.

A package accepts experimental declarations with `experimental = true` under
`[project]` in its `koja.toml`. The flag silences the warning in that
package's own files only. A dependency's flag does not cover the project, and
the project's flag does not cover a dependency. Scripts and single files have
no manifest and always warn.

`@experimental` and `@doc false` do not combine. `@doc false` hides a
declaration from the docs, which is the marker for an internal you do not
want others to depend on. `@experimental` keeps the declaration in the docs
with a callout and warns at each use. Putting both on one declaration is a
compile error.

### `@doc`

Documents a function, struct, or enum:

```koja
@doc """
Adds two integers.
"""
def add(a: Int32, b: Int32) -> Int32
  a + b
end
```

`@doc false` excludes an item from generated documentation. Use it on a
public declaration that exists for another package's benefit and that you do
not want others to depend on. It is a documentation convention, not a
compiler wall. To publish an unstable declaration with a warning instead of
hiding it, use [`@experimental`](#experimental).

`@doc` on a `priv` declaration is a compile error, since private items never appear in generated documentation.

Doc strings support Markdown and are rendered by `koja doc`.

---

## C FFI

Koja can call C functions via the `@extern "C"` annotation. FFI declarations live on structs (types are namespaces). No `unsafe` keyword. Safety is the wrapper author's responsibility.

### Declaring Extern Functions

`@extern "C"` on a function marks it as a C declaration. `@link "libname"` tells the linker which library provides the symbol (`-l libname`). Extern functions live inside structs, which serve as namespaces.

```koja
struct FFI
  @extern "C" @link "mylib"
  def add_numbers(a: Int32, b: Int32) -> Int32

  @extern "C" @link "mylib"
  def fill_buffer(buf: CPtr<Int32>, count: Int32, value: Int32)
end

result = FFI.add_numbers(3, 4)
result.print()
```

Extern functions have no body. Parameter and return types must be FFI-compatible: explicit-width primitives (`Int32`, `UInt8`, `Float32`, etc.), `Bool`, `CPtr<T>`, or `()`. Extern functions can coexist with normal Koja functions in the same struct. Use `priv def` on the extern declarations and expose safe public wrappers.

Both backends call extern functions. The compiled binary links the `@link` library with `-l`, and the interpreter loads it as a shared library and calls the symbol through libffi (see [Execution Backend](#execution-backend)).

A `Float32` / `Float64` value returned by an extern call is checked at the call site. A NaN or infinity handed back by C panics with an `ArithmeticError` (`non-finite float returned by <name>`), keeping the finite-only float invariant intact across the FFI boundary (see [Arithmetic Faults](#arithmetic-faults)). `CPtr<Float32>.read()` and `CPtr<Float64>.read()` apply the same check (`non-finite float read by CPtr.read`), so a NaN in a C-filled buffer cannot enter a `Float` either.

Declare C return types at their true width and let [numeric widening](#numeric-widening) do the rest. A C `int` bound as `Int32` flows directly into `Int` contexts with correct sign extension, so negative error codes survive the trip. Reading a C `int` as `Int` would zero-extend the upper 32 bits and corrupt negative values.

### Symbol Naming

When the C symbol name differs from the Koja function name, use `@link "lib:symbol"` to specify the C symbol after a colon:

```koja
struct Crypto
  @extern "C" @link "crypto:EVP_sha256"
  priv def evp_sha256 -> CPtr<UInt8>

  @extern "C" @link "crypto:SHA256"
  priv def sha256_raw(data: CPtr<UInt8>, len: Int64, out: CPtr<UInt8>)
    -> CPtr<UInt8>
end
```

`@link "crypto"` (without a colon) uses the Koja function name as the C symbol. `@link "crypto:SHA256"` links to the C symbol `SHA256` while the Koja function name is `sha256_raw`. This keeps all Koja function names in proper `snake_case` regardless of the C library's naming conventions.

### `CPtr<T>`

A raw C pointer type. `Copy` semantics (just a machine word). No ownership tracking. The compiler will not auto-free memory behind a `CPtr<T>`.

```koja
struct CPtr<T>
  def null -> CPtr<T>
  def alloc(count: Int) -> CPtr<T>
  def free(self)
  def offset(self, n: Int) -> CPtr<T>
  def read(self) -> T
  def write(self, value: T)
  def null?(self) -> Bool
  def address(self) -> Int
end
```

`alloc` and `free` use C's `malloc` and `free`. All functions are compiler intrinsics. `address` returns the raw address as an `Int` bit pattern (0 for null). `CPtr<T>` implements `Debug` by rendering that address as 16 hex digits: `ptr.format()` gives `CPtr(0x00006000023a4f10)` and a null pointer gives `CPtr(0x0)`. `==` on two pointers compares their addresses, not the pointed-to values.

```koja
buf: CPtr<Int32> = CPtr.alloc(4)
buf.write(42)
buf.read().print()
buf.free()

null_ptr: CPtr<Int32> = CPtr.null()
null_ptr.null?().print()
```

Type annotations on the variable drive generic inference for static functions like `CPtr.alloc()` and `CPtr.null()`. In a comparison the other operand supplies the type, so `p == CPtr.null()` needs no annotation.

`CPtr<UInt8>` additionally provides the two ways to get a pointer to a `Binary`'s bytes:

- `CPtr.borrow(bytes: Binary) -> CPtr<UInt8>`: zero-cost view of the binary's payload. The result cannot be bound to a variable, returned, or stored. It may only be consumed within the statement that borrows it (as a call argument or chained receiver), where the source `Binary` is guaranteed to be live.
- `CPtr.copy(bytes: Binary) -> CPtr<UInt8>`: malloc'd owned copy of the bytes. Nameable like any value. The caller frees it. Use this when a C API retains the pointer past the call.

```koja
digest: CPtr<UInt8> = CPtr.alloc(32)
FFI.blake3_hash(CPtr.borrow(data), data.byte_size(), digest) # fine

p = CPtr.borrow(data) # compile error: a borrowed pointer cannot be bound
owned = CPtr.copy(data) # owned copy, free it when C is done
```

### `CString`

A pointer-and-length descriptor for a null-terminated C string. It does
not encode ownership. `String.to_cstring()` allocates owned memory, while
`CPtr<UInt8>.to_cstring()` wraps an existing pointer without allocating.

```koja
struct CString
  ptr: CPtr<UInt8>
  len: Int
end

enum CString.ConversionError
  InteriorNul
  InvalidLength
  InvalidUTF8
  NullPointer
end
```

Convert between Koja strings and C strings:

```koja
name = "hello"
cs = name.to_cstring().unwrap()
cs.len.print()

back = cs.to_string().unwrap()
(back == name).print()

cs.free()
```

`String.to_cstring() -> CString ! CString.ConversionError`
allocates a null-terminated copy via `malloc` and rejects `String`
values containing U+0000 with `InteriorNul`.
`CString.to_string() -> String ! CString.ConversionError` copies
exactly `len` bytes and rejects invalid lengths, pointers, and UTF-8.
It does not consume or free the C buffer. Call `free()` only when the
descriptor owns malloc-compatible storage.

### Passing Pointers to C

`CPtr<T>` is accepted in `@extern "C"` signatures, enabling pointer-passing FFI:

```koja
struct FFI
  @extern "C" @link "mylib"
  def fill_array(buf: CPtr<Int32>, count: Int32, value: Int32)

  @extern "C" @link "mylib"
  def sum_array(buf: CPtr<Int32>, count: Int32) -> Int32
end

buf: CPtr<Int32> = CPtr.alloc(4)
FFI.fill_array(buf, 4, 10)
total = FFI.sum_array(buf, 4)
total.print()
buf.free()
```

For string-accepting C functions, pass `cs.ptr` (the `CPtr<UInt8>`) and `cs.len`:

```koja
cs = "hello".to_cstring().unwrap()
FFI.some_c_function(cs.ptr, cs.len)
cs.free()
```

For byte-accepting C functions, borrow a pointer to the `Binary` at the call site:

```koja
FFI.consume_bytes(CPtr.borrow(data), data.byte_size())
```

Pointers passed to C are valid for the duration of the call. A C function that keeps the pointer past the call needs `CPtr.copy` (an owned copy the caller frees).

---

## Standard Library

The following types and functions are available in every file with no alias needed.

### `Kernel`

Core runtime operations.

#### `Kernel.exit(code: Int)`

Terminates the process immediately with the given exit code. `0` indicates success, and any non-zero value indicates failure. Never returns, so a match arm or function body may end in `Kernel.exit(...)` regardless of the type the surrounding code expects.

```koja
Kernel.exit(0)
```

#### `Kernel.panic(message: String)`

Aborts the process with the given message and a symbolicated stack trace. Never returns. Used internally by `unwrap()` on `Option.None` and `Result.Err`.

```koja
Kernel.panic("something went wrong")
```

### `Option<T>`

```koja
enum Option<T>
  Some(T)
  None
end
```

Functions: `unwrap()`, `or(default)`, `or_err(error)`, `some?()`, `none?()`, `map((T -> U))`, `then((T -> Option<U>))`.

`or_err(error)` bridges to `Result`: `Some(v)` becomes `Ok(v)` and `None` becomes `Err(error)`, ready for [`try`](#try).

```koja
x = Option.Some(42)
x.unwrap().print() # 42
x.or(0).print() # 42
x.some?().print() # true

y: Option<Int> = Option.None
y.or(99).print() # 99

mapped = x.map((v: Int) -> v * 10)
mapped.unwrap().print() # 420
```

### `Result<T, E>`

```koja
enum Result<T, E>
  Ok(T)
  Err(E)
end
```

Functions: `unwrap()`, `or(default)`, `ok?()`, `err?()`, `ok()`, `err()`, `map((T -> U))`, `map_err((E -> F))`.

```koja
ok: Result<Int32, Int32> = Result.Ok(42)
ok.unwrap().print() # 42

err: Result<Int32, Int32> = Result.Err(1)
err.or(99).print() # 99
```

For unwrap-or-propagate control flow, prefer `try` / `fail` / `rescue` over combinator chains. See [Error Handling](#error-handling).

### `Range`

An inclusive range with `start` and `stop` endpoints.

```koja
struct Range
  start: Int
  stop: Int
end
```

Used by `String.slice` for substring extraction:

```koja
greeting = "hello world"
hello = greeting.slice(Range{start: 0, stop: 4})
hello.print() # "hello"
```

### `List<T>`

Dynamically-sized, heap-backed collection. Compiler intrinsic backed by C's `malloc`/`realloc`/`free`.

```koja
list: List<Int32> = List.new()
list = list.append(10)
list = list.append(20)

list.length().print() # 2
list.get(0).unwrap().print() # 10
list.empty?().print() # false
```

`append` returns a new list with the element added (rebind with `list = list.append(x)`). The original is unchanged. `get` returns `Option<T>` (`None` for out-of-bounds).

Functions:

- `new() -> List<T>`: creates an empty list.
- `append(self, item: T) -> List<T>`: appends an element.
- `last(self) -> Option<T>`: returns the last element, or `None` if empty.
- `length(self) -> Int`: returns the number of elements.
- `get(self, index: Int) -> Option<T>`: returns the element at `index`, or `None` if out of bounds.
- `empty?(self) -> Bool`: returns `true` if the list has no elements.
- `map(self, f: (T -> U)) -> List<U>`: returns a new list with `f` applied to each element.
- `filter(self, f: (T -> Bool)) -> List<T>`: returns elements for which `f` returns `true`.
- `any?(self, f: (T -> Bool)) -> Bool`: returns `true` if `f` returns `true` for at least one element.
- `all?(self, f: (T -> Bool)) -> Bool`: returns `true` if `f` returns `true` for every element. Returns `true` for an empty list.
- `pop(self) -> (Option<T>, List<T>)`: returns the last element and remaining list.

```koja
nums = [1, 2, 3, 4, 5]
doubled = nums.map((n: Int) -> n * 2)
evens = nums.filter((n: Int) -> n % 2 == 0)
has_big = nums.any?((n: Int) -> n > 3)
all_pos = nums.all?((n: Int) -> n > 0)
```

`==` compares lists element by element. Two lists are equal when they have the same length and the elements at each index are equal. The conformance is conditional (`impl Equality for List<T: Equality>`), and since every Koja type implements `Equality`, every list is comparable.

List literals (`[a, b, c]`) are backed by the `ListLiteral<T>` protocol. See [Literal Protocols](#literal-protocols).

### `Map<K, V>`

A generic hash map. Keys must implement `Hash` and `Equality`, and the compiler checks this bound. Uses open addressing with linear probing.

```koja
m: Map<String, Int> = Map.new()
m = m.put("a", 1)
m = m.put("b", 2)

m.get("a").unwrap().print() # 1
m.has?("b").print() # true
m.length().print() # 2

for (key, value) in m
  "#{key}: #{value}".print()
end
```

Functions:

- `new() -> Map<K, V>`: creates an empty map.
- `put(self, key: K, value: V) -> Map<K, V>`: inserts or updates a key-value pair.
- `get(self, key: K) -> Option<V>`: returns `Option.Some(value)` if the key exists, `Option.None` otherwise.
- `has?(self, key: K) -> Bool`: returns `true` if the key exists.
- `remove(self, key: K) -> Map<K, V>`: removes the entry for the key. Returns the map unchanged if the key is absent.
- `length(self) -> Int`: returns the number of entries.
- `empty?(self) -> Bool`: returns `true` if the map has no entries.

`for` yields `(K, V)` entries. Iteration order is unspecified.

`==` compares maps by key and value. Insertion order does not affect equality.

Map literals (`[key: value, ...]`) are backed by the `MapLiteral<K, V>` protocol. See [Literal Protocols](#literal-protocols).

### `Set<T>`

A generic hash set of unique elements. Elements must implement `Hash` and `Equality`, and the compiler checks this bound. Uses open addressing with linear probing.

```koja
s: Set<Int> = Set.new()
s = s.insert(1)
s = s.insert(2)
s = s.insert(1)

s.length().print() # 2
s.has?(1).print() # true

for item in s
  item.print()
end
```

Functions:

- `new() -> Set<T>`: creates an empty set.
- `insert(self, item: T) -> Set<T>`: adds an element. Returns unchanged if already present.
- `has?(self, item: T) -> Bool`: returns `true` if the element exists.
- `remove(self, item: T) -> Set<T>`: removes the element. Returns unchanged if absent.
- `length(self) -> Int`: returns the number of elements.
- `empty?(self) -> Bool`: returns `true` if the set has no elements.

`for` yields each element once. Iteration order is unspecified.

`==` compares sets by membership. Insertion order does not affect equality.

`Set<T>` implements `ListLiteral<T>`, so list literal syntax constructs a set when the target type is `Set<T>`:

```koja
names: Set<String> = ["alice", "bob", "alice"] # Set with 2 elements
```

### String Functions

`String` implements `Enumeration<String, Int>`, so `for` iterates Unicode characters:

```koja
for c in "hello"
  c.print()
end
```

Functions:

- `length(self) -> Int`: returns the number of Unicode codepoints.
- `get(self, index: Int) -> Option<String>`: returns the single-character string at the given index, or `None` if out of bounds.
- `alpha?(self) -> Bool`: returns `true` if the string contains only ASCII alphabetic characters (a-z, A-Z).
- `at(self, index: Int) -> Option<String>`: alias for `get`.
- `byte_length(self) -> Int`: returns the number of bytes in the UTF-8 encoding.
- `codepoints(self) -> List<String>`: returns each Unicode codepoint as a single-character string in a list.
- `contains?(self, other: String) -> Bool`: returns `true` if the string contains `other` as a substring.
- `digit?(self) -> Bool`: returns `true` if the string contains only numeric characters (`0`-`9`).
- `downcase(self) -> String`: returns a copy with ASCII uppercase letters converted to lowercase.
- `empty?(self) -> Bool`: returns `true` if the string has zero length.
- `ends_with?(self, suffix: String) -> Bool`: returns `true` if the string ends with `suffix`.
- `graphemes(self) -> List<String>`: returns each grapheme cluster as a string in a list. Currently equivalent to `codepoints()`.
- `join(parts: List<String>, separator: String) -> String`: static. Joins a list of strings with `separator` between each element.
- `replace(self, old: String, new: String) -> String`: replaces all occurrences of `old` with `new`.
- `reverse(self) -> String`: returns a copy with the codepoints in reverse order.
- `slice(self, range: Range) -> String`: returns a substring spanning the given inclusive range of character indices. Clamps out-of-bounds endpoints.
- `split(self, separator: String) -> List<String>`: splits on each occurrence of `separator`. An empty separator splits into individual characters.
- `starts_with?(self, prefix: String) -> Bool`: returns `true` if the string starts with `prefix`.
- `to_binary(self) -> Binary`: zero-cost conversion to `Binary` (every valid UTF-8 string is a valid byte sequence).
- `to_float(self) -> Float ! NumericConversionError`: parses the string as a 64-bit float (see [Parsing](#parsing)).
- `to_int(self) -> Int ! NumericConversionError`: parses the string as a 64-bit signed integer (see [Parsing](#parsing)).
- `trim(self) -> String`: returns a copy with leading and trailing whitespace removed.
- `trim_end(self) -> String`: returns a copy with trailing whitespace removed.
- `trim_start(self) -> String`: returns a copy with leading whitespace removed.
- `upcase(self) -> String`: returns a copy with ASCII lowercase letters converted to uppercase.
- `whitespace?(self) -> Bool`: returns `true` if the string contains only whitespace characters (space, `\n`, `\r`, `\t`).

```koja
s = "hello world"
s.length().print() # 11
s.get(0).unwrap().print() # "h"
s.contains?("world").print() # true
s.starts_with?("hello").print() # true
s.split(" ").length().print() # 2
s.upcase().print() # "HELLO WORLD"
s.slice(Range{start: 0, stop: 4}).print() # "hello"
"  hello  ".trim().print() # "hello"
```

`String` also implements `Equality` (content comparison via `==`) and `Hash` (FNV-1a).

### Binary and Bits

`Binary` represents an arbitrary byte sequence. `Bits` represents an arbitrary bit sequence. Both are heap-backed value types (copied by reference-counted share like `String`).

#### Literals

Binary and bitstring literals use `<<>>` syntax with comma-separated segments:

```koja
header = <<0x48, 0x65, 0x6C, 0x6C, 0x6F>>
wide = <<0x0102::16>>
le = <<0x0102::16 little>>
neg = <<-1::8 signed>>
msg = <<0x01, port::16>>
```

Segment modifiers: `::N` (bit width), `::N byte` (byte width), `signed`/`unsigned`, `big`/`little`, type annotations (`: Float32`, `: Int16`). Byte-aligned totals produce `Binary`, non-byte-aligned produce `Bits`. String literals can appear as segments for protocol framing.

`Binary`-typed values splice their bytes into the literal, so a framed message builds in one expression. A bare segment is a splice whenever its value is `Binary`-typed. `payload: Binary` spells it out explicitly. Splices take no width or endianness modifiers, and the fixed-width segments around a splice must total whole bytes:

```koja
frame = <<0x51, (payload.byte_size() + 4)::32, payload>>
```

#### Pattern Matching

Binary patterns destructure byte sequences in `match`:

```koja
match packet
  <<tag::8, length::16, rest: Binary>> -> handle(tag, rest)
  _ -> "no match".print()
end
```

Greedy rest capture with `rest: Binary` consumes all remaining bytes. Patterns that don't match the data length fall through to the next arm.

Float-extract segments (`x: Float32` in a pattern) are not supported yet. When they land, a segment decoding to NaN or infinity will fail the match and fall through to the next arm, Erlang-style, preserving the finite-only float invariant (see [Arithmetic Faults](#arithmetic-faults)).

#### Functions

- `at(self, index: Int) -> Option<Int>`: returns the byte at `index` as an `Int` in `0..255`, or `Option.None` out of bounds.
- `byte_size(self) -> Int`: returns the number of bytes.
- `find(self, needle: Binary, from: Int) -> Option<Int>`: returns the byte offset of the first occurrence of `needle` at or after byte offset `from`, or `Option.None` when there is no match. An empty needle matches at `from`.
- `slice(self, range: Range) -> Binary`: copies the inclusive byte range `[start, stop]`. Endpoints clamp to the binary's bounds.
- `to_bits(self) -> Bits`: zero-cost widening from bytes to bits.
- `to_string(self) -> String ! String.ConversionError`: attempts to interpret bytes as UTF-8, failing with `InvalidUTF8` when decoding fails.

`Binary` implements `Equality` (length plus byte comparison, so `a == b` works) and `Hash`, making it usable as a `Map` key or `Set` element. Its `Debug` rendering is the byte-list form `<<83, 0, 0, 0, 4>>`, truncated with a trailing `...` past 64 bytes.

`Bits` functions:

- `bit_size(self) -> Int`: returns the number of bits.
- `byte_at(self, index: Int) -> Option<Int>`: returns storage byte `index` as an `Int` in `0..255`, or `Option.None` out of bounds. Bytes hold bits MSB-first with zeroed trailing padding, and the bitstring occupies `ceil(bit_size / 8)` bytes.

`Bits` also implements `Equality` (bit length plus bit comparison) and `Hash`, so it works as a `Map` key or `Set` element. Its `Debug` rendering is the round-trippable literal form: whole bytes as decimals, then any trailing partial byte as `value::width`, e.g. `<<72, 101, 5::3>>`. Truncation past 64 bytes matches `Binary`.

#### Conversion Functions

- `String.to_binary(self) -> Binary`: zero-cost widening from UTF-8 string to bytes.
- `CPtr<UInt8>.to_binary(self, len: Int) -> Binary`: creates a `Binary` by copying `len` bytes from the pointer. The pointer is not freed. A negative length panics.
- `Bits.to_binary(self) -> Binary ! String`: narrows bits to bytes. Fails if the bit length is not divisible by 8.

```koja
bin = "hello".to_binary()
bits = bin.to_bits()
roundtrip = bits.to_binary().unwrap().to_string().unwrap()
roundtrip.print() # "hello"
```

### File I/O

Three error domains cover I/O. `IO.Error` is a failure on an open stream, `File.Error` is a failure on a path, and `Socket.Error` is a failure in connection setup. A function fails with the domain of the failure, so `File.open` fails with `File.Error` and a read on the descriptor it returned fails with `IO.Error`.

- `IO.Error`: `BrokenPipe`, `Closed`, `ConnectionReset`, `Interrupted`, `TimedOut`, `Unknown(Int)`.
- `File.Error`: `AlreadyExists`, `DirectoryNotEmpty`, `InvalidPath`, `IsDirectory`, `NotDirectory`, `NotFound`, `PermissionDenied`, `Unknown(Int)`.

#### `IO.Reader<E>` and `IO.Writer<E>`

The stream protocols. Each is generic in `E`, the error its implementor fails with, so the protocol does not need one enum wide enough for every stream. `IO.Descriptor` implements `IO.Reader<IO.Error>` and `TCPSocket` implements `IO.Reader<IO.Error | TLSError>`, and a caller sees the TLS cause by name. A type that implements `read` gets `read_string` and `read_line` from the protocol, and a type that implements `write` gets `write_all`. Each method takes an options struct as its last parameter with an all-default value, so a call names only what it changes.

- `IO.Reader.read(self, count: Int, options: IO.Reader.Options = IO.Reader.Options{}) -> Binary ! E`: reads up to `count` bytes. An empty `Binary` is end of input.
- `IO.Reader.read_string(self, count: Int, options) -> String ! E | String.ConversionError`: reads up to `count` bytes and decodes them as UTF-8.
- `IO.Reader.read_line(self, options) -> Option<String> ! E | String.ConversionError`: reads up to and drops the next newline. `Option.None` at end of input.
- `IO.Writer.write(self, data: Binary | String, options: IO.Writer.Options = IO.Writer.Options{}) -> Int ! E`: writes data and returns the byte count written, which can be less than the size of `data`. A call with data writes at least one byte or fails.
- `IO.Writer.write_all(self, data: Binary | String, options) ! E`: writes all of `data`. It calls `write` until the destination has accepted every byte. `options.timeout` bounds each `write`, not the whole call, and a failure can come after some bytes are written.

`IO.Reader.Options` and `IO.Writer.Options` each hold `timeout: Option<Duration>`, `Option.None` by default. A read or write that waits past its timeout fails with `IO.Error.TimedOut`.

A call site never writes `E`. A bound names it, and the bound's error is what the generic body fails with.

```koja
line = try socket.read_line(IO.Reader.Options{timeout: Option.Some(limit)})

def drain<S: IO.Reader<IO.Error>>(source: S) -> Int ! IO.Error
  bytes = try source.read(4096)
  bytes.byte_size()
end
```

#### `IO.Descriptor`

An open file descriptor. `File.open` returns one for a file, `STDIN`, `STDOUT`, and `STDERR` name the standard streams, and the socket types wrap one. `IO.Descriptor` implements `IO.Reader<IO.Error>` and `IO.Writer<IO.Error>`, and every operation on an open descriptor fails with `IO.Error`. `raw` is the integer the operating system knows the descriptor by.

```koja
struct IO.Descriptor
  raw: Int32
end
```

Functions:

- `read`, `read_string`, `read_line`, `write`, and `write_all` as the protocols define them.
- `close(self) ! IO.Error`: closes the descriptor. A later read or write fails with `IO.Error.Closed`.

Three functions are for processes that drive a descriptor directly. Reads and writes wait for readiness on their own, so most code never calls them. Each takes an `IO.Descriptor.Interest`, `Readable` or `Writable`.

- `block(self, interest: IO.Descriptor.Interest, timeout: Option<Duration> = Option.None) -> Bool`: suspends the current process until the descriptor is ready or `timeout` passes. Returns `true` when the wait ended on the timeout.
- `watch(self, interest: IO.Descriptor.Interest)`: registers the descriptor for one `IO.Ready` message to the mailbox of the current process. The registration fires once, so call `watch` again after each message.
- `unwatch(self)`: removes the registration.

`IO.Ready` is the message `watch` produces, `Read(IO.Descriptor)`, `Write(IO.Descriptor)`, or `Error(IO.Descriptor)`. A process that handles it names it in its message union, as `impl Process<App, AppMsg | IO.Ready, String>`. `TCPServer` is the stdlib process that works this way, and its owner sees `TCPServer.Event` instead.

#### `File`

Operations on paths. Each function names a file or directory by its path and fails with `File.Error`. `open` returns the `IO.Descriptor` for the file, and from there reads, writes, and `close` are `IO.Descriptor` methods that fail with `IO.Error`. `File` has no instance methods.

Functions:

- `File.open(path: String, mode: File.Mode) -> IO.Descriptor ! File.Error`: opens a file with the given mode (`File.Mode.Read`, `File.Mode.Write`, `File.Mode.Append`).
- `File.read(path: String) -> String ! File.Error | IO.Error | String.ConversionError`: reads an entire file as UTF-8 text (opens, reads, closes).
- `File.read_binary(path: String) -> Binary ! File.Error | IO.Error`: reads an entire file as bytes.
- `File.write(path: String, content: Binary | String) ! File.Error | IO.Error`: writes text or bytes (creates or truncates).
- `File.exists?(path: String) -> Bool`: returns true if a file or directory exists at the path.
- `File.dir?(path: String) -> Bool`: returns true only for directories (`exists?` covers both).
- `File.regular?(path: String) -> Bool`: returns true only for regular files. A symbolic link counts as the file it points to.
- `File.delete(path: String) ! File.Error`: deletes a file.
- `File.rename(source: String, destination: String) ! File.Error`: renames (moves) a file.
- `File.mkdir(path: String) ! File.Error`: creates a single directory, erroring if the parent is missing or the path already exists.
- `File.mkdir_p(path: String) ! File.Error`: creates a directory and any missing parents (like `mkdir -p`), succeeding if it already exists.
- `File.rmdir(path: String) ! File.Error`: removes an empty directory.
- `File.rm_rf(path: String) ! File.Error`: removes a file, or a directory with all its contents (like `rm -rf`). It removes a symbolic link and does not follow it, and it succeeds if the path does not exist.
- `File.ls(path: String) -> List<String> ! File.Error`: returns the names in a directory, in byte order. A name is not a full path, and a name that is not valid UTF-8 is left out.

```koja
content = try File.read("config.txt")
content.print()

log = try File.open("app.log", File.Mode.Append)
_ = try log.write("started\n")
try log.close()
```

### Environment

- `System.env() -> Map<String, String>`: returns a copy of every environment variable. A variable whose name or value is not valid UTF-8 is left out.
- `System.get_env(key: String) -> Option<String>`: returns a UTF-8 host value or `Option.None` when absent.
- `System.set_env(key: String, value: String)`: sets a UTF-8 environment value.

`System.get_env` and `System.set_env` panic when a key or value contains U+0000.
`System.get_env` also panics if the host value is not valid UTF-8.

### Commands

`System.Command` is a program to run as a child of this program. `run` starts the child, suspends the calling process until the child exits, and returns a `System.Command.Output`. Other processes keep running during the wait.

```koja
struct System.Command
  args: List<String> = []
  cwd: Option<String> = Option.None
  env: Option<Map<String, String>> = Option.None
  program: String
  timeout: Option<Duration> = Option.None
end

struct System.Command.Output
  exit_code: Int
  stderr: Binary
  stdout: Binary
end
```

```koja
output = try System.Command{program: "git", args: ["status", "--short"]}.run()
output.exit_code.print() # 0
```

`program` is a path, or a name that the child finds through its `PATH`. `args` reach the program as written. No shell reads them, so a space or a `$` in an argument needs no quoting. The child reads end of input from stdin, and `run` captures stdout and stderr apart.

A non-zero exit is a value, not an error. `exit_code` holds it, and `success?()` is `true` for 0. A child that a signal killed has an `exit_code` of 128 plus the signal number.

`cwd` and `env` default to the values of this program. An `env` map is the whole environment of the child, and an empty map is an empty environment. Start from `System.env()` to change one variable.

```koja
clone = System.Command{
  args: ["clone", url, directory],
  env: Option.Some(System.env().remove("DATABASE_URL")),
  program: "git",
  timeout: Option.Some(Duration.new(5, Duration.Unit.Minutes)),
}

output = try clone.run()
```

`timeout` bounds the run, and `Option.None` sets no bound. A negative `timeout` behaves as zero. When it passes, the runtime kills the child and every program in its process group, and `run` fails with `TimedOut`. That variant carries the output the child wrote before the kill.

`run` fails with `System.Command.Error`.

- `Interrupted` means a system message arrived during the wait. The runtime kills the child.
- `InvalidArgument` means `program`, an argument, `cwd`, or an `env` entry holds a NUL byte, or an `env` name is empty or holds `=`.
- `InvalidDirectory` means `cwd` is missing or is not a directory.
- `NotFound` means no program has that path or name.
- `PermissionDenied` means the operating system refused to run the program.
- `TimedOut(System.Command.Output)` means the timeout passed.
- `Unknown(Int)` carries the raw OS errno of a cause outside the mapped set.

A child that starts its own children and then exits can leave them with its stdout or stderr open. With no `timeout`, `run` then waits until they exit too.

### Runtime

Read-only process metrics. See [Runtime Observability](#runtime-observability) for the semantics and the overload contract.

- `Runtime.process_count() -> Int`: live processes.
- `Runtime.process_count(state: Process.State) -> Int`: live processes in one lifecycle state.
- `Runtime.scheduler_count() -> Int`: scheduler threads that run processes.
- `Runtime.mailbox_depth() -> Int`: the calling process's queued message count.
- `pid.state() -> Option<Process.State>`: one process's lifecycle state, `Option.None` when dead or unknown.
- `pid.mailbox_depth() -> Option<Int>`: one process's queued message count, `Option.None` when dead or unknown.

### Trace

Closure-scoped spans over `Process.context`. See [Tracing](#tracing) for the semantics. `Trace` and its types are [`@experimental`](#experimental) and can change in a later release.

- `Trace.root<R>(name: String, work: (Trace.Span -> R)) -> R` and `Trace.root<R>(name, options: Trace.RootOptions, work) -> R`: runs `work` in a span at a trace boundary. Starts a new sampled trace without a parent, continues `options.parent` otherwise. Ignores the context the process carries.
- `Trace.RootOptions{kind: Trace.SpanKind = Internal, parent: Option<Trace.Parent> = Option.None}`: how a root opens.
- `Trace.span<R>(name: String, work: (Trace.Span -> R)) -> R` and `Trace.span<R>(name, kind, work)`: runs `work` in a child span of the calling process's context. `Internal` when `kind` is omitted.
- `Trace.current() -> Process.Context`: the calling process's context, the same as `Process.context()`.
- `Trace.Parent{sampled: Bool, span: Int, trace_hi: Int, trace_lo: Int}`: a parent decoded off the wire. `Trace.Parent.new(trace_id: Binary, span_id: Binary, sampled: Bool) -> Trace.Parent ! Trace.Error` is the constructor, and `trace_id(self) -> Binary` and `span_id(self) -> Binary` give the ids back as bytes. `Trace.Error` is `InvalidSpanId` or `InvalidTraceId` when an id is not 8 or 16 bytes.
- `Trace.Span`: the handle inside a closure. `attribute(self, key: String, value: Trace.Attribute)`, `status(self, status: Trace.Status)`, `recording?(self) -> Bool`.
- `Trace.SpanRecord{attributes: Map<String, Trace.Attribute>, context: Process.Context, ended_at: Timestamp, kind: Trace.SpanKind, name: String, parent_span_id: Option<Binary>, started_at: Timestamp, status: Trace.Status}`: a finished span.
- `Trace.Attribute{value: Bool | Float | Int | String}`: a span attribute. Literals convert where a `Trace.Attribute` is expected. `Trace.Attribute.from(value)` wraps a variable.
- `Trace.SpanKind`: `Client`, `Internal`, `Server`. `Trace.Status`: `Error(String)`, `Ok`, `Unset`.
- `Trace.Export.pop() -> Option<Trace.SpanRecord>`: the oldest finished span, for exporter packages. `Trace.Export.dropped() -> Int`: records a full queue has refused.

### Log

Structured records with a per-process configuration. See [Logging](#logging) for the semantics. `Log` and its types are [`@experimental`](#experimental) and can change in a later release.

- `Log.debug(message: String, attributes: Map<String, Log.Attribute> = [:])`, `Log.info`, `Log.warn`, `Log.error`, `Log.trace`: writes one record at that level through the calling process's handlers. Returns before the record is built when the level is below the floor.
- `Log.configure(config: Log.Config)`: installs the configuration in the calling process. Processes spawned after the call start with a copy.
- `Log.with(attributes: Map<String, Log.Attribute>) -> Log.Logger`: a logger that merges `attributes` into every record. `Log.Logger` has the five level functions and `with(self, attributes)` for a narrower logger. An attribute named at the call wins.
- `Log.Config{handlers: List<(Log.Record -> ! Log.Error)>, level: Log.Level = Info}`: the handlers that take each record and the level floor.
- `Log.Level`: `Trace`, `Debug`, `Info`, `Warn`, `Error`. `at_least?(self, floor) -> Bool`, `parse(text: String) -> Log.Level ! Log.Level.ParseError`, `to_string(self) -> String`. `parse` reads a name in any letter case and fails with `Unknown(text)` for anything else.
- `Log.Record{attributes: Map<String, Log.Attribute>, context: Process.Context, level: Log.Level, message: String, timestamp: Timestamp}`: one emitted record. `context` is the calling process's context at the time of the call.
- `Log.Attribute{value: Bool | Float | Int | String}`: a record attribute. Literals convert where a `Log.Attribute` is expected. `Log.Attribute.from(value)` wraps a variable, and `to_string(self)` renders the value.
- `Log.Handler`: a protocol with `handle_log(self, record: Log.Record) ! Log.Error` and a default `to_fn(self) -> (Log.Record -> ! Log.Error)` that closes over the handler for a `Log.Config`.
- `Log.Error`: `Closed`, `Failed(String)`, `Write(IO.Error)`. `message(self) -> String` names the cause. `Log` drops a failing handler for the rest of that emit and writes one `Warn` record through the handlers that remain.
- `Log.Formatter<T>`: a protocol with `format_log(self, record: Log.Record) -> T`.
- `Log.Text`: a `Log.Formatter<String>` that writes `2026-09-21T14:13:20.123456Z INFO swept 12 rows job=cleaner`. The timestamp is UTC in RFC 3339 form and the attributes follow as `key=value` pairs.
- `Log.Stdout<F: Log.Formatter<String>>`: a `Log.Handler` built with `Log.Stdout.new(formatter)` that writes each rendered record to stdout. The default configuration is `Log.Stdout.new(Log.Text{})` at `Info`.
- `Log.Capture`: a collector process for tests. `Log.Capture.start() -> Log.Capture` spawns it, `handler(self)` returns the fn to put in a `Log.Config`, and `take(self) -> List<Log.Record>` returns every record so far and clears the collector.

### Time

Three structs. `Duration` is a span, `Instant` is a point on the monotonic clock, and `Timestamp` is a point on the wall clock. Elapsed time in the running process comes from `Instant`, never from two `Timestamp` reads, because the wall clock can jump.

- `Duration{unit: Duration.Unit, value: Int}`: `new(value, unit)`, `to_hours`, `to_minutes`, `to_seconds`, `to_milliseconds`, `to_microseconds`, `to_nanoseconds`, `plus`, `minus`, `zero?`. `Duration.Unit` is an enum of those six units, each of fixed length. `new` stores the caller's number and unit as given, so `Duration.new(30, Duration.Unit.Seconds)` holds `30` and `Seconds`. A `to_*` accessor truncates toward zero when it moves to a coarser unit and traps when the span does not fit `Int` at a finer one. `plus` and `minus` return the finer of the two units. Two durations are equal when they cover the same span, so one second equals `1_000` milliseconds.
- `Instant{nanoseconds: Int}`: `now`, `elapsed`, `since(earlier)` (zero when `earlier` is later), `plus(Duration)`, `minus(Duration)`. The field counts nanoseconds from an anchor fixed in this process. It has no epoch, means nothing to another process, and is not a timestamp.
- `Timestamp{since_epoch: Duration}`: `new(value, unit)`, `now`, `plus(Duration)`, `minus(Duration)`, `since(earlier)`. A `Duration` from the Unix epoch. `new` stores the caller's value and unit as given, so nothing is truncated on the way in, and `now` reads the clock in microseconds. Every conversion out is a `Duration` accessor on the field: `t.since_epoch.to_seconds()` is Unix time in seconds. Two timestamps are equal when they name the same moment, whatever their units.

```koja
started = Instant.now()
work()
IO.puts("took #{started.elapsed().to_milliseconds()}ms")

created_at = Timestamp.now()
expires_at = Timestamp.new(claims.exp, Duration.Unit.Seconds)
timeout = Duration.new(30, Duration.Unit.Seconds)
```

`Duration` writes its own `equals?` so the comparison crosses units. `Instant` and `Timestamp` derive `Equality`, and `Timestamp` inherits the cross-unit comparison through its field. All three derive `Debug`. None has an ordering yet.

The calendar types answer the other two questions about a moment, what the clock and calendar showed and what they showed in a given place. `Date`, `Time`, and `LocalDateTime` are civil values with no zone. `DateTime` is a `Timestamp` viewed in a `TimeZone`. A constructed civil value is always valid, since `Date.new` and `Time.new` check every field, and the year runs from 0 to 9999.

- `Date{day: Int, month: Int, year: Int}`: `new(year, month, day) ! Date.Error`, `at(time)`, `day_of_week`, `day_of_year`, `days_in_month`, `leap_year?`, `plus_days`, `plus_months`, `plus_years`, `from_epoch_days`, `to_epoch_days`, and the constant `Date.UNIX_EPOCH`. `plus_months` clamps to the last day of the target month, so January 31 plus one month is February 28 or 29. `Weekday` is an enum from `Monday` to `Sunday` with `iso_number`.
- `Time{hour: Int, microsecond: Int, minute: Int, second: Int}`: `new(hour, minute, second, microsecond = 0) ! Time.Error`, `since_midnight() -> Duration`, `after_midnight(Duration)`, and the constant `Time.MIDNIGHT`. Microsecond precision, since `Timestamp.now` reads microseconds. `after_midnight` wraps at 24 hours and truncates nanoseconds.
- `LocalDateTime{date: Date, time: Time}`: `in_zone(zone) -> TimeZone.Resolution`, `plus_days`, `plus_months`. A clock reading with no zone, what a database `timestamp` column holds.
- `TimeZone`: an enum with `UTC`, `Fixed(TimeZone.Offset)`, and `Named(TimeZone.Rules)`. `identifier`, `offset_at(timestamp)`. `TimeZone.Offset{seconds: Int}` is a distance from UTC within -18:00..+18:00, built with `new(seconds) ! TimeZone.Offset.Error`, with the constant `TimeZone.Offset.UTC`.
- `TimeZone.Rules`: the data behind a named zone, `{final: TimeZone.Rule, identifier: String, initial: TimeZone.Offset, transitions: List<TimeZone.Transition>}`. A `TimeZone.Transition{at: Timestamp, offset: TimeZone.Offset}` holds from `at` until the next one. `TimeZone.Rule{daylight: Option<TimeZone.Rule.Daylight>, standard: TimeZone.Offset}` covers the years after the last transition, with `TimeZone.Rule.Point{month, week, weekday, seconds}` as the POSIX `Mm.w.d/time` form. The stdlib evaluates the rules and ships no data. The `koja-lang/tz` package embeds the IANA database and returns a `Named` zone from `TZ.zone("America/Chicago")`.
- `TimeZone.Resolution`: `Unique(DateTime)`, `Gap(DateTime, DateTime)`, or `Ambiguous(DateTime, DateTime)`, returned wherever a civil time is placed in a zone. `compatible()` picks the answer most callers want, `earlier()` and `later()` pick a side, and `unique() ! TimeZone.Error` fails unless there was one answer. A `match` that forgets an arm does not compile. `UTC` and `Fixed` always resolve to `Unique`. A `Named` zone reports its skipped hour as `Gap` and its repeated hour as `Ambiguous`.
- `DateTime{timestamp: Timestamp, zone: TimeZone}`: `now(zone)`, `date`, `time`, `local`, `offset`, `in_zone`, `to_utc`, `plus(Duration)`, `minus(Duration)`, `since(earlier)`, `plus_days -> TimeZone.Resolution`, `plus_months -> TimeZone.Resolution`. Nothing is cached, so `date` and `time` compute from the two fields. Two values are equal when they name the same instant in the same zone. `plus` is exact and moves the timestamp. `plus_days` is calendar arithmetic and keeps the clock time.

Text goes through a format protocol per type, `Date.Format`, `Time.Format`, `LocalDateTime.Format`, and `DateTime.Format`. Each type has `to_string(format = ISO8601.Extended)` and `parse(text, format = ISO8601.Extended)`, which forward to the protocol, so the common case names no format. `ISO8601` is the stdlib format, an enum whose `Extended` variant writes `2026-09-16T17:39:00Z` and whose `Basic` variant writes `20260916T173900Z`. A `DateTime` in `Extended` form is RFC 3339. A parse fails with the field's error, `Date.Error.InvalidDay(30)`, when a field is out of range, and with `Malformed(text)` for any other shape.

```koja
created_at = Timestamp.now()
shown = DateTime{timestamp: created_at, zone: TimeZone.UTC}
json = shown.to_string()
back = try DateTime.parse(json)
assert back.timestamp == created_at

birthday = try Date.parse(form.field("birthday"))
compact = birthday.to_string(ISO8601.Basic)
```

### Console I/O

`IO` is the I/O namespace. Its own functions are the console, and the descriptor type `IO.Descriptor`, the stream protocols `IO.Reader` and `IO.Writer`, the stream error `IO.Error`, and the readiness message `IO.Ready` nest under it. `STDIN`, `STDOUT`, and `STDERR` are `IO.Descriptor` constants for direct access.

Functions:

- `IO.puts(message: String)`: writes to stdout with a trailing newline.
- `IO.warn(message: String)`: writes to stderr with a trailing newline.
- `IO.write(message: String)`: writes to stdout without a trailing newline.
- `IO.gets(prompt: String) -> Option<String> ! IO.Error | String.ConversionError`: prints `prompt` and reads one line from stdin without its newline. `Option.None` at end of input.

```koja
IO.puts("hello")
match try IO.gets("What is your name? ")
  Option.Some(name) -> IO.puts("Hello, #{name}!")
  Option.None -> IO.puts("Goodbye.")
end
```

### Parsing

Static functions on `Int` and `Float` for parsing strings:

- `Int.parse(input: String) -> Int ! NumericConversionError`: parses a string as a 64-bit signed integer.
- `Float.parse(input: String) -> Float ! NumericConversionError`: parses a string as a 64-bit float.

Failures distinguish malformed text from values that don't fit: `NumericConversionError.InvalidFormat` for text that isn't a number, `NumericConversionError.OutOfRange` for a well-formed number outside the target's range (an integer overflowing 64 bits, or a float magnitude like `1e999` that would round to infinity). Only finite floats parse. There is no literal syntax for infinities or NaN. This is the same error enum the checked narrowing functions use (see [Numeric Widening](#numeric-widening)).

```koja
x = Int.parse("42").unwrap()
x.print() # 42

y = Float.parse("3.14").unwrap()
y.print() # 3.14

match Int.parse("99999999999999999999")
  Result.Ok(_) -> ()
  Result.Err(e) -> e.print() # OutOfRange
end
```

### `URI`

An RFC 3986 URI, parsed into its components. Fields hold the encoded (wire-form) text exactly as it appears in the URI. Every URI has a path (possibly empty), so `path` is not optional:

```koja
struct URI
  fragment: Option<String>
  host: Option<String>
  path: String
  port: Option<Int>
  query: Option<String>
  scheme: Option<String>
  userinfo: Option<String>
end
```

Functions:

- `URI.parse(input: String) -> URI ! URI.Error`: parses and validates an absolute or relative URI. The scheme is lowercased, and a known scheme's default port fills `port` when the input has none. Errors carry the offending part of the input.
- `to_string(self) -> String`: reassembles the URI, omitting the port when it equals the scheme's default.
- `URI.encode(input: String) -> String`: percent-encodes every character that is neither reserved nor unreserved.
- `URI.decode(input: String) -> String ! URI.Error`: percent-unescapes, rejecting malformed `%XX` sequences and invalid UTF-8.
- `URI.default_port(scheme: String) -> Option<Int>`: the well-known port for a scheme (`"https"` gives `443`), or `Option.None`.

`URI` implements `Equality` (component-wise) and `Debug` (`format` renders the assembled URI string, so interpolation produces the URL).

```koja
uri = URI.parse("https://example.com/pkg?v=1").unwrap()
uri.host.unwrap().print() # "example.com"
uri.port.unwrap().print() # 443
"fetching #{uri}".print() # "fetching https://example.com/pkg?v=1"

URI.encode("put it+й").print() # "put%20it+%D0%B9"
```

### `Base`

RFC 4648 encoding and decoding: base16 (hex), base64, and url-safe base64. Encoders accept either a `String` (encoded as its UTF-8 bytes) or a `Binary`, and return the encoded text. Decoders take a `String` and return the decoded bytes, or a `Base.Error` (`InvalidCharacter` with the offending character, `InvalidLength`, or `InvalidPadding`).

- `Base.encode16(data: Binary | String) -> String`: lowercase hex, two characters per byte.
- `Base.decode16(text: String) -> Binary ! Base.Error`: accepts both cases.
- `Base.encode64(data: Binary | String) -> String`: standard `+/` alphabet, padded with `=`.
- `Base.decode64(text: String) -> Binary ! Base.Error`
- `Base.url_encode64(data: Binary | String) -> String`: url-safe `-_` alphabet, padded with `=`.
- `Base.url_decode64(text: String) -> Binary ! Base.Error`

Base64 decoders accept both padded and unpadded input, but `=` may only appear as final padding:

```koja
Base.encode64("foobar").print() # "Zm9vYmFy"
Base.decode64("Zm9vYg==").unwrap().print() # <<102, 111, 111, 98>>
Base.decode64("Zm9vYg").unwrap().print() # <<102, 111, 111, 98>>
Base.encode16(<<0, 15, 255>>).print() # "000fff"
Base.url_encode64(<<251, 239>>).print() # "--8="
```

### `Checksum`

Checksums detect accidental corruption in binary data. They do not provide cryptographic authentication.

- `Checksum.crc32(data: Binary) -> UInt32`: computes CRC-32/ISO-HDLC.
- `Checksum.crc32c(data: Binary) -> UInt32`: computes CRC-32/ISCSI, also known as CRC-32C or Castagnoli.

```koja
Checksum.crc32("123456789".to_binary()) == 0xCBF43926
Checksum.crc32c("123456789".to_binary()) == 0xE3069283
```

### JSON package

`JSON.Value` is a JSON value, a union of one type for each kind of value:

```koja
type Value = Null | Bool | Number | String | List<Value> | Object
```

`Bool`, `String`, and `List` are the Koja types. A JSON array is a `List<JSON.Value>`, so every `List` function works on it. The other three belong to the package:

- `JSON.Null` has one value, the constant `JSON.NULL`.
- `JSON.Number` holds the number as JSON writes it, in its `text` field.
- `JSON.Object` holds its `entries`, a `List<(String, JSON.Value)>`. It keeps entry order and duplicate names.

A literal builds a value in a position that expects one. A map literal builds an object, a list literal builds a list of values, and a number literal builds a number:

```koja
payload: JSON.Value = [
  "name": "Koja",
  "active": true,
  "scores": [10, 20, 30],
  "owner": JSON.NULL
]
```

A variable needs no conversion when its type is one of the six, so a `String`, a `Bool`, a `List<JSON.Value>`, or another `JSON.Value` goes in as it is. An `Int` or a `Float` is not one of the six, so call `to_json()` on it:

```koja
count = 3
name = "Koja"
tags: List<JSON.Value> = ["fast", "small"]
payload: JSON.Value = ["name": name, "count": count.to_json(), "tags": tags]
```

To read a value, `match` with a typed binding for each type the code accepts. `JSON.get(value, key)` returns the value of a key as an `Option<JSON.Value>`. It returns `None` when the value is not an object or has no such key, and the last entry when a key occurs more than one time. `Object.get(key)` does the same for a `JSON.Object`.

```koja
match JSON.get(payload, "name")
  Option.Some(name: String) when not name.empty?() -> name
  _ -> fail "name is required"
end
```

An array arrives as a list, so the arm binds the list itself:

```koja
match JSON.get(payload, "tags")
  Option.Some(tags: List<JSON.Value>) -> tags.length()
  _ -> 0
end
```

`JSON.decode` checks a number against the JSON grammar and keeps its text, so it loses no digit. The code that reads the number picks the type:

- `number.to_int()` returns `Int ! NumericConversionError`. A number with a fraction of zero is an integer, so `1.0` gives `1` and `1e2` gives `100`. It fails with `InvalidFormat` for `1.5`, the same as `"1.5".to_int()`, and with `OutOfRange` for an integer that does not fit in 64 bits.
- `number.to_float()` returns `Float ! NumericConversionError`. It gives the nearest float, and fails with `OutOfRange` when the magnitude is too large.

Two numbers are equal when they have the same value, so a decoded `1` equals a decoded `1.0`.

`JSON.Encoding` converts a type to `JSON.Value` through `to_json`. `Bool`, `Int`, `Float`, `String`, `List<T: JSON.Encoding>`, and the three package types conform, so `JSON.Value` conforms too.

```koja
struct Point
  x: Int
  y: Int
end

impl JSON.Encoding for Point
  def to_json(self) -> JSON.Value
    ["x": self.x.to_json(), "y": self.y.to_json()]
  end
end

text = JSON.encode(Point{x: 3, y: 4})
pretty = JSON.encode(payload, JSON.EncodeOptions{pretty?: true})
decoded = JSON.decode(text)
```

`JSON.encode` accepts an optional `JSON.EncodeOptions` argument. The `pretty?: Bool = false` field selects indented output, as in `JSON.encode(value, JSON.EncodeOptions{pretty?: true})`.

`JSON.decode` returns `JSON.Value ! String`. Typed decoding is not part of this API.

### `Path`

POSIX path manipulation, modeled on Elixir's `Path`. All functions are pure string operations except `expand`, which reads the current working directory and `HOME`. None of them touch the file system, so `..` resolution is lexical and assumes no symlinks.

- `Path.absolute?(path: String) -> Bool`: `true` when the path starts with `/`.
- `Path.basename(path: String) -> String`: last component, ignoring a trailing slash. The root `/` has an empty basename.
- `Path.dirname(path: String) -> String`: directory component. A path without a separator gives `.`, and a trailing slash counts as a separator (`"foo/bar/"` gives `"foo/bar"`).
- `Path.extname(path: String) -> String`: extension of the last component including the dot, or `""`. A leading-dot file such as `.gitignore` has no extension.
- `Path.rootname(path: String) -> String`: the path with its extension stripped.
- `Path.join(parts: List<String>) -> String`: joins segments, collapsing duplicate separators and stripping a trailing slash. Empty segments are skipped, and an empty list gives `""`.
- `Path.split(path: String) -> List<String>`: path components. An absolute path's first component is `"/"`, and `""` gives an empty list.
- `Path.expand(path: String) -> String`: absolute path with `.` and `..` resolved. A leading `~` or `~/` expands to `HOME` (left literal when unset), and relative paths resolve against the working directory.
- `Path.relative_to(path: String, base: String) -> String`: path from `base` to `path`. Two relative paths give a minimal path that may walk up with `..`, two absolute paths only strip a shared prefix, and `path` is returned (normalized) when `base` is not a prefix or the kinds are mixed.

```koja
Path.join(["/usr", "local/", "bin"]).print() # "/usr/local/bin"
Path.extname("archive.tar.gz").print() # ".gz"
Path.expand("/foo/bar/../baz").print() # "/foo/baz"
Path.split("/foo/bar").print() # ["/", "foo", "bar"]
Path.relative_to("tmp/foo/bar", "tmp/bat").print() # "../foo/bar"
```

### `Enumeration<T, Cursor>` Protocol

```koja
protocol Enumeration<T, Cursor>
  def cursor(self) -> Cursor

  def next(self, cursor: Cursor) -> Option<(T, Cursor)>
end
```

Any type that implements `Enumeration<T, Cursor>` can be used with `for`. `List`, `String`, `Range`, `Map`, and `Set` conform.

`cursor` returns the initial traversal state. `next` returns an element and the next cursor, or `None` when traversal ends.

The source remains unchanged. Cursor types are implementation details, and callers must not interpret opaque cursors.

### `Equality` Protocol

```koja
protocol Equality
  def equals?(self, other: Self) -> Bool
end
```

Powers the `==` and `!=` operators. Every Koja type implements it. Primitives compare by value, collections compare element-wise, and structs and enums compare field by field through the derived implementation unless the type writes its own `equals?`.

Two function values are equal when they come from the same named function or closure expression and their captured values are equal. `&f/1 == &f/1` is `true`, and two closures created by the same `fn` expression compare their captures with `==`. Two closure expressions at different source locations are never equal, even when their text is identical, since the compiler never merges distinct expressions.

```koja
def make_adder(n: Int) -> (Int -> Int)
  adder = fn (x: Int) -> x + n end
  adder
end

make_adder(1) == make_adder(1) # true
make_adder(1) == make_adder(2) # false, captures differ
```

Two union values are equal when they carry the same member and the payloads are equal. `Cat{name: "x"} == Dog{name: "x"}` is `false` under `type Pet = Cat | Dog`.

Functions implement `Equality` but not `Hash`, so `f.hash()` is a compile error. A union implements `Hash` when every member does, so it works as a `Map` key or `Set` element.

### `Hash` Protocol

```koja
protocol Hash
  def hash(self) -> Int
end
```

Required for keys in `Map<K, V>` and elements in `Set<T>`. Implemented for all numeric types, `Bool`, `String`, `Binary`, and `Bits`. Integers use SplitMix64, and strings and binaries use FNV-1a.

### `Bitwise` Protocol

```koja
protocol Bitwise
  def band(self, other: Self) -> Self

  def bor(self, other: Self) -> Self

  def bxor(self, other: Self) -> Self

  def bnot(self) -> Self

  def bsl(self, n: Int) -> Self

  def bsr(self, n: Int) -> Self
end
```

Bitwise operations are functions rather than symbolic operators. Koja reserves `<<`/`>>` for binary literals, `|` for union types, and `&` for protocol composition in trait bounds. All integer types implement `Bitwise`.

`bsl` and `bsr` panic when the shift count is negative or at least the receiver's bit width (`1.bsl(64)` on an `Int`), matching the [arithmetic fault](#arithmetic-faults) contract. The other four operations never fault.

```koja
flags = 0b1010
(flags.band(0b1100)).print() # 8  (0b1000)
flags.bor(0b0001).print() # 11 (0b1011)
1.bsl(4).print() # 16
16.bsr(4).print() # 1
```

### `Debug` Protocol

```koja
protocol Debug
  def format(self) -> String

  def print(self) # default: IO.puts(self.format())

  def inspect(self) -> Self # default: prints, then returns self
end
```

`format` returns a round-trippable string representation of the value. `print` writes that string to stdout (via `IO.puts`) and returns `()`. `inspect` is the chainable variant. It prints and returns `self`, useful for tap-style debugging in the middle of an expression. The compiler auto-derives `Debug` for all types: primitives via intrinsics, enums as `VariantName` or `VariantName(payload)`, structs as `TypeName{field: value, ...}`. Generic types derive the same full field-by-field body as concrete ones. Fields whose type the derive does not render (`CPtr<T>`, function values) render as a literal `"..."` placeholder, though `CPtr<T>` itself has a real `Debug` impl that shows its hex address when formatted directly. Implementing `format` is enough to get `print` and `inspect` for free. Custom implementations can override the derived one via `impl Debug for MyType`.

`Debug.format` for `String` is round-trippable. It wraps the contents in double quotes and escapes `\`, `"`, `\n`, `\r`, `\t`. That means `.print()` shows top-level strings quoted, and aggregates render their `String` fields quoted too:

```koja
p = Point{x: 1, y: 2}
p.print() # Point{x: 1, y: 2}
"point is #{p}".print() # "point is Point{x: 1, y: 2}"
"n = #{42}".print() # "n = 42"
"hello".print() # "hello"
User{name: "alice"}.print() # User{name: "alice"}
```

For raw, unquoted output use `IO.puts` directly (it writes its `String` argument verbatim and adds a newline):

```koja
IO.puts("hello") # hello
IO.puts(p.format()) # Point{x: 1, y: 2}
```

### Literal Protocols

Literal protocols let custom types opt into contextual literal syntax. A conversion applies only to a literal expression, not to a variable or another expression.

Scalar protocols receive the canonical literal value and return `Self`:

```koja
protocol BoolLiteral
  def from_bool(value: Bool) -> Self
end

protocol IntLiteral
  def from_int(value: Int) -> Self
end

protocol FloatLiteral
  def from_float(value: Float) -> Self
end

protocol StringLiteral
  def from_string(value: String) -> Self
end
```

Negated numeric literals and interpolated strings also use these protocols. Sized numeric literal fitting stays separate, so `x: UInt8 = 4` still materializes a `UInt8` directly.

**`ListLiteral<T>`**: the compiler builds a `List<T>` from `[a, b, c]` and passes it to `from_list`:

```koja
protocol ListLiteral<T>
  def from_list(list: List<T>) -> Self
end
```

`List<T>` and `Set<T>` implement `ListLiteral<T>`.

**`MapLiteral<K, V>`**: the compiler passes `[k: v, ...]` as an ordered list of entry tuples:

```koja
protocol MapLiteral<K, V>
  def from_entries(entries: List<(K, V)>) -> Self
end
```

Entry order and duplicate keys remain available to the conformer. The default `Map<K, V>` carrier still lowers directly to `Map.new().put(...)` without an intermediate entry list.

Collection element, key, and value types come from the selected conformance. A non-generic type can therefore implement `ListLiteral<Item>` or `MapLiteral<Key, Value>`.

Each entry of a list or map literal flows into the element, key, or value type the way an argument flows into a parameter. A member widens into a union, and a numeric literal takes a sized type:

```koja
mixed: List<Int | String> = [1, "a"]
bytes: List<UInt8> = [1, 2, 3]
```

When the expected type is a union, a literal builds one member of it. See [Union Types](#union-types).

---

## Tooling

| Command       | Description                                      |
| ------------- | ------------------------------------------------ |
| `koja new`    | Scaffold a new project directory                 |
| `koja build`  | Compile to a native binary via LLVM              |
| `koja run`    | Build and execute in one step                    |
| `koja check`  | Type check without compiling                     |
| `koja test`   | Run the project's `test` blocks                  |
| `koja tasks`  | List tasks from the project, deps, and toolchain |
| `koja deps`   | Fetch and inspect dependencies (`get`, `update`) |
| `koja format` | Opinionated code formatter (`--check` for CI)    |
| `koja doc`    | Generate HTML docs, or print one symbol's doc    |
| `koja lex`    | Dump tokens                                      |
| `koja parse`  | Dump AST                                         |

### Project Selection

Project-aware commands use the `koja.toml` in the current working directory by default. Use the global `-S, --project <directory>` option to select another project:

```sh
koja run -S ../my_app
koja test --project ../my_app
```

The selector controls the manifest, sources, dependencies, build directory, default documentation output, and diagnostic paths. It does not change the command or launched program working directory. Relative file operations in the program still use the caller's working directory.

The selector works with project-mode `build`, `check`, `run`, `shell`, `test`, `tasks`, `deps`, `format`, and `doc` commands. Do not combine it with a standalone source file or explicit `format` paths.

### Execution Backend

`koja run` executes through the interpreter by default for fast startup. Pass `--backend=llvm`, or any code generation flag such as `--release`, to compile a native binary and run that instead. `koja build` always compiles.

The interpreter runs `@extern "C"` functions too. After lowering, the driver resolves every extern the program declares. A symbol with a built-in handler uses it. Any other symbol is looked up through the dynamic loader, first as `lib<name>.dylib` or `lib<name>.so` for its `@link` library under the project root (or the script's directory), then on the loader's own search path, then in the running process, which covers libc and libm. When every symbol resolves, the program runs on the interpreter and each foreign call goes through libffi with the declared signature. When one does not resolve, a bare `koja run` compiles through LLVM instead, so an FFI project always runs. Pass `--backend=interpreter` to force the interpreter, and the driver lists every extern it could not resolve.

A static archive (`.a`) cannot be loaded at run time, so a project that ships only one compiles through LLVM. Build the library as a shared library next to the archive to run it on the interpreter.

### Documentation

`koja doc` generates an HTML tree for the project, its dependencies, and the standard library (`--project-only` skips the last two). Outside a project it documents the standard library alone. `koja doc serve` generates and hosts the tree locally.

`koja doc <symbol>` prints one symbol's doc to the terminal as plain markdown: `koja doc List.append`, `koja doc Process.MonitorRef`. `koja doc search <query>` lists every symbol whose name or documentation contains the query, and renders the full doc when the query is an exact name.

### Target CPU

Compiled binaries target a portable baseline for the build architecture, so a binary built on one machine runs on any other machine of the same architecture. The baseline is `x86-64-v2` on x86_64 and `generic` on aarch64. Two builds of the same commit produce the same instruction set.

Pass `--target-cpu native` to `koja build` or `koja run` to use every instruction the build machine supports. The binary is then only guaranteed to run on that machine.

```sh
koja build --release --target-cpu native
```

### Project Scaffolding

`koja new <path>` creates a project directory with the following structure:

```
my_app/
  .gitignore
  AGENTS.md
  koja.toml
  src/
    app.koja
  test/
    app_test.koja
```

`src/app.koja` holds a `greet` function and the `App` process entry. `test/app_test.koja` holds one `test` block that asserts on `greet`, so `koja test` passes from the first command. `AGENTS.md` is a short guide to the language and the CLI for coding agents.

The directory is created as typed. The package name is the last path segment in snake_case, so `koja new my_app`, `koja new my-app`, and `koja new MyApp` all scaffold package `my_app` with namespace `MyApp`. A nested path like `koja new projects/my-app` creates the intermediate directories.

The `koja.toml` file defines the project configuration:

```toml
[project]
entry = "App"
koja = "0.17"
name = "my_app"
version = "0.1.0"
```

Fields:

- `name`: package identity, lowercase snake_case (used as the binary output name and the dependency key).
- `namespace`: PascalCase name code uses for qualified access. Optional, derived from `name` when omitted (`my_app` -> `MyApp`).
- `version`: semantic version string.
- `entry`: the type implementing `Process` that the program starts (required for `build`/`run`).
- `src`: source directories (default `["src"]`).
- `test`: test directories (default `["test"]`).
- `koja`: minimum compiler version, e.g. `koja = "0.17.0"`. A bare version, no operators. An older compiler refuses the package (and any package depending on it) with an error naming both versions.
- `experimental`: `true` accepts [`@experimental`](#experimental) declarations in this package's own files without a warning (default `false`). Each package in the graph sets its own flag.

A `[dependencies]` table declares path and git dependencies (see [Dependencies](#dependencies)), and a `[tasks]` table exports custom CLI tasks (see [Custom Tasks](#custom-tasks)).

### Custom Tasks

A package exports CLI tasks in its `koja.toml`, mapping a task name to a type implementing the `Koja.Task` protocol. Task names are prefixed with the package's `name`, so who provides a task is always visible and names never collide across the dependency graph:

```toml
[tasks]
"postgres.migrate" = "Migrate"
```

The type's `run` receives everything after `--` on the command line. Failing (via `fail` or a propagated `try`) prints the error to stderr and exits non-zero:

```koja
struct Migrate
end

impl Koja.Task for Migrate
  def run(args: List<String>) ! String
    IO.puts("running migrations")
  end
end
```

Tasks run with `koja run <task.name> [-- args]` and are invocable from any project that depends on the exporting package. `koja tasks` lists every task in scope:

```
$ koja tasks
koja.new
myapp.seed
postgres.migrate
$ koja run postgres.migrate -- --dry-run
```

`Koja.Task` lives in the qualified `Koja` stdlib package, the toolchain's API surface. Like `koja test`, task runs execute through the standard `Process` pipeline: the driver synthesizes a process entry that calls the task type's `run` with the arguments.

The toolchain exports its own tasks through the `Koja` package, so they are in scope everywhere -- even outside a project. `koja new` is an alias for `koja run koja.new`.

### Language Server (LSP)

Real-time diagnostics, document formatting, hover (type signatures + `@doc`), and go-to-definition. Integrates with VS Code / Cursor via a bundled extension.

### Formatter

Zero-config, opinionated. `koja format` reformats in place (the whole project with no arguments, like `mix format`), and `koja format --check` exits non-zero if formatting differs. The formatter handles escape re-encoding for round-trip correctness and preserves annotations.
