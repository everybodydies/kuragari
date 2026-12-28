/// Errors from the store and the secrets module.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error(
        "database schema version {found} is newer than this app supports ({supported}); \
         update Kuragari"
    )]
    SchemaTooNew { found: u32, supported: u32 },

    #[error("the database is damaged: {0}")]
    Damaged(String),

    /// No OS keychain could be reached. The message explains what is missing
    /// on this platform. The app may offer [`crate::secrets::Secrets::in_memory`].
    #[error("no OS keychain available: {0}")]
    NoKeychain(String),

    /// The keychain exists but refused access (locked, or the user denied
    /// the prompt).
    #[error("the OS keychain is locked or refused access: {0}")]
    KeychainAccess(String),

    /// Any other keychain failure.
    #[error("keychain error: {0}")]
    Keychain(String),
}

pub type Result<T> = std::result::Result<T, Error>;
