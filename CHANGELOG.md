# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- A block closure has a head that ends with an arrow, as in `fn x -> x + 1 end`. One parameter with no type takes no parentheses. A parameter with a type, or more than one parameter, takes parentheses, as in `fn (a: Int, b: Int) ->`. A closure with no parameters is `fn -> 42 end`. A parameter with no type takes its type from the place the closure goes, such as a call argument. `koja format` prints a block closure with this head.
- A closure that uses `try` or `fail` has an error channel. The body ends in the plain value and the closure returns a `Result`, as the body of a `!` function does. The place the closure goes gives the types, as in `run(s -> (try parse(s)) + 1)` for a parameter of type `(String -> Int ! ParseError)`. With no such place, the first `try` or `fail` gives the error type. A `try` or a `fail` where the function type has no `!` is a compile error.
- A block closure widens its last expression and each `return` into the return type of the place it goes. `adopt: (Cat -> Pet) = fn cat -> cat end` compiles, as a short closure in a call argument does.
- A function body can start with a closure, as in `def adder(n: Int) -> (Int -> Int)` with the body `fn x -> x + n end`.
- A function type takes an error type after `!`, as a function signature does. `(String -> Int ! ParseError)` is the same type as `(String -> Result<Int, ParseError>)`. With no return type before the `!`, the success type is unit, as in `(String -> ! WriteError)`.
- The `_` parameter of a closure takes a type, as in `list.reduce(0, (acc: Int, _: Int) -> acc + 1)` and `fn (_: Int) -> 0 end`.
- A `rescue` handler can be a block. A handler that starts on the line after the arrow holds statements and runs to `end`, so it can release a resource before it fails.
- A `rescue` handler can leave with `return` or `break`, as in `rescue _ -> return false end`. A `return` or a `fail` leaves the function that holds the handler.
- An arm of an `if`, `cond`, `match`, or `receive` that gives a value can end in `break`. The other arms set the type.
- `.apply(...)` calls any closure. `inc.apply(1)` is the same call as `inc(1)`, and `answer.apply()` is the same call as `answer()`. A closure that a call returns can be called in place, as in `add(1).apply(2)`. Signature help shows the function type inside the parentheses of a closure call.

### Changed

- **Breaking change.** The `def` keyword declares a function. `fn greet(name: String) -> String` becomes `def greet(name: String) -> String`, and a private function is `priv def`. The keyword applies to a package function, a method in a type body or in an `impl`, `extend`, or `builtin` block, a protocol method, and an `@extern` function. A declaration that starts with `fn` is a compile error that names `def`, and the editor offers a quick fix for it. A diagnostic, a hover, signature help, and `koja doc` show `def`.
- A function type puts the parameter types before the arrow, inside one pair of parentheses. `fn (Int, String) -> Bool` becomes `(Int, String -> Bool)` and `fn () -> Int` becomes `(-> Int)`. A tuple parameter keeps its own parentheses, as in `((Int, Bool) -> Int)`. A diagnostic, a hover, and `koja doc` show a function type in the new spelling.
- **Breaking change.** A closure that uses `try` or `fail` and ends in `Result.Ok(...)` is a compile error. End the body in the plain value, or add `try` to forward a `Result`.
- `koja format` prints a block closure in a call argument as a short closure when the body is one expression. `issues.map(fn issue -> issue.title end)` becomes `issues.map(issue -> issue.title)`.
- **Breaking change.** The parameters of one closure are all typed or all untyped. `(acc: Int, x) -> acc + x` is a compile error. Write `(acc: Int, x: Int) -> acc + x`, or `(acc, x) -> acc + x` when the call gives the types.
- `koja doc` labels a function `def`. The label shows on a function page, in a package index, in `search-index.json`, and in `koja doc search` output such as `# Global.List.append/2 (def)`. The anchor of a function on a type page is `#def-<name>-<arity>`, so a link to `#fn-append-2` becomes `#def-append-2`.
- `def` is a reserved word. A variable, a parameter, a field, or a function with the name `def` needs a new name.
- The editor outline shows a function by its parameters and return type, as in `(self, item: T) -> Stack<T>`, with no keyword.
- The hint for a `return` that does not fit the type of a closure body names the two ways to state the type, which are an annotation on the binding and a named function with `&name/arity`.
- The `cannot infer type parameter` error has a hint that names an annotation on the binding.
- **Breaking change.** A `rescue` handler closes with `end`. `port = parse_port(raw) rescue _ -> 8080` becomes `port = parse_port(raw) rescue _ -> 8080 end`. A handler with no `end` is a compile error that shows the new form, and the editor offers a quick fix.
- **Breaking change.** A closure in a field is called with `.apply(...)`. `button.on_click(5)` becomes `button.on_click.apply(5)`. `button.on_click(5)` always calls a method, and it is a compile error when `on_click` is only a field. The editor offers a quick fix.
- **Breaking change.** A call is a compile error when a local closure and a function share the name and both take that number of arguments. With `def inc(x: Int) -> Int` and a local closure `inc`, write `inc.apply(1)` to call the closure or `App.inc(1)` to call the function of the package `App`.

### Removed

- **Breaking change.** A closure head with no arrow is a compile error. `fn (x) x + 1 end` becomes `fn x -> x + 1 end`. The editor offers a quick fix.
- **Breaking change.** A closure states no return type. `fn (x: Int) -> Int x + 1 end` becomes `fn (x: Int) -> x + 1 end`. To state the type, annotate the binding or pass a named function with `&name/arity`. The editor offers a quick fix that removes the type.
- **Breaking change.** The `fn (...)` spelling of a function type is a compile error. `fn (Int, String) -> Bool` becomes `(Int, String -> Bool)`. The editor offers a quick fix.

### Fixed

- A closure whose body ends in an assignment returns unit.
- A value of a `type` alias for a function type can be called. With `type Handler = (Int -> Int)` and a parameter `h: Handler`, `h(1)` compiles.
- The compiler no longer crashes on a field access of a function value, such as `f.name`. It reports that a function value has no such field.
- The compiler no longer crashes on a `for` body where every path returns, or on an `if` where each branch calls `Kernel.panic` before its last line.
- The compiler no longer crashes on a `loop` that returns before its `break`.
- A closure whose body ends in a call that never returns, such as `Kernel.panic`, takes the return type of the place it goes. `stop: (Int -> Int) = fn n -> Kernel.panic("no") end` compiles.
- A value takes the parts that an expected type knows when one type parameter of that type has no type yet. `Config{create: fn -> Result.Ok(7) end}` compiles for `struct Config<T>` with the field `create: (-> Result<T, String>)`, and `T` is `Int`. An argument of a generic function does the same, as in `wrap(Result.Ok(1))` for a parameter of type `Result<T, String>`.
- The arms of a `match`, an `if`, a `cond`, or a `?:` fill each other's type arguments under such an expected type. A closure with `Result.Ok(7)` in one arm and `Result.Err("boom")` in another compiles in that `create` field.

## [0.21.4] - 2026-12-17

### Added

- Homebrew installs Koja on macOS and Linux with `brew install koja-lang/tap/koja`. Each release updates the tap. `koja` follows the newest release, and a formula such as `koja@0.21` stays on one minor line.

### Fixed

- A closure body that assigns to a captured variable no longer gives a wrong value, a compiler panic, or a crash. The variable is a copy inside the body, so the outer variable keeps its value and each call starts from the captured value. With `total = 10`, a closure with the body `total += n` and then `total` gives `12` for `add(2)`, and `total` is still `10`.
- A `return` in a block closure with no return type is checked against the type of the last expression. `nums.map(fn (x: Int) ... end)` with `return "big"` and a last expression of `x` reports a return type mismatch, and the compiler no longer panics. A closure that ends with a `return` takes the type of that value, so `pick = fn (n: Int) return 2 end` compiles.
- A variable that gets its first value in one arm of an `if` or a `cond` stays valid after the block when another arm returns, panics, or breaks. A `String` or a `List` in such a variable is no longer freed too early under `--backend=llvm`.

## [0.21.3] - 2026-12-09

### Added

- A short closure takes more than one parameter, as in `list.reduce(0, (acc, x) -> acc + x)`. A parameter in parentheses can carry a type, as in `list.map((x: Int) -> x + 5)`.

### Fixed

- More than one process can read a constant that holds a recursive value or a value from a literal protocol under `--backend=llvm`. For `enum Tree` with a `Node(Int, Tree, Tree)` variant, processes that read `const ROOT = Tree.Node(1, Tree.Leaf, Tree.Leaf)` at the same time no longer crash or get a wrong value. The same is true for `const LABEL: Label = 42` when `Label.from_int` builds a string.
- The body of a closure argument reads its type from the expected type of the call. `results: List<Result<Int, String>> = list.map(x -> Result.Ok(x))` compiles. The same call also compiles as an argument or as the result of a function.
- A short closure body that fits the return type of its parameter takes that type. `sizes: List<Int32> = list.map(x -> 1)` and `mixed: List<Int | String> = list.map(x -> x)` compile.
- A value in the payload of an enum variant reads its type from the variant. For a function that returns `(Connection, Result<Option<Event>, Error>)`, the line `return (conn, Result.Ok(Option.None))` compiles.
- `koja format` keeps a comment that sits between `=` and a closure. A comment before a value goes above the statement or element that holds the value.

## [0.21.2] - 2026-11-29

### Added

- `TCPSocket.descriptor()` returns the file descriptor of a connection, as `TCPListener.descriptor()` does. A process calls `watch` on it to get an `IO.Ready` message when the connection has bytes to read.

### Changed

- `map = map.remove(key)` and `set = set.remove(item)` are faster, most of all on a large table.

### Fixed

- `Map` and `Set` under `--backend=llvm` no longer use tombstones. `remove` takes the entry out of the table and shifts the entries after it back. A tombstone stayed in the table after each `remove`, so a later `put` or `insert` could store a key twice, and a lookup of a missing key could hang after many removes.
- A binary pattern with an integer segment that does not sit on byte boundaries compiles under `--backend=llvm`. `<<reserved::1, stream::31>>` binds both fields, and `<<5::3, rest::5>>` tests the literal.
- `IOReady.Read(descriptor)` and `IOReady.Write(descriptor)` under `--backend=llvm` bind the descriptor that became ready, as the interpreter does. A process that watches more than one descriptor can tell them apart.
- A binary pattern under `--backend=llvm` matches a `Bits` value by its bit length, as the interpreter does. `<<first::8>>` does not match a value of 12 bits.
- A `: Bits` rest segment under `--backend=llvm` keeps the partial last byte of the value. For `<<0xAA, 5::4>>`, the arm `<<head::8, rest: Bits>>` binds `rest` to `<<5::4>>`.

## [0.21.1] - 2026-11-27

### Added

- An enum variant pattern and a struct pattern match one member of a union. For a `Result<Int, ParseError | NetError>`, the arm `Result.Err(ParseError.BadDigit(pos)) ->` compiles, and so does `Cat{name: n} ->` for a `Cat | Dog` value. A `match` is exhaustive when its arms cover every variant of each member.
- A `match` arm on a union can name more than one member, as in `rest: Bool | String ->` for a `Bool | Int | String` value. The arm runs for each of those members, and `rest` is a `Bool | String`.

### Changed

- A number literal that does not fit the type of an annotated declaration reports the value and the range, as in ``local `tiny` expects `Int8`, but value `300` does not fit in `Int8` (range -128..=127)``. A reassignment and a write to a field report the same.
- A type declaration that is a member of a union inside its own definition is a compile error, as in `type Tree = Int | List<Float | Tree>`. Give the inner union a type declaration of its own, as in `type Item = Float | Tree` with `type Tree = Int | List<Item>`.

### Fixed

- A generic function can return a union that uses its type parameter. `fn wrap<T>(item: T) -> Int | List<T>` with the body `[item]` compiles. A local variable of such a type works too, and so does a method of a generic struct.
- A number literal takes the width of the local or the field on a reassignment, a write to a field, and a compound assignment. For `small: Int32 = 1`, the lines `small = 2` and `small += 1` compile, and so does `self.count += 1` for an `Int32` field. A sized value widens into an `Int` local or field, as in `total = small`.
- A member of a union widens on a reassignment and on a write to a field. For `pet: Pet = cat`, the line `pet = dog` compiles, and so does `home.pet = dog` for a field of type `Pet`. A union with fewer members widens the same way. A local with no annotation keeps the type of its first value.
- The value of a reassignment reads its type from the local. For `found: Option<Int>`, the line `found = Option.None` compiles, and `items = []` compiles for a list.
- A member of a union widens in the payload of a generic enum variant. For `type Pet = Cat | Dog`, a function that returns `Option<Pet>` can end with `Option.Some(cat)`. This works in every position that names the type, and for `Result.Ok`, `Result.Err`, and the variants of each generic enum. A literal works the same way, so `x: Option<Int32> = Option.Some(42)` compiles.
- A generic struct literal, variant constructor, or function call takes its type arguments from a member of the expected union. For a `String | Box<Int32>`, the value `Box{value: 3}` compiles, and so do `Option.None` for a `String | Option<Int>` and `List.new()` for a `String | List<Int>`. When two members have the same generic type, the values decide.
- A union that uses a type parameter is the same type as the union written by hand when the parameter gets its type. For `struct Holder<T>` with a field `value: String | T`, the field of a `Holder<Int | Bool>` is a `Bool | Int | String`, and the field of a `Holder<String>` is a `String`. A function that returns `Int | T` returns an `Int` when `T` is `Int`. In a generic body, a `match` on an `Int | T` value with the arms `n: Int ->` and `t: T ->` runs the first arm when `T` is `Int`.
- A type declaration of a union takes the members of a type declaration of a union that the file declares later. For `type B = Int | A` followed by `type A = String | Bool`, `B` is a `Bool | Int | String`, and a `match` on a `B` value can have a `text: String ->` arm. A union inside a type argument, a tuple, or a function type does the same, so `type Row = List<Int | A>` is a `List<Bool | Int | String>` in each order of the two declarations.
- A member of a union widens in a tuple literal that is an argument of a generic function. For a `List<(String, Pet)>`, `pets.append(("tom", tom))` compiles when `tom` is a `Cat`.
- A destructuring assignment from a tuple literal follows the rules of a plain assignment for each name. For `pet: Pet` and `small: Int32`, the line `(pet, small) = (dog, 7)` compiles.
- A `match` arm can give a binding the type of the value it matches, as in `n: Int ->` for an `Int` value. The arm matches every value, the same as `n ->`. The annotation also works inside enum, tuple, and struct patterns, as in `Option.Some(n: Int) ->`.
- A struct literal takes its type arguments from a type declaration of a generic type. For `type IntBox = Box<Int32>`, the line `box: IntBox = Box{value: 3}` compiles.

## [0.21.0] - 2026-11-22

### Added

