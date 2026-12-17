# Closures

**Status: draft (2026-12-16). Not accepted.** This document proposes one
closure form in place of the two that ship today. It also proposes a
block handler for `rescue` in the same shape and a new spelling for
function types. [LANGUAGE.md](../LANGUAGE.md) documents the shipped
surface, which this design would change. The open questions at the end
must be settled before any of it is built.

## Summary

Koja gets one closure form, and `fn` goes back to meaning one thing.

- A closure is a parameter list, an arrow, and a body. The block closure
  `fn (...) -> T ... end` is removed.
- A body on the same line as the arrow is one expression. It needs no
  `end`.
- An arrow at the end of a line opens a block. The block closes with
  `end`.
- A closure never states its return type. The body gives it, or the
  place the closure goes gives it.
- A closure that uses `try` or `fail` has an error channel. The body
  gives the error type by the same rule.
- A closure is valid in every expression position, not only as a call
  argument.
- A `rescue` handler takes a block by the same rule.
- A function type is written `(A -> B)`, with the parentheses around the
  whole type. It can carry `!`, as in `(A -> B ! E)`. The type
  `fn (A) -> B` is removed.

```koja
# A declaration is the only place `fn` appears.
fn label_filter(label: String) -> (Issue -> Bool)
  issue -> issue.labels.any?(l -> l == label)
end

# One expression needs no `end`.
titles = issues.map(issue -> issue.title)
id_sum = issues.reduce(0, (sum, issue) -> sum + issue.id)

# An arrow at the end of a line opens a block.
each(issues, issue ->
  state = issue.open? ? "open" : "closed"
  IO.puts("#{issue.id} #{state}")
end)

# A closure in a variable types its parameters.
describe = (issue: Issue) -> "#{issue.id} #{issue.title}"
```

## Motivation

Koja has two closure forms, and they share nothing.

```koja
titles = issues.map(issue -> issue.title)

rows = issues.map(fn (issue)
  state = issue.open? ? "open" : "closed"
  "#{issue.id} #{state}"
end)
```

A second statement makes the author rewrite both ends of the closure.
The head changes from `issue ->` to `fn (issue)`, and an `end` appears.
Among the twelve languages in the prior art section, only Julia and
Python also change the head when the body grows.

The block form reads like a declaration with the name missing. It was
built to mirror a function signature, so it carries a return type slot:

```koja
describe = fn (issue: Issue) -> String "#{issue.id} #{issue.title}" end
```

Nothing separates `String` from the body. The arrow that names a return
type here is the same arrow that opens a body in `issue -> issue.title`.
A reader has to know which form is in front of them to read the arrow.

The short form is valid only as a call argument (decided 2026-07-18). So
the block form is the only choice in a variable, a struct field, a map,
and the last line of a function. Those are the places where it reads
worst.

The return type slot is mostly unused weight. The compiler in 0.21.3
already takes the return type of a block closure from its body. The
source does not reflect that. At commit `a1bc6798`, `lib`, `examples`,
and `tests` hold 114 block closures, and 108 of them write a return
type.

The function type has its own problem. It is open on the right, so a
function that returns a closure chains two arrows:

```koja
fn label_filter(label: String) -> fn (Issue) -> Bool
```

## Design principle

The arrow has one meaning in each place, and the two meanings never
meet.

| Place                                                 | `->` means      |
| ----------------------------------------------------- | --------------- |
| A `fn` declaration                                    | what comes back |
| Inside a function type `(A -> B)`                     | what comes back |
| After the parameters of a closure                     | the body starts |
| After the head of a `match`, `cond`, or `receive` arm | the body starts |
| After `rescue e`                                      | the body starts |

The first two are type positions. The last three are value positions.

`fn` follows the same idea. It starts a named declaration and appears
nowhere else.

### One rule for a body

Each value position is an arm. An arm is a head, an arrow, and a body.
The head is a pattern, a condition, or a parameter list.

- A body on the same line as the arrow is one expression.
- An arrow at the end of a line opens a block. The block runs until the
  next arm or the `end` of the construct that holds the arm.

