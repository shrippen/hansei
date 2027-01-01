use std::collections::HashMap;
use std::io::{self, BufReader};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use hansei_batch::{Decision, Message as ThreadMessage};
use hansei_diff::Mode;
use hansei_service::{
    Api, BatchSummary, BatchView, CompareView, DecideResult, Error, Estimate, Event, FeedbackInput,
    FileSummary, FileView, FindingsView, Freshness, HomeView, JournalView, Layout, ProviderCheck,
    RuleSectionView, Secrets, SettingsPatch, SettingsView, StatusView, TaskInput, Unsubscribe,
    Verdict,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::wire::{EVENT, Failure, Message, SUBSCRIBE, Writer, read_line};

const QUEUE: usize = 256;
const CLOSED: &str = "rpc: connection to the Hansei daemon closed";

type Result<T, E = Error> = std::result::Result<T, E>;
type Answer = std::result::Result<Value, Failure>;

#[derive(Default)]
struct State {
    last_call: u64,
    waiting: HashMap<u64, Sender<Answer>>,
    last_subscriber: u64,
    subscribers: HashMap<u64, SyncSender<Event>>,
    is_closed: bool,
}

/// Uses a running daemon as if it were the service itself.
pub struct Client {
    stream: UnixStream,
    writer: Writer,
    state: Arc<Mutex<State>>,
}

fn locked(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Client {
    /// Connects to the daemon's socket.
    pub fn dial(path: &Path) -> io::Result<Self> {
        let stream = UnixStream::connect(path)?;
        let client = Self {
            writer: Writer::new(stream.try_clone()?),
            state: Arc::default(),
            stream: stream.try_clone()?,
        };
        let state = Arc::clone(&client.state);
        thread::spawn(move || listen(stream, &state));
        Ok(client)
    }

    /// Ends the connection; every call from now on fails.
    pub fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    /// Calls a method by name.
    pub fn call(&self, method: &str, params: impl Serialize) -> Result<Value> {
        let params = serde_json::to_value(params).map_err(text)?;
        let (sender, answer) = channel();
        let id = {
            let mut state = locked(&self.state);
            if state.is_closed {
                return Err(text(CLOSED));
            }
            state.last_call += 1;
            let id = state.last_call;
            state.waiting.insert(id, sender);
            id
        };
        let request = Message::request(id, method, params);
        if let Err(error) = self.writer.send(&request) {
            locked(&self.state).waiting.remove(&id);
            return Err(text(error));
        }
        match answer.recv() {
            Ok(answer) => answer.map_err(|failure| text(failure.message)),
            Err(_) => Err(text(CLOSED)),
        }
    }

    fn fetch<T: DeserializeOwned>(&self, method: &str, params: impl Serialize) -> Result<T> {
        serde_json::from_value(self.call(method, params)?).map_err(text)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}

fn text(error: impl ToString) -> Error {
    Error::Text(error.to_string())
}

/// Hands answers and events on until the connection is gone.
fn listen(stream: UnixStream, state: &Mutex<State>) {
    let mut lines = BufReader::new(stream);
    while let Some(line) = read_line(&mut lines) {
        let Ok(message) = serde_json::from_slice::<Message>(&line) else {
            continue;
        };
        if message.method == EVENT {
            let event = message.params.unwrap_or_default();
            if let Ok(event) = serde_json::from_value::<Event>(event) {
                for subscriber in locked(state).subscribers.values() {
                    let _ = subscriber.try_send(event.clone()); // a slow one misses it
                }
            }
            continue;
        }
        let Some(id) = message.id.and_then(|id| id.as_u64()) else {
            continue;
        };
        if let Some(waiting) = locked(state).waiting.remove(&id) {
            let answer = match message.error {
                Some(failure) => Err(failure),
                None => Ok(message.result.unwrap_or_default()),
            };
            let _ = waiting.send(answer);
        }
    }

    // Without their senders all waiting calls and subscribers end.
    let mut state = locked(state);
    state.is_closed = true;
    state.waiting.clear();
    state.subscribers.clear();
}

/// The parameters of a file, with the way it is shown.
fn shown(id: &str, path: &str, layout: Layout) -> Value {
    let mode: Mode = layout.mode;
    json!({ "id": id, "path": path, "mode": mode, "context": layout.context })
}

impl Api for Client {
    fn status(&self) -> Result<StatusView> {
        self.fetch("status", ())
    }

    fn home(&self) -> Result<HomeView> {
        self.fetch("home", ())
    }

    fn findings(&self, freshness: Freshness) -> Result<FindingsView> {
        let is_fresh = freshness == Freshness::Fresh;
        self.fetch("findings", json!({ "refresh": is_fresh }))
    }

    fn batches(&self) -> Result<Vec<BatchSummary>> {
        self.fetch("batches", ())
    }

    fn batch(&self, id: &str) -> Result<BatchView> {
        self.fetch("batch", json!({ "id": id }))
    }

    fn file(&self, id: &str, path: &str, layout: Layout, secrets: Secrets) -> Result<FileView> {
        let mut params = shown(id, path, layout);
        params["reveal"] = (secrets == Secrets::Revealed).into();
        self.fetch("file", params)
    }

    fn compare(
        &self,
        id: &str,
        path: &str,
        from: usize,
        to: usize,
        layout: Layout,
    ) -> Result<CompareView> {
        let mut params = shown(id, path, layout);
        params["from"] = from.into();
        params["to"] = to.into();
        self.fetch("compare", params)
    }

    fn decide(
        &self,
        id: &str,
        path: &str,
        hunk: &str,
        decision: Decision,
        reason: &str,
    ) -> Result<DecideResult> {
        let params = json!({
            "id": id, "path": path, "hunk": hunk, "decision": decision, "reason": reason,
        });
        self.fetch("decide", params)
    }

    fn decide_file(&self, id: &str, path: &str, decision: Decision) -> Result<DecideResult> {
        let params = json!({ "id": id, "path": path, "decision": decision });
        self.fetch("decideFile", params)
    }

    fn edit_hunk(&self, id: &str, path: &str, hunk: &str, text: &str) -> Result<FileSummary> {
        let params = json!({ "id": id, "path": path, "hunk": hunk, "text": text });
        self.fetch("editHunk", params)
    }

    fn edit_file(&self, id: &str, path: &str, content: &str) -> Result<FileSummary> {
        let params = json!({ "id": id, "path": path, "content": content });
        self.fetch("editFile", params)
    }

    fn set_version(&self, id: &str, path: &str, n: usize) -> Result<FileSummary> {
        self.fetch("setVersion", json!({ "id": id, "path": path, "n": n }))
    }

    fn reopen(&self, id: &str, path: &str) -> Result<FileSummary> {
        self.fetch("reopen", json!({ "id": id, "path": path }))
    }

    fn undo_file(&self, id: &str, path: &str) -> Result<FileSummary> {
        self.fetch("undoFile", json!({ "id": id, "path": path }))
    }

    fn undo_batch(&self, id: &str) -> Result<BatchSummary> {
        self.fetch("undoBatch", json!({ "id": id }))
    }

    fn journal(&self, limit: usize) -> Result<Vec<JournalView>> {
        self.fetch("journal", json!({ "limit": limit }))
    }

    fn journal_diff(&self, id: &str) -> Result<CompareView> {
        self.fetch("journalDiff", json!({ "id": id }))
    }

    fn discard(&self, id: &str) -> Result<()> {
        self.call("discard", json!({ "id": id })).map(drop)
    }

    fn cancel(&self, id: &str) -> Result<()> {
        self.call("cancel", json!({ "id": id })).map(drop)
    }

    fn task(&self, input: TaskInput) -> Result<BatchSummary> {
        self.fetch("task", input)
    }

    fn estimate(&self, input: &TaskInput) -> Result<Estimate> {
        self.fetch("estimate", input)
    }

    fn feedback(&self, input: FeedbackInput) -> Result<ThreadMessage> {
        self.fetch("feedback", input)
    }

    fn regenerate(&self, id: &str, path: &str, hunk: &str) -> Result<ThreadMessage> {
        self.fetch(
            "regenerate",
            json!({ "id": id, "path": path, "hunk": hunk }),
        )
    }

    fn suggestion(
        &self,
        id: &str,
        suggestion: &str,
        verdict: Verdict,
    ) -> Result<Option<BatchSummary>> {
        let accept = verdict == Verdict::Accept;
        let params = json!({ "id": id, "sid": suggestion, "accept": accept });
        self.fetch("suggestion", params)
    }

    fn finding_batch(&self, rule: &str, provider: &str) -> Result<BatchSummary> {
        let params = json!({ "rule": rule, "provider": provider });
        self.fetch("fromFinding", params)
    }

    fn import(&self) -> Result<usize> {
        let answer = self.call("import", ())?;
        serde_json::from_value(answer["imported"].clone()).map_err(text)
    }

    fn settings(&self) -> Result<SettingsView> {
        self.fetch("settings", ())
    }

    fn set_settings(&self, patch: SettingsPatch) -> Result<SettingsView> {
        self.fetch("setSettings", patch)
    }

    fn set_key(&self, provider: &str, key: &str) -> Result<()> {
        let params = json!({ "provider": provider, "key": key });
        self.call("setKey", params).map(drop)
    }

    fn check_provider(&self, name: &str) -> ProviderCheck {
        let check = self.fetch("checkProvider", json!({ "name": name }));
        check.unwrap_or_else(|error| ProviderCheck {
            message: error.to_string(),
            ..ProviderCheck::default()
        })
    }

    fn rule_section(&self, reference: &str) -> Result<RuleSectionView> {
        self.fetch("ruleSection", json!({ "ref": reference }))
    }

    fn dismiss_update(&self, version: &str) -> Result<()> {
        let params = json!({ "version": version });
        self.call("dismissUpdate", params).map(drop)
    }

    fn subscribe(&self) -> (Receiver<Event>, Unsubscribe) {
        let (sender, events) = sync_channel(QUEUE);
        let (id, is_first) = {
            let mut state = locked(&self.state);
            state.last_subscriber += 1;
            let id = state.last_subscriber;
            if !state.is_closed {
                state.subscribers.insert(id, sender);
            }
            (id, state.subscribers.len() == 1)
        };
        if is_first {
            let _ = self.call(SUBSCRIBE, ());
        }
        let state = Arc::clone(&self.state);
        let stop = Unsubscribe::new(move || {
            locked(&state).subscribers.remove(&id);
        });
        (events, stop)
    }
}
