use super::*;

fn found(text: &str) -> Vec<&str> {
    find(text)
        .into_iter()
        .map(|m| &text[m.start..m.end])
        .collect()
}

#[test]
fn finds_key_values() {
    for (line, want) in [
        ("- Passwort: geheim123", true),
        ("APP_KEY=base64:abcdefghijkl", true),
        ("| Admin-Passwort | Elbfeuer-2026! |", true),
        ("| Passwort | siehe Vaultwarden |", false),
        ("| Passwort | Wird beim Setup gesetzt |", false),
        ("**Passwort:** Elbfeuer-2026!", true),
        ("- Passwort: siehe Vaultwarden: Nextcloud", false),
        ("- APP_KEY=${APP_KEY}", false),
        ("Token: <aus Gitea>", false),
        ("password: ****", false),
        ("db_password: \"hunter2hunter2\"", true),
        ("Kein Geheimnis hier, nur Text über Passwörter.", false),
    ] {
        assert_eq!(!find(line).is_empty(), want, "{line:?}: {:?}", found(line));
    }
}

#[test]
fn finds_formats() {
    let text = "key sk-ant-api03-abcdefghijklmnopqrstuvwx and https://admin:s3cretpw@nas.local/share\n\
                -----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----";
    let values = found(text);
    assert_eq!(values.len(), 3, "{values:?}");
    assert_eq!(values[1], "s3cretpw");
}

/// The value of the first line and the key overlap; nothing of either may be left.
#[test]
fn hides_a_key_that_starts_behind_text() {
    let text = "private_key: RSA -----BEGIN RSA PRIVATE KEY-----\nMIIEabc\n\
                -----END RSA PRIVATE KEY----- (old)";
    let hidden = mask(text);
    assert!(!hidden.contains("MIIEabc"), "{hidden}");
    assert!(hidden.starts_with("private_key: •") && hidden.ends_with("• (old)"));

    let redactor = Redactor::default();
    let sent = redactor.redact(text);
    assert_eq!(sent, "private_key: ⟦GEHEIM_1⟧ (old)");
    assert_eq!(redactor.restore(&sent), text);
}

#[test]
fn finds_private_keys() {
    for key in [
        "-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\nMIIEdef==", // the end is cut off
        "-----BEGIN RSA PRIVATE KEY-----\r\nMIIEabc\r\nMIIEdef",
        "-----BEGIN RSA PRIVATE KEY-----\nDEK-Info: AES-128-CBC,00\n\nMIIEabc",
        "-----BEGIN PGP PRIVATE KEY BLOCK-----\n\nlQOYabc\n=ab12\n-----END PGP PRIVATE KEY BLOCK-----",
        "---- BEGIN SSH2 ENCRYPTED PRIVATE KEY ----\nP2/abc\n---- END SSH2 ENCRYPTED PRIVATE KEY ----",
        "-----begin private key-----\nMIIEabc\n-----end private key-----",
        "Private-Lines: 2\r\nAAAAabc\r\nAAAAdef=",
        "AGE-SECRET-KEY-1QYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQ",
    ] {
        let text = format!("# Key\n{key}\nEin Satz danach.\nPrivate-MAC: 1");
        assert_eq!(found(&text), [key]);
    }
    let prose = "Die Datei beginnt mit -----BEGIN PRIVATE KEY----- und mehr.\nEin Satz.";
    assert!(found(prose).is_empty(), "no key follows");
}

#[test]
fn redacts_line_by_line() {
    let redactor = Redactor::new();
    let text = "a\n-----BEGIN PRIVATE KEY-----\nMIIEabc\n-----END PRIVATE KEY----- b\nc";
    let lines = redactor.redact_lines(text);
    assert_eq!(
        lines,
        ["a", "⟦GEHEIM_1⟧", "⟦GEHEIM_1⟧", "⟦GEHEIM_1⟧ b", "c"]
    );
}

/// The whole text hides the password in the address, the line alone the whole cell.
#[test]
fn restores_a_line_hidden_twice() {
    let redactor = Redactor::new();
    let text = "| Passwort |\n| Token | https://u:geheim99@h |";
    let lines = redactor.redact_lines(text);
    assert!(!lines[1].contains("geheim99"), "{}", lines[1]);
    assert_eq!(redactor.restore(&lines.join("\n")), text);
}

