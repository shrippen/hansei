//! The tests of the service, one file per topic, and what they share: a service beside a test
//! vault with a scripted AI and keys in memory.

mod andon;
mod andonnew;
mod andonstate;
mod costs;
mod discard;
mod fake;
mod flow;
mod followup;
mod masks;
mod own;
mod reasons;
mod saveerror;
mod service;
mod settings;
mod update;
mod withheld;

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hansei_batch::{Decision, FileStatus, Status};
use hansei_config::{Config, Provider as Settings, ProviderKind};
use hansei_diff::Mode;
use hansei_llm::{Call, Cancel, Error as LlmError, Prompt, Provider, Script};
use hansei_secrets::Memory;
use hansei_testvault::TestVault;
use jiff::Zoned;
use serde_json::json;
use tempfile::TempDir;

use crate::service::locked;
use crate::{
    Api, BatchSummary, BatchView, DecideResult, FeedbackInput, FileView, Freshness, Layout,
    Options, Secrets, Service, SettingsPatch, TaskInput,
};

const NEXTCLOUD: &str = "IT/Dienste/Nebelhorn/Nextcloud.md";
const SCRIPT: &str = "script";
/// How long a test waits for something that happens in the background.
const PATIENCE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(5);
const SEND_DELAY: Duration = Duration::from_millis(20);
const CONTEXT: i64 = 3;

const SPLIT: Layout = Layout {
    mode: Mode::Split,
    context: CONTEXT,
};
const UNIFIED: Layout = Layout {
    mode: Mode::Unified,
    context: CONTEXT,
};

/// What plays the model in a run.
type Play = dyn Fn(&Cancel, &Prompt, &mut Call) -> Result<String, LlmError> + Send + Sync + 'static;

/// The AI of a service. Both can be changed while the service runs.
struct Brain {
    play: Mutex<Arc<Play>>,
    is_local: AtomicBool,
}

impl Brain {
    fn new(
        play: impl Fn(&Cancel, &Prompt, &mut Call) -> Result<String, LlmError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            play: Mutex::new(Arc::new(play)),
            is_local: AtomicBool::new(true),
        })
    }

    fn swap(
        &self,
        play: impl Fn(&Cancel, &Prompt, &mut Call) -> Result<String, LlmError> + Send + Sync + 'static,
    ) {
        *locked(&self.play) = Arc::new(play);
    }

    /// Makes the providers built from now on count as outside this machine.
    fn leave_machine(&self) {
        self.is_local.store(false, Ordering::SeqCst);
    }

    fn stay_home(&self) {
        self.is_local.store(true, Ordering::SeqCst);
    }

    fn script(self: &Arc<Self>, name: &str) -> Script {
        let brain = Arc::clone(self);
        let script = Script::new(name, move |cancel, prompt, call| {
            let play = Arc::clone(&locked(&brain.play));
            play(cancel, prompt, call)
        });
        if self.is_local.load(Ordering::SeqCst) {
            script
        } else {
            script.external()
        }
    }
}

/// Settings whose only provider is the script.
fn use_script(config: &mut Config) {
    config.providers = vec![script_settings(SCRIPT)];
    SCRIPT.clone_into(&mut config.provider);
}

fn script_settings(name: &str) -> Settings {
    Settings {
        name: name.into(),
        kind: ProviderKind::Other(SCRIPT.into()),
        model: SCRIPT.into(),
        ..Settings::default()
    }
}

/// Options without a network, a keyring or the real data folder.
fn options(data_dir: &Path) -> Options {
    Options {
        data_dir: data_dir.to_owned(),
        lang: "de".into(),
        version: String::new(),
        demo: false,
        update_url: String::new(),
        now: Box::new(Zoned::now),
        providers: Box::new(crate::default_provider),
        keys: Box::new(Memory::default()),
        send_delay: SEND_DELAY,
    }
}

fn scripted(data_dir: &Path, brain: &Arc<Brain>) -> Options {
    let brain = Arc::clone(brain);
    Options {
        providers: Box::new(move |settings, _| {
            let provider: Arc<dyn Provider> = Arc::new(brain.script(&settings.name));
            Ok(provider)
        }),
        ..options(data_dir)
    }
}

/// A running service with what it needs to live; dropping it closes the service.
struct Fixture {
    service: Service,
    vault: TestVault,
    data: TempDir,
    brain: Arc<Brain>,
}

