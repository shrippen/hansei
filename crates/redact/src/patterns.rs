//! What a secret looks like. The classes are spelled out in ASCII: `\b`, `\s` and `\d` would
//! also take Unicode, so a token right after an umlaut would be missed.

use std::sync::LazyLock;

use regex::Regex;

/// Text in a pattern that stands for white space inside a class.
const SPACE: &str = r"\t\n\x0c\r ";

fn compile(pattern: &str) -> Regex {
    Regex::new(&pattern.replace("SPACE", SPACE)).expect("fixed pattern")
}

macro_rules! patterns {
    ($($(#[$doc:meta])* $name:ident = $pattern:expr;)*) => {
        $($(#[$doc])* pub static $name: LazyLock<Regex> = LazyLock::new(|| compile($pattern));)*
    };
}

patterns! {
    /// "key: ", "KEY=", `"key": ` or "'key' => "; the value is the rest of the line (see `line_value`).
    KEY_VALUE = r#"(?im)(?:^|[SPACE\-\*\|>"'`(,;])((?:[a-z0-9_]*[_\- ]?)?(?:passwor[dt]|passphrase|kennwort|passwd|pwd|pass|secret|geheimnis|token|api[_\- ]?key|apikey|app[_\- ]?key|client[_\- ]?secret|access[_\- ]?key|private[_\- ]?key|auth[_\- ]?key|webhook[_\- ]?url)[a-z0-9_]*)["'`]?[ \t]*(?:\*\*)?[ \t]*(?:=>|[:=])[ \t]*(?:\*\*)?[ \t]*"#;
    /// "| Passwort | xyz |"
    TABLE = r"(?im)\|[SPACE]*(?:\*\*)?[^|\n]*(?:passwor[dt]|passphrase|kennwort|passwd|pwd|secret|geheimnis|token|api[_\- ]?key|app[_\- ]?key|client[_\- ]?secret|private[_\- ]?key)[^|\n]*?(?:\*\*)?[SPACE]*\|[SPACE]*`?([^|\n`]*?)`?[SPACE]*\|";
    /// What `TABLE` takes for a key, in the head of a column.
    TABLE_KEY = r"(?i)passwor[dt]|passphrase|kennwort|passwd|pwd|secret|geheimnis|token|api[_\- ]?key|app[_\- ]?key|client[_\- ]?secret|private[_\- ]?key";
    /// A list item before the first border of a row: "- | Dienst | Passwort |".
    ROW_ITEM = r"^[SPACE>]*(?:[\-*+]|[0-9]+[.)])[SPACE]+\|";
    /// The line below the head of a table: "|---|:--:|".
    TABLE_RULE = r"^[SPACE>|:\-]*-[SPACE>|:\-]*$";
    /// Known token formats (sk-ant-…, ghp_…, AKIA…).
    TOKEN = r"(?-u:\b)(?:sk-ant-[A-Za-z0-9_\-]{16,}|sk-[A-Za-z0-9]{32,}|gh[pousr]_[A-Za-z0-9]{30,}|glpat-[A-Za-z0-9_\-]{20,}|xox[baprs]-[A-Za-z0-9\-]{10,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_\-]{35}|(?i:AGE-SECRET-KEY-(?:PQ-)?1[A-Z0-9]{20,}))(?-u:\b)";
    JWT = r"(?-u:\b)eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}(?-u:\b)";
    /// <https://user:pass@host>
    URL_CREDS = r"[a-zA-Z][a-zA-Z0-9+.\-]*://[^SPACE:/@]+:([^SPACE@/]+)@";
    /// A private key from BEGIN to END, also of PGP and SSH2. Without END, what looks like the
    /// key: the headers and lines of one Base64 word.
    PEM = r"(?im)-{4,5} ?BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)? ?-{4,5}(?:(?s:.)*?-{4,5} ?END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)? ?-{4,5}|(?:(?:[ \t\r]*\n)+[ \t>]*(?:[A-Z0-9+/]{4,}=*|=[A-Z0-9+/]{4}|(?:Proc-Type|DEK-Info|Version|Comment):[^\n]*)[ \t\r]*$)+)";
    /// The secret part of a PuTTY key file.
    PUTTY = r"(?im)Private-Lines:[ \t]*[0-9]+(?:[ \t\r]*\n[ \t>]*[A-Z0-9+/]+=*[ \t\r]*$)+";
    /// Where a value without quotes ends: " # comment", " | next cell". "abcd #efgh" is one value.
    VALUE_BORDER = r" (?:#(?:[SPACE]|$)|\|(?:[^|]|$))";
    /// Keys that name a setting about a secret, not the secret (…_URL, …_METHOD, …_FILE).
    SETTING_KEY = r"(?i)(?:ur[il]|endpoint|method|type|path|file|dir|name|user|username|mode|length|lifetime|expiry|expires|timeout|header|enabled?|algorithm|provider|scope)$";
    WEBHOOK = r"(?i)webhook";
    /// Values that refer to a secret: ${ENV}, {{name}} (only a name), <…>, [[note]], a
    /// placeholder, "siehe Vaultwarden …", "SSH-Key", or that say there is none: "nein", masks.
    /// `null` counts alone or before the next quoted key: `null, "user": …`.
    /// A word counts only as a whole: "Januar2026!" is a password. So does a variable:
    /// "${DB_PASS:-geheim123}" and "env('DB_PASS', 'geheim123')" hold one.
    /// The markup before it is not part of the value (see `is_reference`).
    REFERENCE = r#"(?ix)^(?:
        \{\{[\p{L}_\x20.:\-]*\}\}$ | <[^>]*>? | \[\[.* | ⟦.*
        | optional\[
        | (?:(?:\$\{[A-Z_][A-Z0-9_.]*(?::?-|:?\?[^}]*)?\} | \$\{\{[^}'"]*\}\})[:/@.,;)*_]*)+(?:[SPACE\x20]|$)
        | (?:\$[A-Z_][A-Z0-9_]*(?:\[[^\]]*\])+ | \$?env(?:\.[A-Z_][A-Z0-9_]*)+
            | \$?env\([\x20]*['"]?[A-Z_][A-Z0-9_]*['"]?(?:,[\x20]*(?:''|""|null|none|false))?[\x20]*\)
          )[,;.:?)*_]*(?:[SPACE\x20]|$)
        | (?:\$[A-Z_][A-Z0-9_]*
            | (?:siehe|see|vaultwarden|bitwarden|keepass(?:xc|dx|2)?|keychain|kwallet|env|ssh|oauth2?|oidc|sso
                |totp|2fa|mfa|hash(?:ed)?|bcrypt|argon2(?:id?)?)(?:[-_]\p{L}+)*
          )(?:[:/] | [,;.?)*_]*(?:[SPACE\x20]|$))
        | (?:n/?a|none|keine?[mnrs]?|leere?[mnrs]?|noch|notwendig|ja/nein|yes/no|true/false|empty|true|false|ja|nein|yes|no|required|erforderlich|optional
            |x+(?:-x+)*|•+|\.\.\.|…|—|-+)[,;.:?)*_]*(?:[SPACE\x20]|$)
        | null[\x20]*,[\x20]*(?:"[^"]*"|'[^']*')[\x20]*(?::|=>)
        | (?:null[\x20,;}\])]*)?$
    )"#;
    /// A placeholder of the `Redactor`.
    PLACEHOLDER = r"⟦GEHEIM_[0-9]+⟧";
}
