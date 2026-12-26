//! Structured error types for nmc.
//!
//! Commands generally return [`anyhow::Result`]; this enum captures the handful
//! of failures that callers want to distinguish. Errors carry enough context
//! (the HTTP method, URL and status) to be actionable on their own.

/// Convenience alias used throughout the crate.
pub type Result<T> = anyhow::Result<T>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "no nmc project manifest found at the nearest project root (looked for {manifest} from {start} upward); run `nmc init` to create one"
    )]
    ProjectNotFound { manifest: String, start: String },

    #[error(
        "no lock file found at the nearest project root (looked for {lock} from {start} upward); run `nmc lock` to create one"
    )]
    LockNotFound { lock: String, start: String },

    #[error("{lock} does not match {manifest}; run `nmc lock` to regenerate it")]
    StaleLock { lock: String, manifest: String },

    #[error("{method} {url} failed with HTTP {status}: {message}")]
    Api {
        method: &'static str,
        url: String,
        status: u16,
        message: String,
    },

    #[error("the NexusMods GraphQL API rejected the `{operation}` query: {message}")]
    GraphQl { operation: String, message: String },

    #[error("not found: {0}")]
    NotFound(String),

    #[error(
        "this operation requires a NexusMods Premium membership: the API only returns download links to premium users"
    )]
    PremiumRequired,

    #[error(
        "cannot download: NexusMods only hands out direct download links to premium members. Provide a premium API key with `nmc config set-key <KEY>`, or a session cookie via the {env} environment variable or `nmc config set-cookie <COOKIE>` to download with a free account"
    )]
    MissingCookies { env: &'static str },

    #[error(
        "cannot download: the configured API key does not belong to a premium member, and no session cookie is set. Provide a session cookie via the {env} environment variable or `nmc config set-cookie <COOKIE>` to download with a free account"
    )]
    NotPremium { env: &'static str },

    #[error("unsupported archive format: {0}")]
    UnsupportedArchive(String),
}

impl Error {
    /// Whether an error is the manifest/lock digest mismatch, which callers
    /// may resolve by regenerating the lock (for example `download --relock`).
    pub fn is_stale_lock(error: &anyhow::Error) -> bool {
        matches!(error.downcast_ref::<Self>(), Some(Self::StaleLock { .. }))
    }
}
