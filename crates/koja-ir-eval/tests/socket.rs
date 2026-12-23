//! Loopback smoke tests for the eval-side socket surface, the
//! `koja_socket_*` externs in `externs/net.rs` and the raw socket
//! intrinsics behind `Socket.resolve` and `Socket.recv_from`.
//! Fixtures use the qualified `Net` stdlib package via
//! [`common::evaluate_qualified_program`].
//!
//! Everything runs single-threaded. A loopback `connect` to a
//! listening backlog completes without a concurrent `accept`, and a
//! datagram queued by `send_to` is immediately readable, so the
//! sequential fixtures never wait on a peer that cannot run.

mod common;

use common::{evaluate_qualified_program, fresh_port};
use koja_ast::util::dedent;
use koja_ir_eval::Value;

#[test]
fn tcp_loopback_round_trip() {
    let port = fresh_port();
    let source = dedent(&format!(
        r#"
        alias Net.TCPListener
        alias Net.TCPSocket

        def main -> String
          listener =
            match TCPListener.bind({port})
              Result.Ok(l) -> l
              Result.Err(e) -> return "bind failed: " <> e.message()
            end

          client =
            match TCPSocket.connect("127.0.0.1", {port})
              Result.Ok(c) -> c
              Result.Err(e) -> return "connect failed: " <> e.message()
            end

          server =
            match listener.accept()
              Result.Ok(s) -> s
              Result.Err(e) -> return "accept failed: " <> e.message()
            end

          match client.write("ping")
            Result.Ok(_) -> ()
            Result.Err(_) -> return "client write failed"
          end

          inbound =
            match server.read_string(4)
              Result.Ok(text) -> text
              Result.Err(_) -> return "server read failed"
            end

          match server.write(inbound <> "/pong")
            Result.Ok(_) -> ()
            Result.Err(_) -> return "server write failed"
          end

          match client.read_string(16)
            Result.Ok(text) -> text
            Result.Err(_) -> "client read failed"
          end
        end
        "#
    ));
    assert_eq!(
        evaluate_qualified_program(&source).expect("fixture should run"),
        Value::string(b"ping/pong".as_slice()),
    );
}

/// A zero bound must poll: readiness is checked before the deadline, so
/// an empty backlog reports `TimedOut` without waiting and without
/// treating the expired deadline as an error of another kind.
#[test]
fn tcp_accept_with_zero_bound_reports_nothing_pending() {
    let port = fresh_port();
    let source = dedent(&format!(
        r#"
        alias Net.Socket.Error as SocketError
        alias Net.TCPListener

        def main -> Bool
          listener =
            match TCPListener.bind({port})
              Result.Ok(l) -> l
              Result.Err(_) -> return false
            end

          match listener.accept(Option.Some(Duration.ZERO))
            Result.Ok(_) -> false
            Result.Err(SocketError.TimedOut) -> true
            Result.Err(_) -> false
          end
        end
        "#
    ));
    assert_eq!(
        evaluate_qualified_program(&source).expect("fixture should run"),
        Value::Bool(true),
    );
}

/// Function mode has no driver, so a bounded wait blocks the thread on a
/// timed `poll(2)` and must still end in `TimedOut`.
#[test]
fn tcp_accept_times_out_without_a_client() {
    let port = fresh_port();
    let source = dedent(&format!(
        r#"
        alias Net.Socket.Error as SocketError
        alias Net.TCPListener

        def main -> String
          limit = Duration{{unit: Duration.Unit.Milliseconds, value: 20}}
          listener =
            match TCPListener.bind({port})
              Result.Ok(l) -> l
              Result.Err(e) -> return "bind failed: " <> e.message()
            end

          match listener.accept(Option.Some(limit))
            Result.Ok(_) -> "accepted"
            Result.Err(SocketError.TimedOut) -> "timed out"
            Result.Err(e) -> "accept failed: " <> e.message()
          end
        end
        "#
    ));
    assert_eq!(
        evaluate_qualified_program(&source).expect("fixture should run"),
        Value::string(b"timed out".as_slice()),
    );
}

#[test]
fn tcp_read_times_out_on_a_silent_peer() {
    let port = fresh_port();
    let source = dedent(&format!(
        r#"
        alias IO.Error as IOError
        alias IO.Reader.Options as ReaderOptions
        alias Net.TCPListener
        alias Net.TCPSocket
        alias Net.TLSError

        def main -> String
          listener =
            match TCPListener.bind({port})
              Result.Ok(l) -> l
              Result.Err(e) -> return "bind failed: " <> e.message()
            end

          client =
            match TCPSocket.connect("127.0.0.1", {port})
              Result.Ok(c) -> c
              Result.Err(e) -> return "connect failed: " <> e.message()
            end

          limit = Duration{{unit: Duration.Unit.Milliseconds, value: 20}}
          match client.read(16, ReaderOptions{{timeout: Option.Some(limit)}})
            Result.Ok(_) -> "read data"
            Result.Err(io_error: IOError) ->
              match io_error
                IOError.TimedOut -> "timed out"
                _ -> "read failed: " <> io_error.message()
              end
            Result.Err(tls_error: TLSError) -> "read failed: " <> tls_error.message()
          end
        end
        "#
    ));
    assert_eq!(
        evaluate_qualified_program(&source).expect("fixture should run"),
        Value::string(b"timed out".as_slice()),
    );
}

#[test]
fn udp_loopback_send_and_recv_from() {
    let port = fresh_port();
    let source = dedent(&format!(
        r#"
        alias Net.IPAddress
        alias Net.Socket.Address as SocketAddress
        alias Net.UDPSocket

        def main -> Bool
          receiver =
            match UDPSocket.bind({port})
              Result.Ok(r) -> r
              Result.Err(_) -> return false
            end

          sender =
            match UDPSocket.bind(0)
              Result.Ok(s) -> s
              Result.Err(_) -> return false
            end

          target = SocketAddress{{ip: IPAddress.LOOPBACK, port: {port}}}
          payload = <<97, 0, 98>>.to_string().unwrap()
          match sender.send_to(payload, target)
            Result.Ok(_) -> ()
            Result.Err(_) -> return false
          end

          match receiver.recv_from(64)
            Result.Ok(received) ->
              (data, address) = received
              data == <<97, 0, 98>>
                and address.ip.version == IPAddress.Version.V4
                and address.ip.to_string() == "127.0.0.1"
                and address.port > 0

            Result.Err(_) -> false
          end
        end
        "#
    ));
    assert_eq!(
        evaluate_qualified_program(&source).expect("fixture should run"),
        Value::Bool(true),
    );
}

#[test]
fn resolve_loopback_hostname() {
    let source = dedent(
        r#"
        alias Net.IPAddress
        alias Net.Socket

        def main -> Bool
          match Socket.resolve("localhost")
            Result.Ok(addrs) ->
              addrs.any?(
                address ->
                  address.version == IPAddress.Version.V4
                    and address.to_string() == "127.0.0.1",
              )

            Result.Err(_) -> false
          end
        end
        "#,
    );
    assert_eq!(
        evaluate_qualified_program(&source).expect("fixture should run"),
        Value::Bool(true),
    );
}
