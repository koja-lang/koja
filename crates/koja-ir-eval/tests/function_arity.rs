use koja_ir_eval::Value;

mod common;

fn evaluate(source: &str) -> Value {
    common::evaluate_script(source).expect("evaluation should succeed")
}

#[test]
fn calls_distinct_function_and_method_overloads() {
    let value = evaluate(
        "
        def choose(value: Int) -> Int
          value
        end

        def choose(left: Int, right: Int) -> Int
          left + right
        end

        struct Counter
          value: Int

          def add(self, value: Int) -> Int
            self.value + value
          end

          def add(self, left: Int, right: Int) -> Int
            self.value + left + right
          end
        end

        counter = Counter{value: 10}
        choose(1) + choose(2, 3) + counter.add(4) + counter.add(5, 6)
        ",
    );
    assert_eq!(value, Value::Int(41));
}

#[test]
fn calls_default_adapter_through_named_reference() {
    let value = evaluate(
        "
        def add(left: Int, right: Int = 4) -> Int
          left + right
        end

        increment = &add/1
        increment.apply(3)
        ",
    );
    assert_eq!(value, Value::Int(7));
}

/// A fallible function's default adapter used to forward the
/// canonical call's `Result` into its own Ok-autowrap and fail to
/// typecheck. The adapter now unwraps with `try` before rewrapping.
#[test]
fn fallible_default_adapter_forwards_through_try() {
    let value = evaluate(
        "
        def half(x: Int, y: Int = 2) -> Int ! String
          if y == 0
            fail \"zero\"
          end

          x / y
        end

        match half(10)
          Result.Ok(n) -> n
          Result.Err(_) -> -1
        end
        ",
    );
    assert_eq!(value, Value::Int(5));
}

/// A defaulted generic parameter infers its type from the default
/// when omitted and from the argument when given, so one function
/// serves `parse(text)`, `parse(text, Plain.Hex)`, and a caller's own
/// `Reader`.
#[test]
fn defaulted_generic_parameter_infers_from_default_or_argument() {
    let value = evaluate(
        "
        protocol Reader
          def read(self, text: String) -> Int
        end

        enum Plain
          Decimal
          Hex
        end

        impl Reader for Plain
          def read(self, text: String) -> Int
            match self
              Plain.Decimal -> 10
              Plain.Hex -> 16
            end
          end
        end

        struct Wide
          width: Int
        end

        impl Reader for Wide
          def read(self, text: String) -> Int
            self.width
          end
        end

        def parse<F: Reader>(text: String, format: F = Plain.Decimal) -> Int
          format.read(text)
        end

        parse(\"x\") * 10_000 + parse(\"x\", Plain.Hex) * 100 + parse(\"x\", Wide{width: 99})
        ",
    );
    assert_eq!(value, Value::Int(101_699));
}

#[test]
fn generic_overloads_monomorphize_independently() {
    let value = evaluate(
        "
        def identity<T>(value: T) -> T
          value
        end

        def identity<T>(first: T, second: T) -> T
          second
        end

        identity(4) + identity(5, 6)
        ",
    );
    assert_eq!(value, Value::Int(10));
}
