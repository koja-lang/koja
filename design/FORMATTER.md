# Formatter

`koja format` rewrites source files into one canonical layout. This document
is normative for `koja-fmt`. It defines the contract the formatter must
uphold and the rules that decide layout and comment placement. When the
implementation and this document disagree, the implementation is wrong.

## Contract

1. Output parses. The formatter never writes a file the parser rejects.
2. Output preserves meaning. Formatting changes trivia, never the program.
3. Formatting is idempotent. One pass reaches the fixed point.
4. Output is canonical. Layout variants of the same program converge to one
   output.
5. No comment is lost. Every comment in the input appears in the output.

The corpus tests in `koja-fmt` enforce rules 3 and 4 over the standard
library and the language test suite. Rule 1 is enforced by a property test
that parses the output of formatting random parseable inputs. Rule 5 is
enforced three ways: a corpus test compares comment multisets before and
after formatting, a property test injects comments at random line
boundaries of corpus files, and the printer asserts that the comment
table is empty after printing. Rule 2 has no blanket enforcement yet. A
violation of any rule is a bug, never a judgment call.

## Layout basics

- Lines wrap at 80 columns. Indentation is 2 spaces per level.
- String literals never split. A line that only a string pushes past 80
  columns stays long.
- Broken field lists (constructions, parameter lists, enum struct variants)
  take one field per line and a trailing comma.
- Broken element lists (list, map, set, and tuple literals) take one
  element per line, without a trailing comma. The delimiters sit on their
  own lines.
- Broken segment lists (binary and bits literals) pack as many segments
  per line as fit, without a trailing comma. The delimiters sit on their
  own lines.
- All three stay inline without a trailing comma when they fit. Width
  alone decides. A list that fits collapses, however the author wrote it.
- Binary and bits patterns break like the literals. A segment
  (`value::spec`) is atomic and never splits around its `::`.
- Long operator chains pack operands per line and wrap with a 2 space
  continuation indent. Keyword operators (`and`, `or`) start the
  continuation line. Symbolic operators (`+`, `<>`, comparisons) end the
  previous line. An operand never splits around its operator.
- An assignment whose value renders as a multi-line block (`match`,
  `cond`, `if`, `receive`, a multi-line closure, or a call that contains
  one) breaks after `=` and indents the value 2 spaces. A value that fits
  on one line stays glued, including a call with an inline closure.
- An assigned method chain with two or more continuation calls that
  does not fit on one line also breaks after `=`. The chain then gets
  its own fit check on the next line, and when it still overflows each
  call takes its own line flush with the chain root. Outside an
  assignment the calls hang 2 spaces under the root.
- String interpolation (`#{...}`) renders its expression flat. The
  segment never introduces a line break inside the string.
- Union types pack like symbolic operator chains: `|` ends the line and
  the continuation indents 2 spaces. This applies in type aliases,
  parameter types, and everywhere else a type renders.
- A generic parameter list (`<T: Hash & Equality, U>`) breaks like a
  parameter list: one entry per line inside the angle brackets. An entry
  keeps its bounds on one line.
- A fallible return (`-> T ! E`) stays grouped. When the signature moves
  the tail to a continuation line, the return and error clauses stay on
  that line if they fit. Only the tail's own overflow separates `-> T`
  and `! E` onto 2-space continuation lines.
- A method call on a collection literal breaks the literal's brackets
  first and hugs the call to the closing bracket.
- A zero-parameter signature drops its empty parens: `def name -> X`.
- A closure head with no parameters is `fn ->`. One parameter with no
  type drops its parens, as in `fn x ->`. A type or a second parameter
  keeps them, as in `fn (a, b) ->`.
- A block closure in a call argument prints as a short closure when its
  body is one expression, so `items.map(fn x -> x + 1 end)` becomes
  `items.map(x -> x + 1)`. The block form stays when the closure has a
  comment, or a body that is a block, a heredoc, `fail`, or `assert`.
- A block closure with one statement stays on one line when it fits, as
  in `add = fn (a, b) -> a + b end`.
