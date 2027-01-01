use std::collections::HashSet;

use super::*;

#[test]
fn every_key_has_both_languages() {
    let mut seen = HashSet::new();
    for (key, de, en) in CATALOG {
        assert!(seen.insert(key), "{key} twice");
        assert!(!de.is_empty() && !en.is_empty(), "{key}");
        assert_eq!(
            de.matches(PLACEHOLDER).count(),
            en.matches(PLACEHOLDER).count(),
            "{key}"
        );
    }
}

#[test]
fn fills_in_order() {
    assert_eq!(
        t("de", "newVersion", &[&2, &"a {}", &3]),
        "v2 · a {}: 3 Änderungen"
    );
    assert_eq!(t("en", "written", &[&"A.md"]), "A.md written to the vault");
}

#[test]
fn wrong_number_of_arguments() {
    assert_eq!(t("en", "written", &[]), "{} written to the vault");
    assert_eq!(t("en", "codenameReason", &[&"a"]), "a is now called {}.");
    assert_eq!(t("en", "ruleTitle", &[&1]), "Rule from feedback");
}

#[test]
fn unknown_key_is_returned() {
    assert_eq!(t("de", "nope", &[&1]), "nope");
}

#[test]
fn configured_language_wins() {
    assert_eq!(lang("de_DE.UTF-8"), "de");
    assert_eq!(lang("EN"), "en");
}
