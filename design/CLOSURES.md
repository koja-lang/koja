# Closures

**Status: accepted (2026-12-21). The build is in progress for 0.22.**
This document replaces the two closure forms that ship today with two
new ones, and it removes the return type from both. It renames the
keyword of a declaration from `fn` to `def`, so `fn` is only a closure.
It also gives `rescue` a block handler and function types a new
spelling. [LANGUAGE.md](../LANGUAGE.md) documents the shipped surface,
which this design changes. The questions at the end that are still open
do not block the first steps.

The draft of 2026-12-16 proposed one closure form with a bare block
body. The design was regrounded on 2026-12-21, and the bare block is now
a rejected alternative. The rename to `def` was decided on the same day.
On 2026-12-22 the call of a closure got two spellings, `f(x)` and
`f.apply(x)`. On 2026-12-26 `f.apply(x)` became the only one. The design of 2026-12-21 also made a bare closure valid outside a call.
That was built and then dropped on 2026-12-23, so the bare closure stays
a call argument. The design of 2026-12-21 gave `end` only to a `rescue`
block handler. On 2026-12-26 every `rescue` handler got `end`.

## Summary

A closure has a bare form and a full form, and neither states a return
type. A declaration starts with `def`, and `fn` is only a closure.

- The bare closure is `params -> expr`. It holds one expression, it has
  no `end`, and it is valid only as a call argument.
- The full closure is `fn params -> body end`. It takes any body, and
  it is valid in every position. `fn` and `end` always come as a pair.
- Both forms share one parameter rule. A list with more than one
  parameter, or with a type, takes parentheses.
- A declaration is `def name(...) -> T`, and a private one is
  `priv def`. Nothing else in a signature changes.
- The block closure of today, `fn (...) -> T ... end`, is removed. The
  full closure takes its place, with an arrow before the body and no
  return type.
- A closure never states its return type. The body gives it, or the
  place the closure goes gives it.
- A closure that uses `try` or `fail` has an error channel. The body
  gives the error type by the same rule.
- In every place but a call argument, a closure takes the full form.
- Every `rescue` handler closes with `end`, and a handler can be a
  block.
- A function type is written `(A -> B)`, with the parentheses around the
  whole type. It can carry `!`, as in `(A -> B ! E)`. The type
  `fn (A) -> B` is removed.
- A closure is called as `f.apply(x)`, in a local, in a field, and in
  any other place. `name(...)` calls only a function, and `x.name(...)`
  calls only a method.

```koja
# One expression in a call argument is a bare closure.
titles = issues.map(issue -> issue.title)
id_sum = issues.reduce(0, (sum, issue) -> sum + issue.id)

# A closure outside a call takes `fn` and `end`.
describe = fn (issue: Issue) -> "#{issue.id} #{issue.title}" end

# Statements take `fn` and `end` too.
each(issues, fn issue ->
  state = issue.open? ? "open" : "closed"
  IO.puts("#{issue.id} #{state}")
end)

counts = issues.reduce(Map.new(), fn (acc, issue) ->
  key = first_label(issue)
  acc.put(key, acc.get(key).or(0) + 1)
end)

# A declaration is `def`, so a function body can start with a closure.
def label_filter(label: String) -> (Issue -> Bool)
  fn issue -> issue.labels.any?(l -> l == label) end
end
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

The block form has no arrow before its body. It reads like a
declaration with the name missing. It was built to mirror a function
signature, so it carries a return type slot:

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

The keyword has a problem as well. `fn` opens a declaration and a
closure. A declaration can leave out its parameter list, so
`fn level -> Int` is a declaration, and a closure head can never be
`fn issue ->`. A function body cannot start with a closure either. The
parser reads `fn` after a signature as the next declaration.

## Design principle

### The arrow

The arrow names what comes back in a type position. It starts a body in
a value position.

| Place                                                 | `->` means      |
| ----------------------------------------------------- | --------------- |
| A `def` declaration                                   | what comes back |
| Inside a function type `(A -> B)`                     | what comes back |
| After the parameters of a closure, bare or full       | the body starts |
| After the head of a `match`, `cond`, or `receive` arm | the body starts |
| After `rescue e`                                      | the body starts |

A closure has no return type, so its arrow never has to do both jobs.

### `def` declares, and `fn` is a value

A function with a name starts with `def`. A function with no name
starts with `fn`, or with nothing when it is a bare closure.

- `def` opens a declaration. A declaration is an item, and it has a
  signature.
- `fn` opens a closure. A closure is an expression, and it has no
  signature to state.

Each keyword gives the arrow one meaning. The arrow after
`def name(...)` names what comes back. The arrow after `fn` starts a
body.

A name after `fn` is always a parameter, so `fn issue -> ... end` is a
closure in every place.

Neither keyword carries empty parentheses. The formatter already drops
them from a declaration, so `def name() -> X` prints as
`def name -> X`. A closure with no parameters follows it and is
`fn -> 42 end`.

### Every `end` has an opener

`end` closes a construct, and a keyword opens each construct.

| Construct                  | Opener   | Closes with |
| -------------------------- | -------- | ----------- |
| `match`, `cond`, `receive` | itself   | `end`       |
| A full closure             | `fn`     | `end`       |
| A `rescue` handler         | `rescue` | `end`       |

A form with no opener holds one expression and takes no `end`. The bare
closure is that form. So is a one-line arm, as in `Option.None -> 0`.

A `rescue` handler has an opener, so it takes `end` on one line too, as
in `rescue _ -> 0 end`.

A bare closure has no opener, so it has no block. An author who needs
statements writes the full form.

## Surface

### The bare closure

A bare closure is `params -> expr`. The body is one expression, and it
ends where the expression ends.

```koja
states = issues.map(issue -> issue.open? ? "open" : "closed")
safe = ids.map(id -> fetch(id).map(issue -> issue.title).or("missing"))
```

This is the short closure of today. Its body does not change. The
expression can wrap onto the next line after the arrow, as it can today.

A bare closure is valid only as a call argument. In every other place a
closure takes the full form:

```koja
commands = [
  Command{name: "count", run: fn args -> Result.Ok(args.length()) end},
  Command{name: "none", run: fn _ -> Result.Err(ApiError.Unauthorized) end}
]

