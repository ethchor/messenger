use openmls::prelude::{MergeCommitError, MergePendingCommitError, ProcessMessageError, WelcomeError};

/// Errors the apps can show or act on.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("this device has no account yet")]
    NotRegistered,
    #[error("this device is already registered as {0}")]
    AlreadyRegistered(String),
    #[error("that username is taken")]
    UsernameTaken,
    #[error("no user named {0}")]
    UserNotFound(String),
    #[error("{0} can't be added right now: they have no invitation keys left. Ask them to open the app.")]
    NoKeyPackages(String),
    #[error("{0}")]
    InvalidInput(String),
    /// A chat's rules don't let us do this.
    #[error("{0}")]
    NotAllowed(String),
    #[error("conversation not found")]
    ConversationNotFound,
    #[error("you are no longer a member of this conversation")]
    NotAMember,
    #[error("recovery key is not valid")]
    BadRecoveryKey,
    #[error("can't reach the server: {0}")]
    Network(String),
    #[error("server error {status} ({code}): {message}")]
    Server { status: u16, code: String, message: String },
    /// The server's limit on how fast anyone can sign up, look people up or
    /// add them; it passes in a minute or so.
    #[error("too many tries for now; wait a minute, then try again")]
    RateLimited,
    #[error("this server lets people in by invitation: ask someone on it for an invite code")]
    InviteRequired,
    #[error("that invite code doesn't work: it may have been used, or have expired")]
    InviteInvalid,
    /// This device was away too long and missed a change to the chat.
    #[error("this device fell behind in this chat and can't send to it any more")]
    FellBehind,
    #[error("storage error: {0}")]
    Storage(String),
    #[error("encryption error: {0}")]
    Mls(String),
    #[error("injected fault at {0}")]
    InjectedFault(String),
    #[error("internal error: {0}")]
    Internal(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Storage(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Internal(format!("json: {e}"))
    }
}

/// Wraps any OpenMLS error (they are generic over the storage error type).
pub(crate) fn mls<E: std::fmt::Debug>(e: E) -> Error {
    Error::Mls(format!("{e:?}"))
}

/// For what OpenMLS does with a message someone sent: trouble with this
/// device's own storage, a full disk say, stays that, so the message is tried
/// again. Taken for a fault in the message, it would have this device skip
/// what everyone else goes along with, and fall out of the chat.
macro_rules! keeping_storage_trouble_apart {
    ($($error:ident),+) => {
        $(impl From<$error<rusqlite::Error>> for Error {
            fn from(e: $error<rusqlite::Error>) -> Self {
                match e {
                    $error::StorageError(e) => e.into(),
                    e => mls(e),
                }
            }
        })+
    };
}

keeping_storage_trouble_apart!(ProcessMessageError, MergeCommitError, WelcomeError);

impl From<MergePendingCommitError<rusqlite::Error>> for Error {
    fn from(e: MergePendingCommitError<rusqlite::Error>) -> Self {
        match e {
            MergePendingCommitError::MergeCommitError(e) => e.into(),
            e => mls(e),
        }
    }
}
