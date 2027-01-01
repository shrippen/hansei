use serde_json::Value;

use crate::{Cancel, Error, Event, Provider, Request, Usage, call_tool};

/// Lets a script call a tool the way a model would: the text and whether it is an error.
pub type Call<'a> = dyn FnMut(&str, Value) -> (String, bool) + 'a;

/// What a script sees of a request.
pub struct Prompt<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    pub on_event: &'a dyn Fn(Event),
}

type Play = dyn Fn(&Cancel, &Prompt, &mut Call) -> Result<String, Error> + Send + Sync;

/// A provider without a model, for tests and the demo: a function plays the model. It may
/// call tools and returns the final text.
pub struct Script {
    name: String,
    is_local: bool,
    play: Box<Play>,
}

impl Script {
    pub fn new(
        name: &str,
        play: impl Fn(&Cancel, &Prompt, &mut Call) -> Result<String, Error> + Send + Sync + 'static,
    ) -> Self {
        Self {
            name: name.to_owned(),
            is_local: true,
            play: Box::new(play),
        }
    }

    /// The same script as a provider outside this machine.
    #[must_use]
    pub fn external(mut self) -> Self {
        self.is_local = false;
        self
    }
}

impl Provider for Script {
    fn name(&self) -> &str {
        &self.name
    }

    fn model(&self) -> &'static str {
        "script"
    }

    fn is_local(&self) -> bool {
        self.is_local
    }

    fn run(
        &self,
        cancel: &Cancel,
        mut request: Request,
        _usage: &mut Usage,
    ) -> Result<String, Error> {
        let prompt = Prompt {
            system: request.system,
            prompt: request.prompt,
            on_event: request.on_event,
        };
        let mut call = |name: &str, input: Value| {
            let raw = input.to_string();
            let result = call_tool(&mut request, name, &raw, input.as_object());
            (result.text, result.is_error)
        };
        (self.play)(cancel, &prompt, &mut call)
    }
}
