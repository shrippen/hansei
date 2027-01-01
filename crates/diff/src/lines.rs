//! Splitting a text into lines and joining them again.

/// Whether a text ends with a newline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Ending {
    Newline,
    Bare,
}

/// Lines without their terminators; CRLF counts as LF.
pub(crate) fn split_lines(text: &str) -> (Vec<String>, Ending) {
    if text.is_empty() {
        return (Vec::new(), Ending::Bare);
    }

    let text = text.replace("\r\n", "\n");
    let (body, ending) = match text.strip_suffix('\n') {
        Some(body) => (body, Ending::Newline),
        None => (text.as_str(), Ending::Bare),
    };
    (body.split('\n').map(String::from).collect(), ending)
}

pub(crate) fn join_lines(lines: &[String], ending: Ending) -> String {
    if lines.is_empty() {
        return String::new();
    }

    let mut out = lines.join("\n");
    if ending == Ending::Newline {
        out.push('\n');
    }
    out
}
