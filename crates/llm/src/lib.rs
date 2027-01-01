//! Runs a tool-using conversation against a configured provider.
//!
//! Each provider owns its own loop so it can keep its native message history (Claude needs
//! its thinking blocks echoed back unchanged).
//!
//! ```text
//! agent ──run(Request)──▶ Provider ──▶ model ──tool call──▶ Tools::call ──▶ result ──▶ model … ──▶ text
//! ```

mod claude;
mod openai;
mod run;
mod script;
mod sparse;
#[cfg(test)]
mod tests;

pub use claude::Claude;
pub use openai::{OpenAi, is_local_url};
pub use run::Cancel;
pub use script::{Call, Prompt, Script};
pub use sparse::without_nulls;

use serde_json::{Map, Value};

/// A function the model may call, as the model sees it.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema properties.
    pub properties: Value,
    pub required: Vec<&'static str>,
}

/// The functions behind the tool specs of a request.
pub trait Tools {
    fn specs(&self) -> Vec<ToolSpec>;
    /// Runs a tool of the specs; the error text goes to the model, so it can correct itself.
    fn call(&mut self, name: &str, input: &Map<String, Value>) -> Result<String, String>;
}

/// A request without tools, e.g. to check a provider.
pub struct NoTools;

impl Tools for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn call(&mut self, name: &str, _input: &Map<String, Value>) -> Result<String, String> {
        Err(format!("unknown tool {name}"))
    }
}

/// Progress of a run.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Streamed answer text.
    Text(String),
    /// A tool call started.
    Tool { name: String, input: String },
    /// Tokens so far in this run, after each turn.
    Usage(Usage),
}

/// One task for the model.
pub struct Request<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    pub tools: &'a mut dyn Tools,
    pub max_turns: usize,
    pub on_event: &'a dyn Fn(Event),
}

/// Counts tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("llm: the model declined the request: {0}")]
    Refused(String),
    #[error("llm: too many tool rounds")]
    Turns,
    #[error("context canceled")]
    Cancelled,
    #[error("llm: no answer within {0} seconds")]
    Timeout(u64),
    /// The provider answered with an error or not at all.
    #[error("llm: {0}")]
    Provider(String),
}

/// One AI backend.
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;
    fn model(&self) -> &str;
    /// Whether nothing leaves this machine.
    fn is_local(&self) -> bool;

    /// Runs the request and returns the last text of the model. `usage` also counts the
    /// tokens of a run that failed: they cost money too.
    fn run(&self, cancel: &Cancel, request: Request, usage: &mut Usage) -> Result<String, Error>;

    /// The models of the provider; `None` if it cannot list them.
    fn models(&self, _cancel: &Cancel) -> Option<Result<Vec<String>, Error>> {
        None
    }
}

/// A single tool result sent back to the model has at most this many bytes.
const MAX_TOOL_RESULT: usize = 200_000;
/// Characters of a tool input shown as progress.
const SHORT_INPUT: usize = 120;

/// What a tool call gave, for the model.
struct ToolResult {
    text: String,
    is_error: bool,
}

/// Reports and runs one tool call. `input` is `None` if the model sent no valid JSON object.
fn call_tool(
    request: &mut Request,
    name: &str,
    raw: &str,
    input: Option<&Map<String, Value>>,
) -> ToolResult {
    (request.on_event)(Event::Tool {
        name: name.to_owned(),
        input: short_input(raw),
    });
    let failed = |text| ToolResult {
        text,
        is_error: true,
    };
    if !request.tools.specs().iter().any(|t| t.name == name) {
        return failed(format!("error: unknown tool {name:?}"));
    }
    let Some(input) = input else {
        return failed("INVALID_JSON: the tool input was not valid JSON, send it again".to_owned());
    };

    match request.tools.call(name, input) {
        Ok(text) => ToolResult {
            text: capped(text),
            is_error: false,
        },
        Err(error) => failed(format!("error: {error}")),
    }
}

fn capped(mut text: String) -> String {
    if text.len() > MAX_TOOL_RESULT {
        text.truncate(text.floor_char_boundary(MAX_TOOL_RESULT));
        text.push_str("\n… (truncated)");
    }
    text
}

/// Shortens a tool input for the progress display.
fn short_input(raw: &str) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(SHORT_INPUT) {
        Some((end, _)) => format!("{}…", &flat[..end]),
        None => flat,
    }
}
