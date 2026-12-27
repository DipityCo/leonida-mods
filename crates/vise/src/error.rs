use crate::sys;
use std::fmt;

/// A non-OK `vise_status_t`, or a failure the plugin or this crate
/// describes in words.
///
/// To act on a kind of failure, match on [`root`](Self::root), which looks
/// through any [`context`](Self::context):
/// `if *err.root() == Error::Unavailable { /* try again */ }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidArg,
    AbiMismatch,
    NotSupported,
    AlreadyRegistered,
    OutOfMemory,
    NotFound,
    Unavailable,
    Internal,
    /// A status code this crate does not know.
    Unknown(i32),
    /// Anything else, in words. Reported to VISE as `VISE_ERR_INTERNAL`.
    Other(String),
    /// Another error and what it happened to ([`Error::context`]).
    Context {
        context: String,
        error: Box<Error>,
    },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    /// `Ok(())` for `VISE_OK`, otherwise the matching error.
    pub fn check(status: sys::vise_status_t) -> Result<()> {
        Err(match status {
            sys::VISE_OK => return Ok(()),
            sys::VISE_ERR_INVALID_ARG => Self::InvalidArg,
            sys::VISE_ERR_ABI_MISMATCH => Self::AbiMismatch,
            sys::VISE_ERR_NOT_SUPPORTED => Self::NotSupported,
            sys::VISE_ERR_ALREADY_REGISTERED => Self::AlreadyRegistered,
            sys::VISE_ERR_OUT_OF_MEMORY => Self::OutOfMemory,
            sys::VISE_ERR_NOT_FOUND => Self::NotFound,
            sys::VISE_ERR_UNAVAILABLE => Self::Unavailable,
            sys::VISE_ERR_INTERNAL => Self::Internal,
            other => Self::Unknown(other),
        })
    }

    /// An [`Error::Other`] with this message.
    #[must_use]
    pub fn msg(message: impl fmt::Display) -> Self {
        Self::Other(message.to_string())
    }

    /// This error with `context` in front, e.g. `"UNLOCK_IS_UNLOCKED"`:
    /// `UNLOCK_IS_UNLOCKED: not_found`. [`root`](Self::root) and
    /// [`status`](Self::status) stay those of this error.
    #[must_use]
    pub fn context(self, context: impl fmt::Display) -> Self {
        Self::Context {
            context: context.to_string(),
            error: Box::new(self),
        }
    }

    /// The error itself, without any [`context`](Self::context).
    #[must_use]
    pub fn root(&self) -> &Self {
        match self {
            Self::Context { error, .. } => error.root(),
            error => error,
        }
    }

    /// The status VISE is told, e.g. when [`Plugin::init`](crate::Plugin::init)
    /// fails with this.
    #[must_use]
    pub fn status(&self) -> sys::vise_status_t {
        match self {
            Self::InvalidArg => sys::VISE_ERR_INVALID_ARG,
            Self::AbiMismatch => sys::VISE_ERR_ABI_MISMATCH,
            Self::NotSupported => sys::VISE_ERR_NOT_SUPPORTED,
            Self::AlreadyRegistered => sys::VISE_ERR_ALREADY_REGISTERED,
            Self::OutOfMemory => sys::VISE_ERR_OUT_OF_MEMORY,
            Self::NotFound => sys::VISE_ERR_NOT_FOUND,
            Self::Unavailable => sys::VISE_ERR_UNAVAILABLE,
            Self::Internal | Self::Other(_) => sys::VISE_ERR_INTERNAL,
            Self::Unknown(code) => *code,
            Self::Context { error, .. } => error.status(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(code) => write!(f, "VISE status {code}"),
            Self::Other(message) => f.write_str(message),
            Self::Context { context, error } => write!(f, "{context}: {error}"),
            other => f.write_str(sys::vise_status_name(other.status())),
        }
    }
}

/// `Display` already shows the whole chain, so there is no
/// [`source`](std::error::Error::source) to show again; see [`Error::root`].
impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self::Other(message.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_keeps_the_kind() {
        let err = Error::NotFound
            .context("UNLOCK_IS_UNLOCKED")
            .context("hooks");
        assert_eq!(err.to_string(), "hooks: UNLOCK_IS_UNLOCKED: not_found");
        assert_eq!(err.status(), sys::VISE_ERR_NOT_FOUND);
        assert_eq!(*err.root(), Error::NotFound);
        assert_eq!(*Error::Unavailable.root(), Error::Unavailable);
        let other = Error::msg("in words").context("X");
        assert_eq!(other.status(), sys::VISE_ERR_INTERNAL);
        assert_eq!(*other.root(), Error::Other("in words".into()));
    }
}
