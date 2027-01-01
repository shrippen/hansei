use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs;

use hansei_config::{Rulebook, Style};
use serde_json::json;

use super::*;
use crate::ProviderView;

const BROKEN: &str = "vault: [kaputt";

/// Sets every setting a front end can change to a value that is not the default. A new field
/// without a value here does not compile.
fn full_patch() -> SettingsPatch {
    SettingsPatch {
        allow: Some(owned(&["IT", "Projekte"])),
        block: Some(owned(&["Archiv", "Tagebuch"])),
        local_only: Some(owned(&["Projekte"])),
        provider: Some("zweiter".into()),
        providers: Some(vec![ProviderView {
            name: "zweiter".into(),
            kind: ProviderKind::OpenAi,
            model: "m".into(),
            base_url: "http://localhost:1/v1".into(),
            fallback: "f".into(),
            local: true,
            price_in: 1.0,
            price_out: 2.0,
            currency: "EUR".into(),
            ..ProviderView::default()
        }]),
        style: Some(Style::Kante),
        codenames: Some(BTreeMap::from([("ALT".into(), "Neu".into())])),
        required: Some(BTreeMap::from([("IT".into(), owned(&["Gerät"]))])),
        review_days: Some(42),
        month_limit: Some(12.5),
        update_check: Some(false),
        rulebooks: Some(vec![Rulebook {
            folder: "IT".into(),
            files: Some(owned(&["IT/Design.md"])),
        }]),
    }
}

/// The patch changes the value, and it comes back.
#[track_caller]
fn kept<T: PartialEq + Debug>(name: &str, patch: Option<T>, before: &T, after: &T) {
    let want = patch.unwrap_or_else(|| panic!("{name}: full_patch has no value"));
    assert!(*before != want, "{name}: full_patch does not change it");
    assert_eq!(*after, want, "{name}");
}

fn saved(s: &Service) -> Config {
    Config::load(s.config().path()).unwrap()
}

/// Every field of the patch reaches the file and comes back. A field that saving forgets
/// fails here.
#[test]
fn set_settings_keeps_every_field() {
    let s = open();
    let before = s.settings().unwrap();
    s.config().save().unwrap();
    s.set_settings(full_patch()).unwrap();
    s.replace_config(saved(&s)); // what counts is the file, not the copy in memory
    let after = s.settings().unwrap();

    // No `..`: a new field of the patch must be compared here.
    let SettingsPatch {
        allow,
        block,
        local_only,
        provider,
        providers,
        style,
        codenames,
        required,
        review_days,
        month_limit,
        update_check,
        rulebooks,
    } = full_patch();
    kept("allow", allow, &before.allow, &after.allow);
    kept("block", block, &before.block, &after.block);
    kept(
        "local_only",
        local_only,
        &before.local_only,
        &after.local_only,
    );
    kept("provider", provider, &before.provider, &after.provider);
    kept("style", style, &before.style, &after.style);
    kept("codenames", codenames, &before.codenames, &after.codenames);
    kept("required", required, &before.required, &after.required);
    let days = review_days;
    kept("review_days", days, &before.review_days, &after.review_days);
    kept(
        "month_limit",
        month_limit,
        &before.month_limit,
        &after.month_limit,
    );
    let check = update_check;
    kept(
        "update_check",
        check,
        &before.update_check,
        &after.update_check,
    );
    kept("rulebooks", rulebooks, &before.rulebooks, &after.rulebooks);

    // The view adds the state of the key.
    let want = providers.unwrap();
    assert_eq!(after.providers.len(), 1, "{:?}", after.providers);
    let mut got = after.providers[0].clone();
    (got.has_key, got.is_default) = (false, false);
    assert_eq!(got, want[0], "providers");
}

/// What the patch leaves out stays as the file has it, also what no front end can change.
#[test]
fn set_settings_keeps_the_rest() {
    let s = open();
    let mut config = Config::clone(&s.config());
    config.import_queue = "/nowhere/queue".into();
    config.max_turns = 7;
    config.save().unwrap();
    s.set_settings(SettingsPatch {
        review_days: Some(42),
        ..SettingsPatch::default()
    })
    .unwrap();

    let saved = saved(&s);
    assert!(
        saved.import_queue == "/nowhere/queue"
            && saved.max_turns == 7
            && saved.checks.review_field == "letzte Prüfung"
            && saved.allow == ["IT"],
        "changed beside the patch: {saved:?}"
    );
}

/// A rejected change leaves file and running service alone.
#[test]
fn set_settings_rejects_bad_values() {
    let s = open();
    s.config().save().unwrap();
    // An unknown style does not even become a patch.
    let style = serde_json::from_value::<SettingsPatch>(json!({"style": "bunt"}));
    assert!(style.is_err(), "style: no error");
    let none = SettingsPatch::default();
    let model = ProviderView {
        name: SCRIPT.into(),
        kind: ProviderKind::Other(SCRIPT.into()),
        ..ProviderView::default()
    };
    let cases = [
        (
            "provider",
            SettingsPatch {
                provider: Some("fehlt".into()),
                ..none.clone()
            },
        ),
        (
            "limit",
            SettingsPatch {
                month_limit: Some(-1.0),
                ..none.clone()
            },
        ),
        (
            "model",
            SettingsPatch {
                providers: Some(vec![model]),
                ..none
            },
        ),
    ];
    for (name, patch) in cases {
        assert!(s.set_settings(patch).is_err(), "{name}: no error");
    }

    let (saved, running) = (saved(&s), s.config());
    assert!(
        saved.style == Style::System
            && running.style == Style::System
            && running.provider == SCRIPT
            && running.providers[0].model == SCRIPT,
        "changed: {running:?}"
    );
}

/// A settings file that cannot be read is not overwritten with the values in memory.
#[test]
fn set_settings_keeps_broken_file() {
    let s = open();
    let path = s.config().path().to_owned();
    fs::write(&path, BROKEN).unwrap();
    let patch = SettingsPatch {
        review_days: Some(42),
        ..SettingsPatch::default()
    };
    assert!(s.set_settings(patch).is_err(), "no error for a broken file");
    assert_eq!(read(&path), BROKEN);
}
