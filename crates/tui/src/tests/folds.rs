use hansei_batch::Decision;
use hansei_diff::{Mode, Row, RowKind};
use hansei_service::{Api, FileView, Layout, Secrets};

use super::{Tui, alone};
use crate::diff_view::Drawn;
use crate::model::Model;

fn text(drawn: &Drawn) -> String {
    let lines = drawn.lines.iter().map(ToString::to_string);
    lines.collect::<Vec<_>>().join("\n")
}

/// Three accepted changes of one line each.
fn folded_file() -> FileView {
    let tui = Tui::review();
    let layout = Layout {
        mode: Mode::Split,
        context: 3,
    };
    let (batch, path) = tui.place();
    let mut file = tui
        .service
        .file(&batch, &path, layout, Secrets::Masked)
        .unwrap();
    let mut hunk = file.hunks.remove(0);
    hunk.state = Decision::Accepted;
    (hunk.folded, hunk.feedback) = (true, 0);
    (hunk.heading, hunk.reason, hunk.rule) = (String::new(), String::new(), String::new());
    file.hunks = vec![hunk; 3];
    file.hunks[1].feedback = 2; // seen in the shared header
    file.rows.clear();
    for at in 0..3 {
        for kind in [RowKind::Hunk, RowKind::Insert] {
            file.rows.push(Row {
                kind,
                hunk: at,
                new_no: usize::try_from(at).unwrap() + 1,
                ..Row::default()
            });
        }
    }
    file.folds = vec![vec![], vec![0], vec![0, 1], vec![1], vec![1, 2], vec![2]];
    file
}

/// Folded neighbours share one header; the change you stand on is always open.
#[test]
fn folded_neighbours() {
    let file = folded_file();
    let mut model: Model = alone();
    model.hunk = 2;
    let drawn = model.draw_file(&file, 80);
    let out = text(&drawn);
    assert!(out.contains("Änderungen 1–2/3 · ◆2"), "{out}");
    assert!(out.contains("Änderung 3/3"), "{out}");
    assert_eq!(drawn.lines.len(), 3, "{out}");
    assert_eq!(drawn.heads, [Some(0), None, Some(1)]);

    model.hunk = 1;
    let drawn = model.draw_file(&file, 80);
    assert_eq!(drawn.lines.len(), 4, "{}", text(&drawn));
}