`end` closes a construct. It never closes an arm.

| Construct                  | Arms | What ends a block          |
| -------------------------- | ---- | -------------------------- |
| `match`, `cond`, `receive` | many | the next arm, or the `end` |
| A closure                  | one  | the `end`                  |
| A `rescue` handler         | one  | the `end`                  |

So a closure block and a `rescue` block close with `end` for the same
reason a `match` does. Each is a construct. A `match` arm has no `end`
of its own because an arm is not one.

The one-line forms follow from the first rule. `Option.None -> 0`,
`x -> x + 1`, and `rescue _ -> 0` are each an arm with one expression,
and nothing comes after it.

## Surface

### The closure

A closure is `params -> body`.

### Parameters and parentheses

The parameter list takes parentheses unless it is one bare name or `_`.

```koja
x -> x + 1                         # one bare name
_ -> 0                             # one ignored parameter
() -> 42                           # no parameters
(a, b) -> a + b                    # two or more
(x: Int) -> x + 1                  # one typed parameter
(a: Int, b: Int) -> a + b          # two or more typed parameters
(pair: (Int, Bool)) -> show(pair)  # a tuple type nests inside
(f: (Int -> Int)) -> f(1)          # a function type nests inside
```

This is the rule of the short closure that ships today (decided
2026-12-04), with two changes. JavaScript and TypeScript have the same
rule for an arrow function.

- **One typed parameter always takes parentheses.** In a call,
  `f(x: Int -> ...)` is a named argument. Outside a call that clash is
  absent, and the rule holds there too. A statement that starts
  `x: Int -> ...` would read as an annotated binding.
- **A list is all typed or all bare.** `(a: Int, b) -> ...` is a compile
  error. This is a change. A partly typed list compiles today as a call
  argument.
- **`_` can carry a type.** `(_: Int, y: Int) -> y` is a parse error
  today. This is a change. A typed list needs it to ignore a parameter.
- **`(x) -> expr` parses.** The formatter prints `x -> expr`, as it does
  today.
- **A tuple parameter has no destructuring form.** `((a, b)) -> expr`
  stays a parse error.

The body takes no parentheses of its own, and the closure as a whole
takes none. `x -> (x, x)` returns a tuple. A closure in parentheses, as
in `(x -> x + 1)`, is legal because any expression can take them. The
style is to leave them off.

### An expression body

A body on the same line as the arrow is one expression. It ends where
the expression ends.

```koja
states = issues.map(issue -> issue.open? ? "open" : "closed")
safe = ids.map(id -> fetch(id).map(issue -> issue.title).or("missing"))
```

This is the short closure of today, with no change.

### A block body

An arrow at the end of a line opens a block. The block holds statements
and closes with `end`. Its value is its last expression, and `return`
leaves the closure, as in a block closure today.

```koja
report = with_token(token ->
  with_retry(3, attempt ->
    issue = fetch(token, attempt)
    "try #{attempt} got #{issue.title}"
  end)
end)
```

A match arm already opens a block this way. An arm whose arrow ends the
line takes statements on the lines below it. The closure is a construct
with one arm, so its block runs to the `end` of the closure.

The closing `end)` stays. Elixir has the same shape in
`Enum.map(list, fn x -> ... end)`, and it has not held that language
back. Koja does one better on the short case, since Elixir needs `end`
on a one-line closure too.

### No return type

A closure has no place to write a return type. The type comes from one
of three sources, in this order:

