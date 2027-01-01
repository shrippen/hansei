//! Servers for the tests: a small HTTP one and a fake Andon on top of it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

use hansei_andon::{DRIFT, Docs, Finding, MISSING, Service as Compose};
use hansei_config::ANDON_KEY;
use hansei_secrets::Keys;
use serde_json::Value;

use super::*;

pub const ANDON_TOKEN: &str = "lese-token";
/// In a blocked folder.
pub const SECRET_NOTE: &str = "Tagebuch/2026-09-20.md";
pub const HOOK_PATH: &str = "/hooks/7/geheime-signatur";
const OK: &str = "200 OK";

/// What a client sent.
pub struct Sent {
    pub is_post: bool,
    pub path: String,
    /// In lower case.
    pub head: String,
    pub body: String,
}

/// An HTTP server; `answer` gets each request and returns status line and body.
pub fn serve(answer: impl Fn(&Sent) -> (&'static str, String) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let answer = Arc::new(answer);

    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let answer = Arc::clone(&answer);
            thread::spawn(move || {
                let Some(sent) = read_request(&mut stream) else {
                    return;
                };
                let (status, body) = answer(&sent);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    url
}

fn read_request(stream: &mut TcpStream) -> Option<Sent> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if reader.read_line(&mut head).ok()? == 0 {
            return None;
        }
    }
    let mut words = head.split_whitespace();
    let is_post = words.next()? == "POST";
    let path = words.next()?.to_owned();
    let head = head.to_lowercase();

    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Sent {
        is_post,
        path,
        head,
        body: String::from_utf8(body).ok()?,
    })
}

#[derive(Default)]
pub struct State {
    docs: Docs,
    is_down: bool,
    pub calls: usize,
    /// Bodies of the webhook.
    pub states: Vec<Value>,
    pub no_hook: bool,
}

/// Answers `/api/docs` with docs and takes the state; fails when down.
#[derive(Clone)]
pub struct Andon {
    pub url: String,
    pub state: Arc<Mutex<State>>,
}

impl Andon {
    pub fn new(docs: Docs) -> Self {
        let state = Arc::new(Mutex::new(State {
            docs,
            ..State::default()
        }));
        let shared = Arc::clone(&state);
        let url = serve(move |sent| respond(&mut locked(&shared), sent));
        Self { url, state }
    }

    pub fn set(&self, is_down: bool, docs: Docs) {
        let mut state = locked(&self.state);
        (state.is_down, state.docs) = (is_down, docs);
    }

    pub fn calls(&self) -> usize {
        locked(&self.state).calls
    }

    pub fn count(&self) -> usize {
        locked(&self.state).states.len()
    }

    pub fn hook(&self) -> String {
        format!("{}{HOOK_PATH}", self.url)
    }

    /// Waits for a state that `is_wanted` takes.
    pub fn until(&self, what: &str, is_wanted: impl Fn(&Value) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let last = locked(&self.state).states.last().cloned();
            if last.as_ref().is_some_and(&is_wanted) {
                return;
            }
            assert!(Instant::now() < deadline, "no state {what}, last {last:?}");
            thread::sleep(POLL);
        }
    }
}

fn respond(state: &mut State, sent: &Sent) -> (&'static str, String) {
    if sent.is_post {
        return hook(state, sent);
    }
    state.calls += 1;
    let bearer = format!("authorization: bearer {ANDON_TOKEN}\r\n");
    if state.is_down {
        return ("502 Bad Gateway", String::new());
    }
    if !sent.head.contains(&bearer) {
        return ("401 Unauthorized", String::new());
    }
    (OK, encode(&state.docs))
}

fn hook(state: &mut State, sent: &Sent) -> (&'static str, String) {
    if state.is_down {
        return ("502 Bad Gateway", String::new());
    }
    if state.no_hook || sent.path != HOOK_PATH {
        return ("404 Not Found", String::new());
    }
    let mut body: Value = serde_json::from_str(&sent.body).unwrap_or_default();
    state.states.push(body["state"].take());
    ("204 No Content", String::new())
}

fn encode(docs: &Docs) -> String {
    let findings: Vec<Value> = docs.findings.iter().map(finding_json).collect();
    json!({"complete": docs.complete, "findings": findings}).to_string()
}

fn finding_json(f: &Finding) -> Value {
    let service = |s: &Compose| json!({"name": s.name, "image": s.image, "ports": s.ports});
    let changes = f
        .changes
        .iter()
        .map(|c| json!({"field": c.field, "old": c.old, "new": c.new, "from": c.from}));
    json!({
        "id": f.id, "rule": f.rule, "host": f.host, "stack": f.stack, "note": f.note,
        "path": f.path, "link": f.link, "compose": f.compose,
        "services": f.services.iter().map(service).collect::<Vec<_>>(),
        "changes": changes.collect::<Vec<_>>(),
    })
}

pub fn complete(findings: Vec<Finding>) -> Docs {
    Docs {
        complete: true,
        findings,
    }
}

pub fn missing(stack: &str) -> Finding {
    Finding {
        id: format!("docs.missing:regis/{stack}"),
        rule: MISSING.into(),
        host: "regis".into(),
        stack: stack.into(),
        compose: format!("https://git.example/{stack}"),
        services: vec![Compose {
            name: stack.into(),
            image: format!("{stack}:1"),
            ports: owned(&["80:80"]),
        }],
        ..Finding::default()
    }
}

pub fn drift(path: &str) -> Finding {
    Finding {
        id: format!("docs.drift:{path}"),
        rule: DRIFT.into(),
        path: path.into(),
        changes: vec![hansei_andon::Change {
            field: "Image".into(),
            old: "alt:1".into(),
            new: "neu:2".into(),
            from: "compose".into(),
        }],
        ..Finding::default()
    }
}

/// A service beside a fake Andon; `prompts` collects what the AI was sent.
pub struct Beside {
    pub s: Fixture,
    pub andon: Andon,
    pub prompts: Arc<Mutex<Vec<String>>>,
}

/// Opens a service beside a fake Andon. The AI is outside this machine and asks a question.
pub fn open_andon(docs: Docs, change: impl FnOnce(&mut Config, &Andon, &dyn Keys)) -> Beside {
    let andon = Andon::new(docs);
    let mut vault = hansei_testvault::new();
    use_script(&mut vault.config);
    vault.config.andon.url.clone_from(&andon.url);
    let keys = Memory::default();
    keys.set(ANDON_KEY, ANDON_TOKEN).unwrap();
    change(&mut vault.config, &andon, &keys);

    let prompts = Arc::new(Mutex::new(Vec::new()));
    let sent = Arc::clone(&prompts);
    let brain = Brain::new(move |_, prompt, call| {
        locked(&sent).push(prompt.prompt.to_owned());
        call("ask_user", json!({"question": "Welche Notiz?"}));
        Ok("ok".into())
    });
    brain.leave_machine();
    let s = start(vault, brain, |o| o.keys = Box::new(keys));
    Beside { s, andon, prompts }
}

/// Changes nothing.
pub fn unchanged(_: &mut Config, _: &Andon, _: &dyn Keys) {}