double = fn (x: Int) -> x * 2 end
```

This is the limit from 2026-07-18, and it stays. The parentheses of the
call bound the closure, so a name and an arrow there can mean nothing
else. Outside a call they can. A name and an arrow at the start of a
line is an arm, and in a ternary or a one-line arm the bare form needs
parentheses or a rule of its own.

The limit costs less than it did. The other choice used to be
`fn (x: Int) -> Int x * 2 end`. It is now `fn x -> x * 2 end`, which is
seven characters longer than the bare form.

The body of a bare closure is not a call argument. A closure that
returns a closure writes the inner one in the full form:

```koja
adders = offsets.map(a -> fn b -> a + b end)
```

A bare closure outside a call argument is a parse error, and so is
`(x -> x + 1)` there. The error shows the full form. A later release can
open more places with no break (see
[Rejected alternatives](#rejected-alternatives)).

### The full closure

A full closure is `fn params -> body end`. The body holds statements.
Its value is its last expression, and `return` leaves the closure, as in
a block closure today.

```koja
report = with_token(fn token ->
  with_retry(3, fn attempt ->
    issue = fetch(token, attempt)
    "try #{attempt} got #{issue.title}"
  end)
end)

ref = Task.async(fn ->
  warm_cache()
  issues.length()
end)
```

The full form is the general one. It is valid in every place an
expression is valid, and it is valid alone on a line. The bare form is
its short spelling for one expression in a call argument.

`fn` and `end` come as a pair, on a one-line body too:

```koja
fn issue -> issue.labels.any?(l -> l == label) end
```

Without that rule, a one-line closure on the last line of a function
would sit one line above an `end` that is not its own.

A full closure is the bare closure with `fn` in front and `end` behind.
When a body grows from one expression to statements, the parameters and
the arrow stay as they are.

The closing `end)` stays. Elixir has the same shape in
`Enum.map(list, fn x -> ... end)`, and it has not held that language
back. Koja does one better on the short case, since Elixir needs `fn`
and `end` on a one-line closure too.

### A closure that stands alone

A closure that starts a statement is not a call argument. It takes the
full form.

```koja
def handler(self) -> (Log.Record -> ! Log.Error)
  collector = self.collector

  fn record ->
    collector.send(record)
  end
end

match kind
  Kind.Double ->
    fn x -> x * 2 end

  Kind.Same -> fn x -> x end