impl Deref for Fixture {
    type Target = Service;

    fn deref(&self) -> &Service {
        &self.service
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.service.close();
    }
}

impl Fixture {
    /// The full path of a note.
    fn path(&self, note: &str) -> PathBuf {
        Path::new(&self.vault.config.vault).join(note)
    }
}

/// Starts a service on a vault; `tweak` changes the options.
fn start(vault: TestVault, brain: Arc<Brain>, tweak: impl FnOnce(&mut Options)) -> Fixture {
    let data = tempfile::tempdir().unwrap();
    let mut options = scripted(data.path(), &brain);
    tweak(&mut options);
    let service = Service::open(vault.config.clone(), options).unwrap();
    Fixture {
        service,
        vault,
        data,
        brain,
    }
}

/// A service whose AI is `brain`, on a fresh vault.
fn open_with(brain: Arc<Brain>) -> Fixture {
    let mut vault = hansei_testvault::new();
    use_script(&mut vault.config);
    start(vault, brain, |_| {})
}

/// A service with the AI that fixes the secret.
fn open() -> Fixture {
    open_with(Brain::new(script_model))
}

/// A model that fixes the secret and, on feedback, the backup line.
fn script_model(_: &Cancel, prompt: &Prompt, call: &mut Call) -> Result<String, LlmError> {
    let (content, _) = call("read_note", json!({"path": NEXTCLOUD}));
    if content.contains("Elbfeuer-2026!") {
        return Err(LlmError::Provider("secret reached the model".into()));
    }
    let mut next = content.replacen(
        "- Passwort: ⟦GEHEIM_1⟧",
        "- Passwort: siehe Vaultwarden: Nextcloud Admin",
        1,
    );
    if prompt.prompt.contains("Borg") {
        next = next.replacen("Restic nach", "Borg nach", 1);
    }

    let edit = json!({
        "path": NEXTCLOUD,
        "content": next,
        "summary": "Secret ersetzt",
        "changes": [{
            "before": "Passwort: ⟦GEHEIM_1⟧",
            "after": "siehe Vaultwarden",
            "reason": "Keine Klartext-Secrets",
            "rule": "Design.md › Secrets",
        }],
    });
    let (out, is_bad) = call("propose_edit", edit);
    if is_bad {
        return Err(LlmError::Provider(out));
    }
    call(
        "finish",
        json!({"title": "Secrets entfernen", "topic": "Secrets",
               "summary": "Ein Passwort ersetzt.", "reply": "Erledigt."}),
    );
    Ok("ok".into())
}

/// Polls until `is_done` says so.
fn eventually(what: &str, mut is_done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(POLL);
    }
}

/// Blocks until the batch has no running AI task.
fn wait(service: &Service, id: &str) -> BatchView {
    let mut view = None;
    eventually("AI task did not finish", || {
        let v = service.batch(id).unwrap();
        let is_over = !v.batch.running && v.batch.status != Status::Working && !v.batch.revising;
        view = Some(v);
        is_over
    });
    view.unwrap()
}

fn task(service: &Service, instruction: &str) -> BatchSummary {
    let input = TaskInput {
        instruction: instruction.into(),
        ..TaskInput::default()
    };
    service.task(input).unwrap()
}

fn comment(batch: &str, text: &str) -> FeedbackInput {
    FeedbackInput {
        batch: batch.into(),
        text: text.into(),
        ..FeedbackInput::default()
    }
}

fn file_view(service: &Service, id: &str, path: &str) -> FileView {
    service.file(id, path, SPLIT, Secrets::Masked).unwrap()
}

fn accept(service: &Service, id: &str, path: &str) -> DecideResult {
    service.decide_file(id, path, Decision::Accepted).unwrap()
}

fn reject(service: &Service, id: &str, path: &str) -> DecideResult {
    service.decide_file(id, path, Decision::Rejected).unwrap()
}

/// The status of the first file of a batch and of the batch itself.
fn status(service: &Service, id: &str) -> (FileStatus, Status) {
    let store = service.store();
    let batch = store.get(id).unwrap();
    (batch.files[0].status, batch.status)
}

fn patched(service: &Service, patch: SettingsPatch) {
    service.set_settings(patch).unwrap();
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|&s| s.to_owned()).collect()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}
