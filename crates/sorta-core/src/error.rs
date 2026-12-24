use crate::t;
use std::borrow::Cow;
use std::fmt;
use std::io;
use std::path::Path;

use serde::Serialize;

pub type Result<T> = std::result::Result<T, Error>;

/// An error with a code that scripts can match on. Codes are part of the CLI's `--json` output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Error {
    pub code: Cow<'static, str>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_action: Option<Cow<'static, str>>,
}

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Error { code: code.into(), message: message.into(), recovery_action: None }
    }

    pub fn recovery(mut self, action: &'static str) -> Self {
        self.recovery_action = Some(action.into());
        self
    }

    pub fn io(path: &Path, error: &io::Error) -> Self {
        Error::new("command_error", format!("{}: {error}", path.display()))
    }

    pub(crate) fn cancelled() -> Self {
        Error::new("cancelled", t!("Cancelled"))
    }

    pub(crate) fn file_changed(rel: &str) -> Self {
        Error::new("file_changed", t!("{path} changed while it was being read", path = rel)).recovery("preview_again")
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
