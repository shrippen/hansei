//! The bridge between the blocking core and the async HTTP clients: one small runtime per
//! run, which ends at once when the run is stopped.

use std::future::Future;
use std::time::Duration;

use tokio::runtime::Builder;
use tokio_util::sync::CancellationToken;

use crate::Error;

/// Stops a run from another thread, by hand or after a time.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    token: CancellationToken,
    timeout: Option<Duration>,
}

impl Cancel {
    /// A run that may take at most this long.
    #[must_use]
    pub fn after(timeout: Duration) -> Self {
        Self {
            timeout: Some(timeout),
            ..Self::default()
        }
    }

    pub fn cancel(&self) {
        self.token.cancel();
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Runs `work` on this thread until it ends, is stopped or takes too long.
    pub(crate) fn block_on<T>(
        &self,
        work: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Error> {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| Error::Provider(e.to_string()))?;
        let result = runtime.block_on(async {
            tokio::select! {
                biased;
                () = self.token.cancelled() => Err(Error::Cancelled),
                () = expire(self.timeout) => {
                    Err(Error::Timeout(self.timeout.unwrap_or_default().as_secs()))
                }
                result = work => result,
            }
        });
        // Does not wait for a thread that still looks up a name.
        runtime.shutdown_background();
        result
    }
}

async fn expire(timeout: Option<Duration>) {
    match timeout {
        Some(timeout) => tokio::time::sleep(timeout).await,
        None => std::future::pending().await,
    }
}
