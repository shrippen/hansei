use super::*;
use crate::reasons::{REASONS, reason_views};

/// Every quick reason has a label in both languages and a place where it is offered.
#[test]
fn reasons() {
    for lang in ["de", "en"] {
        for r in reason_views(lang) {
            assert!(
                !r.label.starts_with("reason.") && !r.label.is_empty(),
                "{}: no {lang} label",
                r.code
            );
            assert!(r.reject || r.feedback, "{} is offered nowhere", r.code);
        }
    }
    let s = open();
    let st = s.status().unwrap();
    assert_eq!(st.reasons.len(), REASONS.len());
}
