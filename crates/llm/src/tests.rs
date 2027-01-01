//! The providers against a small server that answers what a test wrote down.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use hansei_config as config;
use serde_json::{Map, Value, json};

use crate::{
    Cancel, Claude, Error, Event, NoTools, OpenAi, Provider, Request, ToolSpec, Tools, Usage,
    capped, is_local_url, short_input,
};

const SSE: &str = "text/event-stream";
const JSON: &str = "application/json";

/// Answers one request after the other and hands on what was asked: head and body.
fn serve(answers: Vec<(&'static str, String)>) -> (String, Receiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sender, asked) = channel();
    thread::spawn(move || {
        for (kind, answer) in answers {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                reader.read_line(&mut head).unwrap();
            }
            let length = head
                .lines()
                .find_map(|l| {
                    l.to_lowercase()
                        .strip_prefix("content-length: ")?
                        .parse()
                        .ok()
                })
                .unwrap_or(0);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            sender.send((head, body)).unwrap();
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                answer.len()
            );
            let mut stream = reader.into_inner();
            stream.write_all((head + &answer).as_bytes()).unwrap();
        }
    });
    (url, asked)
}

fn configured(url: &str) -> config::Provider {
    config::Provider {
        name: "p".to_owned(),
        model: "m".to_owned(),
        base_url: url.to_owned(),
        ..config::Provider::default()
    }
}

/// One tool that remembers its inputs.
#[derive(Default)]
struct Echo(Vec<Value>);

impl Tools for Echo {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "echo",
            description: "says it again",
            properties: json!({"text": {"type": "string"}}),
            required: vec!["text"],
        }]
    }

    fn call(&mut self, _name: &str, input: &Map<String, Value>) -> Result<String, String> {
        self.0.push(Value::Object(input.clone()));
        Ok("echoed".to_owned())
    }
}

fn run(
    provider: &dyn Provider,
    tools: &mut dyn Tools,
) -> (Result<String, Error>, Usage, Vec<Event>) {
    let events = RefCell::new(Vec::new());
    let mut usage = Usage::default();
    let request = Request {
        system: "sys",
        prompt: "ask",
        tools,
        max_turns: 3,
        on_event: &|e| events.borrow_mut().push(e),
    };
    let result = provider.run(&Cancel::default(), request, &mut usage);
    (result, usage, events.into_inner())
}

/// A streamed Claude turn: its content blocks with their deltas, and why it stopped.
fn claude_turn(blocks: &[(Value, Value)], stop: &Value) -> String {
    let mut events = vec![json!({"type": "message_start", "message": {
        "id": "msg", "type": "message", "role": "assistant", "model": "m", "content": [],
        "stop_reason": null, "stop_sequence": null,
        "usage": {"input_tokens": 10, "cache_creation_input_tokens": 5,
                  "cache_read_input_tokens": 100, "output_tokens": 1}}})];
    for (index, (block, delta)) in blocks.iter().enumerate() {
        events.push(json!({"type": "content_block_start", "index": index, "content_block": block}));
        events.push(json!({"type": "content_block_delta", "index": index, "delta": delta}));
        events.push(json!({"type": "content_block_stop", "index": index}));
    }
    events.push(json!({"type": "message_delta", "delta": stop, "usage": {"output_tokens": 7}}));
    events.push(json!({"type": "message_stop"}));
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}

fn text_block(text: &str) -> (Value, Value) {
    (
        json!({"type": "text", "text": ""}),
        json!({"type": "text_delta", "text": text}),
    )
}

fn tool_block(id: &str, input: &str) -> (Value, Value) {
    (
        json!({"type": "tool_use", "id": id, "name": "echo", "input": {}}),
        json!({"type": "input_json_delta", "partial_json": input}),
    )
}

