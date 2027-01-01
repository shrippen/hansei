//! The AI runs in the background.

use std::collections::HashMap;
use std::fmt::Display;
use std::thread;

use hansei_agent::{Env, Outcome};
use hansei_batch::Status;
use hansei_llm::{Cancel, Provider};

use crate::costs::LiveCost;
use crate::service::locked;
use crate::write::is_finished;
use crate::{Error, Event, EventKind, Result, Service};

const PROGRESS_MAX: usize = 140;
const PANIC: &str = "panic";

struct Running {
    cancel: Cancel,
    /// Why Hansei stopped the run itself, e.g. the monthly limit.
    reason: Option<String>,
}

/// The running tasks by batch.
#[derive(Default)]
pub struct Runs {
    running: HashMap<String, Running>,
    /// What running tasks cost so far.
    pub live: HashMap<String, LiveCost>,
}

impl Runs {
    pub fn is_running(&self, id: &str) -> bool {
        self.running.contains_key(id)
    }

    pub fn count(&self) -> usize {
        self.running.len()
    }

    pub fn cancel_all(&self) {
        self.running.values().for_each(|run| run.cancel.cancel());
    }
}

/// Takes a run off the list, also if it panicked.
struct Ending {
    service: Service,
    id: String,
}

impl Drop for Ending {
    fn drop(&mut self) {
        if thread::panicking() {
            self.service.end_broken(&self.id, &PANIC);
        }
        locked(&self.service.0.runs).running.remove(&self.id);
        self.service.publish(&Event::batch(&self.id));
    }
}

impl Service {
    pub(crate) fn is_running(&self, id: &str) -> bool {
        locked(&self.0.runs).is_running(id)
    }

    /// Runs `work` in the background and tracks it for closing and cancelling. A service that
    /// closes takes no run any more: closing would not wait for it.
    pub(crate) fn start(
        &self,
        id: &str,
        work: impl FnOnce(&Service, &Cancel) + Send + 'static,
    ) -> Result<()> {
        // Held until the thread is in it, so closing waits for it. Not `runs`: `Ending` takes
        // that lock if the system has no thread left.
        let mut threads = locked(&self.0.threads);
        let cancel = Cancel::default();
        {
            let mut runs = locked(&self.0.runs);
            self.refuse_if_closed()?; // closing cancels what is in `runs` by now
            let run = Running {
                cancel: cancel.clone(),
                reason: None,
            };
            runs.running.insert(id.to_owned(), run);
        }
        let ending = Ending {
            service: self.clone(),
            id: id.to_owned(),
        };
        let started = thread::Builder::new().spawn(move || work(&ending.service, &cancel));
        match started {
            Ok(thread) => {
                threads.retain(|thread| !thread.is_finished());
                threads.push(thread);
                Ok(())
            }
            Err(error) => {
                drop(threads);
                self.end_broken(id, &error);
                Err(error.into())
            }
        }
    }

    pub(crate) fn refuse_if_closed(&self) -> Result<()> {
        if self.is_closed() {
            return Err(Error::Closed);
        }
        Ok(())
    }

    /// A batch whose run broke off says so; it must not look at work forever.
    fn end_broken(&self, id: &str, why: &dyn Display) {
        locked(&self.0.runs).live.remove(id);
        let mut store = self.store();
        let Ok(batch) = store.get_mut(id) else {
            return;
        };
        batch.revising = false;
        if batch.status == Status::Working {
            batch.status = Status::Failed;
        } else if is_finished(batch) {
            batch.status = Status::Done;
        }
        batch.error = self.text("failed", &[why]);
        batch.progress.clear();
        self.raise(self.save(&mut store, id));
    }

    /// Stops a run; `reason` is what the batch shows as its error, None for a stop by hand.
    pub(crate) fn stop(&self, id: &str, reason: Option<String>) {
        if let Some(run) = locked(&self.0.runs).running.get_mut(id) {
            if !run.cancel.is_cancelled() {
                run.reason = reason;
            }
            run.cancel.cancel();
        }
    }

    /// Lets the agent work for a batch. Its events become progress of the batch. The run
    /// keeps the settings it began with.
    pub(crate) fn run_agent(
        &self,
        id: &str,
        provider: &dyn Provider,
        cancel: &Cancel,
        work: impl FnOnce(&Env) -> Outcome,
    ) -> Outcome {
        let config = self.config();
        work(&Env {
            vault: &self.0.vault,
            config: &config,
            provider,
            lang: self.0.lang,
            now: self.now(),
            cancel,
            on_event: &|event| self.progress(id, provider, event),
        })
    }

    /// The error of a run: why Hansei stopped it, else what went wrong.
    pub(crate) fn run_error(&self, id: &str, outcome: &Outcome) -> Option<String> {
        let error = outcome.error.as_ref()?;
        let runs = locked(&self.0.runs);
        let reason = runs.running.get(id).and_then(|run| run.reason.clone());
        Some(reason.unwrap_or_else(|| error.to_string()))
    }

    fn progress(&self, id: &str, provider: &dyn Provider, event: hansei_llm::Event) {
        match event {
            hansei_llm::Event::Usage(usage) => {
                // Live cost: what the batch used before plus this run so far.
                let mut live = self
                    .store()
                    .get(id)
                    .map(|batch| batch.usage)
                    .unwrap_or_default();
                live.input += usage.input;
                live.output += usage.output;
                live.cost += self.watch_cost(id, provider, usage);
                let text = serde_json::to_string(&live).unwrap_or_default();
                self.publish(&Event::new(EventKind::Usage).of(id).text(text));
            }
            hansei_llm::Event::Tool { name, input } => {
                let text = shortened(format!("{name} {input}").trim(), PROGRESS_MAX);
                if let Ok(batch) = self.store().get_mut(id) {
                    batch.progress.clone_from(&text);
                }
                self.publish(&Event::new(EventKind::Progress).of(id).text(text));
            }
            hansei_llm::Event::Text(text) => {
                self.publish(&Event::new(EventKind::Ai).of(id).text(text));
            }
        }
    }
}

/// At most `max` characters of a text.
pub(crate) fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}
