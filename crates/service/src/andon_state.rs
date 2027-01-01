//! Tells Andon how far the review is.
//!
//! ```text
//! start, batch changed, conformity changed ─► wake ─► wait a moment ─► send if it differs
//! ```
//!
//! What could not be sent goes out with the next change. Nothing is written to the vault.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use hansei_andon::{State, send};
use hansei_batch::Column;
use hansei_config::ANDON_HOOK_KEY;

use crate::service::locked;
use crate::{Freshness, Service};

/// How long closing waits for Andon.
const LAST_SEND: Duration = Duration::from_secs(3);

/// How far the sending thread is.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    #[default]
    Running,
    /// The service closes: send what is left, then end.
    Closing,
    Over,
}

/// What the sending thread waits for.
#[derive(Default)]
struct Signals {
    is_due: bool,
    /// A batch changed since the last sending; closing may not lose it.
    is_changed: bool,
    phase: Phase,
}

/// The link between the service and the thread that sends.
#[derive(Default)]
pub struct Sender {
    signals: Mutex<Signals>,
    news: Condvar,
}

/// What Andon has, and where it was sent.
struct Sent {
    hook: String,
    state: State,
}

impl Sender {
    pub fn note_change(&self) {
        locked(&self.signals).is_changed = true;
    }

    fn wake(&self) {
        locked(&self.signals).is_due = true;
        self.news.notify_all();
    }

    /// Waits for a reason to send, then a moment for more of them. False: the service closes.
    fn wait(&self, delay: Duration) -> bool {
        let idle = |s: &mut Signals| !s.is_due && s.phase == Phase::Running;
        let signals = self.news.wait_while(locked(&self.signals), idle);
        let signals = signals.unwrap_or_else(PoisonError::into_inner);

        let running = |s: &mut Signals| s.phase == Phase::Running;
        let waited = self.news.wait_timeout_while(signals, delay, running);
        let (mut signals, _) = waited.unwrap_or_else(PoisonError::into_inner);
        signals.is_due = false;
        signals.phase == Phase::Running
    }

    fn enter(&self, phase: Phase) -> MutexGuard<'_, Signals> {
        let mut signals = locked(&self.signals);
        signals.phase = signals.phase.max(phase);
        self.news.notify_all();
        signals
    }

    /// Lets the thread send a last change and waits for that, but not for long.
    pub fn finish(&self) {
        let working = |s: &mut Signals| s.phase != Phase::Over;
        let signals = self.enter(Phase::Closing);
        let waited = self.news.wait_timeout_while(signals, LAST_SEND, working);
        drop(waited);
        drop(self.enter(Phase::Over));
    }
}

impl Service {
    /// Asks for a look at the state; it never waits.
    pub(crate) fn wake_andon(&self) {
        self.0.sender.wake();
    }

    /// Starts the thread that sends until the service closes.
    pub(crate) fn spawn_sender(&self) {
        let service = self.clone();
        thread::spawn(move || {
            let sender = &service.0.sender;
            let mut sent = None;
            while sender.wait(service.0.options.send_delay) {
                service.send_state(&mut sent);
            }
            // A change made just before closing, e.g. by a command.
            if locked(&sender.signals).is_changed {
                service.send_state(&mut sent);
            }
            drop(sender.enter(Phase::Over));
        });
    }

    fn send_state(&self, sent: &mut Option<Sent>) {
        if self.config().andon.url.is_empty() {
            return;
        }
        // Reading only; no keyring says no more than that.
        let Ok(hook) = self.0.options.keys.get(ANDON_HOOK_KEY) else {
            self.set_send_error(String::new());
            return;
        };
        {
            let mut signals = locked(&self.0.sender.signals);
            if signals.phase == Phase::Over {
                return; // closing did not wait: the data folder may belong to someone else
            }
            // Before the look: a change from here on counts as new.
            signals.is_changed = false;
        }
        let state = self.andon_state();
        if sent
            .as_ref()
            .is_some_and(|last| last.hook == hook && last.state == state)
        {
            return;
        }

        let error = match send(&hook, &state) {
            Ok(()) => {
                *sent = Some(Sent { hook, state });
                String::new()
            }
            Err(error) => {
                *sent = None; // send again, whatever the state is then
                self.0.sender.note_change();
                match error {
                    hansei_andon::Error::Hook => self.text("andonBadHook", &[]),
                    other => self.text("andonNotSent", &[&other]),
                }
            }
        };
        self.set_send_error(error);
    }

    fn set_send_error(&self, text: String) {
        locked(&self.0.docs).send_error = text;
    }

    /// Counts the batches as the board shows them.
    fn andon_state(&self) -> State {
        let conformity = self.check_notes(Freshness::Cached).conformity;
        let store = self.store();
        let mut state = State {
            conformity,
            claimed: store.claims().open,
            ..State::default()
        };
        for batch in store.all() {
            match batch.column() {
                Column::Review => state.review += 1,
                Column::Feedback => state.feedback += 1,
                Column::Done => state.done += 1,
                Column::Working | Column::Failed => {}
            }
        }
        state
    }
}