end
```

This is the place that shows why the bare form stays in a call. A
statement that starts with a name and an arrow looks like an arm.

- **In a function body or a closure body.** A bare closure that starts
  a statement is a parse error. The error shows the full form.
- **In the body of an arm.** A bare closure alone on a line reads as
  the next arm, and no parser can tell the two apart. The full form is
  the only spelling there.

A one-line arm takes the full form too. `Kind.Same -> x -> x` would put
two arrows with two meanings on one line.

### Parameters and parentheses

The two forms share one rule. A parameter list with more than one
parameter, or with a type, takes parentheses.

| Parameter list    | Bare closure                | Full closure                     |
| ----------------- | --------------------------- | -------------------------------- |
| none              | `() -> 42`                  | `fn -> ... end`                  |
| one bare name     | `x -> x + 1`                | `fn x -> ... end`                |
| one ignored       | `_ -> 0`                    | `fn _ -> ... end`                |
| two or more       | `(a, b) -> a + b`           | `fn (a, b) -> ... end`           |
| one typed         | `(x: Int) -> x + 1`         | `fn (x: Int) -> ... end`         |
| two or more typed | `(a: Int, b: Int) -> a + b` | `fn (a: Int, b: Int) -> ... end` |

The forms differ on the empty list only. A bare closure needs something
before its arrow, so it writes `()`. A full closure has `fn` there, so
it writes `fn ->`. That matches the type, which is `(-> Int)`.

A type nests inside the parentheses:

```koja
(pair: (Int, Bool)) -> show(pair)  # a tuple type
(f: (Int -> Int)) -> f.apply(1)    # a function type
```

This is the rule of the short closure that ships today (decided
2026-12-04), with the changes below. JavaScript and TypeScript have the
same rule for an arrow function.

- **One typed parameter always takes parentheses.** In a call,
  `f(x: Int -> ...)` is a named argument.
- **A typed list takes parentheses after `fn` too.** The list would
  parse without them. It would read badly, because `Int -> n + 1` in
  `fn n: Int -> n + 1 end` looks like a function type. A typed list
  with no parentheses is a parse error that shows them.
- **A list is all typed or all bare.** `(a: Int, b) -> ...` is a compile
  error. This is a change. A partly typed list compiles today as a call
  argument.
- **`_` can carry a type.** `(_: Int, y: Int) -> y` is a parse error
  today. This is a change. A typed list needs it to ignore a parameter.
- **The parser reads more than the formatter prints.** `(x) -> expr`,
  `fn (x) -> ... end`, and `fn () -> ... end` parse. The formatter
  prints `x -> expr`, `fn x -> ... end`, and `fn -> ... end`.
- **A tuple parameter has no destructuring form.** `((a, b)) -> expr`
  stays a parse error.

The body takes no parentheses of its own. `x -> (x, x)` returns a tuple.

### One spelling in each place

Both forms parse in a call argument, and the formatter picks one. The
split is by body.

- **One expression in a call argument.** The formatter prints the bare
  form. It rewrites `issues.map(fn issue -> issue.title end)` to
  `issues.map(issue -> issue.title)`.
- **Statements, in any place.** The full form is the only spelling.
- **A closure outside a call argument.** The full form is the only
  spelling, and the formatter keeps it.

So the full form with one expression in a call argument is a convenience
for input. It is what an Elixir hand or a model writes first.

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
   type alone, and a body that fails with more than one error type. It
   also covers a body that never returns, such as one that ends with
   `Kernel.panic`. That body takes the return type of the place, as
   the body of a function takes its declared type.
3. **A named function.** When neither is enough, or when the closure
   captures nothing, write a function and pass `&name/arity`.

The second source works in 0.21.3 with the block form. This compiles
there, and it does not compile without the annotation:

```koja
missing: fn (Int) -> Option<Issue> = fn (id) Option.None end
```

The body cannot fix the type inside `Option`, so the binding does.

A body that never returns is the same case. Its last expression has
the type `Never`, as in a body that ends with `Kernel.panic`. `Never`
fits no other type in a function type, so the closure takes the return
type of the place it goes. This is the rule for the body of a named
function. With no such place, the closure returns `Never`.

A named function cannot capture. That is why the second source comes
before the third.

This is the rule that Kotlin, Scala, and Java already have. A lambda in
those languages cannot state a return type. The languages that allow
one, such as Rust and Swift, almost never use it. Types are required at
declarations because a signature is a contract. A closure is an
expression inside a body, and it gets the treatment of a local variable.

### Where the types go

Parameter types stay, and the place a closure goes decides whether it
writes them. The rule is the same for both forms.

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
double = fn (x: Int) -> x * 2 end

# the fallback, for a body that cannot give the type
missing: (Int -> Option<Issue>) = fn _ -> Option.None end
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
  one must fit it. Two different types are an error, and no union is
  inferred. A destination can name a union.

```koja
# The type is (String -> Int ! ParseError).
parse_plus =
  fn (s: String) ->
    n = try parse(s)
    n + offset
  end

# A destination names the union.
port_of: (String -> Int ! ConfigError | ParseError) =
  fn path ->
    config = try read_config(path)
    try parse_port(config.port)
  end
```

A destination that gives a return type decides the channel. When that
type is a `Result`, the body checks against it. When it has no `!`, a
`try` or a `fail` in the body is an error, and the fix is a `rescue` in
the body. A return type that the call has not inferred yet, such as the
`T` of `(Int -> T ! E)`, is no destination.

An `assert` counts as a `fail`. A `try` or a `fail` in a nested closure
belongs to that closure and gives the outer one no channel.

A closure that uses neither has no channel. It returns its last
expression as written, and a `Result` passes through as data.

```koja
Command{name: "count", run: fn args -> Result.Ok(args.length()) end}
issue = try with_retry(3, attempt -> fetch(token, attempt))
```

The body does not wrap by a special rule. The wrap is what the type
means. A body that gives an `Int` and can fail with `ParseError` has
the type `Int ! ParseError`, and that is `Result<Int, ParseError>`.

A body with a channel then reads like the body of a `!` function:

- It ends in the plain value. A `Result` there is an error, and the
  error asks for a `try`.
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

### A block handler for `rescue`

Before 0.22 a `rescue` handler was one expression. A handler that had to
release a resource before it failed had no place to do so, and the code
fell back to a `match`. A handler could not hold a `return` either.
[GAPS.md](GAPS.md#rescue-handlers-cannot-return) records both.

`rescue` is the opener, so every handler closes with `end`. A handler on
the line of the arrow is one statement, and `end` goes on the line where
that statement ends.

```koja
port = parse_port(raw) rescue _ -> 8080 end
cs = path_cstring(path) rescue _ -> return false end
```

A handler that starts on the next line is a block, and the block runs to
`end`.

```koja
dst_cs = path_cstring(destination) rescue error ->
  src_cs.free()
  fail error
