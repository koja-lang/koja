mod common;

use common::*;

// A handler of one statement.

#[test]
fn short_rescue_stays_inline() {
    assert_unchanged(
        "
        def caller(s: String) -> Int
          parse(s) rescue _ -> 0 end
        end
        ",
    );
}

#[test]
fn long_rescue_breaks_onto_continuation_line() {
    assert_fmt(
        "
        def connect(config: Config) -> Connection ! Error
          socket = TCPSocket.connect(config.host, config.port) rescue e -> fail Error.ConnectFailed(e.message()) end
          handshake(socket)
        end
        ",
        "
        def connect(config: Config) -> Connection ! Error
          socket = TCPSocket.connect(config.host, config.port)
            rescue e -> fail Error.ConnectFailed(e.message()) end
          handshake(socket)
        end
        ",
    );
}

#[test]
fn rescue_too_long_for_continuation_line_becomes_block_under_it() {
    assert_fmt(
        "
        def connect(config: Config) -> Connection ! Error
          socket = TCPSocket.connect(config.host, config.port) rescue error -> fail Error.ConnectFailed(config.host, config.port, error.message()) end
          handshake(socket)
        end
        ",
        "
        def connect(config: Config) -> Connection ! Error
          socket = TCPSocket.connect(config.host, config.port)
            rescue error ->
              fail Error.ConnectFailed(config.host, config.port, error.message())
            end
          handshake(socket)
        end
        ",
    );
}

#[test]
fn block_with_one_statement_collapses_to_one_line() {
    assert_fmt(
        "
        def load(path: String) -> Config
          text = File.read(path) rescue _ ->
            return Config.default()
          end
          parse(text)
        end
        ",
        "
        def load(path: String) -> Config
          text = File.read(path) rescue _ -> return Config.default() end
          parse(text)
        end
        ",
    );
}

#[test]
fn return_fail_and_break_stay_inline() {
    assert_unchanged(
        "
        def first(items: List<String>) -> Int ! ParseError
          for item in items
            n = Int.parse(item) rescue _ -> break end
            m = Int.parse(item) rescue e -> fail e end
            k = Int.parse(item) rescue _ -> return 0 end
          end

          0
        end
        ",
    );
}

#[test]
fn empty_handler_stays_inline() {
    assert_unchanged_script("File.delete(path) rescue _ -> end");
}

// A handler that is a block.

#[test]
fn block_handler_keeps_head_on_subject_line() {
    assert_unchanged(
        "
        def load(path: String) -> Config
          text = File.read(path) rescue e ->
            Logger.warn(e.message())
            return Config.default()
          end
          parse(text)
        end
        ",
    );
}

#[test]
fn block_handler_goes_under_continuation_line_when_head_does_not_fit() {
    assert_fmt(
        "
        def connect(config: Config) -> Connection ! Error
          socket = TCPSocket.connect(config.host, config.port, config.timeout) rescue error ->
            Logger.warn(error.message())
            fail Error.ConnectFailed(error.message())
          end
          handshake(socket)
        end
        ",
        "
        def connect(config: Config) -> Connection ! Error
          socket = TCPSocket.connect(config.host, config.port, config.timeout)
            rescue error ->
              Logger.warn(error.message())
              fail Error.ConnectFailed(error.message())
            end
          handshake(socket)
        end
        ",
    );
}

#[test]
fn assignment_handler_stays_a_block() {
    assert_fmt_script(
        "
        count = 0
        value = parse(s) rescue _ -> count = 1 end
        ",
        "
        count = 0
        value = parse(s) rescue _ ->
          count = 1
        end
        ",
    );
}

#[test]
fn block_expression_handler_is_a_block() {
    assert_fmt_script(
        "
        value = parse(s) rescue e -> if e.fatal?
          1
        else
          2
        end end
        ",
        "
        value = parse(s) rescue e ->
          if e.fatal?
            1
          else
            2
          end
        end
        ",
    );
}

#[test]
fn handler_with_block_closure_argument_is_a_block() {
    assert_fmt_script(
        "
        value = parse(s) rescue e -> report(fn x ->
          log(e)
          log(x)
        end) end
        ",
        "
        value = parse(s) rescue e ->
          report(fn x ->
            log(e)
            log(x)
          end)
        end
        ",
    );
}

// Comments.