- Annotation layout (`@extern "C" @link "m"` on one line or two) is the
  author's choice. Both spellings are stable.
- A ternary stays inline when it fits. A broken ternary keeps the
  condition on the head line and gives each branch a continuation line
  that starts with its `?` or `:`, indented 2 spaces. A broken ternary is
  still a line construct, so a trailing comment follows the last branch.
- A `rescue` handler of one statement stays on one line when the whole
  expression fits, as in `port = parse_port(raw) rescue _ -> 8080 end`.
  When it does not fit, `rescue e -> statement end` goes on a
  continuation line, indented 2 spaces. When that line does not fit
  either, the statement goes in a block under the continuation line,
  and `end` lines up with `rescue`.
- A `rescue` handler is a block when it holds two or more statements, a
  comment, an assignment, a block expression, or a call with a block
  closure argument. The head `rescue e ->` stays on the line of the
  subject when it fits, and `end` lines up with the start of the
  statement. When the head does not fit, it goes on a continuation
  line, the body indents under it, and `end` lines up with `rescue`.
- An empty `rescue` handler prints as `rescue _ -> end`.
- A `rescue` block handler that is the whole body of a closure or an arm
  forces the block form of that closure or arm.
- Enum struct variants lay out like struct literals. Braces hug the variant
  name, and short field lists stay on one line.
- Declarations keep source order. The formatter never reorders top-level
  items or the members of a type body, so a `test` block stays where the
  author put it among fields, nested types, and functions.
- The formatter renders through a Wadler-style document algebra. A group
  collapses onto one line when it fits and breaks otherwise.

## Construct shapes

Comment placement follows from a two-way split of constructs.

A **line construct** has no interior. Examples include a struct field, a
`const`, an `alias`, a `type` alias, a protocol method signature, and an
arm written on one line.

A **block construct** has an interior and a terminator (`end` or a closing
delimiter). Examples include function bodies, `struct`/`enum`/`protocol`/
`impl`/`extend` bodies, `match`/`cond`/`receive`, block closures,
`rescue` block handlers, and broken collection literals.

Three refinements:

- **An assignment that breaks after `=` is still a line construct.** The
  break has no terminator, so the assignment has no interior to hold a
  comment between `=` and the value. A broken ternary is the same. The
  value can be a block construct with an interior of its own.
- **Arms classify by authored shape.** A `match`, `cond`, or `receive` arm
  written on one line (`1 -> 10`) is a line construct. An arm whose body
  spans multiple lines is a block. The construct kind does not decide, the
  shape the author wrote decides.
- **A block header is itself a line construct.** A function signature, a
  type declaration header, an arm head, and an `end` line each behave as a
  line construct for comment purposes, even though they open or close a
  block.

## Comment attachment

Before printing, the formatter assigns every comment to an owner slot in
one pass over the AST in source order. The printer consumes slots while it
renders, and an empty table after printing proves no comment was dropped.
Ownership follows four rules:

1. A comment on a construct's last line trails that construct.
2. Any other comment belongs to the innermost block that contains it.
   Inside that block it leads the next sibling child. When no child
   follows, it dangles before the block's terminator.
3. A comment between an annotation and its declaration hoists above the
   annotation.
4. A value never claims a comment that starts before it. Rule 2 places a
   comment between two children of a block. A comment inside one child,
   before the value of that child, leads the child. The child is the
   innermost statement, argument, element, field, parameter, or arm that
   holds the value.

Dangling comments before `else` or `after` render above that keyword at
the keyword's indent. The AST records no span for these keywords, so the
pass locates them in a token stream lexed from the same source.

## Comment rules

1. **A trailing comment stays glued to its line construct.** `x: Int # px`,
   `1 -> 10 # one`, `alias Process.Step # shorthand`, and
   `def f(x: Int) -> Int # doubles x` all keep the comment on that line.
2. **A comment inside a block stays inside that block, where it was
   written.** The formatter never moves a comment across a block boundary in
   either direction. A comment between the last statement and `end` stays in
   the body.
