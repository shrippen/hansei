use std::io;

/// Why a call failed. The texts are shown to people.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Another Hansei process already owns the data folder (usually the daemon).
    #[error("service: another Hansei process is running")]
    Busy,
    /// The service is shutting down.
    #[error("service: Hansei is shutting down")]
    Closed,
    /// The path is not part of the batch.
    #[error("service: file is not part of this batch")]
    NoFile,
    /// The change does not exist in the current version.
    #[error("service: change not found in the current version")]
    NoHunk,
    /// The AI is still working on the batch.
    #[error("service: the AI is still working on this batch")]
    Running,
    /// Anything else, in the language of the user.
    #[error("{0}")]
    Text(String),
    #[error(transparent)]
    Batch(#[from] hansei_batch::Error),
    #[error(transparent)]
    Config(#[from] hansei_config::Error),
    #[error(transparent)]
    Journal(#[from] hansei_journal::Error),
    #[error(transparent)]
    Keys(#[from] hansei_secrets::Error),
    #[error(transparent)]
    Stats(#[from] hansei_stats::Error),
    #[error(transparent)]
    Vault(#[from] hansei_vault::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Error {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }
}