#[test]
fn claude_runs_tools_and_keeps_its_thinking() {
    let thinking = (
        json!({"type": "thinking", "thinking": "", "signature": "sig"}),
        json!({"type": "thinking_delta", "thinking": "hm"}),
    );
    let first = claude_turn(
        &[
            thinking,
            tool_block("t1", r#"{"text":"hi"}"#),
            tool_block("t2", r#"{"text":"#),
        ],
        &json!({"stop_reason": "tool_use"}),
    );
    let second = claude_turn(&[text_block("done")], &json!({"stop_reason": "end_turn"}));
    let (url, asked) = serve(vec![(SSE, first), (SSE, second)]);
    let provider = Claude::new(
        config::Provider {
            fallback: "default".to_owned(),
            ..configured(&url)
        },
        "secret".to_owned(),
    );

    let mut tools = Echo::default();
    let (result, usage, events) = run(&provider, &mut tools);
    assert_eq!(result.unwrap(), "done");
    assert_eq!(tools.0, [json!({"text": "hi"})]);
    let spent = Usage {
        input: 230,
        output: 14,
        cached: 200,
    };
    assert_eq!(usage, spent);
    assert!(events.contains(&Event::Text("done".to_owned())));
    assert!(events.contains(&Event::Usage(spent)));

    let (head, body) = asked.recv().unwrap();
    assert!(head.contains("authorization: Bearer secret"), "{head}");
    assert!(head.contains("server-side-fallback-2026-07-01"), "{head}");
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["max_tokens"], 64_000);
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(body["tools"][0]["eager_input_streaming"], true);
    assert_eq!(body["tools"][0]["input_schema"]["type"], "object");

    let (_, body) = asked.recv().unwrap();
    assert_eq!(body["messages"][1]["content"][0]["thinking"], "hm");
    assert_eq!(body["messages"][1]["content"][0]["signature"], "sig");
    let results = &body["messages"][2]["content"];
    assert_eq!(results[0]["tool_use_id"], "t1");
    assert!(results[0].to_string().contains("echoed"), "{results}");
    assert_eq!(results[1]["is_error"], true);
    assert!(results[1].to_string().contains("INVALID_JSON"), "{results}");
}

#[test]
fn claude_says_why_it_stopped() {
    let refusal = json!({"stop_reason": "refusal",
        "stop_details": {"type": "refusal", "category": null, "explanation": "no"}});
    let cut = json!({"stop_reason": "max_tokens"});
    let (url, _asked) = serve(vec![
        (SSE, claude_turn(&[], &refusal)),
        (SSE, claude_turn(&[text_block("ha")], &cut)),
    ]);
    let provider = Claude::new(configured(&url), "k".to_owned());

    let (result, usage, _) = run(&provider, &mut NoTools);
    assert!(matches!(result, Err(Error::Refused(why)) if why == "no"));
    assert_eq!(usage.output, 7, "a refused run costs money too");
    let (result, ..) = run(&provider, &mut NoTools);
    assert!(result.unwrap_err().to_string().contains("cut off"));
}

#[test]
fn openai_runs_tools() {
    let calls = json!([
        {"id": "c1", "type": "function", "function": {"name": "echo", "arguments": "{\"text\":\"hi\"}"}},
        {"id": "c2", "type": "function", "function": {"name": "nope", "arguments": "{}"}},
    ]);
    let first = json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": calls}}],
        "usage": {"prompt_tokens": 3, "completion_tokens": 2}});
    let second = json!({"choices": [{"message": {"role": "assistant", "content": "done"}, "finish_reason": "stop"}]});
    let (url, asked) = serve(vec![(JSON, first.to_string()), (JSON, second.to_string())]);
    let provider = OpenAi::new(configured(&format!("{url}/v1/")), "secret".to_owned());

    let mut tools = Echo::default();
    let (result, usage, _) = run(&provider, &mut tools);
    assert_eq!(result.unwrap(), "done");
    assert_eq!(tools.0.len(), 1);
    assert_eq!((usage.input, usage.output), (3, 2));

    let (head, body) = asked.recv().unwrap();
    assert!(head.starts_with("POST /v1/chat/completions "), "{head}");
    assert!(head.contains("Bearer secret"), "{head}");
    assert_eq!(body["messages"][0]["role"], "system");
    let (_, body) = asked.recv().unwrap();
    assert_eq!(body["messages"][2]["content"], Value::Null);
    assert_eq!(body["messages"][3]["content"], "echoed");
    assert_eq!(body["messages"][3]["tool_call_id"], "c1");
    assert!(body["messages"][4].to_string().contains("unknown tool"));
}

