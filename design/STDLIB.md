# Standard Library: One Shape for an API

**Status: draft (2026-12-31).** This document argues a position for
the shape of a standard library API. It says when a function is
static, how a call takes optional inputs, and how a function gets its
name. [archive/20260610-STDLIB.md](archive/20260610-STDLIB.md) covers
which packages exist. This document covers the API inside them. Some
positions are proposals and not decisions. Each is marked **Open**.

## Summary

- A type with a value has methods. A type with no value has static
  functions.
- An API with many parts has two layers. A struct holds all the parts,
  and short functions cover the common case.
- A short function builds the struct and uses it. It has no code path
  of its own.
- A struct that acts has the method that runs it. A struct that is
  data has no such method, and the actor takes it as an argument.
- A static function takes its optional inputs as one options struct
  in the last position. A value that a program sets up holds its
  settings, so its methods take none.
- Open: the rule for names, and the changes to the standard library
  of today.

## What exists today

About 700 public functions are in `lib/`. Each module reads well
alone. The mismatch shows when the modules are next to each other.

### Static functions and methods hold to one rule

`String`, `List`, `TCPSocket`, and `Duration` are values and have
methods. `File`, `Path`, `System`, `IO`, `Base`, and `HTTP` have no
value and have static functions. [IO.md](IO.md) states this for
`File`. No module breaks the rule.

### Optional inputs have five shapes

- A default parameter, as in `HTTP.get(url, timeout)` and
  `TCPSocket.connect(host, port, timeout)`.
- An options struct in the last position, as in `IO.Reader.Options`,
  `IO.Writer.Options`, `JSON.EncodeOptions`, and `Trace.RootOptions`.
- A second function name, as in `connect_tls` and `connect_tls_with`.
- A builder, as in `TLSConfig.client().with_alpn(...).with_ca(...)`.
- A struct that the caller builds and runs, as in
  `System.Command{...}.run()`.

Each shape was a good answer for its module. `System.Command` has
five inputs and four have defaults, so it became a struct. `HTTP.get`
had one optional input, so it took a default parameter. No rule said
which shape to use, so each module took the nearest example.

`HTTP` shows the cost. `HTTP.request(method, url, headers, body,
timeout)` takes five positional arguments. `HTTP.Request` holds four
of them by name, and the client does not take it.

### Names mix full words and short forms

`File` has `mkdir`, `rmdir`, `ls`, and `rm_rf` next to `delete`,
`rename`, and `exists?`. `System.Command` has the fields `args`,
`cwd`, and `env` next to `program` and `timeout`. `Map` has `put`
where `Set` has `insert`.

## Design

### Two layers

An API with many parts is a struct. The fields have defaults, so a
caller names only the parts that differ. A struct literal with
defaults is what Koja has in place of keyword arguments.

A common case gets a short function. The short function builds the
struct and uses it, so the struct can do all that the short function
does. A caller that outgrows the short function moves to the struct
and loses nothing.

The short function comes in two kinds, one for each kind of struct.

- A struct that is a setting gets a short function that returns it.
  `TLSConfig.client()` and `HTTP.Status.ok()` are examples.
- A struct that acts gets a short function that builds it and runs
  it. `System.Command` has no such function yet.

### The struct that runs is the actor

`System.Command` holds all that a run needs, and no other party takes
part. It has `run`.

`HTTP.Request` is a message. A server reads one from bytes, and a
client writes one. A request cannot go anywhere without a connection,
TLS, and a timeout, and those belong to the client. So `Request` has
no method that sends it. The client is the actor, and it takes the
request as an argument.

For a command, the data and the actor are one struct. For HTTP they
are two.

### HTTP has both a function and a client

Both have a place. A program that keeps its own configured client
uses the client, which is the common pattern in a service. A program
that does not uses the functions on `HTTP`.

```koja
response = try HTTP.get(url)
response = try HTTP.get(url, options)
response = try HTTP.send(request)

response = try client.get(url)
response = try client.send(request)
```

The functions on `HTTP` and the methods of the client have the same
names. Code moves from one to the other with a change of receiver.
[HTTP.md](HTTP.md) puts the client in the `scout` package, as a
handle to processes that keep connections.