- A `type` alias of a union can name itself in a type argument of `List`, `Map`, `Set`, or a generic struct or enum, as in `type Value = Int | String | List<Value>`. Two aliases can name each other the same way. A recursive alias is a type of its own, so two recursive aliases with the same members are different types.
- A union satisfies a protocol bound when every member implements the protocol, so a `Cat | Dog` value can go to `fn show<T: Label>(value: T)`. A call through the bound runs the function of the member the value holds. The protocol must take `self` in every function and name `Self` in no other position.
- A literal in a position that expects a union builds one member of it. `"text"` is the `String` member and `true` is the `Bool` member. Without such a member, the literal goes to the one member that implements its literal protocol, and it is an error when two members do.
- Each entry of a list or map literal flows into the expected element type the way an argument does. `List<Int | String> = [1, "a"]`, `List<UInt8> = [1, 2, 3]`, and a `List<Shape>` literal that holds a `Circle` and a `Square` compile.
- `JSON.Number` holds a JSON number as its text. `to_int()` and `to_float()` convert it and fail with `NumericConversionError`. `to_int()` accepts a number with a fraction of zero, so `1.0` and `1e2` are integers.
- `JSON.NULL` is the JSON `null` value, of the new type `JSON.Null`.
- `JSON.get(value, key)` returns the value of a key in a JSON object as an `Option<JSON.Value>`, and `Option.None` when the value is not an object. `JSON.Object.get(key)` does the same for an object.
- `HTTP.Version` names the HTTP version of a message: `HTTP1_0`, `HTTP1_1`, or `HTTP2`.
- `HTTP.Method` gains `Connect`, `Query`, and `Trace`, so an exhaustive `match` needs three more arms.
- Every `HTTP` client function takes a trailing `timeout: Option<Duration> = Option.None`. It bounds the whole request except the DNS lookup, and a request that passes it fails with `HTTP.Error.Timeout`.
- `HTTP.patch`, `HTTP.post`, `HTTP.put`, and `HTTP.request` take a `Binary | String` body.
- `Request.text()` and `Response.text()` decode the body as UTF-8 and fail with `String.ConversionError`.
- `Request.serialize()` encodes a request as HTTP/1.1 bytes. It adds `Host` and `Content-Length` when the headers have none.
- `Status.reason()` returns the standard reason phrase for a code, or `""` when there is none.
- `IO.Writer.write_all(data, options)` writes all of `data`. It is a default body on the protocol, so `IO.Descriptor`, `TCPSocket`, and every other writer have it. It calls `write` until the destination has accepted every byte. `options.timeout` bounds each `write`, not the whole call, and a failure can come after some bytes are written. The contract of `write` now says that a call with data writes at least one byte or fails.
- `TLSConfig.with_alpn(protocols)` names the application protocols a client offers during the TLS handshake, as in `TLSConfig.client().with_alpn(["h2", "http/1.1"])`. `TCPSocket.alpn()` and `TLSSession.alpn()` return the protocol the server selected as an `Option<String>`, with `Option.None` when it selected none and on a connection without TLS. The list is the new field `TLSConfig.alpn`, which is empty by default. A name that is empty or longer than 255 bytes fails the client handshake with the new variant `TLSError.ProtocolNameInvalid`, so an exhaustive `match` on `TLSError` needs one more arm. A server handshake ignores the list.
- `TCPSocket.set_nodelay(enabled)` and `Socket.set_nodelay(enabled)` turn the `TCP_NODELAY` option on or off, and fail with `Socket.Error`. A new connection keeps the system default, which is off. A package that writes a message and then waits for the reply turns it on after `connect` or `accept`.
- `Socket.Error.Closed` means the socket is no longer open, the same meaning as `IO.Error.Closed`. `accept`, `bind`, `listen`, and `connect` on a closed socket fail with it in place of `Socket.Error.Unknown(0)`, and a `TCPServer` whose listener is closed reports it. An exhaustive `match` on `Socket.Error` needs one more arm.
- `PACKAGE_NAME` and `PACKAGE_VERSION`, constants every package declares from the `name` and `version` fields of its `koja.toml`.
- `Koja.version()` returns the version of the toolchain that compiled the program, the same string `koja --version` prints.

### Changed

- **Breaking change.** `JSON.Value` is the union `Null | Bool | Number | String | List<Value> | Object`, not an enum. A `match` arm names a type with a binding, so `Value.String(text) ->` becomes `text: String ->` and `Value.Array(items) ->` becomes `items: List<JSON.Value> ->`. The constructors `Value.null`, `Value.bool`, `Value.int`, `Value.float`, `Value.string`, `Value.array`, `Value.object`, and `Value.entry` are gone. A `String`, a `Bool`, a `List<JSON.Value>`, or a literal is a value as it is, `Value.Null` becomes `JSON.NULL`, and an `Int` or `Float` variable takes `.to_json()`.
- **Breaking change.** `JSON.decode` returns each number as a `JSON.Number` with the text it had, in place of an `Int` or a `Float`. Call `to_int()` or `to_float()` where the code needs one. An integer too large for 64 bits no longer fails the decode, a long fraction keeps every digit, and `JSON.encode` writes the same text back.
- **Breaking change.** `Request.body` and `Response.body` are `Binary`. `response.body` becomes `try response.text()` where the code needs a `String`, and `body_as_binary()` is gone. `Response.new(status, body)` takes `Binary | String` and sets `Content-Length` from the byte size, not the character count.
- **Breaking change.** `Request.uri`, a `URI`, replaces `Request.path`. `request.path` becomes `request.uri.path`, and the query moves to `request.uri.query`. `Request.Parser` fills `uri.host` and `uri.port` from the `Host` header. It keeps the query as it arrived, so `uri.query` can hold text that `URI.parse` rejects, such as `tag[]=a`.
- **Breaking change.** `Request.Parser` and `Response.Parser` replace `Parser.parse_request` and `Parser.parse_response`. A parser reads a stream in pieces. `feed(bytes)` adds bytes, and `next()` returns the next event, or `Option.None` when it needs more. The events are the message with an empty body, a `Data(Binary)` for each piece of the body, and `End`. A parser has no body limit, so its owner counts the `Data` bytes. `Parser.Options` caps the head at 16 KiB. Both parsers fail with `Parser.Error`, which is `HeadersTooLarge`, `Malformed(String)`, or `UnsupportedMethod(String)`.
- **Breaking change.** The parsers reject messages that `HTTP.Parser` accepted. These are `Malformed`: a `Content-Length` that is not a number, two `Content-Length` headers that differ, `Content-Length` with `Transfer-Encoding`, an HTTP/1.1 request without exactly one `Host` header, a space before the colon of a header, a bare CR or LF in the head, and a request target with a `#` or an invalid path. The parsers drop the reason phrase of a response and the trailers of a chunked body.
- **Breaking change.** The `HTTP` client functions fail with `HTTP.Error | Socket.Error | IO.Error | TLSError`, so a network failure keeps its own type. `HTTP.Error` is now `BodyTooLarge`, `InvalidUrl(String)`, `Parse(Parser.Error)`, or `Timeout`. A union has no `message()`, so `rescue e -> fail e.message()` becomes a `match` on the type of `e`.
- **Breaking change.** `Request.version` and `Response.version` are an `HTTP.Version` that defaults to `Version.HTTP1_1`. `version: "HTTP/1.1"` becomes `version: Version.HTTP1_1`, or leave the field out.
- **Breaking change.** `Status` holds only its `code`. `Status.new(503, "Service Unavailable")` becomes `Status.new(503)`, and `status.reason` becomes `status.reason()`.
- **Breaking change.** `Response.serialize()` returns `Binary`. The status line is always `HTTP/1.1` with `status.reason()`.
- **Breaking change.** `IO.Error.last()`, `File.Error.last()`, `Socket.Error.last()`, and `IO.Error.from_errno()` are gone. Each one read a value that a different failed call could replace first. Every function that can fail already returns its error, so match on that error. `from_code` on the three enums stays but is no longer in the docs.
- The `HTTP` client reads the response as bytes, so a binary body arrives whole and a multibyte character split across two reads no longer fails. It turns `TCP_NODELAY` on, skips a 1xx response other than 101, and fails with `HTTP.Error.BodyTooLarge` for a body over 16 MiB.
- `koja format` puts each element of a list, map, or tuple literal on its own line when the literal does not fit on one line. The broken form has no trailing comma, and a literal that fits stays on one line. Binary literals still pack.

### Fixed

- A write to a socket whose peer has closed fails with `IO.Error.BrokenPipe`. Before, the OS ended the whole program with SIGPIPE. A write to stdout or stderr after the reader has gone still ends the program with SIGPIPE, so `app | head` behaves like other tools.
- A failed call on a file, a descriptor, a socket, or a TLS connection always reports its own cause. Before, a program with many processes could get the cause of a different failed call, such as `File.Error.NotFound` in place of `File.Error.AlreadyExists`.
- A process that receives a message always takes on the `Process.Context` of the sender. Before, a compiled program could give that context to a different process, so a `Trace` span could join the wrong trace.
- `Socket.connect`, `TCPSocket.connect`, and the `HTTP` client report the real cause of a failed connection in a compiled program, such as `Socket.Error.ConnectionRefused`.
- A block closure checks its last expression against its declared return type, the way a function does. A member widens into a declared union, as in `fn (cat: Cat) -> Pet cat end`, and a value of another type is a compile error.
- The arms of an `if`, a `cond`, a `match`, a `receive`, or a `?:` can yield different members of a union when the position expects that union, as in `pet: Pet = likes_cats ? cat : dog`.
- `==` and `!=` compare a union with one of its members on either side, as in `pet == Cat{name: "Tom"}` and `tom == pet` where `pet` is a `Cat | Dog`. A narrower union compares with a wider one the same way.
- A struct can hold a union that names the struct, as in `struct Node` with a `next: Int | Node` field.
- A constant of a union type takes a value of one member, as in `const NOTHING: Value = Null{}`, and so does a union field of a struct constant.
- A constant of type `Int` or `Float` takes a sized number from another constant, as in `const WIDE: Int = SMALL` where `SMALL` is an `Int32`, and so does an `Int` or `Float` field of a struct constant.
- A compiled program can hold a struct constant of a recursive type, as in `const LEAF: Node = Node{value: 1, next: Option.None}` where `Node` has a `next: Option<Node>` field.
- A function can end with a `return` statement, as in a `fn answer -> Int` whose only statement is `return 42`.
- A compiled `for` loop over a `List` no longer copies the list on each step. `List.map`, `filter`, and `reduce` are faster for the same reason.
- A `for` loop over a `String` runs in linear time. `String.downcase`, `upcase`, `codepoints`, and the other functions that walk a string are faster for the same reason.
- A backtrace from a compiled program shows each function name as written, such as `Stack.pop_item`. It includes a function whose name starts with `_` and the frame of a top-level `test`.
- A compiled program stops at startup with a clear message when a command-line argument is not valid UTF-8.
- A package can hold two test files with the same name in different directories, and `koja test` runs both.

## [0.20.1] - 2026-11-06

### Added

- A `fn` typed field can default to a named function reference, as in `on_reject: fn (Int) -> () = &ignore_reject/1`. A constant still does not hold one.

### Changed

- A public struct or enum variant whose field default names a `priv` constant or `priv fn` is a compile error, the same as a public field whose type is `priv`. Before, a public struct's default could read a `priv` constant.

### Fixed

- A `Map` or `Set` keyed by a union, by an enum with its own `Hash` impl, or by a generic struct whose `Hash` and `Equality` impls are conditional compiles under `--backend=llvm`. Before, each one typechecked and ran under the interpreter but failed LLVM codegen with "does not implement Hash".
- `==` and `!=` accept a static method call or a qualified constant as the right operand, so `p == Point.ORIGIN` and `i == Outer.Inner.make(1)` typecheck, as does `Option.Some(i) == Option.Some(Outer.Inner.make(1))`. Before, the right operand was resolved twice and the second pass read the path as an unknown identifier or as a static call on a value. An operand of `==` that fails to typecheck now reports once.
- A type parameter that appears only in a protocol bound's arguments is inferred from the bounded type's conformance. `fn drain<R: IO.Reader<E>, E>(source: R)` called with an `IO.Descriptor` fills `E` with `IO.Error`, and `fn count<T, Cursor, E: Enumeration<T, Cursor>>(source: E)` called with a `List<Int>` fills `T` and `Cursor`. Before, both failed with "cannot infer type parameter", and a generic consumer of `IO.Reader<E>` had to name one error type in its bound. When no conformance answers, the call reports the empty parameter once. Before, a second error named the bound with `<unresolved>` in it.
- `assert` types a comparison in either direction, so `assert Option.None == p` and `assert 0 == n` on a `UInt32` typecheck the way `assert p == Option.None` and `assert n == 0` do. Before, only the right operand took its type from the left. An operand that fails to typecheck now reports once. Before, the failure was followed by four more errors that named the internal `$assert_left_0` temporary.
- A `Map` or `Set` keyed by a type alias to a union, such as `type Key = Int | String` and `Map<Key, Int>`, accepts a member of the union as a key, so `table.get(7)` and `table.put("seven", 7)` typecheck. Before, both failed with "type parameter `K` of `Map` cannot be both `Key` and `Int`".
- A protocol default method that collides with a function the type already defines reports `already defined` at the `impl` block or header entry, with a note at the previous definition. Before, the method was dropped silently and the first call reported an unrelated error.
- An operator stays quiet when an operand already failed to typecheck. Before, `not nope` and `nope + 1` reported the unknown identifier and then a second error about an `<unresolved>` operand.
- A string interpolation whose expression fails to typecheck reports once. Before, `"#{nope}"` reported the unknown identifier twice, because the resolver wrapped the failed expression in `.format()` and walked it again.

## [0.20.0] - 2026-10-10

### Added

- `IO.Reader<E>` and `IO.Writer<E>`, the stream protocols, generic in the error each implementor fails with. A type that implements `read(count, options) -> Binary ! E` gets `read_string(count, options)` and `read_line(options)` from the protocol, each failing with `E | String.ConversionError`. `read_line` returns `Option<String>`, with `Option.None` at end of input. `IO.Writer<E>` requires `write(data, options) -> Int ! E`. `IO.Descriptor` implements both as `IO.Reader<IO.Error>` and `IO.Writer<IO.Error>`. `TCPSocket` implements both as `IO.Reader<IO.Error | TLSError>` and `IO.Writer<IO.Error | TLSError>`, so a TLS failure on an open connection keeps its name instead of folding into a stream error. A call site never writes `E`. A bound does, as in `fn drain<S: IO.Reader<IO.Error>>(source: S)`.
- `IO.Error`, the error for an open stream, with `BrokenPipe`, `Closed`, `ConnectionReset`, `Interrupted`, `TimedOut`, and `Unknown(Int)`. `File.Error`, the error for a path, with `AlreadyExists`, `DirectoryNotEmpty`, `InvalidPath`, `IsDirectory`, `NotDirectory`, `NotFound`, `PermissionDenied`, and `Unknown(Int)`. Each has `from_code(code) -> Option<Self>`, `last()`, and `message()`.
- `IO.Reader.Options` and `IO.Writer.Options`, each with `timeout: Option<Duration> = Option.None`. Every stream read and write takes one as a trailing parameter with an all-default value, so `socket.read(16, IO.Reader.Options{timeout: Option.Some(limit)})` bounds one call and `socket.read(16)` waits without limit. A call that passes its timeout fails with `IO.Error.TimedOut`. A timed out write can follow a partial write, so the count returned by an earlier `write` is the only record of what was sent. On both backends a timeout is a bounded reactor wait, the mechanism `receive ... after` uses, so no socket option is set.
- `TCPSocket.connect(host, port, timeout)`, `connect_addr(addr, timeout)`, `connect_tls(host, port, timeout)`, and `connect_tls_with(host, port, config, timeout)` take a trailing `Option<Duration>` that bounds the TCP handshake. It defaults to `Option.None`. DNS resolution is not bounded. The two TLS forms apply the same bound again, measured anew, to the TLS handshake.
- `TCPListener.accept(timeout)`, `TCPSocket.upgrade_tls(host, config, timeout)`, `accept_tls(config, timeout)`, `TLSSession.connect(descriptor, host, config, timeout)`, and `TLSSession.accept(descriptor, config, timeout)` take a trailing `Option<Duration>`, `Option.None` by default, that bounds the wait for a connection or the handshake.
- `IO.Descriptor.block` takes a trailing `timeout: Option<Duration> = Option.None` and returns `Bool`, `true` when the wait ended on the timeout. `Socket.accept` and `Socket.connect` take the same parameter. A `Duration.ZERO` bound is a poll on every one of them, so `listener.accept(Option.Some(Duration.ZERO))` returns a pending connection at once and fails with `Socket.Error.TimedOut` when the backlog is empty.
- `IO.Descriptor.Interest`, with `Readable` and `Writable`, names the readiness a process waits for. `IO.Descriptor.block` and `IO.Descriptor.watch` take one.
- A `const` can hold a list, map, or set literal, such as `const PRIMES = [2, 3, 5, 7]` or `const PORTS = ["http": 80]`, and a struct or enum variant whose fields hold one. A constant value takes the same grammar as a field default, so it can also read another constant declared anywhere in the program. A collection constant is built once at program start and every read borrows the shared value. A constant that depends on itself through other constants is a compile error.
- A union widens into a wider union that holds all of its members, the same way one member does. A `Cat | Dog` value flows into a `Cat | Dog | Fish` slot, and a function that fails with `ParseError | NetError` can be called with `try`, or rescued with `rescue e -> fail e`, from one that fails with `ParseError | NetError | AuthError`. Before, both were type errors.
- `@experimental` marks a declaration as unstable. Every use warns with `` `Name` is experimental and may change in a later release. ``, the tag's optional message, and a hint that names the opt-in. It goes where `@deprecated` goes, with the same carve-outs inside the tagged declaration and in `impl`/`extend` blocks on a tagged target, and does not combine with `@doc false`. `koja doc` marks a tagged item `experimental` and renders an `Experimental` callout.
- `experimental = true` under `[project]` in `koja.toml` accepts `@experimental` declarations in that package's own files without a warning. The flag is per package, so a dependency's flag does not cover the project and the project's flag does not cover a dependency.
- **Experimental.** `Process.context()` returns the calling process's `Process.Context`, a 32-byte request context the runtime carries with the work. `spawn` copies the parent's context into the child, every `cast`, `call`, and `send_after` message carries the sender's context, and the receiver takes it on when the message is dequeued. A reply leaves the caller's context alone. The value answers `sampled?()`, `trace_id()` (16 bytes), and `span_id()` (8 bytes). A process nobody traced carries `Process.Context.ZERO`. `Trace` fills it in, and user code reads it but never builds one.
- **Experimental.** `Trace`, closure-scoped spans in the standard library. `Trace.root(name, work)` or `Trace.root(name, options, work)` starts a trace at a boundary, and `Trace.span(name, work)` or `Trace.span(name, kind, work)` opens a child of the calling process's context. Both install the span's context for the closure, so every message sent inside it carries the span, and both restore the context they found. The closure gets a `Trace.Span` handle with `attribute(key, value)`, `status(status)`, and `recording?()`. `Trace.Attribute`, `Trace.SpanKind`, and `Trace.Status` are the value types.
- **Experimental.** `Trace.Parent` carries a parent decoded off the wire. `Trace.Parent.new(trace_id, span_id, sampled)` builds one and fails with `Trace.Error` on a wrong length, and `trace_id()` and `span_id()` give the ids back as bytes. `Trace.RootOptions{kind, parent}` is how a root opens, with `Internal` and no parent as the defaults. `Trace.root` ignores the context the process carries. Without a parent it starts a new sampled trace, and with one it keeps the parent's trace id and sampled flag and names the parent's span as its parent. `Trace.current()` is the context a codec encodes into an outgoing header.
- **Experimental.** `Trace.Export`, the queue an exporter package drains. A finished `Trace.SpanRecord` joins a queue of at most 4096 records. `Trace.Export.pop()` takes the oldest and `Trace.Export.dropped()` counts what a full queue refused.
- **Experimental.** `Log`, structured logging in the standard library. `Log.trace`, `Log.debug`, `Log.info`, `Log.warn`, and `Log.error` take a message and a `Map<String, Log.Attribute>` and write a `Log.Record` that carries the calling process's `Process.Context` and a timestamp. `Trace` is the floor below `Debug`, for the records that show every step. `Log.with(attributes)` returns a `Log.Logger` whose records merge the bound attributes, with the call's own attributes winning. A handler is a `fn (Log.Record) -> Result<(), Log.Error>`, or a type that implements `Log.Handler` and reaches that shape through `to_fn()`. A handler that fails is dropped for the rest of that emit, and one `Warn` record named `log handler failed` goes through the handlers that remain. A handler that logs does not recurse. `Log.Level`, `Log.Attribute`, `Log.Record`, `Log.Config`, `Log.Error`, `Log.Handler`, and `Log.Formatter<T>` are the types, and `Log.Text` and `Log.Stdout` are the stdlib formatter and handler.
- **Experimental.** `Log.configure(config)` installs a `Log.Config` in the calling process. The runtime holds the configuration and the level floor on the process slot beside the context, so a record below the floor is dropped before it is built. `spawn` copies the parent's configuration into the child, and a process spawned before the call keeps what it had. A process nobody configured writes `Info` and above to stdout through `Log.Text`.
- **Experimental.** `Log.Capture`, a collector process for tests. `Log.Capture.start()` spawns it, `handler()` is the fn for a `Log.Config`, and `take()` returns every record so far and clears the collector.
- `koja test --only <file>:<line>` runs one test. Repeat the flag to run several.
- Quick fixes in the language server. The `unless` removal and a valued `return` in a `Unit` function carry the first ones.
- A `Run test` code lens on each `test` block.
- The language server rechecks open documents when a `.koja` file or `koja.toml` changes on disk.
- `koja shell` now accepts `:q` as an alias for `:quit`.

