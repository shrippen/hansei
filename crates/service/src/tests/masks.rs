use hansei_diff::{Row, Seg};

use crate::masks::{DEFAULT_LAYOUT, compared};

const KEY: &str = "-----BEGIN RSA PRIVATE KEY-----\nMIIEaaa\nMIIEbbb\nMIIEccc\n\
                   -----END RSA PRIVATE KEY-----";

fn text(segs: &[Seg]) -> String {
    segs.iter().map(|seg| seg.text.as_str()).collect()
}

/// A hidden key keeps its lines: otherwise the rows below show the wrong lines and the end
/// of the key stays readable.
#[test]
fn rows_around_a_key() {
    for lead in ["", "private_key: RSA "] {
        let note = format!("# N\n{lead}{KEY}\nt1\nt2\nt3\nt4\nt5\nt6");

        let rows = compared(&note, &note.replace("# N", "# N2"), DEFAULT_LAYOUT);
        assert!(!format!("{rows:?}").contains("MIIE"), "{rows:?}");

        let rows = compared(&note, &note.replace("t2", "t2x"), DEFAULT_LAYOUT);
        let is_changed = |row: &&Row| text(&row.old) != text(&row.new);
        let changed: Vec<_> = rows.iter().filter(is_changed).collect();
        let shown: Vec<_> = changed
            .iter()
            .map(|row| (text(&row.old), text(&row.new)))
            .collect();
        assert_eq!(shown, [("t2".to_owned(), "t2x".to_owned())], "{rows:?}");
    }
}

/// The last line of the key is a value of its own and goes on behind it.
#[test]
fn rows_below_a_joined_secret() {
    let key = "private_key: RSA -----BEGIN RSA PRIVATE KEY-----\nMIIEaaa\n\
               token: MIIEccc -----END RSA PRIVATE KEY----- (old)";
    let note = format!("# N\n{key}\nt1\nt2\nt3\nPasswort: geheim123");
    let rows = compared(&note, &note.replace("t2", "t2x"), DEFAULT_LAYOUT);
    let lines = rows.iter().filter(|row| row.new_no > 0);
    let shown: Vec<String> = lines.map(|row| text(&row.new)).collect();
    assert_eq!(
        shown[shown.len() - 4..],
        ["t1", "t2x", "t3", "Passwort: •••••••••"]
    );
}