3. **A line that carries a comment never merges with following code.** A
   `#` comment claims the rest of its physical line, so joining code after
   it changes the program. Every collapse decision must check for pending
   comments in the span first. This rule makes comment-corruption bugs
   impossible by construction.
4. **A block that contains a comment never collapses.** This follows from
   rule 3. Collapsing would destroy the block the comment lives in and force
   the comment to re-anchor with a different meaning.

### The authoring idiom

To annotate an inline arm, use a trailing comment. To annotate a block arm,
write the comment inside the block, after the arrow:

```koja
match x
  1 -> 10 # one
  _ ->
    # everything else lands here
    0
end
```

If one arm requires block layout, all sibling arms use block layout. This
rule also applies to `else` in `cond` and `after` in `receive`.

### Boundary cases

**A comment between two arms.** A comment run directly after an arm stays
with that arm. A blank line before the comment run makes it lead the next
arm. Indentation does not change ownership.

```koja
match x
  1 -> 10
  # stays with arm 1

  # leads the wildcard arm
  _ -> 0
end
```

The formatter produces:

```koja
match x
  1 ->
    10
    # stays with arm 1

  # leads the wildcard arm
  _ ->
    0
end
```

**A comment before a block terminator.** It stays inside the block. A
comment between the last arm and `end` must not escape the `match`.

**Header and terminator lines.** A trailing comment on `struct Point`,
`def f -> Int`, or `end` stays on that line. Nothing can follow `end` on its
line, so the placement is always safe.

**Comments inside bracketed constructs.** A comment inside a collection
literal, a construction, a call argument list, or a parameter list keeps
that construct broken (rule 4) and stays with its element. A broken field
list or element list is one item per line, so the comment rides its item.

```koja
nums = [
  1,
  2, # two
  # header values start here
  3
]
```

In a segment list a comment breaks only its own line and packing resumes
after it. A trailing comment ends the packed line after its segment, and a
leading comment takes its own line above the segment that starts the next
packed run. Rule 3 holds because no code follows a comment on its line.

```koja
frame = <<
  1, 2, # two
  3, 4, 5, 6,
  # header values start here
  7, 8
>>
```

**Comments inside patterns.** A comment inside a list, tuple, enum,
struct, or binary pattern anchors to its element the same way, in match
and receive heads, destructuring assignments, and `for` loops. The
container breaks, the arm's `->` and any `when` guard glue to the
closing delimiter, and nested containers anchor their own comments. The
one exception is a comment between or-pattern alternatives. The
alternative list has no per-line layout, so the comment hoists above the
arm.

```koja
match packet
  [
    # version byte
    version,
    flags
  ] -> decode(version, flags)
  _ -> drop()
end
```

**Comments inside wrapped arm heads.** A comment before the final physical
line of a wrapped `match`, `cond`, or `receive` head hoists above the arm. A
comment on the final head line stays trailing after `->`. A comment after the
head leads the arm body.

```koja
match n
  # bounded positive
  x when x > 0 and x < 100 -> # selected
    x
end
```

**A comment before a value.** A comment after `=`, `name:`, or `?` with
the value on a later line moves above the innermost child that holds the
value (attachment rule 4). For an assignment that child is the statement.
For a named argument it is the argument, and the comment keeps the
argument list broken.

```koja
add =
  # adds one
  fn (n: Int) ->
    n + 1
  end

run(job:
  # adds one
  fn (n: Int) -> n + 1 end)
```

The formatter produces:

```koja
# adds one
add = fn (n: Int) -> n + 1 end

run(
  # adds one
  job: (n: Int) -> n + 1,
)
```

**A comment between an annotation and its declaration.** It moves above
the annotation. An annotation glues to its declaration, so nothing can sit
between them:

```koja
# explains the function
@doc "Adds one."
def add_one(x: Int32) -> Int32
```

## Non-goals

The formatter does not rewrite comments. It does not hoist trailing
comments onto their own line, reflow comment text, or normalize comment
markers. Comment content is preserved byte for byte.

A comment trails a construct only on the last line of that construct
(attachment rule 1). A comment after `=`, after `name:`, or after `?` with
the value on a later line is not a trailing comment, so attachment rule 4
applies.
