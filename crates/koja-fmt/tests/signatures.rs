mod common;

use common::*;
use koja_ast::util::dedent;
use koja_fmt::format_signature;
use koja_parser::ParseMode;

#[test]
fn error_channel_signature_stays_inline() {
    assert_unchanged(
        "
        def parse(s: String) -> Int ! ParseError
          1
        end
        ",
    );
}

#[test]
fn union_error_signature_stays_inline() {
    assert_unchanged(
        "
        def fetch(url: String) -> Limits ! HTTP.Error | ParseError
          parse(url)
        end
        ",
    );
}

#[test]
fn protocol_method_error_signature_round_trips() {
    assert_unchanged(
        "
        protocol Decode
          def decode(self, raw: Binary) -> Self ! DecodeError
        end
        ",
    );
}

#[test]
fn bare_error_signature_round_trips() {
    assert_unchanged(
        "
        def ping(host: String) ! String
          send(host)
        end

        protocol Store
          def flush(self) ! StoreError
        end
        ",
    );
}

#[test]
fn unit_error_signature_normalizes_to_bare_form() {
    assert_fmt(
        "
        def ping(host: String) -> () ! String
          send(host)
        end
        ",
        "
        def ping(host: String) ! String
          send(host)
        end
        ",
    );
}

#[test]
fn function_type_round_trips() {
    assert_unchanged(
        "
        struct Hooks
          on_event: (Event -> Bool)
          on_pair: (Int, String -> Bool)
          on_start: (-> Int)
          on_parse: (String -> Int ! ParseError | IO.Error)
          on_write: (String -> ! WriteError)
          on_stop: (-> ! WriteError)
          on_tuple: ((Int, Bool) -> Int)
          on_nested: ((Int -> Int) -> (String -> Bool))
          on_maybe: Option<(Int -> Int)>
          on_either: (Int -> Int) | Nil
        end
        ",
    );
}

#[test]
fn old_function_type_prints_as_the_arrow_form() {
    assert_fmt(
        "
        struct Hooks
          on_event: fn (Event) -> Bool
          on_pair: fn(Int, String) -> Bool
          on_start: fn () -> Int
          on_nested: fn (fn (Int) -> Int) -> fn (String) -> Bool
        end
        ",
        "
        struct Hooks
          on_event: (Event -> Bool)
          on_pair: (Int, String -> Bool)
          on_start: (-> Int)
          on_nested: ((Int -> Int) -> (String -> Bool))
        end
        ",
    );
}

#[test]
fn function_type_drops_a_unit_return_before_an_error_type() {
    assert_fmt(
        "
        struct Hooks
          on_write: (String -> () ! WriteError)
          on_stop: (-> () ! WriteError)
          on_unit: (String -> ())
        end
        ",
        "
        struct Hooks
          on_write: (String -> ! WriteError)
          on_stop: (-> ! WriteError)
          on_unit: (String -> ())
        end
        ",
    );
}

#[test]
fn function_type_written_across_lines_joins_to_one_line() {
    assert_fmt(
        "
        struct Hooks
          on_pair: (
            Int,
            String
            -> Bool
            ! ParseError
          )
        end
        ",
        "
        struct Hooks
          on_pair: (Int, String -> Bool ! ParseError)
        end
        ",
    );
}

#[test]
fn protocol_method_signature_wraps_at_width() {
    // Protocol method signatures share the function signature
    // renderer and wrap the same way.
    assert_fmt(
        "
        protocol Transport
          def send_datagram_with_options(self, payload: Binary, destination_address: String, destination_port: Int32, ttl: Int32) -> Int ! SendError
        end
        ",
        "
        protocol Transport
          def send_datagram_with_options(
            self,
            payload: Binary,
            destination_address: String,
            destination_port: Int32,
            ttl: Int32,
          ) -> Int ! SendError
        end
        ",
    );
}

#[test]
fn long_union_alias_packs_with_trailing_pipe() {
    // Unions pack like symbolic operator chains.
    assert_fmt(
        "
        type IncomingNetworkEvent = ConnectionEstablished | ConnectionClosed | DataReceived | HandshakeTimeout | ProtocolViolation
        ",
        "
        type IncomingNetworkEvent = ConnectionEstablished | ConnectionClosed |
          DataReceived | HandshakeTimeout | ProtocolViolation
        ",
    );
}