/// A password may begin like a word that refers to one.
#[test]
fn tells_secrets_from_references() {
    for value in [
        "Januar2026!",
        "notgeheim1",
        "ssh4ever!",
        "env1ronment",
        "Seeadler7",
        "xylophon9",
        "-abc123",
        "*abc123",
        "$geheim1!",
        "none!1234",
        "no-way-jose",
    ] {
        assert_eq!(found(&format!("Passwort: {value}")), [value]);
        assert_eq!(found(&format!("| Passwort | {value} |")), [value]);
    }
    for value in [
        "siehe Vaultwarden",
        "**siehe Vaultwarden**",
        "Vaultwarden/Netz",
        "Vaultwarden-Eintrag",
        "SSH-Key",
        "env:DB_PASS",
        "$DB_PASS",
        "none",
        "keins, nur lokal",
        "nein.",
        "xxxx-xxxx",
        "-----",
        "n/a (SSO)",
        "keine",
        "**keine**",
        "keine Angabe",
        "keinen",
        "noch offen",
        "noch nicht gesetzt",
        "notwendig",
        "leeres Feld",
        "ja/nein",
        "none?",
        "env('DB_PASSWORD')",
        "env.DB_PASSWORD",
        "$env.DB_PASS",
        "$config['token']",
        "Optional[str] = None",
        "siehe_oben",
        "KeePass2",
        "KeePassDX",
        "true",
    ] {
        let line = format!("Passwort: {value}");
        assert!(find(&line).is_empty(), "{line:?}: {:?}", found(&line));
    }
}

/// What is no secret must not hide the one behind it.
#[test]
fn finds_the_second_secret() {
    assert_eq!(found("Passwort: none, Token: geheim123"), ["geheim123"]);
    assert_eq!(
        found("token_url: https://a.b, password: geheim123"),
        ["geheim123"]
    );
    assert_eq!(found("token_url: password=geheim123"), ["geheim123"]);
    let comment = "Passwort: geheim123 # Token: abcd5678";
    assert_eq!(found(comment), ["geheim123", "abcd5678"]);
    let table = "| Notiz | altes Passwort |\n| Passwort | Elbfeuer-2026! |";
    assert_eq!(found(table), ["Elbfeuer-2026!"]);
}

/// A reference counts only if nothing else follows it.
#[test]
fn finds_secrets_behind_references() {
    for value in [
        "_ssh_geheim",
        "*ssh*geheim",
        "env.Geheim2026!",
        "env('DB_PASSWORD', 'geheim123')",
        "$Pa[ss]w0rd",
        "${DB_PASSWORD:-geheim123}",
        "${DB_PASSWORD-geheim123}",
        "${DB_PASSWORD}geheim123",
        "${{ secrets.DB || 'geheim123' }}",
        "null Bock2026!",
    ] {
        assert_eq!(found(&format!("Passwort: {value}")), [value]);
    }
    for value in [
        "_siehe Vaultwarden_",
        "_keine_",
        "*keine*, nur lokal",
        "__siehe_oben__",
        "${DB_PASSWORD}",
        "${DB_PASSWORD:-}",
        "${DB_PASSWORD:?fehlt noch}",
        "${DB_USER}:${DB_PASSWORD}",
        "${{ secrets.DB_PASSWORD }}",
        "env('DB_PASSWORD', '')",
        "null",
        "null,",
    ] {
        let line = format!("Passwort: {value}");
        assert!(find(&line).is_empty(), "{line:?}: {:?}", found(&line));
    }
}

