//! The local socket: requests, answers, and the limits on what a client may ask for.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use guiraffe_mcp::{MAX_CLIENTS, Socket, read_request};

fn socket_path(name: &str) -> std::path::PathBuf {
    let dir = tempfile::tempdir().expect("a temporary directory");
    // The directory lives as long as the socket, so the path stays valid.
    let path = dir.path().join(name);
    std::mem::forget(dir);
    path
}

#[test]
fn a_call_comes_in_and_the_answer_goes_back() {
    let path = socket_path("inspect.sock");
    let socket = Socket::start(&path).expect("the socket starts");
    let mut client = UnixStream::connect(&path).expect("the client connects");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("a timeout");
    writeln!(client, "{{\"method\":\"style\"}}").expect("the call");
    client.flush().expect("the call is sent");

    let request = socket.next_request().expect("the call comes in");
    assert!(request.text().contains("style"), "{request:?}");

    request.answer("{\"ok\":true}");
    let mut reader = BufReader::new(client.try_clone().expect("a copy"));
    let mut answer = String::new();
    reader.read_line(&mut answer).expect("the answer");
    assert!(answer.contains("\"ok\":true"), "{answer}");
}

#[test]
fn a_request_that_is_too_large_is_refused() {
    let path = socket_path("big.sock");
    let _socket = Socket::start(&path).expect("the socket starts");
    let mut client = UnixStream::connect(&path).expect("the client connects");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .expect("a timeout");

    // A request larger than a mebibyte is refused by the socket.
    let huge = "x".repeat(2 * 1024 * 1024);
    let _ = writeln!(client, "{huge}");
    let mut reader = BufReader::new(client.try_clone().expect("a copy"));
    let mut answer = String::new();
    let read = reader.read_line(&mut answer);
    assert!(read.is_err() || answer.is_empty(), "{answer}");
}

#[test]
fn the_socket_serves_at_most_eight_clients() {
    let path = socket_path("many.sock");
    let _socket = Socket::start(&path).expect("the socket starts");
    let mut clients = Vec::new();
    for _ in 0..MAX_CLIENTS {
        clients.push(UnixStream::connect(&path).expect("the client connects"));
    }
    // The next client is closed again right away.
    let extra = UnixStream::connect(&path).expect("the client connects");
    extra
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .expect("a timeout");
    let mut reader = BufReader::new(extra.try_clone().expect("a copy"));
    let mut answer = String::new();
    let read = reader.read_line(&mut answer);
    assert!(read.is_ok(), "the connection is refused, not broken");
    assert_eq!(answer.len(), 0, "the refused client reads nothing");
}

#[test]
fn request_reader_bounds_an_unterminated_line() {
    let mut oversized = std::io::repeat(b'x');
    let mut reader = std::io::BufReader::new(&mut oversized);
    let mut line = String::new();
    let error = read_request(&mut reader, &mut line).expect_err("oversized request");
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(line.len(), 1024 * 1024 + 1);
}

#[test]
fn a_dropped_request_sends_nothing_and_keeps_the_client() {
    let path = socket_path("note.sock");
    let socket = Socket::start(&path).expect("the socket starts");
    let mut client = UnixStream::connect(&path).expect("the client connects");
    writeln!(client, "a notification\na request").expect("two lines");
    drop(socket.next_request().expect("the notification"));
    let request = socket.next_request().expect("the request");
    assert_eq!(request.text(), "a request");
    request.answer("done");
    let mut answer = String::new();
    BufReader::new(client)
        .read_line(&mut answer)
        .expect("the answer");
    assert_eq!(answer, "done\n");
}

#[test]
fn only_its_owner_can_open_the_socket_and_dropping_it_removes_it() {
    use std::os::unix::fs::PermissionsExt;
    let path = socket_path("own.sock");
    let socket = Socket::start(&path).expect("the socket starts");
    let mode = std::fs::metadata(&path)
        .expect("the file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(socket);
    assert!(!path.exists());
    assert!(UnixStream::connect(&path).is_err());
}

#[test]
fn a_file_in_the_way_is_kept_and_a_stale_socket_replaced() {
    let path = socket_path("taken");
    std::fs::write(&path, "notes").expect("a file");
    assert!(Socket::start(&path).is_err());
    assert_eq!(std::fs::read_to_string(&path).expect("kept"), "notes");
    std::fs::remove_file(&path).expect("make room");
    drop(std::os::unix::net::UnixListener::bind(&path).expect("a stale socket"));
    assert!(Socket::start(&path).is_ok());
}