#[test]
fn comment_on_the_arrow_line_keeps_the_block() {
    assert_unchanged_script(
        "
        value = parse(s) rescue _ -> # not a number
          0
        end
        ",
    );
}

#[test]
fn comment_above_the_handler_statement_keeps_the_block() {
    assert_unchanged_script(
        "
        value = parse(s) rescue _ ->
          # not a number
          0
        end
        ",
    );
}

#[test]
fn comment_below_the_handler_statements_stays_before_end() {
    assert_unchanged_script(
        "
        value = parse(s) rescue e ->
          log(e)
          0
          # the caller checks for zero
        end
        ",
    );
}

#[test]
fn comment_in_empty_handler_keeps_the_block() {
    assert_unchanged_script(
        "
        File.delete(path) rescue _ ->
          # the file is already gone
        end
        ",
    );
}

#[test]
fn comment_after_end_stays_on_its_line() {
    assert_unchanged_script(
        "
        port = parse(s) rescue _ -> 8080 end # default
        value = parse(s) rescue e ->
          log(e)
          0
        end # zero
        ",
    );
}

#[test]
fn comment_before_rescue_moves_above_the_statement() {
    assert_fmt_script(
        "
        port = parse(s) # first
          rescue _ -> 8080 end
        ",
        "
        # first
        port = parse(s) rescue _ -> 8080 end
        ",
    );
}

// A handler inside another construct.

#[test]
fn handler_in_call_argument() {
    assert_unchanged_script(
        "
        connect(host, parse(s) rescue _ -> 8080 end)
        total = (parse(a) rescue _ -> 0 end) + 1
        ",
    );
}

#[test]
fn handler_in_short_closure() {
    assert_fmt(
        "
        def total(items: List<String>) -> Int
          items.map(fn s -> Int.parse(s) rescue _ -> 0 end end).sum()
        end
        ",
        "
        def total(items: List<String>) -> Int
          items.map(s -> Int.parse(s) rescue _ -> 0 end).sum()
        end
        ",
    );
}

#[test]
fn block_handler_forces_the_block_form_of_a_closure() {
    assert_fmt_script(
        "
        read = fn s -> Int.parse(s) rescue e ->
          log(e)
          0
        end end
        ",
        "
        read =
          fn s ->
            Int.parse(s) rescue e ->
              log(e)
              0
            end
          end
        ",
    );
}

#[test]
fn handler_in_match_arm_stays_inline() {
    assert_unchanged(
        "
        def pick(s: String, mode: Mode) -> Int ! ParseError
          match mode
            Mode.Strict -> Int.parse(s) rescue e -> fail e end
            Mode.Loose -> Int.parse(s) rescue _ -> 0 end
          end
        end
        ",
    );
}

#[test]
fn block_handler_in_match_arm_forces_the_block_arm_layout() {
    assert_fmt(
        "
        def pick(s: String, mode: Mode) -> Int
          match mode
            Mode.Strict -> Int.parse(s) rescue e ->
              Logger.warn(e.message())
              0
            end
            Mode.Loose -> Int.parse(s) rescue _ -> 0 end
          end
        end
        ",
        "
        def pick(s: String, mode: Mode) -> Int
          match mode
            Mode.Strict ->
              Int.parse(s) rescue e ->
                Logger.warn(e.message())
                0
              end

            Mode.Loose ->
              Int.parse(s) rescue _ -> 0 end
          end
        end
        ",
    );
}

#[test]
fn comment_in_handler_forces_the_block_arm_layout() {
    assert_fmt(
        "
        def pick(s: String, mode: Mode) -> Int
          match mode
            Mode.Strict -> Int.parse(s) rescue _ -> # not a number
              0
            end
            Mode.Loose -> 0
          end
        end
        ",
        "
        def pick(s: String, mode: Mode) -> Int
          match mode
            Mode.Strict ->
              Int.parse(s) rescue _ -> # not a number
                0
              end

            Mode.Loose ->
              0
          end
        end
        ",
    );
}

// More than one handler.

#[test]
fn chained_and_nested_handlers_stay_inline() {
    assert_unchanged_script(
        "
        n = parse(a) rescue _ -> 0 end rescue _ -> 1 end
        m = parse(a) rescue _ -> parse(b) rescue _ -> 1 end end
        ",
    );
}

#[test]
fn expression_goes_on_after_end() {
    assert_unchanged_script(
        "
        name = (lookup(id) rescue _ -> default_user() end).name
        ",
    );
}
