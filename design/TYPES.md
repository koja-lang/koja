# Type System Design

This document records the durable shape of Koja's type system. It describes
identity, composition, and dispatch rather than repeating syntax. See
[LANGUAGE.md](../LANGUAGE.md) for the current language and [GAPS.md](GAPS.md)
for known limitations.

## Foundations

Koja is statically typed. Type checking seals every expression with its
resolved type before IR lowering begins. Both backends consume that same sealed
program, so they cannot reinterpret source-level typing decisions.

The type system follows four principles.

- Named data types are nominal.
- Anonymous data types are structural.
- Every value follows the same value-semantics rules.
- Protocol dispatch is static through monomorphization.

## Products

Product types combine values that exist together.

### Structs

A `struct` is a named nominal product. Two structs with identical fields remain
different types. Structs define API boundaries, carry documentation, and may
own inline functions.

Fields participate in value semantics. Reading a field leaves the containing
struct usable. Updating a field produces a new independent value and rebinds
the target.

### Anonymous tuples

An anonymous tuple is a structural positional product with arity two or
greater. Its identity is the ordered sequence of element types. Field names are
intentionally absent. Code uses destructuring when it needs the elements.

Tuples are appropriate for local plumbing and multiple return values. A value
that needs durable field names or functions should be a struct.

The unit type `()` is the empty product. Koja has no one-element tuple.

### Anonymous records

Anonymous records are committed for 0.16 but are not implemented yet. They
complete the product model with a structural named shape.

Record identity is determined by field names and field types, independent of
declaration site or field order. Records are intended for lightweight boundary
data such as decoded JSON and query results. They do not define functions. A
shape that owns behavior or represents a stable domain concept should remain a
struct.

The record design must preserve explicit boundary conversion. Naming policies
such as camel case or snake case belong to encoders and boundary libraries,
not structural type identity.

## Sums

An `enum` is a named nominal sum. Its variants define the complete set of cases
and may carry payloads.

A union type is an anonymous structural sum written from its member types. A
named `type` declaration may give that union a stable name without changing its
member-based semantics. Values widen into a compatible union explicitly in the
sealed program, and pattern matching must remain exhaustive.
[UNIONS.md](UNIONS.md) holds the full model for unions.

A literal in a union position builds one member, and the choice is static.
The member that is the literal's default type wins. Without it, the single
member that conforms to the literal's protocol receives the literal. Two
conforming members is an error, never a guess. A union therefore needs no
literal conformance of its own, which it could not hold anyway, because a
union owns no functions.

## Functions and closures

Named functions and closures share function types. A closure captures values
by value, using the same copy rules as arguments and assignments. Function
types describe parameter and return types without exposing whether a callable
has an environment.

Short closures rely on context for their parameter types and their return
type. Stored closures use the explicit block form so their complete type is
visible.

## Generics and protocols

Generics are monomorphized. Each concrete instantiation is checked and lowered
without runtime type erasure.

Protocols define behavior rather than data identity. Bounds constrain generic
parameters, and protocol calls resolve statically. Koja has no dynamic protocol
objects or vtable-based dispatch.

A union satisfies a bound when every member does and the protocol dispatches
on the receiver alone. Every function must take `self` and name `Self` in no
other position. The tag of the receiver is the one thing that picks a member
impl, so a static function has nothing to read, a `Self` parameter could hold
a different member, and a `Self` result would differ by arm. The call lowers
to a closed switch over the members, which is a `match` the compiler writes,
not a vtable. A direct call on a union value stays an error. The bound is the
place where the program states that every member must conform.

`Self` names the implementing type inside protocol and implementation
contexts. Direct functions belong to type declarations or `extend` blocks.
Protocol conformance uses `impl Protocol for Type`.

## Type inference

Koja infers types in one direction. The place a value goes has an expected
type, and the checker passes that type down into the value. A value with no
expected type gets its type from its own parts. The checker has no inference
variables, so a later statement never changes the type of an earlier one.

An expected type can have a hole. Take `struct Config<T>` with the field
`create: (-> Result<T, String>)`. In `Config{create: fn -> Result.Ok(7) end}`
the literal has not fixed `T` when the closure resolves, so the closure goes
where `(-> Result<?, String>)` is expected.

Each known part of an expected type reaches the value, and the value fills the
hole. `Result.Ok(7)` reads `String` for `E` from the expected type and gives
`Int` for `T`. A type parameter never takes a type with a hole, so
`Result<List<?>, String>` gives `E` and leaves `T` empty.

Sibling values hint each other in two places. The arms of a `match`, an `if`,
a `cond`, or a `?:` fill the holes of each other, with or without an expected
type. The operands of `==` and `!=` do the same.

### Where a hint stops

An annotation on the binding is the way out at each limit below. Each limit
has a test in `inference_failures.rs` or `bidirectional_inference.rs`, under
`crates/koja-typecheck/tests`.

These positions get no expected type.

- The receiver of a method call, as in `Option.None.unwrap_or(1)`.
- The subject of `match`, `try`, and `rescue`.
- The operands of an arithmetic operator. `sum: Int32 = 1 + 2` is an error.
- A binding with no annotation.

These values see the expected type from outside and do not see each other.

- The fields of one struct literal and the payload values of one variant.
  `Slot{first: 1, second: Option.None}` is an error for `second: Option<T>`.
- The plain arguments of one call.
- Two closure arguments of one call. A closure argument does see the types
  that the plain arguments give.
- A `return` and the last expression of one closure.

These expected types give less than they hold.

- An element type or a value type with a hole gives a list or a map literal no
  hint. `List<Result<?, String>>` gives `[Result.Ok(1)]` nothing.
- A return type with a hole gives no error type to a closure that uses `try`
  or `fail`. The body gives the whole error channel.
- A union with two members of one head, such as
  `Option<Int> | Option<String>`, gives no hint.
- A unit return type does not fix the return type of a closure argument.

A later use never reaches back. `xs = []` is an error even when the next line
appends an `Int`.

These limits follow from the one-direction model. Inference variables would
lift most of them, and no design for them is selected.

## Aliases and package names

The `type` keyword gives a transparent name to any type expression, most
commonly a union. Package `alias` declarations
are file-local shorthands for qualified external types. Neither mechanism
creates a new nominal wrapper, with one exception. A `type` alias of a union
that names itself is a type of its own, because its members cannot be compared
by structure. [UNIONS.md](UNIONS.md) states the rule.

Package qualification is separate from type identity. Files in one package
share a namespace, while external declarations are reached through their
package name.

## Value semantics

All types obey one semantic rule. Bindings, parameters, returns, captures, and
fields are independent values. Heap sharing through reference counting and
copy-on-write is an implementation optimization and cannot be observed as
aliasing.

The complete runtime contract lives in
[MEMORY-MODEL.md](MEMORY-MODEL.md).

## Evolution

New type-system work must preserve the named versus anonymous distinction,
static dispatch, and value semantics. Concrete release commitments belong in
[ROADMAP.md](ROADMAP.md). Compiler gaps and undecided compatibility changes
remain in [GAPS.md](GAPS.md) until a design is selected.
