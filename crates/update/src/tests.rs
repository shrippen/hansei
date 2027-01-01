use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;

use super::*;

// A one-thread HTTP server for the tests; `answer` gets the head and body of each request
// and returns status line, extra header lines and body.
struct Reply {
    status: &'static str,
    headers: String,
    body: String,
}

fn reply(status: &'static str, body: &str) -> Reply {
    Reply {
        status,
        headers: String::new(),
        body: body.to_owned(),
    }
}

fn serve(answer: impl Fn(&str, &str) -> Reply + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (head, body) = read_request(&mut stream);
            let reply = answer(&head, &body);
            let _ = write!(
                stream,
                "HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n{}",
                reply.status,
                reply.body.len(),
                reply.headers,
                reply.body
            );
        }
    });
    url
}

// The head in lower case and the body.
fn read_request(stream: &mut TcpStream) -> (String, String) {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") && reader.read_line(&mut head).unwrap() > 0 {}
    let head = head.to_lowercase();

    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |n| n.parse().unwrap());
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (head, String::from_utf8(body).unwrap())
}

const FOUND: &str = r#"{"format":1,"projects":{"hansei":{"version":"0.2.0","date":"2027-01-01","url":"https://example/v0.2.0"}}}"#;

// The version read from a server that answers with `body`.
fn version_of(body: &'static str) -> String {
    let url = serve(move |_, _| reply("200 OK", body));
    latest(&url).unwrap().version
}

#[test]
fn compares_versions() {
    for (a, b, want) in [
        ("0.10.0", "0.9.3", true),
        ("0.9.3", "0.10.0", false),
        ("1.0", "1.0.0", false),
        ("v1.0.1", "1.0", true),
        ("1.1.0-rc1", "1.0.9", true),
        ("1.0.0+2", "1.0.0", false),
        ("1.0.0", "dev", false),
        ("", "0.1.0", false),
    ] {
        assert_eq!(newer(a, b), want, "{a} newer than {b}");
    }
}

#[test]
fn request_tells_nothing() {
    let (tx, rx) = mpsc::channel();
    let url = serve(move |head, body| {
        tx.send((head.to_owned(), body.to_owned())).unwrap();
        reply("200 OK", FOUND)
    });
    latest(&format!("{url}/versions.json")).unwrap();

    let (head, body) = rx.recv().unwrap();
    assert!(
        head.starts_with("get /versions.json http/1.1\r\n"),
        "{head}"
    );
    assert!(!head.contains("cookie") && body.is_empty(), "{head}");
}

#[test]
fn reads_the_release() {
    assert_eq!(version_of(FOUND), "0.2.0");
    for (name, body) in [
        (
            "no entry, before the first release",
            r#"{"format":1,"projects":{"andon":{"version":"9","url":"https://x"}}}"#,
        ),
        (
            "unknown format",
            r#"{"format":2,"projects":{"hansei":{"version":"0.2.0","url":"https://x"}}}"#,
        ),
        (
            "no https",
            r#"{"format":1,"projects":{"hansei":{"version":"0.2.0","url":"javascript:x"}}}"#,
        ),
        (
            "control characters in the version",
            r#"{"format":1,"projects":{"hansei":{"version":"0.2.0-\u001b[31mX","url":"https://x"}}}"#,
        ),
        (
            "control characters in the address",
            r#"{"format":1,"projects":{"hansei":{"version":"0.2.0","url":"https://x/\u001b]0;evil\u0007"}}}"#,
        ),
        (
            "reversed text in the address",
            r#"{"format":1,"projects":{"hansei":{"version":"0.2.0","url":"https://x/\u202e"}}}"#,
        ),
        (
            "no version",
            r#"{"format":1,"projects":{"hansei":{"version":"\u001b[31m","url":"https://x"}}}"#,
        ),
        ("null list", r#"{"format":1,"projects":null}"#),
    ] {
        assert_eq!(version_of(body), "", "{name}");
    }
}

#[test]
fn printable_text() {
    assert!(printable("https://x/a b?q='ä\"\\"));
    assert!(!printable("a\u{a0}b"));
    assert!(!printable("\n"));
}

#[test]
fn a_web_page_is_no_list() {
    let page = serve(|_, _| reply("200 OK", "<html>"));
    assert!(matches!(latest(&page), Err(Error::Unreadable(_))));

    let gone = serve(|_, _| reply("404 Not Found", FOUND));
    assert!(matches!(latest(&gone), Err(Error::Status(_))));
}

#[test]
fn the_build_decides_the_address() {
    assert_eq!(URL.is_empty(), cfg!(feature = "noupdate"));
}