end
```

Both forms follow one rule. The handler must produce the success type or
diverge.

A handler is a `match` with one arm, and it is not a closure. `return`
and `fail` leave the nearest `def` or `fn`, so in a handler they leave
the function that holds it. `break` leaves the nearest loop. The keyword
is the tell. `fn` makes a function, and `rescue` does not.

The first version of this section gave `end` only to the block handler.
That plan broke in three places.

- The formatter could not print a block of one statement on one line
  when the expression went on after `end`.
- `rescue` was an opener in one form and not in the other, so the table
  in [Every `end` has an opener](#every-end-has-an-opener) had an
  exception.
- `return`, `break`, and `fail` needed a special rule for the one-line
  form, because that form held one expression.

With `end` on every handler the grammar is
`rescue binder -> statements end`, and none of the three remain. The cost
is one word on each handler. About four of five handlers are a `fail` or
a `return`, and `end` adds nothing for the reader there.
`fn x -> x + 1 end` pays the same price.

The arrow at the end of a line still means two things, and the keyword
is the tell. After `rescue e` it opens a block. After the parameters of
a bare closure it continues one expression.

This is not the block-scoped rescue that
[ERROR-HANDLING.md](ERROR-HANDLING.md#rescue) refuses. The handler still
covers one expression. Only the handler grows.

The fix path that `GAPS.md` agreed on 2026-10-04 made `return`, `break`,
and `fail` valid as a one-statement body after an arrow. This rule
covers the `rescue` half of that path. The half for a bare closure is
still open.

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

The parentheses are required in every position, so the type has one
spelling.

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
def log_line(message: String) ! WriteError  # the declaration
(String -> ! WriteError)                    # its type
```

`(String -> () ! WriteError)` is the same type. A declaration accepts
`-> () ! E` today and the formatter prints `! E`. The function type
follows it, so the formatter prints the short form.

The type is closed, so it nests and combines with no extra rule. A
function that returns a closure reads as one type after one arrow:

```koja
def label_filter(label: String) -> (Issue -> Bool)
def map<U>(self, f: (T -> U)) -> List<U>
def reduce<U>(self, initial: U, f: (U, T -> U)) -> U
def async(work: (-> R)) -> Ref<(), R>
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

`(-> Int)` takes nothing. `(() -> Int)` takes one unit value. The second
form is legal under the grammar and gets no special rule.

### Named functions as values

`&name/arity` does not change. Its role grows a little, since it is the
third source of a return type.

### Calling a closure

A closure is called as `f.apply(x)`. This is the only call of a closure,
in a local, in a field, and in any other place.

```koja
def twice(f: (Int -> Int), x: Int) -> Int
  f.apply(f.apply(x))
end

label_filter("bug").apply(issue)
```

The shape of a call says what it calls.

| The call           | It calls   |
| ------------------ | ---------- |
| `name(...)`        | a function |
| `x.name(...)`      | a method   |
| `value.apply(...)` | a closure  |

Koja has two namespaces. A function lives under its name and arity, and
it is not a value until `&name/arity` makes it one. A closure lives in a
local or a field. Before 0.22 a call read from both, and one of the two
won in silence.

- A local won over a function of the same name. With `def inc` in scope
  and `inc = fn (x: Int) -> x + 100 end`, `inc(1)` called the closure.
- A method won over a field of the same name. With a field `run` and a
  method `run`, `hooks.run(21)` called the method. With no such method,
  it called the field.

A local owns its name. `inc(1)` is an error when `inc` is a local, and a
function of that name does not change this. The hint shows
`inc.apply(_)` for the closure and the full name `App.inc(_)` for the
function. `&inc/1` already has the same rule.

The reason is that a new `def` must not change or break a call in other
code. If `f(x)` could call a local, a new function `f` in the package
would have one of two effects. One of the two would win in silence, or a
call that nobody touched would become an error. With `apply`, a new
`def` can only change the hint of a call that is already an error.

A field has the same rule. `x.name(...)` always calls a method, so
`hooks.run(21)` calls the method and `hooks.run.apply(21)` calls the
field. When the type has the field and no such method, the error shows
`apply` and the editor offers a quick fix. A new method, in the type or
in an `extend` block of another package, then never changes which code a
call runs.

`add(1)(2)` is an error that shows `apply`, as in `add(1).apply(2)`.

`apply` takes the parameters of the function type. A value of the type
`(Int, Int -> Int)` is called as `f.apply(a, b)`. The compiler knows
`apply`. It cannot be a method in the stdlib, because no one signature
covers every function type.

Ruby and Elixir also keep functions and closures apart, and both mark
the call of a closure. Ruby writes `f.call(x)` and Elixir writes
`f.(x)`.

The cost is a longer call. `acc = f(acc, item)` becomes
`acc = f.apply(acc, item)`. Most code passes a closure and does not call
one, so the cost is small. `lib` had 16 such calls on 2026-12-26. A
later release can add `f(x)` with no break, but it could not remove
`f(x)` that way.

### `def` for a declaration

Every declaration starts with `def`. That covers a function at the top
level, a method in a type body, an `impl`, or a `builtin` block, a
protocol method, and an `@extern` declaration.

```koja
protocol Source
  def fetch(self, id: Int) -> Issue ! ApiError
  def name -> String
