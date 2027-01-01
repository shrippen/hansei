use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;

use super::*;

const TOKEN: &str = "lese-token";

// The answer as andon/internal/web/routes_api.go writes it.
const ANSWER: &str = r#"{"complete":true,"findings":[
 {"id":"docs.missing:regis/kometa","rule":"docs.missing","host":"regis","stack":"kometa","compose":"https://git.example/kometa/compose.yaml","services":[{"name":"kometa","image":"kometateam/kometa:latest","ports":["80:80"]}]},
 {"id":"docs.drift:IT/A.md","rule":"docs.drift","note":"A","path":"IT/A.md","changes":[{"field":"Image","old":"a:1","new":"a:2","from":"compose"}]}]}"#;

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

fn redirect(to: &str) -> Reply {
    Reply {
        headers: format!("Location: {to}\r\n"),
        ..reply("302 Found", "")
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

#[test]
fn fetches() {
    let url = serve(|head, _| {
        let authorized = head.contains(&format!("authorization: bearer {TOKEN}\r\n"));
        if !head.starts_with("get /api/docs http/1.1\r\n") || !authorized {
            return reply("401 Unauthorized", "unauthorized");
        }
        reply("200 OK", ANSWER)
    });

    let docs = fetch(&format!("{url}/"), TOKEN).unwrap();
    assert!(docs.complete && docs.findings.len() == 2, "{docs:?}");
    assert_eq!(docs.findings[0].services[0].ports[0], "80:80");
    assert_eq!(docs.findings[1].changes[0].new, "a:2");
    assert!(matches!(fetch(&url, "falsch"), Err(Error::Key)));
}

#[test]
fn null_lists_are_empty() {
    let url = serve(|_, _| reply("200 OK", r#"{"findings":[{"services":null,"path":null}]}"#));
    let docs = fetch(&url, TOKEN).unwrap();
    assert!(!docs.complete && docs.findings[0].services.is_empty());

    let url = serve(|_, _| reply("200 OK", r#"{"findings":null}"#));
    assert!(fetch(&url, TOKEN).unwrap().findings.is_empty());
}

// Whatever goes wrong, the error does not hold the token.
#[test]
fn fetch_errors_hide_the_token() {
    let down = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let broken = serve(|_, _| reply("200 OK", "<html>"));
    let echo = serve(|_, _| reply("200 OK", &format!(r#"{{"complete":"{TOKEN}"}}"#)));
    let busy = serve(|_, _| reply("502 Bad Gateway", ""));

    for url in [&down, &broken, &echo, &busy, "http://bad host"] {
        let err = fetch(url, TOKEN).unwrap_err();
        let text = format!("{err} {err:?}");
        assert!(!text.contains(TOKEN), "{url}: {text}");
    }
    let err = fetch(&busy, TOKEN).unwrap_err();
    assert_eq!(err.to_string(), "andon: 502 Bad Gateway");
}

#[test]
fn sends_the_state() {
    let (tx, rx) = mpsc::channel();
    let url = serve(move |head, body| {
        tx.send((head.to_owned(), body.to_owned())).unwrap();
        reply("204 No Content", "")
    });
    let state = State {
        review: 2,
        claimed: vec!["docs.missing:regis/kometa".to_owned()],
        ..State::default()
    };
    send(&format!("{url}/hooks/7/x"), &state).unwrap();

    let (head, body) = rx.recv().unwrap();
    assert!(head.starts_with("post /hooks/7/x "), "{head}");
    assert!(
        head.contains("content-type: application/json\r\n"),
        "{head}"
    );
    assert_eq!(
        body,
        r#"{"state":{"review":2,"feedback":0,"done":0,"conformity":0.0,"claimed":["docs.missing:regis/kometa"]}}"#
    );
}

#[test]
fn send_errors_hide_the_address() {
    let gone = serve(|_, _| reply("404 Not Found", ""));
    assert!(matches!(send(&gone, &State::default()), Err(Error::Hook)));

    let busy = serve(|_, _| reply("500 Internal Server Error", ""));
    let bad = "http://bad host/hooks/7/geheim".to_owned();
    let scheme = "ftp://andon/hooks/7/geheim".to_owned();
    let relative = "/hooks/7/geheim".to_owned();
    let down = "http://127.0.0.1:1/hooks/7/geheim".to_owned();
    for hook in [
        format!("{busy}/hooks/7/geheim"),
        bad,
        scheme,
        relative,
        down,
    ] {
        let err = send(&hook, &State::default()).unwrap_err();
        let text = format!("{err} {err:?}");
        assert!(!text.contains("geheim"), "{hook}: {text}");
    }
}

// A login page in front of Andon answers with a redirect: the state did not arrive.
#[test]
fn send_redirect_is_an_error() {
    let url = serve(|head, _| {
        if head.contains(" /login ") {
            return reply("200 OK", "");
        }
        redirect("/login")
    });
    let sent = send(&format!("{url}/hooks/7/x"), &State::default());
    assert!(
        matches!(sent, Err(Error::Status(StatusCode::FOUND))),
        "{sent:?}"
    );
}

// A redirect, e.g. to a login on another port, must not carry the token along.
#[test]
fn fetch_follows_no_redirect() {
    let (tx, rx) = mpsc::channel();
    let login = serve(move |head, _| {
        tx.send(head.to_owned()).unwrap();
        reply("200 OK", "{}")
    });
    let url = serve(move |_, _| redirect(&login));

    assert!(fetch(&url, "geheim").is_err());
    assert!(rx.try_recv().is_err(), "the other server was asked");
}