### Changed

- **Breaking change.** `File` is the path module and `IO.Descriptor` is the handle. `File.open(path, mode)` returns the `IO.Descriptor` for the file and fails with `File.Error`, and reads, writes, and `close` are then `IO.Descriptor` methods that fail with `IO.Error`. There is no `File` value. `File.read`, `File.read_binary`, `File.write`, `File.delete`, `File.rename`, `File.mkdir`, `File.mkdir_p`, and `File.rmdir` fail with `File.Error` instead of `String`, the one-shot `read` and `write` add `IO.Error` for the stream half, and the functions that returned a sentinel `String` return `Unit`. A `rescue message -> ...` on one of these becomes `rescue e -> ...` with `e.message()` or `#{e}` for the text, and a `file: File` binding becomes `descriptor: IO.Descriptor`.
- **Breaking change.** `Fd` becomes `IO.Descriptor` and `Fd.Interest` becomes `IO.Descriptor.Interest`. The struct field is `raw: Int32`, so `Fd{descriptor: n}` becomes `IO.Descriptor{raw: n}` and `fd.descriptor` becomes `descriptor.raw`. The socket types follow. `Socket.fd` becomes `Socket.descriptor`, `TCPListener.fd()` becomes `TCPListener.descriptor()`, and the `fd` parameter on `TLSSession.accept`, `connect`, `read`, and `write` becomes `descriptor`. `IO.Ready` carries an `IO.Descriptor` in each variant. The runtime externs keep their `koja_fd_*` names.
- **Breaking change.** Stream errors are `IO.Error` and connection errors are `Socket.Error`. `TCPSocket.read`, `read_binary`, `write`, and `close`, `TCPListener.close`, and `UDPSocket.close` fail with `IO.Error`. `Socket.create`, `bind`, `listen`, `accept`, `resolve`, `set_reuse_addr`, `recv_from`, and `send_to` fail with `Socket.Error` instead of `String`. The `close` functions on `Socket`, `TCPSocket`, `TCPListener`, and `UDPSocket` return `Unit`, so `_ = socket.close()` becomes `try socket.close()` or a bare call under `rescue`.
- **Breaking change.** `IO.Descriptor.read(count)` returns `Binary`. `IO.Descriptor.read_string(count)` is the decoding read, so the old `read` becomes `read_string` and the old `read_binary` becomes `read`. `IO.Descriptor.close` fails with `IO.Error` instead of `String`.
- **Breaking change.** `TCPSocket.read(count)` returns `Binary` and `TCPSocket.read_string(count)` decodes, the same split as `IO.Descriptor`, so the old `read` becomes `read_string` and the old `read_binary` becomes `read`. Both come from the `IO.Reader` conformance, and `read_line` arrives with them. `read` fails with `IO.Error | TLSError` and no longer lists `String.ConversionError`, so a `match` on it drops that arm. `TLSSession.read_binary(descriptor, count, timeout)` becomes `TLSSession.read(descriptor, count, timeout)`.
- **Breaking change.** `IO.gets(prompt)` returns `Option<String> ! IO.Error | String.ConversionError`, with `Option.None` at end of input. It reads through `STDIN.read_line`. Before, it returned `String` and could not report an error. `name = IO.gets("> ")` becomes a `match` on `try IO.gets("> ")`, or `try IO.gets("> ") rescue ...` followed by an `Option` unwrap.
- **Breaking change.** `Socket.Error` keeps the connection setup causes and gains `Interrupted`. `BrokenPipe` and `ConnectionReset` moved to `IO.Error`, so a `Socket.Error.BrokenPipe` pattern becomes `IO.Error.BrokenPipe`. `NotConnected` and `WouldBlock` are gone, since no function produced them.
- **Breaking change.** `IO.Descriptor.block` and `IO.Descriptor.watch` take an `IO.Descriptor.Interest` instead of a bare flag. `fd.block(true)` becomes `descriptor.block(IO.Descriptor.Interest.Readable)` and `fd.block(false)` becomes `descriptor.block(IO.Descriptor.Interest.Writable)`. `fd.watch(0)` becomes `descriptor.watch(IO.Descriptor.Interest.Readable)` and `fd.watch(1)` becomes `descriptor.watch(IO.Descriptor.Interest.Writable)`.
- `TCPServer` reports an accept failure to its owner as `TCPServer.Event.Error` and keeps listening. Before, it dropped the failure and waited for the next connection.

### Removed

- **Breaking change.** The `@test` annotation is removed after its 0.19 deprecation. The compiler reports an old annotation with a hint that names the replacement, so `@test "description"` on a function becomes a `test "description"` block, and a body that returned `Result<T, String>` returns nothing and uses `assert` or `fail` instead.
- **Breaking change.** The `File` value type and `File.close` are removed. `File.open` returns an `IO.Descriptor`, so `file.close()` becomes `descriptor.close()` on the descriptor it returned.
- **Breaking change.** `IO.Descriptor.read_binary` and `TCPSocket.read_binary` are removed. `read` returns `Binary` on both now, so `socket.read_binary(n)` becomes `socket.read(n)`.
- **Breaking change.** `TCPListener.try_accept` and `Socket.try_accept_raw` are removed. A zero bound on `accept` is the same poll, so `match listener.try_accept()` with `Option.Some(socket)` and `Option.None` arms becomes `match listener.accept(Option.Some(Duration.ZERO))` with `Result.Ok(socket)` and `Result.Err(Socket.Error.TimedOut)` arms, and the other `Result.Err` arm now sees the failures `try_accept` hid.
- **Breaking change.** `TCPServer.Event.Closed` is removed. No version of `TCPServer` ever produced it, since the server hands each `TCPSocket` to its owner at `Connected` and does not watch it after that, so a closed connection is seen by the holder as an empty `read` or an `IO.Error`. A `TCPEvent.Closed(_) ->` arm in an owner's `handle` is deleted.

### Fixed

- Two nested types with the same last name, such as `File.Error` and `IO.Error`, stay distinct in a union. Before, `File.Error | IO.Error` collapsed to one member and a value of the other was rejected.
- Diagnostics spell a nested type by its full path, so a mismatch reads `expects IO.Error, got File.Error` where both printed as `Error` before. Types from `Global` drop the `Global.` prefix they carried in some messages, and types from every other package keep theirs, so a type reads the same way in every message.
- A field default can be a struct literal named through a dotted path, such as `options: IO.Reader.Options = IO.Reader.Options{}`, or through a file alias. Enum variants with a payload, such as `Option.Some(3)`, are accepted as defaults too. Before, the dotted literal was rejected and the aliased one could panic the compiler.
- The language server syncs documents incrementally and checks 150 ms after the last edit. A check that an edit overtook publishes nothing, so a multi-step edit no longer leaves errors from a half-applied state on screen.
- Language server positions are right on a line with a multi-byte character. Before, every hover, highlight, and edit after it on that line was off by the extra bytes.
- `koja format` no longer panics on a comment inside an empty list, map, or struct literal. The literal stays broken open with the comment inside, the layout an empty call argument list already used.
- A read, write, or wait that a signal interrupts fails with `Interrupted`. Before, the interpreter recorded no cause for it, so the caller saw a stale one.
- A `const` or type declared inside a `@deprecated` or `@experimental` type counts as inside it, so its body no longer warns about its own owner. Before, the compiler hoisted it out without the tag and warned.
- Reading a constant owned by a `@deprecated` or `@experimental` type, such as `Old.ZERO`, warns for the owner, the same as a static call does. Before, the read was silent.
- A literal that converts through a literal protocol, such as `1` into a type that conforms to `IntLiteral`, no longer counts as a use of the carrier type. Before, the symbol index listed the carrier's declaration line as a reference, and a `@deprecated` carrier warned there from every converting literal.

## [0.19.1] - 2026-09-26

### Added

- Short closures with no parameters: `Task.async(() -> compute())` and `Test.crashes(() -> list.get(5).unwrap())` replace the `fn () ... end` block form for one-expression thunks.
- `koja doc` lists protocol conformances. Each struct, enum, and builtin page has a "Conforms to" section with the protocols from the type header and from `impl` blocks, the requirement functions under each one, and the condition of a conditional impl such as `where T: Equality`. A function with no `@doc` shows the protocol requirement's doc.
- Protocol pages list their implementors. Search and `koja doc <symbol>` resolve conformance functions such as `Int.band`.

### Changed

- `_ = expr` is a discard. It evaluates `expr` and binds nothing, so one body can discard values of different types. Reading `_` is an unknown identifier error. Before, `_` was an ordinary local whose type was fixed at its first assignment.
- `koja format` puts one blank line between the fields (or enum variants) of a type and its nested constants. Consecutive constants still stack.

### Fixed

- `koja format` breaks an assigned method chain after `=` and keeps each call flush with the chain root. Before, a chain whose first call overflowed left `)` on its own line above an indented `.with_password(...)`.
- Constants can hold `Option.None`, directly or in a struct field, such as `const EMPTY: Slot = Slot{ref: Option.None}`.
- Constant type errors show the full type, such as `Option<Int>`, instead of only `Option`.

## [0.19.0] - 2026-09-22

### Added