end

struct Tracker
  token: String

  def new(token: String) -> Tracker
    Tracker{token: token}
  end

  priv def first_label(issue: Issue) -> String
    issue.labels.first().or("none")
  end
end
```

Nothing else in a signature changes.

- **A private declaration is `priv def`.** `priv` is a modifier on every
  kind of item. Beside 525 private functions, the tree has
  `priv const`, `priv struct`, `priv enum`, and `priv protocol`. Ruby
  and Crystal write `private def`.
- **The return type keeps the arrow.** A function type is then the
  signature with the names taken out.
  `def fetch(id: Int) -> Issue ! ApiError` has the type
  `(Int -> Issue ! ApiError)`.
- **The parameter list stays optional.** `def level -> Int` takes no
  parameters.

The rename has two reasons.

The first is the grammar. With `fn` on both, a closure head cannot be
`fn issue ->`, because `fn level -> Int` is a declaration. A function
body cannot start with a closure. With `def`, a name after `fn` is
always a parameter, and `fn` after a signature is always a closure.

The second is how it reads. In Elixir and Clojure, `fn` is the word for
a function with no name. Feedback on 2026-12-21 was that `fn` on a
function with a name reads as odd next to that. Elixir, Ruby, Crystal,
and Python all declare with `def`.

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

# 0.22
clamp =
  fn (n: Int) ->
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

# 0.22
Command{name: "count", run: fn args -> Result.Ok(args.length()) end}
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

# 0.22
response = Trace.root(
  "GET /entities",
  Trace.RootOptions{kind: Trace.SpanKind.Server},
  fn span ->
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

# 0.22
def label_filter(label: String) -> (Issue -> Bool)
  fn issue -> issue.labels.any?(l -> l == label) end
end
```

The `wanted = label` line of today works around a parser bug. A function
whose first statement starts with `fn` reads as a declaration with no
body. Under this design a declaration starts with `def`, so a body can
start with a closure.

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

# 0.22
doubled =
  fn (m: Int) ->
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

# 0.22
dst_cs = path_cstring(destination) rescue error ->
  src_cs.free()
  fail error
