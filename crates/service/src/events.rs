//! Tells the front ends what changed.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use hansei_batch::{Batch, Store};

use crate::service::locked;
use crate::{Error, Event, EventKind, Result, Service, Unsubscribe};

const QUEUE: usize = 256;

/// The subscribers.
#[derive(Default)]
pub struct Hub {
    subscribers: HashMap<usize, SyncSender<Event>>,
    last: usize,
    /// Errors nobody listened to yet, e.g. while starting.
    missed: Vec<Event>,
}

impl Hub {
    fn add(&mut self) -> (usize, Receiver<Event>) {
        let (sender, events) = sync_channel(QUEUE.max(self.missed.len()));
        for event in self.missed.drain(..) {
            let _ = sender.try_send(event);
        }
        self.last += 1;
        self.subscribers.insert(self.last, sender);
        (self.last, events)
    }

    /// Never waits: a slow subscriber misses events and refreshes later.
    fn send(&mut self, event: &Event) {
        if event.kind == EventKind::Error && self.subscribers.is_empty() {
            self.missed.push(event.clone());
            return;
        }
        for subscriber in self.subscribers.values() {
            let _ = subscriber.try_send(event.clone());
        }
    }

    pub fn close(&mut self) {
        self.subscribers.clear();
    }
}

impl Service {
    pub(crate) fn listen(&self) -> (Receiver<Event>, Unsubscribe) {
        let (id, events) = locked(&self.0.hub).add();
        let service = self.clone();
        let stop = Unsubscribe::new(move || {
            locked(&service.0.hub).subscribers.remove(&id);
        });
        (events, stop)
    }

    pub(crate) fn publish(&self, event: &Event) {
        if event.kind == EventKind::Batch {
            self.0.sender.note_change();
            self.wake_andon();
        }
        locked(&self.0.hub).send(event);
    }

    pub(crate) fn toast(&self, text: String) {
        self.publish(&Event::new(EventKind::Toast).text(text));
    }

    /// Stores a batch; the error says which one is only in memory. The front ends load the
    /// batch again to show that, also when the call itself fails.
    pub(crate) fn save(&self, store: &mut Store, id: &str) -> Result<()> {
        if store.save(id).is_ok() {
            return Ok(());
        }
        self.publish(&Event::batch(id));
        Err(Error::Text(self.unsaved(store.get(id)?)))
    }

    /// The text for a batch whose last save failed, empty for a saved one.
    pub(crate) fn unsaved(&self, batch: &Batch) -> String {
        match &batch.save_error {
            Some(error) => self.text("saveFailed", &[&batch.title, error]),
            None => String::new(),
        }
    }

    /// Tells the front ends about an error that no caller waits for, e.g. after an AI run.
    pub(crate) fn raise(&self, result: Result<()>) {
        if let Err(error) = result {
            self.publish(&Event::new(EventKind::Error).text(error.to_string()));
        }
    }

    /// Reports a daily history (streak, conformity) that was not saved.
    pub(crate) fn raise_history(&self, result: Result<(), hansei_stats::Error>) {
        self.raise(result.map_err(|error| self.error("historyFailed", &[&error])));
    }
}