#[test]
fn models_are_listed() {
    let list = json!({"data": [{"id": "a"}, {"id": "b"}]}).to_string();
    let (url, _asked) = serve(vec![(JSON, list)]);
    let provider = OpenAi::new(configured(&url), String::new());
    let models = provider.models(&Cancel::default()).unwrap().unwrap();
    assert_eq!(models, ["a", "b"]);
}

/// A model that never answers: a run ends at once when it is stopped.
#[test]
fn a_waiting_run_can_be_stopped() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let claude = Claude::new(configured(&url), "k".to_owned());
    let openai = OpenAi::new(configured(&url), String::new());
    let providers: [&dyn Provider; 2] = [&claude, &openai];
    for provider in providers {
        let cancel = Cancel::default();
        let stopper = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            stopper.cancel();
        });
        let start = Instant::now();
        let request = Request {
            system: "",
            prompt: "x",
            tools: &mut NoTools,
            max_turns: 1,
            on_event: &|_| {},
        };
        let result = provider.run(&cancel, request, &mut Usage::default());
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    let slow = openai.models(&Cancel::after(Duration::from_millis(50)));
    assert!(matches!(slow, Some(Err(Error::Timeout(_)))));
}

#[test]
fn local_urls() {
    for url in [
        "http://localhost:11434/v1",
        "http://127.0.0.1/v1",
        "http://[::1]:1/v1",
    ] {
        assert!(is_local_url(url), "{url}");
    }
    for url in [
        "",
        "http://localhost.evil.example/v1",
        "https://api.example.com/v1",
    ] {
        assert!(!is_local_url(url), "{url}");
    }
}

#[test]
fn long_texts_are_cut_at_a_character() {
    assert!(capped("ä".repeat(150_000)).ends_with("\n… (truncated)"));
    assert_eq!(capped("ä".to_owned()), "ä");
    assert_eq!(short_input("{ \"a\":\n  1 }"), "{ \"a\": 1 }");
    assert_eq!(short_input(&"ä".repeat(121)), "ä".repeat(120) + "…");
}

/// Looking up a name blocks a thread of its own; a stopped run does not wait for it.
#[test]
fn a_blocked_lookup_does_not_hold_a_run() {
    let start = Instant::now();
    let result: Result<(), Error> = Cancel::after(Duration::from_millis(50)).block_on(async {
        let lookup = tokio::task::spawn_blocking(|| thread::sleep(Duration::from_secs(3)));
        lookup.await.map_err(|e| Error::Provider(e.to_string()))
    });
    assert!(matches!(result, Err(Error::Timeout(_))), "{result:?}");
    assert!(start.elapsed() < Duration::from_secs(1));
}

/// Servers leave fields out or send null for them.
#[test]
fn openai_takes_sparse_answers() {
    let call = json!({"id": null, "type": null, "function": {"name": "echo", "arguments": "{\"text\":null}"}});
    let first = json!({"choices": [{"message": {"tool_calls": [call]}}],
        "usage": {"prompt_tokens": 3, "completion_tokens": null}});
    let second = json!({"choices": [{"message": {"content": "done"}}], "usage": null});
    let (url, asked) = serve(vec![(JSON, first.to_string()), (JSON, second.to_string())]);
    let provider = OpenAi::new(configured(&url), String::new());
    let (result, usage, _) = run(&provider, &mut Echo::default());
    assert_eq!(result.unwrap(), "done");
    assert_eq!((usage.input, usage.output), (3, 0));
    asked.recv().unwrap();
    assert_eq!(asked.recv().unwrap().1["messages"][2]["role"], "assistant");

    let broken = json!({"choices": null, "error": {"message": "boom"}}).to_string();
    let empty = json!({"data": null}).to_string();
    let (url, _asked) = serve(vec![(JSON, broken), (JSON, empty)]);
    let provider = OpenAi::new(configured(&url), String::new());
    let (result, ..) = run(&provider, &mut Echo::default());
    assert!(result.unwrap_err().to_string().contains("boom"));
    let models = provider.models(&Cancel::default()).unwrap().unwrap();
    assert!(models.is_empty());
}
