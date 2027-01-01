use std::thread;
use std::time::{Duration, Instant};

use hansei_batch::Status;
use hansei_service::{Api, TaskInput};

use super::*;

/// The demo can be prepared in both languages and its AI proposes something.
#[test]
fn prepares_and_plays() {
    let dir = tempfile::tempdir().unwrap();
    for lang in ["de", "en"] {
        let dir = dir.path().join(format!("{MARKER}-{lang}"));
        prepare(&dir, lang).unwrap();
        let world = World::load().unwrap();
        let (all, done) = (
            world.batches.len(),
            world.batches.iter().filter(|b| b.done).count(),
        );
        let service = open(&dir, lang, world).unwrap();
        let batches = service.batches().unwrap();
        assert_eq!(batches.len(), all);
        let finished = batches.iter().filter(|b| b.status == Status::Done);
        assert_eq!(finished.count(), done);

        let task = TaskInput {
            instruction: "Passwörter durch Verweise ersetzen".into(),
            ..TaskInput::default()
        };
        let id = service.task(task).unwrap().id;
        let deadline = Instant::now() + Duration::from_secs(30);
        let batch = loop {
            let batch = service.batch(&id).unwrap().batch;
            if !batch.running && batch.status != Status::Working {
                break batch;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(batch.status, Status::Review, "{}", batch.error);
        assert!(batch.counts.files > 0);
        service.close();
    }
}

#[test]
fn spares_other_folders() {
    let dir = tempfile::tempdir().unwrap();
    assert!(prepare(dir.path(), "de").is_err());
    assert!(dir.path().exists());
}
