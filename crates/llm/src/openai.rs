use std::time::Duration;

use hansei_config as config;
use reqwest::{Client, RequestBuilder, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::claude::chain;
use crate::{Cancel, Error, Event, Provider, Request, ToolSpec, Usage, call_tool, without_nulls};

const CHAT_PATH: &str = "/chat/completions";
const MODELS_PATH: &str = "/models";
const TIMEOUT: Duration = Duration::from_secs(15 * 60);
const FINISH_LENGTH: &str = "length";
/// Bytes of an error answer that are shown.
const MAX_ERROR_BODY: usize = 2048;

/// Speaks the OpenAI chat completions protocol, which Ollama, LM Studio and many gateways
/// offer. It is used for non-Claude models only.
pub struct OpenAi {
    config: config::Provider,
    key: String,
}

/// Whether an endpoint runs on this machine (localhost, loopback).
#[must_use]
pub fn is_local_url(raw: &str) -> bool {
    Url::parse(raw)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .is_some_and(|host| matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Message {
    #[serde(default = "assistant")]
    role: String,
    content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ToolCall {
    #[serde(default)]
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    function: Function,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Function {
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
}

#[derive(Debug, Deserialize)]
struct Response {
    #[serde(default)]
    choices: Vec<Choice>,
    #[serde(default)]
    usage: Option<Spent>,
    #[serde(default)]
    error: Option<Failure>,
}

#[derive(Debug, Deserialize)]
struct Choice {
    message: Message,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Spent {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
}

#[derive(Debug, Deserialize)]
struct Failure {
    #[serde(default)]
    message: String,
}

#[derive(Deserialize)]
struct ModelList {
    #[serde(default)]
    data: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    #[serde(default)]
    id: String,
}

impl OpenAi {
    /// A provider for an OpenAI-compatible endpoint (`base_url` ends in `/v1`).
    #[must_use]
    pub fn new(config: config::Provider, key: String) -> Self {
        Self { config, key }
    }

    fn client(&self) -> Result<Client, Error> {
        let mut builder = Client::builder().timeout(TIMEOUT);
        // What stays on this machine must not take the way over a proxy.
        if is_local_url(&self.config.base_url) {
            builder = builder.no_proxy();
        }
        builder.build().map_err(|e| failed(&e))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.config.base_url.trim_end_matches('/'))
    }

    /// Sends a request with the key and returns the body of a good answer.
    async fn send(&self, request: RequestBuilder) -> Result<Vec<u8>, Error> {
        let request = match self.key.as_str() {
            "" => request,
            key => request.bearer_auth(key),
        };
        let response = request.send().await.map_err(|e| failed(&e))?;
        let status = response.status();
        let body = response.bytes().await.map_err(|e| failed(&e))?;
        if status.is_success() {
            return Ok(body.into());
        }
        let shown = String::from_utf8_lossy(&body[..body.len().min(MAX_ERROR_BODY)]);
        Err(Error::Provider(format!(
            "{} answered {}: {}",
            self.config.name,
            status.as_u16(),
            shown.trim()
        )))
    }

    async fn chat(
        &self,
        client: &Client,
        messages: &[Message],
        tools: &[Value],
    ) -> Result<Response, Error> {
        let body = json!({"model": self.config.model, "messages": messages, "tools": tools});
        let raw = self
            .send(client.post(self.url(CHAT_PATH)).json(&body))
            .await?;
        let response: Response = read(&raw)?;
        match response.error {
            Some(error) => Err(Error::Provider(format!(
                "{}: {}",
                self.config.name, error.message
            ))),
            None => Ok(response),
        }
    }

    /// The same tool loop as the Claude provider, over chat completions.
    async fn converse(
        &self,
        request: &mut Request<'_>,
        usage: &mut Usage,
    ) -> Result<String, Error> {
        let client = self.client()?;
        let tools: Vec<Value> = request.tools.specs().into_iter().map(tool).collect();
        let mut messages = vec![
            message("system", request.system),
            message("user", request.prompt),
        ];
        let mut text = String::new();

        for _ in 0..request.max_turns {
            let response = self.chat(&client, &messages, &tools).await?;
            let spent = response.usage.unwrap_or_default();
            usage.input += spent.prompt_tokens;
            usage.output += spent.completion_tokens;
            (request.on_event)(Event::Usage(*usage));
            let Some(choice) = response.choices.into_iter().next() else {
                return Err(Error::Provider(format!(
                    "empty answer from {}",
                    self.config.name
                )));
            };

            if let Some(content) = &choice.message.content {
                text.clone_from(content);
                (request.on_event)(Event::Text(text.clone()));
            }
            let calls = choice.message.tool_calls.clone().unwrap_or_default();
            if calls.is_empty() {
                if choice.finish_reason.as_deref() == Some(FINISH_LENGTH) {
                    return Err(Error::Provider(format!(
                        "answer cut off by {}",
                        self.config.name
                    )));
                }
                return Ok(text);
            }

            messages.push(choice.message);
            for call in calls {
                messages.push(answer(request, call));
            }
        }
        Err(Error::Turns)
    }
}

impl Provider for OpenAi {
    fn name(&self) -> &str {
        &self.config.name
    }

    fn model(&self) -> &str {
        &self.config.model
    }

    /// True when configured so or when the endpoint is on this machine.
    fn is_local(&self) -> bool {
        self.config.local || is_local_url(&self.config.base_url)
    }

    fn run(
        &self,
        cancel: &Cancel,
        mut request: Request,
        usage: &mut Usage,
    ) -> Result<String, Error> {
        cancel.block_on(self.converse(&mut request, usage))
    }

    fn models(&self, cancel: &Cancel) -> Option<Result<Vec<String>, Error>> {
        Some(cancel.block_on(async {
            let request = self.client()?.get(self.url(MODELS_PATH));
            let raw = self.send(request).await?;
            let list: ModelList = read(&raw)?;
            Ok(list.data.into_iter().map(|m| m.id).collect())
        }))
    }
}

/// The role of an answer that does not name one.
fn assistant() -> String {
    "assistant".to_owned()
}

/// Reads an answer; some servers send null for what they leave out.
fn read<T: DeserializeOwned>(raw: &[u8]) -> Result<T, Error> {
    let answer: Value = serde_json::from_slice(raw).map_err(|e| failed(&e))?;
    serde_json::from_value(without_nulls(answer)).map_err(|e| failed(&e))
}

/// Runs a tool and returns its result as a message.
fn answer(request: &mut Request, call: ToolCall) -> Message {
    let raw = &call.function.arguments;
    let input = serde_json::from_str::<Map<String, Value>>(raw).ok();
    let result = call_tool(request, &call.function.name, raw, input.as_ref());
    Message {
        tool_call_id: Some(call.id),
        ..message("tool", &result.text)
    }
}

fn message(role: &str, content: &str) -> Message {
    Message {
        role: role.to_owned(),
        content: Some(content.to_owned()),
        tool_calls: None,
        tool_call_id: None,
    }
}

fn tool(spec: ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": {
                "type": "object",
                "properties": spec.properties,
                "required": spec.required,
            },
        },
    })
}

fn failed(error: &(dyn std::error::Error + 'static)) -> Error {
    Error::Provider(chain(error))
}
