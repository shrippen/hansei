use anthropic::types::beta::AnthropicBeta;
use anthropic::types::beta::messages::{
    BetaCacheControl, BetaContentBlock, BetaContentBlockParam, BetaFallbackParam,
    BetaFallbacksParam, BetaMessage, BetaMessageParam, BetaStopDetails, BetaStopReason,
    BetaTextBlockParam, BetaTool, BetaToolInputSchema, BetaToolUnion, MessageCreateParams,
};
use anthropic::types::models::ModelListParams;
use anthropic::{Client, ClientBuilder};
use hansei_config as config;
use serde_json::{Map, Value};

use crate::openai::is_local_url;
use crate::{Cancel, Error, Event, Provider, Request, ToolSpec, Usage, call_tool};

/// Generous because the model writes whole notes into tool calls; streaming keeps long
/// requests clear of HTTP timeouts.
const MAX_TOKENS: i64 = 64_000;
/// Lets the API pick the fallback model after a refusal.
const FALLBACK_DEFAULT: &str = "default";

/// Talks to the Claude API through the official SDK.
pub struct Claude {
    config: config::Provider,
    key: String,
}

impl Claude {
    /// Without a key the SDK looks for credentials itself (`ANTHROPIC_API_KEY`,
    /// `ANTHROPIC_AUTH_TOKEN`, an `ant auth login` profile).
    #[must_use]
    pub fn new(config: config::Provider, key: String) -> Self {
        Self { config, key }
    }

    /// A client for one run: its connections belong to the runtime of that run.
    fn client(&self) -> Result<Client, Error> {
        let mut builder = ClientBuilder::from_env();
        if !self.key.is_empty() {
            builder = builder.api_key(&self.key);
        }
        if !self.config.base_url.is_empty() {
            builder = builder.base_url(&self.config.base_url);
        }
        if is_local_url(&self.config.base_url) {
            builder = builder.no_proxy();
        }
        builder.build().map_err(failed)
    }

    /// Streams a turn, runs the requested tools, sends all results back in one user message
    /// and repeats until the model stops asking for tools.
    async fn converse(
        &self,
        request: &mut Request<'_>,
        usage: &mut Usage,
    ) -> Result<String, Error> {
        let client = self.client()?;
        let mut params = self.params(request);

        for _ in 0..request.max_turns {
            let message = turn(&client, params.clone(), request).await?;
            count(usage, &message);
            (request.on_event)(Event::Usage(*usage));
            if message.stop_reason == Some(BetaStopReason::Refusal) {
                return Err(Error::Refused(explanation(&message)));
            }

            let (text, results) = answer(&message, request);
            if results.is_empty() && message.stop_reason == Some(BetaStopReason::MaxTokens) {
                return Err(Error::Provider(format!(
                    "answer cut off at {MAX_TOKENS} tokens"
                )));
            }
            if results.is_empty() {
                return Ok(text);
            }
            // Keep the full assistant turn (incl. thinking blocks) in the history.
            params = params
                .add_message(message)
                .add_message(BetaMessageParam::user(results));
        }
        Err(Error::Turns)
    }

    /// The first request: cached system prompt, tools, user message, fallbacks.
    fn params(&self, request: &Request) -> MessageCreateParams {
        let system =
            BetaTextBlockParam::new(request.system).cache_control(BetaCacheControl::ephemeral());
        let tools: Vec<BetaToolUnion> = request.tools.specs().into_iter().map(tool).collect();
        let params = MessageCreateParams::new(
            self.config.model.as_str(),
            [BetaMessageParam::user(request.prompt)],
            MAX_TOKENS,
        )
        .system(vec![system])
        .tools(tools);

        // Server-side fallback: a refused request is served again by another model in the
        // same call.
        match self.config.fallback.as_str() {
            "" => params,
            FALLBACK_DEFAULT => params
                .fallbacks(BetaFallbacksParam::Default)
                .add_beta(AnthropicBeta::ServerSideFallback2026_07_01),
            model => params
                .fallbacks(BetaFallbacksParam::Fallbacks(vec![BetaFallbackParam::new(
                    model,
                )]))
                .add_beta(AnthropicBeta::ServerSideFallback2026_06_01),
        }
    }
}

impl Provider for Claude {
    fn name(&self) -> &str {
        &self.config.name
    }

    fn model(&self) -> &str {
        &self.config.model
    }

    fn is_local(&self) -> bool {
        self.config.local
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
            let client = self.client()?;
            let mut pager = client.models().list(ModelListParams::new()).auto_pager();
            let mut out = Vec::new();
            while let Some(model) = pager.try_next().await.map_err(failed)? {
                out.push(model.id);
            }
            Ok(out)
        }))
    }
}

/// Streams one model turn and returns the whole message.
async fn turn(
    client: &Client,
    params: MessageCreateParams,
    request: &Request<'_>,
) -> Result<BetaMessage, Error> {
    let call = client.beta().messages().create_stream(params);
    let mut stream = call.accumulate().await.map_err(failed)?;
    while let Some(event) = stream.try_next().await.map_err(failed)? {
        if let Some(text) = event.text_delta() {
            (request.on_event)(Event::Text(text.to_owned()));
        }
    }
    stream.final_message().await.map_err(failed)
}

/// The text of a turn and the results of the tools it called.
fn answer(message: &BetaMessage, request: &mut Request) -> (String, Vec<BetaContentBlockParam>) {
    let mut text = String::new();
    let mut results = Vec::new();
    for block in &message.content {
        match block {
            BetaContentBlock::Text(part) => text.push_str(&part.text),
            BetaContentBlock::ToolUse(call) => {
                // Inputs arrive unchecked (eager streaming), so broken JSON is possible.
                let input = call.parse_input::<Map<String, Value>>().ok();
                let raw = call.input.to_string();
                let result = call_tool(request, &call.name, &raw, input.as_ref());
                results.push(if result.is_error {
                    call.error_result(result.text).into()
                } else {
                    call.result(result.text).into()
                });
            }
            _ => {}
        }
    }
    (text, results)
}

fn tool(spec: ToolSpec) -> BetaToolUnion {
    let schema = BetaToolInputSchema::new()
        .properties(spec.properties)
        .required(
            spec.required
                .iter()
                .map(|&r| r.to_owned())
                .collect::<Vec<_>>(),
        );
    BetaTool::new(spec.name, schema)
        .description(spec.description)
        // Whole notes travel as tool input; stream them instead of one late burst.
        .eager_input_streaming(true)
        .into()
}

fn count(usage: &mut Usage, message: &BetaMessage) {
    let tokens = |n: Option<i64>| u64::try_from(n.unwrap_or(0)).unwrap_or(0);
    let spent = &message.usage;
    let cached = tokens(spent.cache_read_input_tokens);
    usage.input +=
        tokens(Some(spent.input_tokens)) + tokens(spent.cache_creation_input_tokens) + cached;
    usage.cached += cached;
    usage.output += tokens(Some(spent.output_tokens));
}

fn explanation(message: &BetaMessage) -> String {
    match &message.stop_details {
        Some(BetaStopDetails::Refusal(refusal)) => refusal.explanation.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

fn failed(error: impl std::error::Error) -> Error {
    Error::Provider(chain(&error))
}

/// An error with its causes: "error sending request" alone does not say what is wrong.
pub fn chain(error: &dyn std::error::Error) -> String {
    let mut out = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !out.contains(&text) {
            out = format!("{out}: {text}");
        }
        source = cause.source();
    }
    out
}