- The `test "description" ... end` declaration. A test block goes at the top level of a file or inside a `struct`, `enum`, `impl`, `extend`, or `builtin` body, so tests can sit next to the code they cover in `src/`. Blocks compile only under `koja test` and are dropped from every other command. Existing `@test` functions keep working alongside them.
- The `assert` keyword, for test bodies. `assert a == b` fails the test with the source text, file, line, and both operands rendered through `Debug`. `assert cond, "message"` adds a message. Any other condition records its source text.
- The `Test` package. `Test.Failure` is the one error type a test body can fail with. `Test.require` unwraps a setup step that must succeed, `Test.skip` ends a test as skipped with a reason, and `Test.crashes` checks that a closure panics. The package also holds the runner and its reporters, so `koja test` is a Koja program. It links only for `koja test` and `koja check`, so a build cannot name `Test.Failure` or leave an `assert` in production code.
- `koja test` flags. `--reporter <name>` selects `dots` (the default), `trace`, or `json`, and `--trace` stays as an alias for `--reporter trace`. The `json` reporter writes one event per line to stderr, or to a file with `--out <path>`, for CI and editors, with each test's time as integer `microseconds`. The human reporters print the time in the unit that fits, `452µs`, `3ms`, or `1.2s`. `--timeout <ms>` sets the deadline for each test. `--backend {interpreter,llvm}` picks the backend the way `koja run` does.
- The interpreter calls `@extern "C"` functions. A symbol without a built-in handler resolves through the dynamic loader, in the `@link` library as a shared library under the project root, on the loader's search path, or in the running process, and runs through libffi with the declared signature. Every FFI-admissible type crosses the boundary, and a non-finite float return traps as it does in compiled code. `koja run` and `koja test` now interpret an FFI project whose libraries are shared libraries.
- `Instant`, a point on the monotonic clock and the type for elapsed time: `started = Instant.now()` then `started.elapsed()`. It counts nanoseconds and does not move when the system time changes.
- `Timestamp`, a `Duration` since the Unix epoch. `Timestamp.new(value, unit)` stores an epoch value in the unit it arrived in, `now()` reads the clock in microseconds, and the `since_epoch` field converts on the way out, so `t.since_epoch.to_seconds()` is Unix time. It replaces `DateTime`.
- Calendar and zone types on top of `Timestamp`. The `DateTime` name returns as the zoned type, see the Removed entry below.
  - `Date`, `Time`, and `LocalDateTime`, civil values with no zone. `Date.new` and `Time.new` check every field, so a value is always valid. `Date` has `day_of_week`, `day_of_year`, `plus_days`, `plus_months` (clamping to the month's end), `plus_years`, and the epoch-day conversions. `Time` has microsecond precision and converts to and from a `Duration` since midnight. `Weekday` runs `Monday` to `Sunday`.
  - `TimeZone`, an enum with `UTC`, `Fixed(TimeZone.Offset)`, and `Named(TimeZone.Rules)`. `TimeZone.Offset` is a distance from UTC within -18:00..+18:00, with the constant `TimeZone.Offset.UTC`.
  - `TimeZone.Rules`, the data behind a named zone. It holds the IANA identifier, the offset before the first transition, a sorted list of `TimeZone.Transition` values, and a `TimeZone.Rule` for the years after the last one. `TimeZone.Rule` holds the standard offset and an optional `TimeZone.Rule.Daylight` with the daylight offset and two `TimeZone.Rule.Point` values, the POSIX `Mm.w.d/time` form. The stdlib evaluates the rules and ships no data. The `koja-lang/tz` package embeds the IANA database and builds a `Named` zone for an identifier such as `America/Chicago`.
  - `TimeZone.Resolution`, returned wherever a civil time is placed in a zone: `Unique`, `Gap`, or `Ambiguous`, with `compatible()`, `earlier()`, `later()`, and `unique()`. `LocalDateTime.in_zone` resolves against the offsets in force around the clock time, so a `Named` zone reports its skipped hour as `Gap` and its repeated hour as `Ambiguous`. `UTC` and `Fixed` always resolve to `Unique`.
  - `DateTime`, a `Timestamp` viewed in a `TimeZone`. `date`, `time`, `local`, and `offset` compute from the two fields. `plus` and `minus` take a `Duration` and are exact. `plus_days` and `plus_months` keep the clock time and return a `TimeZone.Resolution`. Two values are equal when they name the same instant in the same zone.
  - A format protocol per type, `Date.Format`, `Time.Format`, `LocalDateTime.Format`, and `DateTime.Format`, each with a `format_*` and a `parse_*` method. Every type has `to_string(format)` and `parse(text, format)` that forward to it, with `ISO8601.Extended` as the default format, so `Date.parse("2026-09-16")` and `date.to_string()` need no argument.
  - `ISO8601`, the stdlib format, with `Extended` (`2026-09-16T17:39:00Z`) and `Basic` (`20260916T173900Z`) variants. A `DateTime` in `Extended` form is RFC 3339. A parse reports an out-of-range field with that field's error and any other shape as `Malformed`.
- A protocol can nest under a type, in the body (`protocol Format` inside `struct Date`) or at the top level with a qualified name (`protocol Date.Format`). It is referenced as `Date.Format` in `impl` headers, bounds, and conformance lists. Several types can each own a `Format`, and one type can implement all of them.
- A constant can nest under a struct, enum, or builtin, in the body (`const ZERO = ...` inside `struct Duration`) or at the top level with a qualified name (`const Duration.ZERO = ...`). It is read as `Duration.ZERO` everywhere, the owner's body included, and can be a field default. The stdlib adds `Int.MAX`, `Int.MIN`, `Duration.ZERO`, `Timestamp.UNIX_EPOCH`, `IPAddress.ANY`, and `IPAddress.LOOPBACK`.
- `koja deps outdated` lists the git dependencies whose remote has something newer than the pin. A `tag` pin is compared against the remote's `X.Y.Z` tags, with an optional `v`, and prints `tz 2026.3.0 -> 2026.4.0`. A `branch`, `rev`, or default-branch pin is compared against the remote head. The command exits 1 when anything is outdated, so CI can run it, and never writes `koja.lock`.
- `alias` binds a package-level function or constant, not only a type. `alias Test.require` makes `require(x)` and `&require/1` available in the file, every arity included, and `alias JSON.decode as parse` renames it. The local name keeps the case of its target.
- New language server features:
  - Find references lists every use of a function, type, constant, local, or type parameter across the project.
  - Rename rewrites every use in one edit. It refuses, with a reason, when the program has errors, when the symbol is declared in the stdlib, or when the symbol is `self` or a method that implements a protocol.
  - Document highlight marks the uses in the open file and tells reads from writes.
  - Inlay hints show the inferred type after a binding, a closure parameter, or a tuple destructure that has no annotation, and the parameter name before each positional argument.

### Changed

- **Breaking change.** `Duration` is a `value` and a `Duration.Unit`, from `Nanoseconds` to `Hours`, built with `Duration.new(30, Duration.Unit.Seconds)`. It stores what the caller wrote, so no constructor can overflow. Two durations are equal when they cover the same span, and `plus` and `minus` return the finer unit. The accessors spell out their unit, `to_hours` through `to_nanoseconds`, and truncate toward a coarser unit. `Duration.from_secs(n)` becomes `Duration.new(n, Duration.Unit.Seconds)`, and `millis()` becomes `to_milliseconds()`.
- Hover, go-to-definition, and completion keep working while the program has type errors. Before, an error anywhere in the project turned them off until it was fixed.
- Hover shows a function signature the way `koja format` writes it. A long parameter list breaks one parameter per line, `self` stays bare, and a `-> T ! E` return keeps that spelling.
- `koja test` runs on the interpreter by default and falls back to LLVM when the project declares a C extern the interpreter cannot resolve, which now means a `@link` library that exists only as a static archive. Pass `--backend llvm` for the native run.
- `koja run --backend=interpreter` and `koja test --backend interpreter` on a project with an extern the loader cannot find report every unresolved symbol up front, with the library name and the loader's reason, instead of failing at the first call.
- `koja test` runs each test in its own process. A crash or a hang is one failed test instead of the end of the run. The deadline is per test and defaults to 60 seconds, replacing the 60 second limit on the whole run.
- `koja test` output follows the compiler's diagnostics style. `--trace` groups tests under their file, type, `Type: Protocol`, or extend target. A failed assertion draws its source line with the expression underlined and both operands labeled in the pretty style, or prints one `file:line:column: failure: ...` line in the short style. `--diagnostics`, `KOJA_DIAGNOSTICS`, `--no-color`, and `NO_COLOR` apply to `koja test` as they do to `koja check`, so piped output carries no color.
- `koja format` keeps the members of a type body in source order. A `test` block, a nested type, and a function stay where the author put them instead of grouping by kind.
- In `assert a == b` the right operand is typed from the left, so a literal or a unit variant on the right takes the left's type. `assert count == 0` against a `UInt32` and `assert stack.peek() == Option.None` now typecheck without an annotated local.
- Errors about a declaration, such as `already defined`, underline its name instead of the whole declaration.
- Errors that involve a second declaration show where it is. `already defined` shows the earlier definition, a duplicate alias shows the earlier alias, and an error about a `priv` item shows where it is declared. The terminal draws the second location under the first, and editors link to it.
- In the editor, the outline view and go-to-definition select the name of a function, type, constant, or protocol instead of the whole declaration.

### Deprecated

- `@test` is deprecated and will be removed in 0.20. Every annotation reports a warning that points at the `test "description"` block. The function still runs under `koja test` until then.

### Fixed

- A binary pattern literal segment wider than 64 bits, such as `<<0::80, rest: Binary>>`, now matches correctly. The interpreter panicked on the width and compiled code compared only part of the segment, so a value with a set high byte matched `<<0::80>>`.
- A `receive` in a helper method of a process whose message type includes `Process.ExitSignal` no longer fails LLVM code generation with `local slot not registered`.
- `koja format` renders a binary pattern segment whose value or size is an expression, such as `<<head::len * 8>>`. The formatter wrote `<expr>` in its place.
- A generic parameter can have a default, `fn parse<F: Reader>(text: String, format: F = Plain.Decimal)`. Calling it without the argument failed with "cannot infer type parameter `F`" because the shorter arity kept a type parameter no argument could bind. The type now comes from the default.
- `koja format` keeps the `\#{` escape in a string pattern. The formatter dropped the backslash, so the output re-parsed as an interpolation.
- A type declared twice reports one error. It also no longer reports an error for each duplicate derived `Debug` and `Equality` method.
- The underline in a terminal error no longer runs one column past the end of the code it points at.
- A struct constant with an enum field, such as `const ZERO = Span{value: 0, unit: Unit.Seconds}`, and an enum constant read from two functions both compile under LLVM. Each failed module verification before.
- `-9223372036854775808` compiles as the smallest `Int`. The literal was rejected because its magnitude alone does not fit.

### Removed

- **Breaking change.** `DateTime` as the epoch time type is removed. That role moves to `Timestamp`, and the name now belongs to the zoned calendar type in the Added section. `DateTime.now().timestamp_millis()` becomes `Timestamp.now().since_epoch.to_milliseconds()`, and two wall-clock reads subtracted to time something become one `Instant`. Check every `DateTime` annotation by hand. The new `DateTime.now` takes a `TimeZone`, so a zero-argument call no longer compiles, but an annotation that never calls a method compiles against the new type and means a different thing.
- **Breaking change.** The `unless` keyword is removed. Write `if not cond` instead. `not` binds tighter than `and` and `or`, so a compound condition needs parentheses (`if not (a and b)`) or De Morgan (`if a != x and b != y`). The word stays reserved, and the parser reports the replacement when it meets an old `unless` block.
- **Breaking change.** `JSON.StringBuilder` is removed after its 0.18.2 deprecation. Accumulate with `<>` or use `String.join`.
- **Breaking change.** `IPAddress.v4?()` and `IPAddress.v6?()` are removed after their 0.18.0 deprecation. Compare `address.version` with `IPAddress.Version.V4` or `IPAddress.Version.V6`.
- **Breaking change.** `IPAddress.any()` and `IPAddress.loopback()` are removed. They are replaced by the constants `IPAddress.ANY` and `IPAddress.LOOPBACK`.

## [0.18.4] - 2026-09-12

### Fixed

- `try self.f(...)` in tail position of a `! E` function is now a real tail call, so accumulator recursion through `try` runs in constant stack and keeps one live copy of the accumulator instead of one per step.
- Recursive builder functions such as `build(n - 1, acc.append(n))` and `build(n - 1, acc <> piece)` now run in linear time under the interpreter as well as in compiled binaries, instead of copying the accumulator on every step.

## [0.18.3] - 2026-09-07

### Added

- `koja doc <symbol>` prints one symbol's documentation to the terminal, such as `koja doc List.append` or `koja doc Process.MonitorRef`.
- `koja doc search` now matches words in documentation bodies, not only symbol names, so a concept query like `koja doc search timeout` lists the symbols that mention it.
- `koja new` accepts a path in kebab, snake, or Pascal case, so `koja new my-app` creates `my-app/` holding package `my_app`.

### Changed

- Compiled binaries now target a portable baseline for their architecture, so a binary built on one x86_64 or aarch64 host runs on any other, and `--target-cpu native` opts back into the build machine's CPU.
- Builder loops such as `xs = xs.append(x)`, `s = s <> piece`, interpolation accumulators, `String.join`, and `String.replace` now run in linear time in both compiled code and `koja run` instead of copying the accumulator on every step.
- Chained rebinds like `xs = xs.append(a).append(b)` now reuse the buffer at every step instead of only the last.
- When a `match` misses a case, the error now shows the exact pattern to add, such as `Option.Some(Color.Green)`.
- `koja --help` groups flags under `Code generation` and `Global options` sections.

### Fixed

- A `match` can now handle a variant's payload across several arms, such as `Result.Err(CallError.Timeout)` and `Result.Err(CallError.ProcessDown)`, without a redundant `Result.Err(_)` catch-all.
- `(a, b) = expr` inside a loop or branch body now rebinds existing variables like plain assignment instead of declaring shadow copies that vanish at the end of the body.
- `koja run` now compiles through LLVM when you pass `--release` or `--target-cpu`, or when the project declares a C extern the interpreter cannot run, instead of ignoring the flags or failing until you pass `--backend=llvm`.
- A `match`, `if`, `cond`, or `?:` bound to a variable now infers generic payload types across its arms, so `Result.Ok(true)` in one arm and `Result.Err("nope")` in another give `Result<Bool, String>` without an annotation.
- `==` and `!=` now infer a generic call on one side from the other operand, so `p == CPtr.null()` and `Option.None == value` need no annotation.
- A `match` arm that can never run now gets a warning even when the overlap is inside a payload, tuple or struct.
- `IO.gets` now returns at end of input instead of hanging, and reads non-ASCII text in full instead of stopping at the first non-ASCII character.
- `==` on two `CPtr` values now compares their addresses instead of always returning `true`.
- `CPtr<Float32>.read()` and `CPtr<Float64>.read()` now panic on a NaN or infinity, matching the check on floats returned by extern calls.

## [0.18.2] - 2026-09-02

### Added

- `==` works on function values. Two functions are equal when they come from the same function or closure expression and their captured values are equal.
- `==` works on union values. Two unions are equal when they carry the same member and the payloads are equal.
- Union values implement `Debug` and `Hash` through their current member, so `pet.print()` shows the member and a union works as a `Map` key.

### Changed

- Derived `Equality` now compares function fields instead of skipping them, so two structs that hold different functions no longer compare equal.
- Diagnostics spell out type arguments such as `List<fn (Int) -> Int>`.

### Deprecated

- `JSON.StringBuilder` is deprecated and will be removed in 0.19.0. Use `<>` or `String.join` instead.

### Fixed

- `JSON.encode` was extremely slow when a value contained one large string.
- A struct with an `Option<fn ...>` or `List<fn ...>` field no longer crashes the compiler.
- Calling a conditional protocol method on an instantiation that does not qualify is a typecheck error instead of a compiler crash.

## [0.18.1] - 2026-09-01

### Added

- `Binary.find` returns the byte offset of the first occurrence of a byte needle at or after a starting offset.

### Fixed

- `String.split`, `contains?`, `replace`, `starts_with?`, and `ends_with?` now run in linear time, so operations on multi-megabyte strings finish in milliseconds instead of minutes.

## [0.18.0] - 2026-08-25

### Added

- Two functions may share a name when their arities differ, and generated docs give each arity its own entry.
- Function parameters can declare trailing default values, so a function is callable at every arity its defaults allow.
- Named function values use mandatory `&name/arity` references, including for single-arity functions.
- `JSON.EncodeOptions` adds a `pretty?: Bool = false` field to `JSON.encode`.
- `impl P for T` now accepts protocols and types from other packages, so a package can implement its own protocol for stdlib types like `String`, and adapter packages can conform one dependency's type to another dependency's protocol.
- `impl P for T` now accepts a concrete instantiation of a generic type as the target, so a package can implement its protocol for `List<Int>` specifically.
- Protocol impls on generic targets can require bounds on the type parameters, as in `impl Encodable for List<T: Encodable>`, and the conformance holds only for instantiations that satisfy them.
- Generic type parameters accept parameterized protocol bounds, such as `E: Enumeration<T, Cursor>`.
- `Range`, `Map`, and `Set` support `for` iteration, with unspecified order for hash collections.
- `Checksum.crc32` and `Checksum.crc32c` compute standard checksums for binary data.
- Scalar literal protocols let custom types accept boolean, integer, float, and string literals from typed contexts.
- `JSON.Encoding` lets user types work with `JSON.encode`, and `JSON.Value` accepts nested list and map literals.
- `IPAddress` can parse and render IPv4 and IPv6 text, including compressed IPv6 and embedded IPv4 forms.
- Project-aware CLI commands accept `-S, --project <directory>` to select a project without changing the caller's working directory.
- The `Runtime` struct reports scheduler and live process counts by lifecycle state and the calling process's mailbox depth, and `pid.state()` and `pid.mailbox_depth()` observe one process.

### Changed

- **Breaking change** Named function values require `&name/arity` syntax instead of a bare function name.
- **Breaking change** The `Equality` protocol function is now `equals?` instead of `eq`, following the `?` suffix convention for boolean functions.
- **Breaking change** `Enumeration<T, Cursor>` uses `cursor` and `next`, and `for` requires declared conformance instead of `length` and `get` methods.
- **Breaking change** `MapLiteral.from_entries` receives ordered source entries instead of a constructed map.
- **Breaking change** Use `JSON.encode` and `JSON.decode` because the `JSON.Encoder` and `JSON.Decoder` types are now private.
- **Breaking change** `Runtime` is now a `Global` name, so rename any user type called `Runtime`.
- `IPAddress.v4` accepts `UInt8` octets so out-of-range values cannot construct an address.
- `IPAddress` exposes its `Version` through the `version` field.
- `koja format` expands all `match`, `cond`, and `receive` arms when one arm requires block layout.
- `koja format` keeps fallible return and error clauses on one continuation line when they fit.
- `koja format` uses a blank line before an arm comment to make the comment lead the next arm.

### Deprecated

- `IPAddress.v4?()` and `IPAddress.v6?()` are deprecated in favor of the `version` field and will be removed in 0.19.0.

### Fixed

- A fallible function (`-> T ! E`) can now declare default parameter values, and calls that omit defaulted arguments no longer fail to typecheck.
- `koja doc serve` no longer stalls page loads for seconds when a browser holds idle connections open.
- `koja doc` sidebars truncate long names with a hover tooltip instead of wrapping them mid-identifier.
- `koja doc` links to predicate function pages like `empty?` no longer break at the `?` in the URL.
- `koja doc` shows deprecation notices and migration guidance in generated pages, listings, terminal search, and the search index.
- `koja doc` generates pages for nested types and preserves full qualified type names in listings, search results, and links.
- `koja format` preserves separate comments in wrapped `match`, `cond`, and `receive` arm heads instead of merging their text.
- Socket DNS and datagram receive results now initialize every `IPAddress` field without reading beyond runtime buffers.
- `==` on lists compares length and elements instead of always returning `true`, and lists whose elements have no equality (such as closures) are rejected at compile time.
- `==` and Debug output on maps and sets inspect their contents instead of using fieldless derived results.

## [0.17.3] - 2026-08-19

### Changed

- Compiled collection rebind loops, like `xs = xs.append(x)`, now run in linear time instead of quadratic.
- Updating a recursive value, like inserting into a tree, no longer copies the whole structure, so big trees stay fast.
- `koja run` is no longer quadratically slow on programs that copy recursive values.

## [0.17.2] - 2026-08-18

### Added

- `CPtr<T>` gains `address(self) -> Int` and a `Debug` impl that renders the pointer as its hex address, so `ptr.print()` shows `CPtr(0x00006000023a4f10)` instead of `CPtr{}`.

### Changed

- `koja format` breaks after `=` when the assigned value is a multi-line block (`match`, `cond`, a multi-line closure, or a call containing one) and keeps short values glued, including calls with inline closures.

### Fixed

- `Ref.call` to a dead process returns `Err(CallError.ProcessDown)` promptly, even when the callee dies mid-wait, instead of blocking for the full timeout.
- Various `koja format` fixes:
  - Long protocol method signatures, generic parameter lists, union types, and `-> T ! E` return signatures now wrap at 80 columns instead of overflowing.
  - String interpolation never breaks inside `#{...}`, so a formatted string stays on one line.
  - A method call on a long collection literal breaks the literal's brackets instead of the argument list.
  - A closure with a block body (for example a `match`) no longer collapses onto one line.
  - Trailing comments on `alias`, `const`, and `type` declarations stay on their line instead of moving below the declaration.
  - Trailing comments on type declaration headers and `end` lines stay on their line.
  - A comment above an `else` or `after` keyword stays there instead of moving into the branch above, and a comment leading the else body stays in the else body.
  - A comment between the last arm and a `match`, `cond`, or `receive` terminator stays inside the block.
  - A comment inside a list, tuple, enum, struct, or binary pattern stays anchored to its element instead of moving to the arm's head line.
  - Formatting never drops a comment. Every comment now has one owner decided before printing, and tests enforce preservation over the whole corpus.

## [0.17.1] - 2026-08-11

### Changed

- `koja check` now checks `test/` sources in addition to `src/`.

### Fixed

- Assigning to a field of a `match` pattern binding no longer corrupts memory and crashes at runtime.
- A match or cond arm whose head wraps across lines now parses on every arm, not just the first.
- Various `koja format` fixes:
  - Trailing comments on enum variants, match/receive/cond arms, and function signatures stay put instead of moving to the next item.
  - Enum struct variants lay out like struct literals. Braces hug the variant name and short field lists stay on one line.
  - A comment above a field inside an enum struct variant no longer moves to before the next variant.
  - A comment between an arm head and its body no longer moves to after the end of the block.
  - A closure no longer collapses onto one line when a comment inside the body would comment out `end`.
  - Comments inside collection literals, constructions, call arguments, parameter lists, and dot chains stay anchored to their element instead of moving below the statement.
  - A comment between an annotation and its declaration hoists above the annotation and stays put on later passes.
- `koja test` now reports parse errors in test files instead of printing `no tests found`.

## [0.17.0] - 2026-08-09

### Added

- Structs and enums can declare protocol conformances in their header (`struct App: Process<C, M, R>`), so an app entry no longer needs a separate `impl` block.
- Struct fields and enum struct-variant fields can declare default values (`port: Int = 5432`), which fill in at constructions that omit the field, including `Option.None` and `[]` on generic fields.
- Public constants are now readable across package boundaries with `Pkg.NAME`.
- Public functions in other packages now work as first-class values with `Pkg.helper`, matching the bare-name form inside a package.
- Standard library constants such as `STDOUT` now resolve by bare name, like `Global` types and functions.
- New `builtin` declaration kind and keyword for compiler-owned types, so `String`, `Int`, `List<T>`, and friends show up in docs, hovers, and search as `builtin` instead of masquerading as structs.
- `koja doc search <query>` looks up a symbol from the terminal, printing the full doc for an exact name and a candidate list for partial matches.
- Go to definition now works on standard library symbols, landing in real source files extracted under `~/.koja/stdlib/`.
- `koja doc` commands now work outside a project, documenting the standard library on its own.
- `koja new` scaffolds an `AGENTS.md` that points coding agents at `koja doc search` and the language's core conventions.
- The compiler warns when a type body has a function whose name is a near miss of an unimplemented default protocol method, catching typos like `pritn` for `print`.

### Changed

- Compute-heavy code runs up to 40% faster on Apple Silicon, where preemption checks now cost a couple of register instructions instead of a thread-local access.
- Linux binaries are now position-independent, so deployments get ASLR.
- `koja format` now always writes files in place like `mix format`, dropping the `--write` flag and the single-file stdout mode.
- Building the compiler from source now requires LLVM 21 (up from LLVM 18).
- `koja doc` pages now match the kojalang.org design, with a centered layout, a navigation rail grouped by kind, and an "on this page" column on large items.
- Generated docs now syntax highlight function signatures and doc-comment code blocks in the website's code style.
- Generated docs now bundle their fonts and no longer load from a CDN, so they render fully offline.

### Removed

- **Breaking change.** `Pair<A, B>` is removed after its 0.16 deprecation. Build with an anonymous tuple `(a, b)` and replace `.first`/`.second` reads and `Pair` patterns with tuple destructuring `(first, second) = value`.

### Fixed

- Closure calls now compile with the callee's declared parameter types, removing a latent miscompile risk for `Float32` and struct arguments.
- A process that overflows its stack now dies with a `** (stack overflow)` diagnostic instead of a bare crash.
- The compiler now verifies every emitted module and reports an internal error instead of producing a corrupt binary.
- Diagnostics from program-wide checks, such as a public signature that leaks a private type, now point at the offending file and line instead of printing `<unknown>`.
- LSP: Editor diagnostics in multi-file projects now appear on the file that owns them instead of being dropped, and clear when an edit elsewhere fixes them.
- LSP: Hovering a keyword or blank spot inside a type no longer shows a bogus `String` hover from the auto-derived `Debug` impl, and derived members no longer appear in the editor outline.
- Generated docs now show the `! E` error channel on fallible function signatures.
- Builtin types like `String` and `Int` now appear in generated docs and `koja doc search`, with their extension methods attached.
- `koja run` temp binaries now live under one `koja-run` directory in the system temp dir, and stale leftovers from interrupted runs sweep automatically.

## [0.16.0] - 2026-08-03

### Added

- Anonymous tuples. Build with `(a, b)`, annotate as `(Int, String)`, take apart with destructuring assignment `(x, y) = pair` or `match` patterns.
- Error channel notation for fallible functions: `-> T ! E` declares a function returning `Result<T, E>`, with success values wrapping in `Result.Ok` automatically.
- `try expr` unwraps an `Ok` value or propagates the `Err` out of the enclosing function, widening the error into a declared union such as `! ParseError | NetError`.
- `fail expr` returns an error from a fallible function, as sugar for `return Result.Err(expr)`.
- `expr rescue e -> handler` handles one expression's error inline, producing the `Ok` value or the handler's result.
- Custom CLI tasks. A package's `[tasks]` table maps package-prefixed names to types implementing the new `Koja.Task` protocol, runnable with `koja run <task.name> [-- args]` from the project or any project depending on it.
- `koja tasks` lists every task exported by the project, its dependencies, and the toolchain.
- Directory functions on `File`: `mkdir` (single level), `mkdir_p` (creates missing parents), `rmdir` (removes an empty directory), and `dir?` (true only for directories).
- Nested types can now be declared inside the owner's body, equivalent to the qualified top-level form `struct Owner.Nested`.
- The `@deprecated "message"` annotation marks a declaration as deprecated, warning at every use site with the given migration guidance.
- Tuples compare with `==`/`!=`, print and interpolate like any other value, and can be members of type unions.

### Changed

- **Breaking change.** `try`, `fail`, and `rescue` are now reserved keywords and can no longer be used as identifiers.
- **Breaking change.** `Result.then` has been removed. Use `try` for unwrap-or-propagate chains.
- **Breaking change.** Standard library APIs now use anonymous tuples for list pops, datagram receives, JSON object entries, parser results, and process envelopes instead of `Pair`.
- **Breaking change.** The manifest `name` is now the package's lowercase snake_case identity, and code-facing PascalCase namespaces are derived from it (`my_app` -> `MyApp`) or declared with the new `namespace` field.
- **Breaking change.** Multiline string content must start on the line after the opening `"""`, and the closing `"""` must sit on its own line.
- **Breaking change.** Explicit `return` values are now typechecked against the declared return type, a bare `return` in a valued function is an error, and `return <value>` is rejected in `Unit` functions and scripts.
- **Breaking change.** Reading a local that is not assigned on every path to the read is now a compile error, instead of silently loading an uninitialized value.
- **Breaking change.** Comparing tuples that contain a closure- or union-typed element is now a compile error, instead of silently skipping those elements.
- `Kernel.exit` is now typed as divergent, so a match arm or function body can end in `Kernel.exit(...)` without a dummy tail value.
- `koja new` is now a task written in Koja itself, exported by the stdlib as `koja.new` and runnable anywhere, including outside a project.
- Compiler errors and warnings now print their `file:line:column` location with a source snippet and caret underline.
- Diagnostics render in a pretty terminal format or a machine-friendly one-line format, selectable via `--diagnostics=pretty|short` or the `KOJA_DIAGNOSTICS` environment variable (defaulting by whether stderr is a terminal).

### Fixed

- `koja format` now exits with an error code when a file fails to parse, instead of printing the error and reporting success.
- `koja format` now preserves multiline string literals exactly, including nested indentation and embedded quotes, instead of corrupting their content.
- A conditional top-level `return` in a script no longer crashes `koja run --backend=llvm`.

## [0.15.3] - 2026-07-21

### Changed

- Message-heavy concurrent programs now scale across cores instead of serializing every send, receive, and spawn on a global scheduler lock.
- Recursive loops that carry a string or collection along are now roughly twice as fast.
- Completed `call`s and timed-out `receive`s now clean up their timeout bookkeeping immediately, making message-heavy programs significantly faster and lighter on memory.
- Compute-heavy processes no longer contend on a runtime lock at every preemption point, freeing up scheduler capacity on multi-core workloads.
- Timers and call timeouts now live outside the scheduler lock, so workers skip timer bookkeeping entirely unless something is actually due.

### Fixed

- Deep recursion no longer overflows the stack when the recursive call sits inside an `if` without an `else`.
- Block closures in multi-statement `match`, `cond`, and `receive` arms no longer get mistaken for the next arm.
- Protocol implementations whose method signatures differ from the protocol only through a type alias or the `Int`/`Int64` and `Float`/`Float64` pairs are now accepted instead of rejected as mismatches.
- Heap values bound inside a `match`, `if`, or `cond` arm are now reclaimed when the arm finishes instead of leaking.
- String and collection temporaries used as `==` or `!=` operands are now reclaimed instead of leaking on every comparison.
- Returning early from inside a `match` arm no longer leaks the matched value.
- Passing an owned `String` or `Binary` where a union type like `Binary | String` is expected no longer leaks the value on every call.
- A binary pattern with a `Binary` or `Bits` tail no longer leaks memory each time the pattern fails to match.
- Long-running servers no longer hold on to the peak memory reached during message bursts.
- Using `return` or `break` inside an expression now reports a parse error instead of silently becoming an ordinary value.
- Short closures outside call arguments now report an actionable parse error instead of producing an ambiguous syntax tree.
- Unterminated string interpolation and unexpected characters now report diagnostics that cover the offending source.
- Source spans now use UTF-8 byte offsets, so locations after non-ASCII text remain valid source ranges.
- Code completions from the LSP and shell now return in a stable order instead of varying between runs.

## [0.15.2] - 2026-07-17

### Fixed

- Closing a file descriptor while another process is blocked reading or writing it can no longer leave that process hung forever.
- Generic process implementations (`impl Process<Config<T>, Msg<T>, R> for Server<T>`) can now be spawned, with `spawn` inferring the instantiated `Ref` type instead of failing with a type mismatch.
- Assigning to a generically typed field and matching a union subject with a typed binding that mentions a type parameter (`xs: List<T>`) no longer crash the compiler inside generic types.
- Union values with a `List`, `Map`, `Set`, or closure member no longer get silently truncated and abort at runtime when copied or passed to a function.
- Matching a union-typed variable at the top level of a script no longer fails to compile.
- `priv fn` helpers inside `impl Protocol for Type` blocks are no longer rejected as undeclared protocol methods, matching the documented visibility rules since 0.15.0.

## [0.15.1] - 2026-07-15

### Fixed

- Programs that wait on socket I/O no longer crash with a segmentation fault on shutdown on multi-core Linux.
- `koja test` now reports when the test binary was killed by a signal, e.g. `terminated by signal 11 (SIGSEGV)`, instead of silently exiting 1 after an all-green run.

## [0.15.0] - 2026-07-14

### Added

- Projects can now depend on git repositories: declare `{ github = "owner/repo", tag = "v1.0" }` (or `git = <url>` with `tag`/`branch`/`rev`) in `koja.toml`, run `koja deps get` to pin exact commits into a committed `koja.lock`, and every build stays offline and reproducible from the lock.
- New `koja deps` commands: `get` fetches and pins dependencies, `update` moves pins forward, `clean` removes the materialized `deps/` directory, and bare `koja deps` shows each dependency's state.
- A package can declare its minimum compiler version with `koja = "0.15.0"` in `[project]`. Older compilers refuse the package with an error naming both versions.
- New `Base` type encodes and decodes base16, base64, and url-safe base64.
- New `Path` type manipulates POSIX paths with `join`, `split`, `dirname`, `basename`, `extname`, `rootname`, `expand`, `relative_to`, and `absolute?`.
- `Binary` values can now be spliced into binary construction literals, so a framed message builds in one expression: `<<0x51, (payload.byte_size() + 4)::32, payload>>`.
- Constants can now be initialized with binary literals, e.g. `const SYNC: Binary = <<0x53::8, 4::32>>`.
- `Binary` and `Bits` values can now be compared with `==` and used as `Map` keys and `Set` elements.
- `Binary` and `Bits` values now print as their literal form, e.g. `<<83, 0, 0, 0, 4>>` and `<<72, 5::3>>`, truncated past 64 bytes, both directly and inside structs.
- New `Bits` functions `bit_size` and `byte_at` read a bitstring's length and storage bytes.
- `koja new` stamps the scaffolding compiler's minor version as the new project's minimum.

### Fixed

- `koja format` now packs wrapped operator chains such as `<>` and `+` with as many operands per line as fit, instead of one per line after the first break.
- `koja format` now packs the segments of a long binary literal or pattern like list elements, instead of one segment per line.
- `koja format` now glues a single trailing call like `.with_password(...)` to the closing paren of a wrapped argument list, instead of dropping it onto its own line.
- `koja format` now always surrounds `@doc`-annotated declarations with blank lines.
- `koja format` no longer removes a blank line between a `const` or `alias` declaration and a comment introducing the next one.

## [0.14.1] - 2026-07-12

### Added

- Releases now include a prebuilt Linux arm64 tarball.
- The unit value `()` can now be printed and interpolated into strings, rendering as `()`.

### Fixed

- Functions can now return `Result<(), E>` and use `()` in any generic position, including enum payloads, collections, and closures.
- Assigning to a variable after it was first assigned inside a `while`, `loop`, `if`, or `match` arm no longer crashes the compiler.
- Builder functions that assign to a field of `self` and then return `self` no longer crash or produce corrupted values.
- Reassigning a struct field that holds a list, map, set, struct, or enum no longer leaks memory.
- Panics on Linux arm64 now print their message and backtrace instead of crashing the program with a segmentation fault.
- `koja format` now keeps a comment above a function, protocol method, or type alias inside a type body attached to it instead of moving it into the body.
- `koja format` no longer moves a comment before an `impl`, `extend`, or `protocol` block's `end` outside the block.
- `koja format` no longer deletes comments placed after struct or enum literal fields.

## [0.14.0] - 2026-07-12

### Added

- Types can now be nested under an owning type and referenced by a qualified path such as `GitHub.Repo` or `Process.ExitSignal`, with support for generics, implementations, extensions, aliases, and `Debug` output.
- Processes now form a lifecycle hierarchy, so exiting a parent automatically stops all of its descendants and prevents orphaned processes from accumulating.
- `Process.monitor(pid)` watches another process and delivers a `Process.ExitSignal` describing which process exited and why.
- `Process.demonitor(ref)` cancels an active process monitor.
- Calling `Process.monitor` now requires the process message type to accept `Process.ExitSignal`.
- `Process.parent()` returns the pid of the process that spawned the caller, or `Option.None` for the entry process.
- `priv` can now hide top-level `struct`, `enum`, `const`, `type`, and `protocol` declarations from other packages.
- Public declarations can no longer expose private types in their signatures.
- Private declarations can no longer use `@doc` because they do not appear in generated documentation.
- `koja shell` now tab-completes keywords, types, functions, session variables, type members, methods, and fields.
- The new auto-imported `URI` type parses and validates RFC 3986 URIs, converts them back to strings, and percent-encodes or decodes text.
- `koja.toml` now accepts a `bin` field under `[project]` for naming the output binary independently of the package name, defaulting to the lowercase package name when omitted.
- The `[project]` table now accepts `authors`, `description`, and `license` metadata.
- A boolean expression can now continue on the next line when that line starts with `and` or `or`.

### Changed

- **Breaking change.** Several standard library types now live under their owning type instead of being auto-imported, including `Process.Priority`, `Process.StopReason`, `Process.ExitReason`, `Process.Step`, `Process.CallError`, `Process.Lifecycle`, `IO.Ready`, `File.Mode`, `Net.Socket.Kind`, `Net.Socket.Address`, `Net.Socket.Error`, `Net.TCPServer.Config`, `Net.TCPServer.Msg`, and `Net.TCPServer.Event`.
- **Breaking change.** Integer arithmetic now panics on overflow, division by zero, and `MIN / -1` instead of wrapping or producing platform-dependent results.
- **Breaking change.** `Float` and `Float32` operations now panic when they would produce NaN or infinity.
- **Breaking change.** `bsl` and `bsr` now panic when the shift count is negative or at least the receiver's bit width.
- **Breaking change.** `Float.to_float32` now returns `Result<Float32, NumericConversionError>` and reports `OutOfRange` when the value is too large for a 32-bit float.
- **Breaking change.** `String.to_cstring` and `CString.to_string` now return `Result<_, CString.ConversionError>` and reject interior NUL bytes, invalid pointer metadata, and invalid UTF-8.
- **Breaking change.** `Binary.to_string` now reports invalid UTF-8 as `String.ConversionError.InvalidUTF8`, and the unchecked `CPtr.to_string` conversion has been removed.
- **Breaking change.** `Binary.ptr` has been replaced by `CPtr.borrow(bytes)` for statement-scoped access and `CPtr.copy(bytes)` for an owned copy.
- **Breaking change.** File and UDP byte APIs now use `Binary`, with `File.read_binary` for binary reads, `Binary | String` accepted by file and UDP writes, and `Binary` returned by UDP receives.
- Panics in spawned processes are now contained to the process that crashed, while a panic in the main process still exits the program with a nonzero status.
- `and` and `or` now short-circuit from left to right, so the right-hand expression is skipped when the result is already determined.
- `ReplyTo.send` now returns `ReplyTo.Delivery.Delivered` or `ReplyTo.Delivery.Expired` to indicate whether the caller was still waiting, and handlers may ignore this advisory result.
- `.print()` and `Debug` now include the full type path when rendering structs and enum variants, such as `Shape.Circle` and `Process.StopReason.Normal`.
- Float literals that are too large for a 64-bit float are now rejected at compile time.
- NaN or infinity returned by an `@extern "C"` call now panics at the call site.
- Parse errors now describe tokens as they appear in source (``expected `)`, found end of file``) instead of internal compiler names (`expected RParen, found EndOfFile`).
- `koja format` now keeps a `#` comment attached to the declaration below it in package files.
- `koja format` now wraps long `if`, `unless`, and `while` conditions with operators at the start of each continuation line and a blank line before the body.
- `koja format` now gives wrapped binary expressions additional indentation so they remain visually distinct from sibling statements.
- The internal `ExitStatus` protocol is no longer exposed through the public `Global` API.

### Fixed

- `String` equality, matching, indexing, slicing, length, parsing, and UDP sends now handle the complete string, including embedded NUL bytes.
- Comparison, division, and modulo now produce correct results for `UInt64` values above `Int.max`.
- Negative process timeouts and delayed sends now behave as zero instead of becoming extremely long waits in compiled programs.
- Enum matches with partial payload patterns now report the uncovered outer variant at compile time instead of reaching an unreachable runtime path.
- Generic call arguments such as `Option.None` and `Result.Err` now infer missing type parameters from the call's enclosing expected return type.
- `koja shell` now loads project files when launched inside a project directory.
- `koja shell` now prints results consistently with `.print()`, including named struct fields, enum variant names, and quoted strings.
- Negative `CPtr.alloc` and `CPtr.to_binary` counts now consistently panic.

## [0.13.0] - 2026-06-24

### Added

- The interpreter now supports `spawn`, cross-process messaging, timers, and I/O in scripts and `koja run --backend=interpreter` — process programs that previously required `--backend=llvm` now run identically on both backends.
- A process stuck in long-running CPU-bound work — an infinite loop, tail recursion, or deep non-tail recursion alike — no longer freezes the others. The runtime now periodically interrupts such work so every process gets a fair turn, and higher-priority processes get a larger share.
- Per-process scheduling priority via `Process.priority()` returning `Priority.Low`, `Priority.Normal`, or `Priority.High` (default `Normal`); the scheduler serves higher priorities first but periodically forces the lowest non-empty tier so lower priorities aren't starved.
- Graceful shutdown on `SIGTERM`: the runtime stops accepting new `spawn`s and gives the program a grace period (default 30s, configurable with the `KOJA_GRACE_MS` environment variable) to wind itself down. A process that handles the `Shutdown` lifecycle signal can exit cleanly; anything still running when the grace period elapses is stopped so the program always terminates.
- Compiled (`--backend=llvm`) programs now print a source backtrace on panic — `** (panic) <message>` followed by `file:line: name()` frames for the user's call chain, including across spawned processes. Function-granular DWARF, so each frame resolves to its function's declaration line.

### Changed

- Message passing and process spawning are dramatically faster (roughly 10× and 25× in micro-benchmarks). When one process sends to, replies to, or spawns another, the runtime now keeps the pair on the same CPU core instead of handing the work off across threads, eliminating a context switch and wakeup per message. Programs that run many processes at once also make better use of every core: each worker thread keeps its own run queue and pulls work from busier threads when it would otherwise sit idle. This is a performance change only — no difference in behavior — and applies to the compiled (`--backend=llvm`) backend.
- Cooperative preemption is now much cheaper: the fairness check is a near-free inline operation that only calls into the scheduler once a process has used up its turn, instead of a function call on every check. Tight loops run measurably faster as a result (~2× on a 200M-iteration micro-benchmark).
- Scheduler timers and deadlines are now backed by a single hashed timing wheel (plus an overflow heap for far-future entries) instead of two binary heaps, making timer arming amortized O(1).

### Fixed

- `--release` now actually engages LLVM `-O3` optimization; previously the flag only affected linking and emitted unoptimized (`-O0`) code.
- A process blocked in a synchronous syscall (e.g. socket `accept`) now wakes when a lifecycle signal (`SIGTERM` → `Shutdown`) arrives, instead of staying stuck until the I/O happens to complete.

## [0.12.2] - 2026-06-17

### Added

- `Option` / `Result` interop combinators `Option.or_err(error)`, `Result.ok()`, `Result.err()`, and `Result.map_err(f)`.

### Fixed

- I/O readiness events now reach a process whose message union includes `IOReady` — the `handle` arm receives them instead of the program hitting an unreachable trap and exiting.
- `Float32` arithmetic, comparison, and negation now work under the interpreter.
- Binary pattern matching no longer crashes on a subject shorter than the pattern's fixed prefix (e.g. `<<a::8, b::8, rest: Binary>>` against `<<>>`); the match cleanly fails instead.
- `Fd.watch` on an already-readable fd (e.g. a pipe with buffered data) no longer hangs the process — a race could drop the first readiness event.
- Formatter: Line-wrapping elements of a list when formatted now align properly vertically.
- Formatter: If a function signature line-wraps, always insert a blank line before the rest of the function body.
- Formatter: preserve comment placement in match arms.
- Formatter: verflowing method chains break at each `.method`, and a sole trailing closure hugs its parentheses.

## [0.12.1] - 2026-06-12

### Fixed

- `koja build` and `koja test` failed on Linux with a wall of `undefined reference` linker errors. Compiling any program could hit it. macOS was unaffected.

## [0.12.0] - 2026-06-12

### Added

- TLS support in the `net` package, built on the bundled BoringSSL. `TCPSocket.connect_tls(host, port)` establishes a verified connection (certificate chain and hostname checked against the system CA bundle); `connect_tls_with` / `upgrade_tls` / `accept_tls` cover custom configs and server-side handshakes. `TLSConfig.client()` / `.insecure()` / `.server(cert, key)` / `.with_ca(ca)` configure verification and credentials. Certificates and keys are in-memory `Crypto.Certificate` / `Crypto.PrivateKey` values parsed from PEM text, validated up front — a swapped cert/key pair or an encrypted key fails with a clear message instead of a handshake error. The HTTP client routes `https://` URLs through TLS automatically, so `HTTP.get("https://...")` works out of the box.
- `koja run` now executes projects with the interpreter by default — no `--backend=llvm` required. The `Process` entry runs in-process with argv passing, sockets, TLS, binary pattern matching, and `receive` over lifecycle signals (`SIGTERM` / `SIGINT` / `SIGHUP`) and `after` timeouts, so real services run unmodified with millisecond startup. Process features the interpreter does not cover yet (`spawn`, cross-process messaging) report a clear runtime error with a `--backend=llvm` hint.
- Implicit numeric widening into the default types: sized integers (`Int8` / `Int16` / `Int32` / `UInt8` / `UInt16` / `UInt32`) now flow into `Int` slots without explicit conversion, and `Float32` into `Float` — at call arguments, fields, payloads, returns, bindings, and assignments. Widening is always lossless. Sideways widening (`Int8` to `Int16`), narrowing, `UInt64` to `Int`, binary operators, and generic inference still require exact types.
- Checked numeric narrowing methods: `Int.to_int8` / `to_int16` / `to_int32` / `to_uint8` / `to_uint16` / `to_uint32` / `to_uint64` and `UInt64.to_int`, each returning `Result<T, NumericConversionError>` with `OutOfRange` when the value does not fit. `Float.to_float32` is total and rounds to the nearest representable value.
- `koja test --trace` prints each test grouped by struct with its `path:line` and per-test timing instead of progress dots. Names print before the test runs, so a crashing test leaves its name as the last line of output. Trace runs skip the per-binary timeout for long debugging sessions.
- `koja test` now enforces a 60-second per-binary timeout, so a hung test process fails fast instead of stalling the suite.
- `Fd.read_binary(count)` and `TCPSocket.read_binary(count)` -- read up to `count` bytes as a `Binary` for binary wire protocols.
- `Binary.at(index) -> Option<Int>` and `Binary.slice(range) -> Binary` -- O(1) byte access and inclusive-range byte slicing (endpoints clamp). The byte-oriented complement to `String.get` / `String.slice`, whose codepoint indexing is O(n) per call; scanners and parsers should step over `text.to_binary()` instead.

### Changed

- **Breaking**: Koja moved from affine ownership to **value semantics**. Every binding, parameter, return, and field is now an independent value: assignment and argument passing copy, and a value stays usable for as long as it is in scope. Copies are cheap — heap-backed values are reference-counted, shared until mutated (copy-on-write), and reclaimed deterministically at scope exit, with no garbage collector. The `move` keyword, borrow-by-default parameters, use-after-move errors, and the `fn(move T) -> U` syntax are gone. Remove `move` from your signatures; code that previously had to satisfy move/borrow rules now just works.
- **Breaking**: the `net` package reports failures with typed errors instead of strings. Socket operations return `Result<_, Net.SocketError>`, a cause-based enum (`ConnectionRefused`, `TimedOut`, `NameNotFound`, ..., `Unknown(errno)`) — match on the cause instead of parsing message text. TLS-capable operations return `Result<_, Net.SocketError | Net.TLSError>`, with `TLSError.VerificationFailed(VerificationError)` carrying why certificate verification failed. `Crypto.Certificate.parse` / `Crypto.PrivateKey.parse` return `Result<_, Crypto.PEMError>`. All error enums expose `message()` for display. `TCPEvent.Error` now carries a `SocketError`, and `TLSSession.read` is removed — use `TCPSocket.read`, which decodes UTF-8 and reports `SocketError.InvalidUTF8`.
- **Breaking**: `Int.parse` and `Float.parse` (and the `String.to_int` / `String.to_float` wrappers) now return `Result<T, NumericConversionError>` instead of `Result<T, String>`: `InvalidFormat` for malformed text, `OutOfRange` for well-formed numbers that don't fit — including an integer overflowing 64 bits and a float like `1e999` that would round to infinity (previously parsed as `inf`). The `inf` / `nan` tokens are rejected as `InvalidFormat`.
- `Fd.write` and `TCPSocket.write` now accept `data: Binary | String` (a `String` is encoded as UTF-8), unifying text and binary writes under one method.

### Removed

- **Breaking**: `fn main` is no longer a program entry point. Every compiled program's entry is a type implementing `Process<C, M, R>`, named by `entry = "App"` in `koja.toml`; the program exits with the code mapped from the entry's `StopReason`. Standalone `.koja` files can no longer be built or run — use a `.kojs` script for entry-free programs, or a project for compiled binaries (`koja check file.koja` still works). `koja new` scaffolds a `Process` entry, and the `koja test` harness runs as one too.
- **Breaking**: The `Clone` protocol and `.clone()` method are removed. Under value semantics every binding is already an independent value, so explicit cloning is unnecessary — replace `x.clone()` with `x`.

### Fixed

- Fixed a scheduler race that could intermittently crash message-heavy programs with a segfault when a yielded process was resumed from a stale stack pointer.
- Fixed a stack overflow in long-running processes: a self-recursive tail call written as the _value_ of an `if` / `match` / `receive` (notably the `receive ... after -> self.loop()` actor loop) was not tail-call-optimized, so the loop grew the stack until it crashed. These loops now run in constant stack.
- Passing a heap-owning local (e.g. a `String` built with `<>`, or a `List`) to a function or method that stores it no longer crashes or returns corrupt data under `--backend=llvm`.
- Fixed an unbounded memory leak on common patterns: a heap-backed temporary passed as an argument (`f(a <> b)`), used as a receiver in a method chain (`make().foo().bar()`), or produced by a literal or constructor was never released. Long-running programs no longer bleed memory on routine work.
- Message payloads that are never delivered — sent to a dead process, or still queued when the program exits — are now reclaimed instead of leaked.
- Fixed a race in the I/O reactor that could leave a process blocked forever on a readiness event delivered between fd registration and the blocking state transition.
- Closing a file descriptor that another process is blocked on now wakes that process with an error instead of stranding it forever; a `Fd.watch` owner of the closed fd receives a synthetic readiness-error event so its handler observes the hangup.
- Closing a file descriptor now drops it from the reactor's watch maps, preventing spurious wakeups when the kernel recycles the fd.
- Package-level functions are now callable from other packages with qualified syntax (`HTTP.get(url)`), as the 0.11.0 changelog advertised — previously this failed with `unknown identifier`. A call to a missing function in a known package now reports `package `X`has no function`y``.
- `JSON.Decoder.decode` is now O(n): it scans the input's UTF-8 bytes instead of indexing codepoints (which walked from the start of the string on every call, making the old decoder quadratic). Decoding a 200 KB payload drops from ~8 s to milliseconds.
- The interpreter no longer deep-copies `String` / `Binary` payloads on every variable read and argument pass — buffers are now shared via reference counting, matching compiled binaries. Workloads that move large payloads through functions (e.g. decoding a big HTTPS JSON response) run several times faster.
- `koja format` now lays out `match` / `cond` / `receive` arms consistently: when any arm body is long enough to wrap, every sibling arm breaks onto its own indented line instead of leaving short siblings inline next to a wrapped one.

## [0.11.0] - 2026-05-27

### Added

- Package private functions declared with top-level `priv fn` in files.
- `koja doc` now includes all stdlib and dependency docs in local files.
- Serve documentation locally with `koja doc serve`.
- `koja new` now scaffolds a `.gitignore`, a `test/` directory, and a `test/main_test.koja` placeholder.

### Changed

- **Breaking**: Renamed the language and toolchain from Expo to Koja. Binaries are `koja` and `koja-lsp`; manifests are `koja.toml` / `koja.lock`; source files use `.koja` (modules) and `.kojs` (scripts). Update project manifests, file extensions, build scripts, editor configs, and any references to `expo`, `expoc`, `.expo`, `.exps`, or `expo.toml`.
- **Breaking**: Project build output moved from `<project>/target/<profile>/` to `<project>/build/<profile>/`. Update any tooling or `.gitignore` entries referencing `<project>/target/`.
- **Breaking**: HTTP client methods moved from the `Http` struct to top-level functions in the `HTTP` package. `Http.get(url)` becomes `HTTP.get(url)`; same for `delete`, `head`, `options`, `patch`, `post`, `put`, and `request`. Use `alias HTTP` for unqualified access, or call qualified (`HTTP.post(url, body, headers)`). The `Http` struct is removed.
- **Breaking**: Bare `impl Type` blocks are renamed to `extend Type`. `impl` is now reserved for protocol conformance (`impl Protocol for Type`); writing `impl Point` produces a compile error pointing to `extend Point`. Methods declared in `extend` blocks have ambient visibility (callable from any package that can name the target type), and collisions on the same method name across `extend` blocks targeting the same type are a hard compile error. Update every inherent `impl Type ... end` to `extend Type ... end`; protocol implementations are unchanged.

## [0.10.0] - 2026-05-15

### Added

- Compiler rewritten around a four-phase sealed pipeline -- `expo-parser → expo-typecheck → expo-ir → expo-ir-llvm` / `expo-ir-eval`. The new pipeline unlocks the interpreter backend, the REPL, script mode, and faster `expo run` iteration; the LLVM backend continues to produce native binaries with the same feature surface.
- `expo shell` -- interactive REPL backed by the new interpreter. Multi-line input for blocks (`struct`, `enum`, `fn`, ...), up-arrow history within the session, and `:help` / `:quit` / `:reset` / `:state` commands. The trailing value of each input is rendered via `Debug.format()`, so `42`, `[1, 2, 3]`, and `User{name: "alice"}` all print without ceremony. No imports needed for stdlib calls (`Duration.from_secs(3).millis()` works at the prompt).
- `.exps` script files -- top-level expressions and statements, no `fn main` required. `.expo` remains the project / module file extension; `.exps` is the script-only sibling that targets the interpreter by default.
- `expo eval <script>` -- one-shot script evaluation. Equivalent to `expo run --backend=interpreter` on a `.exps` file.
- `--backend={interpreter, llvm}` on `expo run` and `expo build`. `expo run` now defaults to the interpreter for millisecond startup; pass `--backend=llvm` for native execution. `expo build` defaults to and requires `llvm` (the interpreter does not produce a binary).
- `JSON` promoted to qualified stdlib package. Ships with the compiler -- no `[dependencies]` entry needed. `JSON.Value` (renamed from `JSONValue`), `JSON.Encoder`, `JSON.Decoder`, `JSON.StringBuilder`. Use `alias JSON.Value` or `JSON.Value.object(...)` to access.
- `Crypto` qualified stdlib package. Full SHA family via direct BoringSSL C FFI (`@extern "C"` + `@link "crypto"`). `SHA1`, `SHA256`, `SHA384`, `SHA512` -- each with one-shot `digest(data)` and streaming (`new`, `update`, `finalize`) APIs. `HMAC` with `sha1`, `sha256`, `sha384`, `sha512` methods. All functions accept and return `Binary`. No Rust shims -- Expo calls BoringSSL's C API directly. `libcrypto.a` is embedded in the compiler binary and written to the link temp dir alongside `libexpo_runtime.a`.
- `TCPSocket` -- ergonomic TCP client. `connect(host, port)` resolves DNS and establishes a connection. `connect_addr(addr)` for direct address connections. `read(count)`, `write(data)`, `close()`.
- `TCPListener` -- TCP server listener. `bind(port)` listens on all interfaces, `bind_addr(addr)` for specific addresses. `accept()` returns a `TCPSocket` for each incoming connection.
- `UDPSocket` -- connectionless UDP socket. `bind(port)` or `bind_addr(addr)` to receive, `send_to(data, addr)` and `recv_from(count)` for datagram I/O. All three types are pure Expo wrappers over `Socket` -- no new intrinsics.
- `CPtr<T>` -- raw C pointer type for FFI interop. `Copy` semantics (just a machine word). Methods: `CPtr.null()`, `CPtr.alloc(count)`, `ptr.free()`, `ptr.offset(n)`, `ptr.read()`, `ptr.write(value)`, `ptr.null?()`. Backed by `malloc`/`free`. All methods are compiler intrinsics.
- `CString` -- null-terminated C string type with `ptr: CPtr<UInt8>` and `len: Int` fields. `String.to_cstring()` allocates a null-terminated copy via `malloc`. `CString.to_string()` copies bytes back into an Expo `String`. `CString.free()` releases the underlying memory.
- `CPtr<T>` accepted in `@extern "C"` signatures, enabling pointer-passing FFI with C libraries. Expo-allocated buffers can be passed to C functions that read or write through pointers.
- Concrete impl specialization -- `impl Type<ConcreteArg>` blocks define methods only available for a specific type argument. `impl CPtr<UInt8>` adds `to_cstring()` without affecting other `CPtr<T>` instantiations. Targeted error messages when specialized methods are called on the wrong type argument.
- Bare function calls within a type now resolve same-type methods. `@extern "C"` private functions declared inline in a struct can be called by name from sibling methods in the same type.
- Plain struct patterns in `match` arms: `match p  Point{x: 5, y: 2} -> ...  end`. Unlisted fields are implicit wildcards (`Point{x: 5}` matches any `y`); empty `Point{}` matches any value of that struct type. Composes with existing patterns, including nested constructors (`Some(Point{x: 5})`) and the Wave 27 enum-pattern CFG-gating that already protects payload projections.
- Multiple annotations per declaration. Annotations can be stacked on separate lines or placed inline separated by whitespace: `@link "argon2" @extern "C"`. The formatter preserves the author's stacked/inline layout and normalizes spacing.
- `@intrinsic` annotation. Marks a function whose body is hand-emitted by the backend (no source body), mirroring the `@extern "C"` declaration shape. Replaces the `panic("intrinsic")` placeholder convention previously used in stdlib for compiler-implemented methods.
- `Step<S>` enum -- process control flow type with `Continue(S)` and `Done(StopReason)` variants. Replaces ad-hoc `Self | StopReason` unions in process handlers.
- `CallError` enum -- `Timeout` and `ProcessDown` variants. Distinguishes a timed-out call from a dead process.
- `Kernel.panic(message: String)` -- the canonical way to abort with a message and a symbolicated stack trace. Lives on the `Kernel` struct alongside `Kernel.exit`, declared `@intrinsic`. Used internally by `Option.unwrap` and `Result.unwrap`.
- `Debug.print(self)` -- default method on the `Debug` protocol that writes `self.format()` to stdout via `IO.puts`. Auto-derived for every type with a `Debug` impl, so any value gets `.print()` for free (e.g. `42.print()`, `user.print()`, `[1, 2].print()`). Borrows the receiver and returns `()` -- the simple-debug-output companion to the existing `Debug.inspect(move self) -> Self` (which prints and returns `self` for chainable tap-style debugging).
- `Ref.signal(event: Lifecycle)` -- sends a lifecycle signal to a process for cooperative shutdown.
- `Ref.kill()` -- immediately terminates a process without sending a signal.
- `Ref.alive?()` -- returns `true` if the process is still running.
- `Binary.ptr()` intrinsic. Returns a `CPtr<UInt8>` to the underlying byte data, enabling zero-copy pointer passing to C FFI functions.
- `CPtr<UInt8>.to_binary(len)` intrinsic. Creates a `Binary` by copying `len` bytes from a raw pointer. Allocates the 8-byte bit-length header and payload, matching the internal Binary/String layout.
- `String.escape_debug(self) -> String` -- escapes backslashes, double quotes, and the `\n`/`\r`/`\t` whitespace escapes so the result is round-trippable as a quoted string literal. Used by `Debug.format` for `String` and available standalone.
- `@link "lib:symbol"` convention for C symbol naming. When the C symbol differs from the Expo function name, append `:symbol` to the `@link` string (e.g. `@link "crypto:SHA256"` for an Expo function named `sha256_raw`). Keeps all Expo function names in `snake_case` regardless of the C library's conventions. The part before the colon is the library name for `-l` flags; the part after is the LLVM function declaration name.
- `--emit-ast` on `expo parse` and `expo check`. Dumps the raw AST (`parse`) or the sealed, type-annotated AST (`check`) to stdout for tooling and debugging. Pairs with the existing `--emit-llvm` on `expo build`.
- BoringSSL integration in `expo-driver`. Builds BoringSSL via `boring-sys` directly in the driver's build script. `libcrypto.a` is located, embedded via `include_bytes!`, and written to the link temp dir at compile time.
- `expo-stdlib` build script auto-discovers `.expo` files under `expo/lib/`. Adding a new stdlib package is just creating a directory with an `expo.toml` and `src/` -- no Rust code changes needed.

### Changed

- **Breaking**: `Process<C, M, R>` protocol redesigned. `new(config) -> Self` replaced by `start(move config) -> Result<Self, StopReason>` -- initialization now runs in the child process context after spawn. `handle` and `handle_signal` return `Step<Self>` instead of `Self | StopReason`. `spawn T.new(config)` becomes `spawn T.start(config)`.
- **Breaking**: Package names are now PascalCase with uppercased acronyms, matching the casing of the types they hold. The auto-imported `std` package is renamed to `Global`; qualified packages move from lowercase to PascalCase (`net` → `Net`, `http` → `HTTP`, `json` → `JSON`, `crypto` → `Crypto`). Update `expo.toml` `name = "..."`, all `alias <pkg>.<Type>` declarations (`alias Net.TCPSocket`, `alias HTTP.Request`, `alias JSON.Decoder`), and any qualified references in expressions and types (`Net.TCPSocket.connect(...)`, `fn build -> HTTP.Headers`). Directory names on disk stay snake_case (`lib/net/`, `lib/http/`); only `lib/std/` is renamed to `lib/global/` to match its new package name.
- **Breaking**: Networking types (`TCPSocket`, `TCPListener`, `UDPSocket`, `Socket`, `IPAddress`, `SocketAddress`, `SocketKind`) moved from the auto-imported `Global` package to the qualified `Net` package. Use `alias Net.TCPSocket` or `Net.TCPSocket.connect(...)` to access them.
- **Breaking**: `JSONValue` renamed to `Value` in the `JSON` package. `JSON.JSONValue` becomes `JSON.Value`. All constructor methods updated (`Value.string(...)`, `Value.object(...)`, etc.).
- **Breaking**: Struct field patterns are always `name: pattern` -- the shorthand `Point{x, y}` (binding under the field's own name) is gone. Write `Point{x: x, y: y}` to bind under the same name, or `Point{x: _}` / omit the field for "don't care". This applies to both plain struct patterns and enum-struct variant patterns (`Shape.Rect{width: width, height: height}`); the explicit form mirrors construction syntax (`Point{x: 5, y: 2}` was already named-only).
- **Breaking**: `Ref.call` now returns `Result<R, CallError>` instead of `Option<R>`. `Task.await` follows suit.
- **Breaking**: `panic(message)` builtin removed -- use `Kernel.panic(message)` instead.
- **Breaking**: `print(value)` builtin removed -- use `value.print()` instead. Same single-call ergonomics, but routed through the `Debug` protocol so it's an ordinary method dispatch with no compiler builtins involved.
- **Breaking**: `Debug.format` for `String` now returns the round-trippable quoted-and-escaped form: `"hello".format()` returns `"\"hello\""` (six characters), and aggregates render their `String` fields quoted (`User{name: "alice"}` instead of `User{name: alice}`). `IO.puts` is unchanged: it still writes its argument verbatim, so `IO.puts("hello")` prints `hello` without quotes.
- **Breaking**: `handle_lifecycle` renamed to `handle_signal` on the `Process` protocol.
- LSP dot-completion rewritten to use the typed AST instead of source-text scanning. Now works for `self.`, chained method calls (`foo.bar().`), and expressions with inferred types.
- LSP signature help rewritten to use AST-based call-site detection instead of backward parenthesis scanning.
- LSP hover for variables now shows inferred types (e.g. `x: Int32` instead of just `x`).
- LSP go-to-definition on methods uses the typed AST instead of name-suffix matching, so dispatch on the actual receiver type now resolves correctly.
- Parser emits partial `FieldAccess` nodes for incomplete `foo.` expressions, improving editor completion at the dot position.
- The parser now accepts PascalCase segments anywhere in `alias` paths, not just for the trailing type name. `alias Net.Socket` parses as expected.
- `expo-stdlib`'s build script reads each package's canonical `name` from its `expo.toml` instead of inferring it from the directory name. Package directory names are now incidental; only `name = "..."` matters.

### Fixed

- Multi-process setups no longer trigger LLVM union type mismatches when two process types coexist. `Step<T>` is a normal generic enum instantiation, avoiding the ad-hoc union codegen path.
- Process initialization (socket binding, timer setup) now runs in the child process context, fixing `EINVAL` errors from resources created in the parent before spawn.
- `match` arms with nested constructor patterns containing literal payloads (e.g. `Some(TokenKind.Ident("and"))`) no longer segfault when the subject's outer tag doesn't match.
- `move self` methods returning `()` on non-Copy structs no longer produce a false "use of moved value" error. The ownership checker's discarded-return-value warning logic was re-inferring the receiver after it had already been marked as moved, triggering a spurious error.

## [0.9.0] - 2026-04-06

### Added

- Inline functions in struct/enum bodies -- `fn` and `priv fn` can now appear directly inside `struct` and `enum` bodies alongside fields and variants. `impl` blocks remain for extensions and protocol conformance.
- Process lifecycle -- new `Lifecycle` enum (`Shutdown`, `Interrupt`, `Reload`), `StopReason`, `ExitStatus` protocol, and `handle_lifecycle` method on the `Process` protocol. OS signals (`SIGTERM`, `SIGINT`, `SIGHUP`) are delivered as typed messages to the entry process.
- Process entry point -- `entry = "App"` in `expo.toml` designates a `Process<C, M, R>` implementation as the program entry point. Exit codes map through `ExitStatus` (`Normal -> 0`, `Shutdown -> 1`). When `C` is `List<String>`, command-line arguments are passed automatically.
- Multi-threaded scheduler -- the runtime now runs N worker threads (cgroup-aware on Linux). Existing programs gain multi-core scheduling with no code changes. Graceful shutdown and deadlock detection included.
- I/O reactor -- non-blocking socket I/O via kqueue (macOS) and epoll (Linux). Processes suspend on `EAGAIN` and resume when the fd is ready.
- Trait bounds -- `<T: Protocol>` constrains type parameters. Multiple bounds use `&` (`<T: Debug & Hash>`). Bounds are verified at call sites with clear error messages.
- `Random` type -- `Random.bytes(count)` for cryptographically secure random bytes, `Random.int(min, max)` for a random integer in an inclusive range. Auto-imported from `std.kernel`.
- Closure `move` params -- closures now support `move` on parameters (`fn (move x: T) -> U ... end`), matching regular function syntax.
- `alias` keyword -- file-private shorthands for package types. `alias json.Decoder` or `alias json.Decoder as JSONDecoder`.
- Local path dependencies -- `[dependencies]` in `expo.toml` with `path` support for local packages.
- Test runner -- `expo test` discovers and runs `@test`-annotated functions. Optional description: `@test "adds two numbers"`.
- `expo new <name>` -- scaffolds a new project with `expo.toml` and `src/main.expo`.
- Debug and release builds -- DWARF debug info in all builds. `expo build --release` enables LLVM `-O3` optimizations. `.dSYM` bundles on macOS.
- Stacktraces on panic -- formatted stacktraces with source locations, demangled names, and contextual hints (e.g., "use `.or(default)` or pattern match to handle None safely").
- `std.process` module -- process types (`Ref`, `ReplyTo`, `Task`, `Process` protocol) moved from `std.kernel` to a dedicated module.
- `std.socket` module -- `Socket`, `IPAddress`, `SocketAddress`, `SocketKind`. TCP and UDP socket creation, bind, connect, listen, accept, send/receive, and DNS resolution.
- `Debug` protocol -- `format(self) -> String` and `inspect(move self) -> Self`. Compiler-derived for all types. `print()` and string interpolation now dispatch through `Debug.format()`.
- `std.io` module -- `IO.puts`, `IO.warn`, `IO.write`, `IO.gets`. `STDIN`, `STDOUT`, `STDERR` as `Fd` constants.
- File operations -- `FileMode` enum, `File.write(path, content)`, `File.exists?(path)`, `File.delete(path)`, `File.rename(src, dst)`.
- `System` type -- `System.get_env`, `System.set_env`, `System.cwd`, `System.hostname`.
- `DateTime` and `Duration` types -- `DateTime.now()`, `Duration.from_secs()`, `Duration.from_millis()`.
- `Binary.byte_size()` and debug formatting for `Binary` and `Bits`.
- Vim plugin -- auto-indentation, `matchit` support, and `:make` integration with `expo check`.

### Changed

- Project config is now `expo.toml` (TOML-based), replacing `project.expo`.

### Removed

- Windows support -- the runtime now targets Unix only (macOS + Linux).
- `import` keyword -- all types and public functions are visible in every file. The transparent file model replaces imports.
- `@moduledoc` annotation -- use `@doc` on individual types instead.
- Module-grouped doc output -- `expo doc` now produces a flat type namespace.

### Fixed

- `Self` inside union return types (e.g., `Self | StopReason`) now resolves correctly in all positions.
- Generic enum variants with partially inferrable type parameters (e.g., `Result.Ok(value)`) no longer fail with an LLVM type mismatch.
- Static method calls as bare statements no longer emit a spurious "unknown variable" error.

## [0.8.0] - 2026-03-30

### Added

- Project system -- `project.expo` config file defines `name`, `version`, source dirs, and entry module. `expo build`, `expo run`, and `expo check` detect it automatically. The project name is the module namespace (`import my_app.server` resolves `src/server.expo`).
- File I/O -- `File.read(path)` reads an entire file, `File.open(path, mode)` returns a handle for streaming access, `File.close(move self)` releases it. Lower-level `Fd` type for raw descriptor operations. All return `Result<T, String>`.
- String standard library -- `alpha?`, `at`, `codepoints`, `contains?`, `downcase`, `empty?`, `ends_with?`, `graphemes`, `join`, `replace`, `reverse`, `split`, `starts_with?`, `to_float`, `to_int`, `trim`, `trim_end`, `trim_start`, `upcase`, `whitespace?`.
- Binary and bitstring literals -- `Binary` and `Bits` types with `<<>>` syntax for construction and pattern matching. Segment modifiers for bit-width, endianness, signedness, and type annotations. String segments in binary literals (`<<"HTTP/1.1 ", rest: Binary>>`). `<>` concatenation for `Binary`, `Bits`, and `String`. `Bitwise` protocol (`band`, `bor`, `bxor`, `bnot`, `bsl`, `bsr`) on all integer types.
- String/Binary/Bits conversions -- `to_binary()`, `to_bits()`, `to_string()` with validation where needed.
- OR patterns in match arms -- `1 | 2 | 3 -> "small"` combines multiple patterns sharing one body. Works in `match` and `receive`.
- Enum `==` and `!=` -- structural equality for enum values, including generic enums like `Option<String>`. Enables `peek() == Option.Some(".")` as an alternative to `match`.
- Tail call optimization -- self-recursive `move self` methods are rewritten as loops, eliminating stack growth. The `move self` recursive idiom is now safe for unbounded iteration.
- Closure type inference -- `opt.map(v -> v * 10)` infers parameter types from context. Short closures (`x -> expr`) compile to native code with variable capture.
- `List<T>` methods -- `first`, `pop`, `replace_at`, `slice`, `concat`, `reverse`, `find`, `reduce`.
- Struct and enum constants -- `const HEADING = Direction.North` and `const ORIGIN = Point{x: 0, y: 0}` work as constant initializers.
- `@doc` on type aliases -- `@doc` annotations on `type Name = ...` declarations, with formatter and LSP support.
- `List.last()` -- returns `Option<T>`.
- Methods on primitive types -- `impl` blocks on built-in types (`String`, `Int`, etc.).
- Warning when the return value of a `move self` method is discarded. Suggests reassignment to capture the result.
- `expo build --emit-llvm` -- dumps LLVM IR to stdout instead of producing an executable.
- Self-hosted lexer -- the Expo lexer rewritten in Expo, compiled by the Rust bootstrap. Produces identical token output to the Rust lexer, validating the language for real-world use.

### Changed

- `List.push` renamed to `List.append` -- better reflects functional semantics (returns a new list).
- `List.get` and `String.get` now return `Option<T>` instead of panicking on out-of-bounds.
- `Eof` token renamed to `EndOfFile` in `expo lex` output.

### Fixed

- Block expressions (`match`, `if/else`, `cond`) now correctly return values and type-check against declared return types.
- Collections (`List`, `Map`, `Set`) of structs larger than 8 bytes no longer corrupt memory.
- Enum payloads containing nested structs are correctly sized with proper alignment.
- `return` from inside `if` blocks no longer causes a use-after-free for heap-owning types (`List`, `String`, etc.).
- Struct construction inside tail-recursive loops no longer grows the stack on each iteration.
- Assigning to smaller-than-64-bit struct fields (e.g. `UInt32`) no longer clobbers adjacent fields.
- Compound assignments on struct fields (`self.pos += 1`) now work correctly.
- Constants referenced by name carry their correct type through compilation.
- Functions where all branches explicitly `return` no longer produce invalid code at the end of the function body.
- Formatter: OR patterns in match arms wrap cleanly across lines instead of overflowing.
- Formatter: `or`/`and` chains in cond conditions pack densely instead of cascading one-per-line.

## [0.7.0] - 2026-03-22

### Added

- Union types -- `Post | Comment | Ad` as anonymous unions, `type Pet = Cat | Dog | Fish` as named aliases. Automatic widening at assignment/call/return sites. `match` with typed binding patterns (`p: Post -> p.title`).
- `Process<C, M, R>` protocol -- structs implement `Process<C, M, R>` to become processes. `spawn T.new(config)` returns a typed `Ref<M, R>` handle. `Ref.cast` for fire-and-forget, `Ref.call` for synchronous request/reply with timeout.
- Default protocol implementations -- protocols can provide method bodies as defaults. Types inherit defaults automatically or override with their own implementation.
- `Task<R>` -- `Task.async(fn () -> R)` / `Task.await` for one-off async work, built on `Process` / `Ref` / `call`.
- Cooperative process runtime -- processes block on `receive` and resume on message arrival. `receive ... after` timeout clause for timed receives. Supported architectures: aarch64, x86_64.
- Recursive types -- structs and enums can reference themselves (linked lists, trees). Automatic cycle detection, heap indirection, and cleanup on drop.
- Typed constants -- `const NAME: Type = expr` with optional type annotations for generic inference.
- LSP: autocomplete (keywords, symbols, imports), signature help, document symbols, hover/go-to-definition on type names in match patterns and constant annotations.
- VS Code: "Expo: Run File" and "Expo: Build File" commands, `expo.path` setting.

### Changed

- **Breaking**: `spawn` requires `T.new(config)` form and returns `Ref<M, R>` (typed handle). Bare function spawn is a compile error. Replaces the old `Process<M>` model.
- **Breaking**: `fn main` runs as a process -- `main` can use `receive`, `call`, and other blocking operations directly alongside spawned processes.
- **Breaking**: `await` keyword removed; task completion uses `Task.await(ref)`.

### Fixed

- `receive` blocks until a message arrives instead of crashing on empty mailbox. Clean exit when `main` finishes (no false deadlock for background processes). `Ref.call` correctly delivers `ReplyTo` and returns the reply value.
- Integer literals in binary operations coerce to match the other operand's width. Method arguments on monomorphized generic types are properly coerced.
- Generic struct literals infer type arguments from field-access types. Generic enum unit variants resolve correctly inside methods with their own type parameters. Generic struct construction from local variables works with function type parameters.
- `Pair<Unit, T>` and similar types with zero-sized fields keep LLVM field indices aligned with layout metadata.
- `expo` CLI reliably links the embedded process runtime across Cargo target directories.
- Vim: multiline docstring highlighting stays consistent when scrolling.

## [0.6.0] - 2026-03-18

### Added

- Lightweight processes -- `spawn` creates a process, `receive` blocks for messages, `Process<M>` is a typed handle with `send`. Message type can be any type (primitives, structs, enums).
- `Map<K, V>` -- generic hash map. Methods: `new`, `put`, `get`, `has?`, `remove`, `length`, `empty?`. Keys must implement `Hash` and `Equality`.
- `Set<T>` -- generic hash set. Methods: `new`, `insert`, `has?`, `remove`, `length`, `empty?`.
- Map literal syntax -- `["key": value]` for populated maps, `[:]` for empty maps.
- List literal syntax -- `[1, 2, 3]` backed by `ListLiteral<T>` protocol.
- `Hash` and `Equality` protocols with built-in implementations for all primitives.
- `List<T>` iterator functions: `map`, `filter`, `any?`, `all?`.
- Bare function references -- `f = double`, `list.map(double)`.
- String equality (`==`, `!=`).
- `unless` expression -- negated `if` for guard clauses.
- `Self` type expression in `protocol` and `impl` blocks.

### Changed

- `Enumerable<T>` protocol renamed to `Enumeration<T>`.

### Fixed

- Interpolated strings no longer produce dangling pointers when returned from functions.
- String memory is now freed at scope exit when owned.
- VS Code: function names with `?` or generics now highlight correctly.

## [0.5.0] - 2026-03-17

### Added

- Ownership and borrowing -- move semantics for non-copy types (structs, enums, `String`). Assignment moves by default; using a moved value is a compile error. Copy types (primitives, `Bool`, `()`, function pointers) are implicitly duplicated. Function parameters borrow by default (read-only); use `move` to take ownership. `move self` enables mutating impl functions that return the modified value (`list = list.push(42)`). `fn (move T) -> U` function type syntax distinguishes borrowing from owning signatures. Variable state tracking (`Live`, `Moved`, `MaybeMoved`) catches use-after-move across branches.
- `List<T>`, `for` loops, and `Enumerable<T>` protocol -- dynamically-sized, heap-backed collection with `List.new()`, `push`, `get`, `length`, and `empty?`. `for item in list ... end` iterates over any type implementing `Enumerable<T>` (defines `length` and `get`). Push uses move semantics and returns the updated list.
- Protocols -- `protocol` keyword for defining function contracts. `impl Protocol for Type` for conformance. Protocol functions are validated for completeness and signature compatibility. `priv fn` helpers allowed in impl blocks. `@doc` annotations supported on protocol declarations.
- Closure captures -- closures can now capture variables from their enclosing scope. Copy types are duplicated; non-copy types are moved, making the original unusable after capture. Captured closures use heap-allocated environment structs that are automatically freed when the closure goes out of scope.
- `clone()` and drop insertion -- `clone()` produces a new owned value without moving the original. Drop insertion provides deterministic cleanup at scope boundaries: `List<T>` backing buffers and captured closure environments are freed automatically.
- Static functions on `impl` blocks -- functions without a `self` parameter are called on the type directly (`List.new()`, `Option.None`). No special syntax needed; just omit `self`.
- Annotation-driven type inference for generics -- `list: List<Int32> = List.new()` infers `T = Int32` from the variable's type annotation.
- VS Code extension: syntax highlighting for ` ```expo ` fenced code blocks in Markdown files.

### Fixed

- Formatter: short struct and enum-struct construction literals now format inline (e.g. `Config{name: "yo", enabled: true}`) instead of always breaking across multiple lines. Trailing commas are added only in the multi-line form.

### Removed

- Pipe operator (`|>`). Dot-call chaining with `move self` functions covers the same use case. The planned `command` construct will handle complex sequential data flow.
- Try operator (`?`). Hidden control flow violates the "no magic" principle. Error handling uses explicit `map`/`then`/`or` chaining instead.
- `ref T` type syntax, turbofish (`::<T>`), and bare `none` keyword. `ref T` is redundant with borrow-by-default; type arguments are inferred from arguments and annotations; `Option.None` replaces bare `none` for proper type checking.

## [0.4.0] - 2026-03-15

### Added

- Generics -- generic functions (`fn identity<T>(x: T) -> T`), generic structs (`struct Pair<A, B>`), and generic enums (`enum Option<T>`) now compile to native code via monomorphization. Type arguments are inferred at call sites.
- Stdlib types via `std.kernel` -- `Option<T>`, `Result<T, E>`, and `Pair<A, B>` are auto-imported into every module. Methods: `unwrap`, `or`, `some?`/`none?` (Option), `ok?`/`err?` (Result), `map`, `then` (both).
- Function type syntax and higher-order methods -- `fn(Int32) -> String` as a type expression enables declaring parameters that accept closures. `map` transforms the contained value; `then` (flat map) chains operations returning `Option`/`Result`.
- Variable type annotations -- `x: Int32 = 42`, `z: Option<Int32> = Option.None`. Optional, supports all types including generics.
- `panic(message)` builtin -- prints the message to stderr and aborts the process. Used by `unwrap` for fatal failures.
- `or` and `and` keywords are now valid as method and field names after `.` (e.g. `x.or(default)`).

### Changed

- **Breaking**: All primitive types renamed to PascalCase. `i32` -> `Int32`, `i64` -> `Int`, `f32` -> `Float32`, `f64` -> `Float`, `bool` -> `Bool`, `string` -> `String`. Unsigned types: `u8` -> `UInt8`, `u16` -> `UInt16`, `u32` -> `UInt32`, `u64` -> `UInt64`. Primitives and user-defined types are now visually uniform.
- **Breaking**: `ref<T>` syntax changed to `ref T` (no angle brackets). `ref` is now a keyword modifier like `const`, `priv`, and `move`.
- Numeric literals coerce to any same-category type annotation (`x: UInt8 = 4`, `y: Int = 10`, `f: Float32 = 3.14`). Cross-category assignments (int to float or vice versa) remain errors.

### Fixed

- `print(true)` now outputs `true` instead of `1`. Booleans print correctly in `print()`, `print_bool()`, and string interpolation (`"#{some_bool}"`).
- Formatter: preserves blank lines between comments and code, no longer inserts spurious `()` on unit enum variant patterns, and correctly places comments inside enum/struct bodies.

## [0.3.0] - 2026-03-14

### Added

- Non-capturing block closures -- `fn (a: Int32, b: Int32) -> Int32 ... end`. Mirrors function signature syntax with required parens and explicit types. Closures compile to function pointers and can be called through variables.
- `Type::Function` in the type system -- closures are typed as `(params) -> return_type`.
- Pipe operator (`|>`) -- desugars `a |> f(b)` to `f(a, b)`. Formatter keeps short chains on one line, breaks with consistent indentation when long.
- `const` keyword for module-level constants (`const MAX_SIZE = 100`). Constants are compile-time inlined literal values (int, float, string, bool). Replaces the previous `SCREAMING_SNAKE` naming convention with an explicit keyword. Fully wired through type checker and codegen.
- Qualified imports (`math.add(1, 2)`) -- module-prefixed function calls now type-check and compile. Both `add(1, 2)` and `math.add(1, 2)` work after `import math`.
- Import conflict detection -- errors on duplicate names from different imports and duplicate module qualifiers.
- Ternary expressions (`condition ? then : else`), with nested ternaries disallowed.
- `expo doc` command -- generates static HTML documentation from `@doc` and `@moduledoc` annotations. Supports `@doc false` and `@moduledoc false` to exclude items. Renders markdown in doc strings via pulldown-cmark. Uses askama templates for HTML generation.
- Documentation generator supports recursive directory input (`expo doc src/`) with dotted module names derived from file paths (e.g. `src/what/util.expo` becomes `what.util`).
- Global sidebar navigation across all module pages with active module highlighting.
- Brand-colored documentation theme (burnt orange `#dd6900` + warm charcoal) with Source Sans 3 / Source Code Pro typography.
- LSP: hover and go-to-definition for qualified calls (`math.add()` shows signature and docs from the source module).
- LSP: nested module path resolution (`import what.util` correctly resolves to `what/util.expo`).
- LSP: closure body traversal for hover and go-to-definition inside closures.
- Vim/VSCode syntax highlighting for module names in imports and qualified calls.

### Changed

- `match` expressions are now value-producing (can be used in assignments when all arms produce values).
- `cond` expressions are now value-producing (can be used in assignments when all arms + `else` produce values).
- `else ->` catch-all arm is now required for `cond` expressions.

### Removed

- Tuples removed from the language. `(a, b)` is now grouping only; use a struct for multiple values. `Pair<A, B>` will be available in stdlib after generics land.

### Fixed

- Better error message for integer literals that overflow i64.

## [0.2.0] - 2026-03-13

### Added

- Multi-module support with import-driven discovery (`import math`, `import utils.strings`).
- Enum types with unit, tuple, and struct variants.
- `match` expressions with pattern matching, nested patterns, `when` guards, and exhaustiveness checking.
- `cond` expressions.
- String interpolation (`"hello #{name}"`) including enum values (prints variant name by default).
- Multiline strings (`"""`) with automatic dedent and escape sequences.
- `priv fn` visibility enforcement -- private functions are inaccessible from other modules.
- Circular import detection with clear error messages.
- `undefined function` diagnostic when calling functions that don't exist.
- Unused variable warnings (suppressed with `_` prefix).
- `@moduledoc` annotation for module-level documentation.
- `@doc` annotation support on `struct` and `enum` declarations (in addition to functions).
- Language server (LSP) with real-time diagnostics, document formatting, hover (type signatures + `@doc` with Markdown-rendered code blocks), go-to-definition, and module documentation on import hover.
- Hex (`0xFF`) and binary (`0b1010`) integer literals.
- Underscore separators in numeric literals (`1_000`, `0xFF_FF`).

## [0.1.0] - 2026-03-13

### Added

- Primitive types: `Int`, `Int32`, `Float`, `Float32`, `Bool`, `String` (and sized integer types).
- Functions with typed parameters and return types.
- Type inference for local variables.
- Structs with named fields.
- `impl` blocks with functions on structs.
- `if`/`else` expressions.
- `while` loops.
- `loop` with `break`.
- Arithmetic, comparison, and logical operators.
- Compound assignment (`+=`, `-=`, `*=`, `/=`).
- String literals.
- Polymorphic `print()` builtin.
- `expo build` -- compile to native binary via LLVM.
- `expo run` -- build and execute in one step.
- `expo check` -- type check without compiling.
- `expo format` -- opinionated code formatter (`--check`, `--write`).
- `expo parse` -- dump AST.
- `expo lex` -- dump tokens.
- Structured error messages with source context, underlines, and hints.
- Colored output with `--no-color` flag and `NO_COLOR` env var support.
- VS Code / Cursor syntax highlighting extension.
- Vim syntax highlighting.