### Options go in a struct, or in the value

A static function has no value behind it. It takes its optional
inputs as one options struct in the last position, with a default, as
`JSON.encode(value, options)` does.

A value that a program sets up holds its settings. Its methods take no
options. `client.get(url)` reads the timeout from the client.

**Open.** [HTTP.md](HTTP.md) differs on two points. It gives each
one-shot function a trailing `timeout` parameter, and it gives each
`scout` function a `timeout` for one request. One of the two
documents must change.

**Open.** The options of `HTTP.get` and the settings of a client are
the same list. One struct that both use would stop the two from
drifting apart.

**Open.** A default parameter stays or goes. `TCPSocket.connect(host,
port, timeout)` has one optional input, and an options struct for one
field is heavy.

## Names

**Open.** This section is a proposal.

Most names follow one rule that is not written down. A function takes
the name that its domain already has. The file system functions have
Unix names, the socket functions have BSD names, and most of the rest
have Elixir names. By that rule `mkdir`, `basename`, and `recv_from`
are correct, and a full word is correct where the domain has none.

These names break the rule or break a pattern next to them.

- `File.delete` removes a file. The rest of the family is `rmdir` and
  `rm_rf`, and Elixir has `rm`.
- `Map.put` and `Set.insert` are two verbs for one action.
- `bind_addr` and `connect_addr` shorten a word that the types
  `SocketAddress` and `IPAddress` spell out.
- `System.set_env` differs from `put_env` in Elixir and from `put` on
  `Map`.
- `System.Command` has `args`, `cwd`, and `env` next to `program` and
  `timeout`.

## Migration

**Open.** No change has started, and no deprecation starts now.

A new name does not have to break callers. The new name lands first,
and the old name gets `@deprecated` with a message that names the new
one. A later minor release removes the old name, as 0.19 did for
`IPAddress.v4?()` and `JSON.StringBuilder`.

`@deprecated` goes on a function or a type. It does not go on a field
or a parameter. A new field name in `System.Command` and a new
parameter of `HTTP.get` break callers, so they wait for a minor
release, with [#243](https://github.com/koja-lang/koja/issues/243).

- `System` gets a short function that builds a `System.Command` and
  runs it. The name is open. This one breaks no caller.
- The sender in `HTTP` takes a `Request`. The short functions build a
  `Request` and pass it on.
- `connect_tls_with` and the `with_` functions of `TLSConfig` get a
  review against the two layers.
- The names in the list above get a decision, one by one.

## Rejected

- **`request.send()`.** A request is data, and a server makes the
  same struct. A method that sends it puts the client inside the
  message.
- **A static `run` next to the method `run`.** A call such as
  `System.Command.run("git", ["status"])` would need no new name. Koja
  allows one function for each name in a type, so it does not compile.
- **A short function that returns an action struct.**
  `System.Command.new("git", ["status"]).run()` saves little against
  the struct literal.
- **A client struct in the standard library that holds settings
  only.** The kept client needs connections, so it is a handle to
  processes. [HTTP.md](HTTP.md) puts it in `scout`.

## Prior art

- **Go.** `http.Get(url)` builds a request and calls `Do` on a
  default client. A service makes its own `http.Client`. `exec.Command`
  is a struct that the caller fills and runs.
- **Rust.** `std::process::Command` is a builder with a method that
  runs it.
- **Elixir.** `System.cmd(program, args, opts)` is one function with a
  keyword list. `File` has the Unix names `ls`, `rm`, `rm_rf`, and
  `mkdir_p`.

## Open questions

1. What is the name of the short function for a command?
2. Does a one-shot `HTTP` function take an options struct or a
   trailing `timeout`? Does a client method take a `timeout` for one
   request? [HTTP.md](HTTP.md) and this document differ.
3. Do `HTTP.get` and the client share one options struct?
4. Does an options struct replace each default parameter, or only a
   function with more than one optional input?
5. Is "the name that the domain already has" the rule for names? Which
   of the breaks get a new name?
6. What check makes a new module follow this document before it
   lands?