end
```

## Rejected alternatives

**A bare block.** `issue ->` at the end of a line, then statements, then
`end`. This was the draft of 2026-12-16, and it gave one head for both
sizes. Its `end` had no keyword above it. It made a wrapped expression
body a break. A bare block on the last line of an arm read as the next
arm, and the draft had no answer for that.

**A bare closure in every slot.** This was the design of 2026-12-21, and
it was built. A slot was a call argument, the right of `=`, a field
value, an element of a list or a map, the value after `return`, and the
body of another arrow. Each place where a name and an arrow already
mean something needed a rule of its own. A bare closure that starts a
statement reads as an arm. The else branch of a ternary needed a
lookahead. A one-line arm put two arrows on one line. The full head had
already made a closure outside a call light, so a bare slot saved seven
characters. A bare closure outside a call is a parse error, so a later
release can open a slot with no break.

**Parentheses as part of the closure.** `(x -> x + 1)` in every place
but a call argument, as a tuple always takes its parentheses. It gives
one rule, and the value mirrors the type `(Int -> Int)`. A parameter
list then takes two pairs, as in `((a, b) -> a + b)`. A call argument is
where most closures go, and it would be the one place with no
parentheses. A narrower version asked for them only in a ternary branch
and a one-line arm. There the parser understands the code and refuses
it, so the parentheses carry load. A reader can then no longer remove a
pair that precedence does not need.

**No short closure.** Every closure is `fn ... end`, as in Elixir. The
language gets one closure form. An arrow in an expression always
follows a keyword, and the parser loses the lookahead that tells
`(a, b) -> ...` from a tuple. The cost is the line that a collection
pipeline is made of:

```koja
issues.filter(i -> i.open?()).map(i -> i.title)
issues.filter(fn i -> i.open?() end).map(fn i -> i.title end)
```

Nested closures are worse, since each level closes with `end)`. Elixir
added `&(&1 * 2)` for this case. This stays possible later, because the
formatter can print each bare closure as a full one.

**Parentheses around a closure that stands alone.** `(issue -> ...)`
sets the closure apart from an arm. It manages the arm problem and does
not remove it. A block in parentheses also opens with `(issue ->` and
closes with `end)`, and that reads badly.

**Square brackets.** Brackets only around a closure that stands alone
have two collisions. `[x -> f(x)]` is already a list that holds one
closure, and a map literal is `[key: value]`. Brackets around every
closure, as in Kotlin and Smalltalk, remove `end)` and the arm problem.
They put two more characters on every closure in a call, and `]` would
close statements in a language where `end` closes everything else.

**An arrow of its own.** `x => x + 1` for a closure, with `->` kept for
an arm. It removes the arm problem with no wrapper. It gives the
language two arrows, and it changes every short closure that ships
today.

**`fn` for a declaration and a closure.** The second pass on 2026-12-21
kept `fn` on both. A declaration can leave out its parameter list, and
the tree has about 150 such as `fn level -> Int`. So the full closure
had to take parentheses always, as in `fn (issue) -> ... end`. The
arrow after `fn` also had two meanings, and only the name told them
apart. `def` removes both costs.

**`defp`.** This is the Elixir spelling of a private function. `priv`
already marks every kind of item, so `defp` would be a second way to
say private, and for functions only. `def` and `defp` also differ by
one letter at the end of a word, which is easy to miss in a review.

**A colon for the return type.** `def fetch(id: Int): Issue`, as in
Scala, Kotlin, TypeScript, and Crystal. Every arrow on a declaration
line would then belong to a function type. It breaks the link between a
signature and its function type, which write the return the same way.
`def level: Int` in a type body also reads like a field. `def` already
tells the two arrows apart, so the colon fixes nothing that is left.

**A dot call.** `f.(x)` for every call of a closure, as in Elixir. Koja
has the same two namespaces, and the dot shows the kind of call at every
call site, as `apply` does. It is shorter, but it adds syntax where
`apply` needs none.

**Both forms.** `f(x)` and `f.apply(x)` for the same call, as in Scala.
This was the decision of 2026-12-22. A call was an error when a local
closure and a function shared the name and both took that number of
arguments. A new `def` could then break a call in a file that nobody
touched. The formatter also could not pick one spelling, because it has
no types.

**A prefix mark on the call.** `&f(x)`. The `&` in `&name/arity` asks
for the value with no call, and here it would ask for the call. A
prefix also does not say what it binds to in `&hooks.on_value(21)`.

**Other marks and names for the call.** `f!(x)` meets the `!` of an
error type, and `f?(x)` meets a name such as `recording?`. `f -> (x)`
is already a bare closure. `f[x]` reads as an index. `call` is the name
of a process call, as in `pid.call(msg, timeout)`.

**No mark and no `apply`.** Each collision would be an error with one
repair, which is a new name. A field that collides with a method from
another package is not always the author's to rename.

**The Elixir parameter list.** `fn a, b -> a + b end`, with no
parentheses on any untyped list. It drops more, and it mirrors the type
`(Int, Int -> Int)`. The bare closure must still write
`(a, b) -> a + b`, so the list would change each time a closure moves
between the two forms.

**A trailing `do` block.** `each(issues) do issue ... end`, as in Ruby
and Julia. It removes `end)` and makes nested callbacks read well. It
adds a keyword and a second place for an argument, and it works only for
the last parameter. It also does nothing for a closure in a variable or
a field.

**A brace block.** `(a, b) -> { ... }`, with the braces optional for one
expression. This is the JavaScript shape, and it gives one head for both
sizes. Braces are held for anonymous records
([TYPES.md](TYPES.md#anonymous-records)), and the two meet right after
the arrow. `row -> {id: row.id}` could be a block or a record.
JavaScript settles it by rule and makes the record take parentheses. A
closure that returns a record is the main use for anonymous records.
That rule would sit on the code people write most with them.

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
`fn(Int -> Int)` puts an opener on a type that has no `end`. A nominal
`Fn<(Int), Int>` turns nesting into angle brackets.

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
design stays in the first group. The full closure is the Elixir shape.
It differs in one place, which is the parentheses on a list with more
than one parameter.

## Compatibility and migration

This is a break. Koja is in Public Preview, so a break can ship before
1.0, but it touches a lot of code.

- **Declarations.** 1,858 in `lib`, `examples`, and `tests`, across 294
  files. Each `fn` becomes `def`. About 2,000 more sit in Koja source
  inside the Rust tests of the compiler. About 270 sit in the code
  blocks of `LANGUAGE.md`, `README.md`, and the other design docs.
- **Block closures.** 114 in `lib`, `examples`, and `tests`, across 31
  files. Each one gains an arrow, and 108 lose a return type. One bare
  parameter loses its parentheses. A body of one expression in a call
  argument becomes a bare closure.
- **Function types.** About 63 uses of `fn (A) -> B` in the same
  directories. Each one takes the new spelling.
- **`rescue` handlers.** 61 in `lib`, `examples`, and `tests`, across 23
  files. Each one gains an `end`. A handler with no `end` is a compile
  error that shows the new form, and the editor offers a quick fix.
- **A closure that uses `try` or `fail`.** Today it ends in
  `Result.Ok(...)` or forwards a `Result`. Under this design it ends in
  the plain value, or in a `try` on the forward. A rough scan found very
  few in the tree.
- **Other packages.** `remem`, `trail`, `postgres-koja`, and the rest
  carry the same forms.

A short closure of today does not change. A wrapped expression body
stays legal.

The compiler work, as far as it is known:

- The lexer gets `def`, and the parser reads it at every declaration
  site. The formatter, the diagnostics, hover, and `koja doc` print it.
- The error for a bare closure outside a call argument shows the full
  form.
- The parser reads `fn params -> body end` with the parameter rule. A
  declaration starts with `def`, so a function body can start with a
  closure.
- The parser reads `rescue binder -> statements end`. It reads one
  statement when the handler starts on the line of the arrow, and a
  block when it starts on the next line. Resolve already lowers a
  handler to a `match` arm body.
- The type checker treats a `break` and a statement of type `Never` as
  divergent, as it does a `return`. An arm or a handler can then end in
  `break`.
- The parser reads `_: T` in a closure parameter list. It reports a
  partly typed list, and a typed list with no parentheses.
- The parser reads `(A -> B)` in a type position, with `!` after the
  return type.
- The type checker gives a closure that uses `try` or `fail` the type
  `T ! E` from its body. It checks each later `try` or `fail` against
  the first. It reports a `try` or a `fail` where the destination has
  no `!`, and a channel body that ends in a `Result`.
- The type checker widens the body of a full closure into the return
  type its destination gives, as it does for a bare closure in a call
  argument. `adopt: (Cat -> Pet) = fn cat -> cat end` compiles.
- The type checker reads `apply` on a value of a function type as a
  call of that value. It reports a call that names a local, and a method
  call that names a closure field.
- The hint from #223 names the binding or a named function.
- The formatter prints the arrow on a full closure, and it prints a full
  closure with one expression in a call argument as a bare closure. It
  prints
  `fn (x) ->` as `fn x ->` and `fn () ->` as `fn ->`. The layout of a
  block closure stays.
- `grammar.ebnf` and `LANGUAGE.md`. The sentence in
  [TYPES.md](TYPES.md#functions-and-closures) that says a stored closure
  uses the block form stays true.
- `tree-sitter-koja` needs `def`, the full closure, the block handler,
  and the new function type. The Zed extension pins a grammar commit, so
  the grammar release comes first. The VS Code and Vim grammars need the
  same forms.

### The migration path

The break is hard. 0.22.0 removes the old forms, and no release warns
first.

A release that warns would only move the date of the break. It would
also keep two sets of forms alive for one release. The compiler, the
docs, `tree-sitter-koja`, and the VS Code, Vim, and Zed extensions would
each carry both. With a hard break, each of them changes once.

A release that warns also could not hold the new closure head.
`fn level -> Int` as a declaration and `fn issue -> ...` as a closure
cannot both parse.

No tool rewrites a project (decided 2026-12-21). The compile errors and
the changelog are the whole path for a user, so both have to be good.

- **Each old form gets its own error.** The parser keeps reading the old
  forms only to report that 0.22 removed them. Each error names the new
  spelling.
- **The parser recovers.** It reads the old form as the new one and goes
  on. One old line gives one error, and no cascade follows it.
- **The output stays usable at size.** A first compile of an old project
  can report thousands of errors.
- **Each removed form gets its own changelog entry.** The entry shows
  the new spelling.

| Old form                | The error says                       |
| ----------------------- | ------------------------------------ |
| `fn name(...)`          | a declaration starts with `def`      |
| `fn (A) -> B` in a type | a function type is `(A -> B)`        |
| `fn (x) body end`       | a closure body starts after an arrow |
| `fn (x) -> T body end`  | a closure states no return type      |

### The staging on `main`

The parser accepted both forms while `lib`, `examples`, and `tests`
moved over. The old forms went before the 0.22.0 tag, so no release
ships both.

`def` landed first. While both keywords declared, `fn` with a name was
still a declaration. The head `fn x ->` waited for the step that ended
that.

The 0.22.0 tag ships the new forms only. Each old form is one parse
error with a fix for the editor, and the parser then reads the new
form.

- `fn (x) body end` reports that a closure body starts after an arrow.
  The fix adds the arrow.
- `fn (x) -> T body end` reports that a closure states no return type.
  The fix removes the type.
- `fn (A) -> B` in a type reports the new spelling. The fix writes
  `(A -> B)`.

The old head with a return type and the new head with a body on the
line of the arrow sit in the same place, so the parser needs a rule.
Only a head in parentheses gets the check, and only when text follows
the arrow on its line. `fn ->` and `fn x ->` are always new, because
the old head always had parentheses. The parser reads a type after the
arrow, and the type is an old return type in two cases.

- An expression starts after the type on the same line, as in
  `fn (n: Int) -> Int n + 1 end`. `(`, `-`, `and`, and `or` do not
  count, because each can continue an expression.
- The type ends the line, and a statement follows before `end`.

In any other case the text is the body, as in `fn (a, b) -> (b, a) end`
and `fn (a) -> Point{x: a} end`.

The rule has two costs. A closure gets the wrong error when its body
starts on the line of the arrow with only a value that reads as a type,
and more statements follow on later lines. The old shapes
`-> Int (n + 1) end` and `-> Int -n end` read as a body.

The formatter is not a migration tool. It does not read a file that
has an old form, so the fix in the editor is the way to move a file.

## Interactions and open questions

The numbers match the draft of 2026-12-16, so a closed question keeps
its number.

1. **The order of the fallbacks.** The first idea was that a closure
   which needs a return type becomes a named function. This document
   puts the destination of the closure before that, because a named
   function cannot capture. The order is not agreed.
2. **A closure on the last line of a match arm.** Closed on 2026-12-21.
   The full form is the spelling for a closure that stands alone (see
   [A closure that stands alone](#a-closure-that-stands-alone)).
3. **The same rule for a function.** A `-> Result<T, E>` function can
   use `try` and `fail` today, and its body does not wrap. Under this
   design it is the one body left where an error leaves by control flow
   and a success leaves as data. A rough scan found 86 such functions in
   `lib`, `examples`, and `tests`, and none uses `try` or `fail`.
   Extending the rule would change
   [ERROR-HANDLING.md](ERROR-HANDLING.md) and `LANGUAGE.md`. This is not
   decided.
4. **A channel body that ends in a `Result`.** Closed on 2026-12-24.
   With a destination, the mismatch is an error. With none, the
   compiler reports the `Result` and asks for a `try`, so no body
   infers a `Result` in a `Result` in silence.
5. **Parentheses in a parameter.** Closed on 2026-12-21. `f: (T -> U)`
   is noisier than `f: fn (T) -> U`, and the parentheses stay required
   so the type has one spelling.
6. **A parameter of the unit type.** Closed on 2026-12-21. `(() -> Int)`
   stays legal and gets no special rule.
7. **A middle of a chain.** `list.map(x -> ...).filter(...)` has no
   binding to annotate, and Koja has no type arguments at a call. When
   the body cannot fix the type, the chain must be split.
8. **The fix path in 0.22.** `GAPS.md` agreed on 2026-10-04 to make
   `return`, `break`, and `fail` valid as a one-statement body after an
   arrow. A bare closure such as `_ -> fail ApiError.Unauthorized` needs
   it. Whether 0.22 includes it is not decided.
9. **A bare closure in parentheses that stands alone.** Closed on
   2026-12-23. `(x -> x + 1)` outside a call argument is a parse error,
   like every bare closure there. The parser asks for the full form.
10. **An old declaration at the top level of a script.** Closed on
    2026-12-21. In a type body, a protocol, or a module file a closure
    cannot stand alone, so `fn level -> Int` there is an old declaration
    and the error is exact. At the start of a statement in a script, a
    name after `fn` is also an old declaration and gets the same error.
    A closure that stands alone there has no use. `fn ->` and `fn _ ->`
    have no name, so they are closures in every place. A rule that reads
    what follows the arrow can narrow this later if the REPL needs it.
11. **The collision rules for a call.** Closed on 2026-12-26 (see
    [Calling a closure](#calling-a-closure)). The work is in 0.22.
    - `apply` is the only call of a closure.
    - `name(args)` is an error when `name` is a local. A function of that
      name changes only the hint.
    - The error for a local sits at the call, not at the binding that
      takes the name.
    - `x.name(args)` is a method call only, so a field always takes
      `apply`.
    - `add(1)(2)` stays an error.

Two known gaps sit next to this design and are not part of it. A `type`
alias for a function type can be called, but it does not give a closure
its parameter types, and a field of that type does not compile
([#234](https://github.com/koja-lang/koja/issues/234)). A closure
annotation cannot name a type parameter of the enclosing function.

## Out of scope

- A bare closure outside a call argument. A later release can add it
  with no break.
- A closure after the call, in any spelling.
- Flattening nested callbacks, as Gleam does with `use`.
- Type arguments at a call.
- Destructuring a tuple parameter.
- Capture semantics. A capture stays a copy.