1. **The body.** The last expression gives the type, and each `return`
   must agree with it. This is the rule in
   [#223](https://github.com/koja-lang/koja/pull/223). The error type
   comes from the body by the same rule (see
   [The error channel](#the-error-channel)).
2. **The place the closure goes.** A parameter type, a struct field
   type, an annotated binding, or the declared return type of the
   enclosing function. This covers a body that cannot fix a generic
   type alone, and a body that fails with more than one error type.
3. **A named function.** When neither is enough, or when the closure
   captures nothing, write a function and pass `&name/arity`.

The second source works in 0.21.3 with the block form. This compiles
there, and it does not compile without the annotation:

```koja
missing: fn (Int) -> Option<Issue> = fn (id) Option.None end
```

The body cannot fix the type inside `Option`, so the binding does.

A named function cannot capture. That is why the second source comes
before the third.

This is the rule that Kotlin, Scala, and Java already have. A lambda in
those languages cannot state a return type. The languages that allow
one, such as Rust and Swift, almost never use it. Types are required at
declarations because a signature is a contract. A closure is an
expression inside a body, and it gets the treatment of a local variable.

### Where the types go

Parameter types stay, and the place a closure goes decides whether it
writes them.

- **The closure has a destination.** It writes no parameter types. A
  destination is a call argument, a struct field, or the return of the
  enclosing function.
- **The closure goes into a variable.** It types every parameter, and
  the body gives the return type. This is the preferred form.
- **The body cannot give the return type.** The binding states the whole
  type, and the parameters stay bare. This is the fallback.

```koja
titles = issues.map(issue -> issue.title)

# preferred
double = (x: Int) -> x * 2

# the fallback, for a body that cannot give the type
missing: (Int -> Option<Issue>) = _ -> Option.None
```

The compiler accepts a type in both places and checks that they agree.
The style is to write it once.

### The error channel

`try` and `fail` in a closure belong to the closure. They never reach
the enclosing function. This is the rule of today
([ERROR-HANDLING.md](ERROR-HANDLING.md#try)).

A closure that uses `try` or `fail` has an error channel, and its type
is `(A -> T ! E)`. The body gives both halves.

- **The success type** comes from the last expression, as above.
- **The error type** comes from the first `try` or `fail`. Each later
  one must agree with it. Two different types are an error, and no
  union is inferred. A destination can name a union.

```koja
# The type is (String -> Int ! ParseError).
parse_plus = (s: String) ->
  n = try parse(s)
  n + offset
end

# A destination names the union.
port_of: (String -> Int ! ConfigError | ParseError) = path ->
  config = try read_config(path)
  try parse_port(config.port)
end
```

A closure that uses neither has no channel. It returns its last
expression as written, and a `Result` passes through as data.

```koja
Command{name: "count", run: args -> Result.Ok(args.length())}
issue = try with_retry(3, attempt -> fetch(token, attempt))
```

The body does not wrap by a special rule. The wrap is what the type
means. A body that gives an `Int` and can fail with `ParseError` has
the type `Int ! ParseError`, and that is `Result<Int, ParseError>`.

A body with a channel then reads like the body of a `!` function:

- It ends in the plain value. A `Result.Ok(...)` there gives a `Result`
  in a `Result`.
- It forwards a `Result` on its last line with `try`.
- An error leaves only at a `try` or a `fail`.

The spelling at the destination does not matter. A parameter typed
`(Int -> T ! E)` and one typed `(Int -> Result<T, E>)` take the same
closures. `!` stays pure notation.

Swift has the same rule for a closure. A closure throws when its body
holds a `try`.

On 0.21.3 a closure never wraps. A closure that uses `try` or `fail`
and ends in a plain value is an error there in every shape tested. So
this rule gives a meaning to code that has none today.

A `fail` as a one-line body, as in `_ -> fail ApiError.Unauthorized`,
depends on the fix path in
[GAPS.md](GAPS.md#rescue-handlers-cannot-return).

### Every expression position

A closure is an expression. It is valid on the right of an assignment
and as a struct field value. It is also valid as an element of a list or
a map, and as the last expression of a function.

```koja
commands = [
  Command{name: "count", run: args -> Result.Ok(args.length())},
  Command{name: "none", run: _ -> Result.Err(ApiError.Unauthorized)}
]

double_if = (pair: (Int, Bool)) ->
  (n, flag) = pair
  flag ? n * 2 : n
end
```

This removes the limit from 2026-07-18. That decision noted that it
could be loosened later without a break, and this is the loosening.

A closure can return a closure. The arrow groups to the right:

```koja
add: (Int -> (Int -> Int)) = a -> b -> a + b
```

### A block handler for `rescue`

A `rescue` handler is one expression today. A handler that must release
a resource before it fails has no place to do so, and the code falls
back to a `match`. [GAPS.md](GAPS.md#rescue-handlers-cannot-return)
records this and leaves the block handler for later "with its own
terminator design".

The rule for a body supplies that design. A `rescue` handler is a
construct with one arm. An arrow at the end of the line opens a block,
and the block runs to `end`.

```koja
dst_cs = path_cstring(destination) rescue error ->
  src_cs.free()
  fail error
end
```

The block follows the rule of the one-line handler. It must produce the
success type or diverge.

This is not the block-scoped rescue that
[ERROR-HANDLING.md](ERROR-HANDLING.md#rescue) refuses. The handler still
covers one expression. Only the handler grows, and the sentence there
that sends a larger handler to a `match` would change.

This does not replace the fix path that `GAPS.md` agreed on 2026-10-04.
That path makes `return`, `break`, and `fail` valid as a one-statement
body after an arrow, so `rescue _ -> return false` works on one line.
The block handler is the step that the fix path left for later.

### The function type

A function type is `(A -> B)`. The parentheses hold the whole type, as
in an Elixir typespec. It replaces `fn (A) -> B`, which is removed.

```koja
(Int -> String)               # one parameter
(Int, String -> Bool)         # two parameters
(-> Int)                      # no parameters
(String -> ())                # unit return
(Int -> (Int -> Int))         # returns a function
((Int, Bool) -> Int)          # one tuple parameter
(String -> Int ! ParseError)  # can fail
```

`!` inside a function type is notation for `Result`, as it is on a
declaration. `(String -> Int ! ParseError)` and
`(String -> Result<Int, ParseError>)` are one type. A function type
cannot carry `!` today.

The closing parenthesis says what the `!` covers, so a union of error
types needs no grouping.

```koja
(String -> User ! HTTP.Error | ParseError)
```

A unit success leaves out the success type, as a declaration does. The
arrow stays, because it ends the parameter list.

```koja
fn log_line(message: String) ! WriteError  # the declaration
(String -> ! WriteError)                   # its type
```

`(String -> () ! WriteError)` is the same type. A declaration accepts
`-> () ! E` today and the formatter prints `! E`. The function type
follows it, so the formatter prints the short form.

The type is closed, so it nests and combines with no extra rule. A
function that returns a closure reads as one type after one arrow:

```koja
fn label_filter(label: String) -> (Issue -> Bool)
fn map<U>(self, f: (T -> U)) -> List<U>
fn reduce<U>(self, initial: U, f: (U, T -> U)) -> U
fn async(work: (-> R)) -> Ref<(), R>
```

The type and the value now look alike. `x -> x + 1` has the type
`(Int -> Int)`.

With two parameters or with none, the parentheses sit in different
places. The value wraps its parameter list, and the type wraps itself.

```koja
(a, b) -> a + b      # the value
(Int, Int -> Int)    # its type

() -> 42             # the value
(-> Int)             # its type
```

This is common. Elixir, Rust, Swift, and Kotlin each write a closure
and its type in different shapes. Scala and TypeScript are among the
few that write both the same way.

The cost is one of reading. `(Int, String -> Bool)` starts like a tuple
type, and the reader finds out at the arrow. The parser collects the
list and decides at the arrow. It already does this to tell
`(a, b) -> expr` from a tuple value. Elixir carries the same cost.

### Named functions as values

`&name/arity` does not change. Its role grows a little, since it is the
third source of a return type.

## Worked example

Each pair shows the code of today and the same code under this design.

A closure in a variable:

```koja
# today
clamp =
  fn (n: Int) -> Int
    if n > 10
      return 10
    end

    return n
  end

# proposed
clamp = (n: Int) ->
  if n > 10
    return 10
  end

  n
end
```

A closure in a struct field:

```koja
# today
Command{name: "count", run: fn (args) Result.Ok(args.length()) end}

# proposed
Command{name: "count", run: args -> Result.Ok(args.length())}
```

A span, from the tracing section of `LANGUAGE.md`:

```koja
# today
response = Trace.root(
  "GET /entities",
  Trace.RootOptions{kind: Trace.SpanKind.Server},
  fn (span: Trace.Span) -> Response
    response = router.dispatch(request)
    span.attribute("http.response.status_code", response.status.code)
    response
  end,
)

# proposed
response = Trace.root(
  "GET /entities",
  Trace.RootOptions{kind: Trace.SpanKind.Server},
  span ->
    response = router.dispatch(request)
    span.attribute("http.response.status_code", response.status.code)
    response
  end,
)
```

A function that returns a closure:

```koja
# today
fn label_filter(label: String) -> fn (Issue) -> Bool
  wanted = label
  fn (issue: Issue) -> Bool issue.labels.any?(l -> l == wanted) end
end

# proposed
fn label_filter(label: String) -> (Issue -> Bool)
  issue -> issue.labels.any?(l -> l == label)
end
```

The `wanted = label` line of today works around a parser bug. A block
closure as the first statement of a function body reads as a nested
declaration, because it starts with `fn`. The proposed form does not
start with `fn`.

A closure that can fail, from the error handling tests:

```koja
# today
doubled =
  fn (m: Int) -> Result<Int, NetError>
    if m > 10
      fail NetError.Timeout
    end

    Result.Ok(m * 2)
  end

# proposed
doubled = (m: Int) ->
  if m > 10
    fail NetError.Timeout
  end

  m * 2
end
```

A handler that frees a resource, from `File.rename`:

```koja
# today
dst_cs =
  match path_cstring(destination)
    Result.Err(error) ->
      src_cs.free()
      fail error

    Result.Ok(value) ->
      value
  end

# proposed
dst_cs = path_cstring(destination) rescue error ->
  src_cs.free()
  fail error
end
```

## Rejected alternatives

**A trailing `do` block.** `each(issues) do issue ... end`, as in Ruby
and Julia. It removes `end)` and makes nested callbacks read well. It
adds a keyword and a second place for an argument, and it works only for
the last parameter. It also does nothing for a closure in a variable or
a field, so the block closure would have to stay beside it.

**A brace block.** `(a, b) -> { ... }`, with the braces optional for one
expression. This is the JavaScript shape, and it gives the same single
head. Braces are held for anonymous records
([TYPES.md](TYPES.md#anonymous-records)), and the two meet right after
the arrow. `row -> {id: row.id}` could be a block or a record.
JavaScript settles it by rule and makes the record take parentheses. A
closure that returns a record is the main use for anonymous records.
That rule would sit on the code people write most with them.

**The Elixir head.** `fn issue -> ... end`. It gives one head for both
sizes, but it keeps `fn` on closures. An arrow after `fn` would then
mean a return type in a declaration and a body in a closure.

**The block closure with a better formatter.** The formatter does print
block closures badly today. Nested callbacks come out with both heads on
one line and `end) end)` at the bottom. A formatter fix would help, and
it would leave every problem in the motivation section in place.

**A return type slot on the arrow form.** `(x): Result<Int, E> -> expr`
was a candidate on 2026-12-04, for the cases the short closure could
not type. The three sources of a return type cover those cases with no
new syntax.

**A wrap set by the destination.** A closure body would wrap in `Ok`
when the type it goes into is written with `!`. Then `!` is no longer
pure notation. A library that changes `Result<T, E>` to `T ! E` in a
parameter would break every closure passed to it. The author of the
callee would choose the rules for a body that the caller writes.

**A wrap by coercion.** A plain value would wrap wherever a `Result` is
expected, and a `Result` would pass through. It needs no rule for
closures, and it breaks no code. It gives each return two expected
types, which [ERROR-HANDLING.md](ERROR-HANDLING.md) refused for a
type-routed `return`. A forward would also pass with no `try`, so an
exit by error would no longer be marked.

**A `!` on the closure.** `(s: String) ! ParseError -> ...` would put
the marker on the page. It is half of a return type slot. A bare `! E`
on a declaration means a unit success, and here it would mean that the
body gives the success type.

**Bars.** `|x| expr` was rejected on 2026-12-04. A parameter type can
hold a union, so the bars would be ambiguous.

**The Swift form for the type.** `(Int) -> String` mirrors the value a
little more closely than `(Int -> String)`. It is open on the right, so
`-> (Issue) -> Bool` chains two arrows again. A union or a `!` after it
needs extra parentheses to say what it covers.

**Other ways to close the type.** Parentheses around the current form,
as in `(fn (Int) -> Int)`, need a formatter rule to survive.
`fn(Int -> Int)` keeps a keyword the rest of this design removes. A
nominal `Fn<(Int), Int>` turns nesting into angle brackets.

## Prior art

Twelve languages, compared on the three points this design changes.

| Language   | Return type on a closure | Body opens with | Statements in the last argument |
| ---------- | ------------------------ | --------------- | ------------------------------- |
| Elixir     | none                     | `->`            | `fn x -> ... end)` in the call  |
| Ruby       | none                     | `\|x\|`         | `do \|x\| ... end` after it     |
| Crystal    | optional, after `:`      | `\|x\|`         | `do \|x\| ... end` after it     |
| Julia      | not on `x -> expr`       | `->`            | `do x ... end` after it         |
| Swift      | optional, after `->`     | `in`            | `{ x in ... }` after it         |
| Kotlin     | not on a lambda          | `->`            | `{ x -> ... }` after it         |
| Rust       | optional, after `->`     | the second `\|` | `\|x\| { ... })` in the call    |
| Gleam      | optional, after `->`     | `{`             | `fn(x) { ... })` in the call    |
| TypeScript | optional, after `:`      | `=>`            | `x => { ... })` in the call     |
| Scala 3    | not on a lambda          | `=>`            | `: x =>` and an indented block  |
| OCaml      | optional, after `:`      | `->`            | `(fun x -> ...)` in parentheses |
| Python     | not on a `lambda`        | `:`             | a named `def`                   |

Three things stand out.

No language here uses `->` for both the return type and the body of a
closure. The four that write a return type after `->` (Swift, Rust,
Gleam, Python) open a closure body with something else. The languages
that open a body with an arrow write a return type after `:` or `::`,
or not at all. Koja today is alone in this.

A return type on a closure is rare in every one of them. Kotlin, Scala,
and Python do not allow one. The rest allow one and seldom use it.

For statements in the last argument, the languages split in two. Elixir,
Rust, Gleam, and TypeScript keep the block inside the call. Ruby,
Crystal, Julia, Swift, Kotlin, and Scala 3 move it after the call. This
design stays in the first group, with Elixir.

## Compatibility and migration

This is a break. Koja is in Public Preview, so a break can ship before
1.0, but it touches a lot of code.

- **Block closures.** 114 in `lib`, `examples`, and `tests`, across 31
  files. Each one changes its head, and 108 lose a return type.
- **Function types.** About 63 uses of `fn (A) -> B` in the same
  directories. Each one takes the new spelling.
- **A wrapped expression body.** Today `x ->` followed by a newline
  continues the expression on the next line. Under this design it opens
  a block, so that code needs an `end` or a different wrap.
- **A closure that uses `try` or `fail`.** Today it ends in
  `Result.Ok(...)` or forwards a `Result`. Under this design it ends in
  the plain value, or in a `try` on the forward. A rough scan found very
  few in the tree.
- **Other packages.** `remem`, `trail`, `postgres-koja`, and the rest
  carry the same forms.

The compiler work, as far as it is known:

- The parser accepts a closure in every expression position and reads a
  block body after an arrow that ends a line.
- The parser reads a block handler after `rescue e ->` at the end of a
  line. Resolve already lowers a handler to a `match` arm body.
- The parser reads `_: T` in a closure parameter list and reports a
  partly typed list.
- The parser reads `(A -> B)` in a type position, with `!` after the
  return type.
- The type checker gives a closure that uses `try` or `fail` the type
  `T ! E` from its body. It checks each later `try` or `fail` against
  the first.
- The type checker widens the body of a closure into the return type
  its destination gives. Today
  `adopt: fn (Cat) -> Pet = fn (cat) cat end` is an error, because a
  block closure does not widen. A short closure in a call argument
  already does.
- The hint from #223 says "Add `-> T` to declare one". It has to name
  the binding or a named function.
- The formatter needs a layout for a block body. The body indents by
  two, and `end` lines up with the line that opened the closure.
- `grammar.ebnf`, `LANGUAGE.md`, and the sentence in
  [TYPES.md](TYPES.md#functions-and-closures) that says a stored closure
  uses the block form.
- `tree-sitter-koja` needs the block body, the block handler, and the
  new function type.
  The Zed extension pins a grammar commit, so the grammar release comes
  first. The VS Code and Vim grammars need the same forms.

### The migration path

The break is hard. 0.22.0 removes the old forms, and no release warns
first.

A release that warns would only move the date of the break. It would
also keep two sets of forms alive for one release. The compiler, the
docs, `tree-sitter-koja`, and the VS Code, Vim, and Zed extensions would
each carry both. With a hard break, each of them changes once.

Two things soften it.

- **The work is staged on `main`.** The parser accepts both forms while
  `lib`, `examples`, and `tests` move over. The old forms go before the
  0.22.0 tag, so no release ships both.
- **The old forms get their own error.** The parser keeps reading
  `fn (x) ... end` and `fn (A) -> B` only to report that 0.22 removed
  them. The error shows the new spelling.

The formatter can help during the staging. It already rewrites some
spellings. It prints `(x) -> expr` as `x -> expr` and `-> () ! E` as
`! E`. A function type is a change of spelling only, so the formatter
can rewrite it. A block closure is not, because it loses a return type.

## Interactions and open questions

1. **The order of the fallbacks.** The first idea was that a closure
   which needs a return type becomes a named function. This document
   puts the destination of the closure before that, because a named
   function cannot capture. The order is not agreed.
2. **A closure on the last line of a match arm.** A closure alone on a
   line inside a multi-line arm starts with a name and an arrow, and so
   does the next arm. The parser would read it as an arm. This is
   expected and not tested. Parentheses or a binding would avoid it.
3. **The same rule for a function.** A `-> Result<T, E>` function can
   use `try` and `fail` today, and its body does not wrap. Under this
   design it is the one body left where an error leaves by control flow
   and a success leaves as data. A rough scan found 86 such functions in
   `lib`, `examples`, and `tests`, and none uses `try` or `fail`.
   Extending the rule would change
   [ERROR-HANDLING.md](ERROR-HANDLING.md) and `LANGUAGE.md`. This is not
   decided.
4. **A channel body that ends in a `Result`.** With a destination, the
   mismatch is an error. With none, the body would infer a `Result` in
   a `Result` in silence. The compiler could report it and ask for a
   `try`.
5. **Parentheses in a parameter.** `f: (T -> U)` is noisier than
   `f: fn (T) -> U`. The parentheses could be optional where nothing
   follows the type. This document keeps them required, so the type has
   one spelling.
6. **A parameter of the unit type.** `(-> Int)` takes nothing.
   `(() -> Int)` would take one unit value. The second form is legal
   under the grammar and probably never wanted.
7. **A middle of a chain.** `list.map(x -> ...).filter(...)` has no
   binding to annotate, and Koja has no type arguments at a call. When
   the body cannot fix the type, the chain must be split.

Three known gaps sit next to this design and are not part of it. A
value of a `type` alias for a function type cannot be called. The
result of a call cannot be called in place, so `add(1)(2)` needs a name
for `add(1)`. A closure annotation cannot name a type parameter of the
enclosing function.

## Out of scope

- A closure after the call, in any spelling.
- Flattening nested callbacks, as Gleam does with `use`.
- Type arguments at a call.
- Destructuring a tuple parameter.
- Capture semantics. A capture stays a copy.