#[test]
fn generic_params_with_bounds_wrap_like_parens() {
    // The angle-bracket list breaks one entry per line, and an
    // entry keeps its bounds intact.
    assert_fmt(
        "
        def merge_sorted<TElement: Comparable & Hash & Equality, TCollection: Iterable & Equality>(left: TCollection, right: TCollection) -> TCollection
          left
        end
        ",
        "
        def merge_sorted<
          TElement: Comparable & Hash & Equality,
          TCollection: Iterable & Equality
        >(left: TCollection, right: TCollection) -> TCollection

          left
        end
        ",
    );
}

#[test]
fn short_fallible_return_tail_groups_on_continuation() {
    assert_fmt(
        "
        priv def parse_embedded_v4(text: String, allowed: Bool, address: String) -> List<Int> ! IPAddress.ParseError
          []
        end
        ",
        "
        priv def parse_embedded_v4(text: String, allowed: Bool, address: String)
          -> List<Int> ! IPAddress.ParseError

          []
        end
        ",
    );
}

#[test]
fn protocol_fallible_return_tail_groups_on_continuation() {
    assert_fmt(
        "
        protocol Decoder
          def decode_packet_with_address(self, packet: Binary, address: String) -> Int ! ParseError
        end
        ",
        "
        protocol Decoder
          def decode_packet_with_address(self, packet: Binary, address: String)
            -> Int ! ParseError
        end
        ",
    );
}

#[test]
fn union_and_bare_error_tails_group_on_continuation() {
    assert_fmt(
        "
        def fetch_resource_with_limits(url: String, retries: Int) -> Limits ! HTTP.Error | ParseError
          fetch(url)
        end

        def flush_remote_replica_with_timeout(replica: Replica, timeout: Duration) ! StoreError
          flush(replica)
        end
        ",
        "
        def fetch_resource_with_limits(url: String, retries: Int)
          -> Limits ! HTTP.Error | ParseError

          fetch(url)
        end

        def flush_remote_replica_with_timeout(replica: Replica, timeout: Duration)
          ! StoreError

          flush(replica)
        end
        ",
    );
}

#[test]
fn long_fallible_return_tail_splits_as_last_resort() {
    // A tail that cannot fit on its continuation line separates the
    // success and error clauses.
    assert_fmt(
        "
        def parse_configuration_file(path: String) -> ConfigurationDocumentWithExtendedMetadata ! ConfigurationParseOrValidationError
          1
        end
        ",
        "
        def parse_configuration_file(path: String)
          -> ConfigurationDocumentWithExtendedMetadata
          ! ConfigurationParseOrValidationError

          1
        end
        ",
    );
}

// format_signature renders a header alone, the way an editor hover
// shows it.

fn first_function(source: &str) -> koja_ast::ast::Function {
    let result = koja_parser::parse(&koja_ast::util::dedent(source), ParseMode::File);
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    match result.ast.items.into_iter().next() {
        Some(koja_ast::ast::Item::Function(f)) => f,
        other => panic!("expected a function, got {other:?}"),
    }
}

#[test]
fn format_signature_keeps_a_short_header_on_one_line() {
    let f = first_function(
        "
        def add(a: Int, b: Int) -> Int
          a + b
        end
        ",
    );
    assert_eq!(
        format_signature(&f, "add", 80),
        "def add(a: Int, b: Int) -> Int"
    );
}

#[test]
fn format_signature_breaks_a_long_header_one_parameter_per_line() {
    let f = first_function(
        "
        priv def prepare_and_run(self, key: String, sql: String, oids: List<Int>, texts: List<Option<String>>, stale_close: Binary) -> (Connection, Result<QueryResult, Error>)
        end
        ",
    );
    assert_eq!(
        format_signature(&f, "Connection.prepare_and_run", 80),
        dedent(
            "
            priv def Connection.prepare_and_run(
              self,
              key: String,
              sql: String,
              oids: List<Int>,
              texts: List<Option<String>>,
              stale_close: Binary,
            ) -> (Connection, Result<QueryResult, Error>)"
        )
        .trim_start()
    );
}

#[test]
fn format_signature_keeps_bounds_and_the_error_tail() {
    let f = first_function(
        "
        def load<T: Decode>(path: String) -> T ! IOError
        end
        ",
    );
    assert_eq!(
        format_signature(&f, "load", 80),
        "def load<T: Decode>(path: String) -> T ! IOError"
    );
}