/// Nothing of a value may stay behind a quote or a hash inside it.
#[test]
fn hides_the_whole_value() {
    for (line, want) in [
        (r#"Passwort: "abcd"efgh12"#, r#"abcd"efgh12"#),
        (r#"Passwort: "abcd\"efgh12", neu"#, r#"abcd\"efgh12"#),
        (r#"Passwort: "abcd # efgh12" # alt"#, "abcd # efgh12"),
        (r#""password": "ab\" cdefgh12","#, r#"ab\" cdefgh12"#),
        ("Passwort: abcd #efgh12", "abcd #efgh12"),
        ("Passwort: abcd1234 # alt", "abcd1234"),
        ("Passwort: abcd1234 #", "abcd1234"),
    ] {
        assert_eq!(found(line), [want], "{line}");
    }
}

#[test]
fn finds_quoted_keys() {
    for line in [
        r#"  "password": "geheim123","#,
        r#"{"user": "nc", "db_password":"geheim123"}"#,
        "'password' => 'geheim123',",
        "`API_KEY`: geheim123",
    ] {
        assert_eq!(found(line), ["geheim123"], "{line}");
    }
    for line in [
        r#""password": null,"#,
        r#""token": {"#,
        r#""token_url": "https://a.b""#,
        "'password' => env('DB_PASSWORD'),",
    ] {
        assert!(find(line).is_empty(), "{line}: {:?}", found(line));
    }
}

/// JSON in one line: a value must not take the next key with it, nor `null` hide the rest.
#[test]
fn tells_the_keys_of_a_line_apart() {
    for (line, want) in [
        (
            r#"{"password": "geheim12\\", "token": "geheim999"}"#,
            vec![r"geheim12\\", "geheim999"],
        ),
        (
            r#"{"password": "geheim\\\", 12", "token": "geheim999"}"#,
            vec![r#"geheim\\\", 12"#, "geheim999"],
        ),
        (r#"{"password": null, "user": "arian"}"#, vec![]),
        (r#"{"password": null , "user": "arian"}"#, vec![]),
        (r#"{"user": "arian", "password": null }"#, vec![]),
        ("['password' => null, 'user' => 'arian']", vec![]),
        (
            r#"{"password": null, "token": "geheim999"}"#,
            vec!["geheim999"],
        ),
        (
            r#"Passwort: null, "Bock2026!""#,
            vec![r#"null, "Bock2026!""#],
        ),
    ] {
        assert_eq!(found(line), want, "{line}");
    }
}

/// The head of a table names what its columns hold.
#[test]
fn finds_secrets_in_a_column() {
    let text = "| Dienst | Notiz | Passwort |\n|---|---|:---:|\n\
                | Nextcloud | lokal | geheim123 |\n| Immich | alt | siehe Vaultwarden |\n\
                | [[Gitea\\|Git]] | neu | `Elbfeuer-2026!` |\n\n| Kein | mehr | Kopf456 |";
    assert_eq!(found(text), ["geheim123", "Elbfeuer-2026!"]);

    let bare = "> Dienst | Token\n> --- | ---\n> Gitea | geheim123>\nEin Satz.";
    assert_eq!(found(bare), ["geheim123>"]);

    let names = "| Dienst | Token-URL |\n|---|---|\n| Gitea | https://a.b/token |";
    assert!(find(names).is_empty(), "{:?}", found(names));

    for rows in [
        "| - | - |\n| Immich | geheim123 |",
        "|---|---|\n| Immich | geheim123 |",
    ] {
        let text = format!("| Dienst | Passwort |\n|---|---|\n{rows}");
        assert_eq!(found(&text), ["geheim123"], "{text}");
    }
    let item = "- | Dienst | Passwort |\n  |---|---|\n  | Immich | geheim123 |";
    assert_eq!(found(item), ["geheim123"]);

    let open = "- | Dienst | Passwort\n  |---|---|\n  | Immich | geheim123 |";
    assert_eq!(found(open), ["geheim123"]);

    // Before a row a dash may be a list item or a cell: both readings count.
    for row in ["- | Gitea | geheim456 |", "- | Gitea | geheim456"] {
        let text = format!("{item}\n{row}");
        let hidden = mask(&text);
        assert!(!hidden.contains("geheim"), "{hidden}");
    }

    // Without outer borders a dash may be the first cell, of a row or of the head.
    for text in [
        "Dienst | Nutzer | Passwort\n--- | --- | ---\n- | admin | geheim123",
        "- | Passwort\n--- | ---\nImmich | geheim123",
    ] {
        assert!(found(text).contains(&"geheim123"), "{text}");
    }

    for row in [
        "| Passwort | Token | geheim123 |",
        "| Passwort | Token | Admin-Passwort | geheim123 |",
    ] {
        assert!(!mask(row).contains("geheim123"), "{}", mask(row));
    }
}

/// One line with very many keys, e.g. a pasted configuration, must not stall the check.
#[test]
fn a_long_line_is_quick() {
    for (part, count) in [("token_url: a, ", 8_000), ("Passwort: none, ", 64_000)] {
        let text = part.repeat(count);
        let start = std::time::Instant::now();
        assert!(find(&text).is_empty());
        assert!(
            start.elapsed().as_secs() < 10,
            "{part}: {:?}",
            start.elapsed()
        );
    }
}

/// A word border is ASCII: an umlaut right before a token must not hide it.
#[test]
fn finds_a_token_after_an_umlaut() {
    assert_eq!(
        found("Schlüsselüsk-ant-api03-abcdefghijklmnopqrstuvwx"),
        ["sk-ant-api03-abcdefghijklmnopqrstuvwx"]
    );
}

#[test]
fn masks() {
    assert_eq!(mask("- Passwort: geheim123"), "- Passwort: •••••••••");
    assert_eq!(mask("Passwort: größe-€1"), "Passwort: ••••••••");
}

#[test]
fn redacts_and_restores() {
    let redactor = Redactor::new();
    let text = "Passwort: geheim123\nnochmal Passwort: geheim123\nToken: abcdefgh99";
    let redacted = redactor.redact(text);
    assert!(
        !redacted.contains("geheim123") && !redacted.contains("abcdefgh99"),
        "leaked: {redacted}"
    );
    assert_eq!(redactor.count(), 2);
    assert_eq!(redacted.matches("⟦GEHEIM_1⟧").count(), 2, "{redacted}");
    assert_eq!(redactor.restore(&redacted), text);
    assert!(redactor.has_unknown("x ⟦GEHEIM_9⟧"));
    assert!(!redactor.has_unknown("x ⟦GEHEIM_1⟧"));
}

#[test]
fn takes_the_value_to_the_end_of_the_line() {
    let masked = mask("MAIL_SMTP_PWD=abcd einn nzyk mkcv ozx");
    assert!(
        !masked.contains("einn") && !masked.contains("ozx"),
        "{masked}"
    );
    let masked = mask("EMAIL_HOST_PASSWORD = 'hunter2hunter2'    # password");
    assert!(
        masked.ends_with("# password") && !masked.contains("hunter2"),
        "{masked}"
    );
}

#[test]
fn an_empty_value_does_not_take_the_next_line() {
    let text = "DB_PASSWD=\nport: 5432\nNEXTAUTH_SECRET_VALUE=\nDB_USER=kaizoku";
    assert!(find(text).is_empty(), "{:?}", found(text));
}

#[test]
fn url_credentials() {
    assert!(find("DATABASE_URL: postgresql://${DB_USER}:${DB_PASSWORD}@db:5432/x").is_empty());
    assert_eq!(
        found("DATABASE_URL: mysql://umami:s3cretpass@db/umami"),
        ["s3cretpass"]
    );
}

#[test]
fn setting_keys_are_no_secrets() {
    for line in [
        "token_endpoint_auth_method: client_secret_post",
        "OIDC_TOKEN_URI=https://auth.example.test/application/o/token/",
        "token_url = https://auth.example.test/token",
        "PASSWORD_FILE=/run/secrets/db_password",
        "SECRET_KEY_LENGTH=64",
    ] {
        assert!(find(line).is_empty(), "{line:?}: {:?}", found(line));
    }
    assert_eq!(
        find("DISCORD_WEBHOOK_URL=https://discord.example.test/api/webhooks/123/abcdef").len(),
        1
    );
}

/// A template's placeholder is no secret; the AI has to see it to replace it.
#[test]
fn template_placeholders() {
    for text in [
        "Token: {{token}}",
        "| Passwort | {{passwort}} |",
        "Token: {{ date:YYYY-MM }}",
    ] {
        assert!(find(text).is_empty(), "{text}: {:?}", found(text));
    }
    for text in [
        "Token: {{a}}geheim123",
        "password: {{ db_pass|default('hunter22') }}",
        "token: {{ 'hunter22' }}",
        "token: {{hunter22}}",
        "postgres://u:{{x|d('hunter22')}}@h/db",
    ] {
        assert!(!find(text).is_empty(), "{text}: the secret is missed");
    }
}

/// The finds in many generated notes (`testdata/golden.json`).
/// They come from the Go version, plus values that only begin like a reference (`x1234`).
#[test]
fn golden() {
    type Found = (usize, usize, String);
    let cases: Vec<(String, Vec<Found>)> =
        serde_json::from_str(include_str!("../testdata/golden.json")).unwrap();
    assert!(cases.len() > 100);
    for (text, want) in cases {
        let got: Vec<_> = find(&text)
            .into_iter()
            .map(|m| (m.start, m.end, m.kind.as_str().to_owned()))
            .collect();
        assert_eq!(got, want, "{text:?}");
    }
}
