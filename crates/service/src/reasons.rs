use hansei_i18n as i18n;

use crate::ReasonView;

/// Where a quick reason is offered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offered {
    Reject,
    Feedback,
    Both,
}

/// The only list of quick reasons: one key or click instead of a typed sentence. The code is
/// stored with a message and given to the AI; its label is `reason.<code>` in the texts.
pub(crate) const REASONS: [(&str, Offered); 7] = [
    ("wrong-fact", Offered::Both),
    ("unneeded", Offered::Reject),
    ("too-long", Offered::Both),
    ("rulebook", Offered::Both),
    ("style", Offered::Reject),
    ("later", Offered::Reject),
    ("question", Offered::Feedback),
];

/// The list with its labels, in the order to show.
pub fn reason_views(lang: &str) -> Vec<ReasonView> {
    REASONS
        .iter()
        .map(|&(code, offered)| ReasonView {
            code: code.to_owned(),
            label: i18n::t(lang, &format!("reason.{code}"), &[]),
            reject: offered != Offered::Feedback,
            feedback: offered != Offered::Reject,
        })
        .collect()
}
