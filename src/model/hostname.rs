//! A hostname as HOMIE accepts it: plain, lowercase, ASCII, no wildcard.

use std::fmt;

use thiserror::Error;

/// A validated hostname.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hostname(String);

/// Why a hostname was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HostnameError {
    /// The string is empty.
    #[error("empty hostname")]
    Empty,
    /// More than 253 characters.
    #[error("hostname is longer than 253 characters")]
    TooLong,
    /// Only `a` to `z`, `0` to `9`, `-` and `.` are allowed.
    #[error("invalid character {0:?} in hostname")]
    InvalidCharacter(char),
    /// A label of more than 63 characters.
    #[error("label {0:?} is longer than 63 characters")]
    LabelTooLong(String),
    /// A label that begins or ends with a hyphen.
    #[error("label {0:?} begins or ends with a hyphen")]
    HyphenAtLabelEdge(String),
    /// A dot at the start, at the end or next to another dot.
    #[error("empty label: a dot at the start, at the end or next to another dot")]
    EmptyLabel,
}

impl Hostname {
    /// The longest hostname, in characters.
    pub const MAX_LEN: usize = 253;
    /// The longest label of a hostname, in characters.
    pub const MAX_LABEL_LEN: usize = 63;

    /// Validates a hostname. Nothing is rewritten: what is stored is what was given.
    pub fn parse(text: &str) -> Result<Self, HostnameError> {
        if text.is_empty() {
            return Err(HostnameError::Empty);
        }
        if let Some(character) = text
            .chars()
            .find(|c| !matches!(c, 'a'..='z' | '0'..='9' | '-' | '.'))
        {
            return Err(HostnameError::InvalidCharacter(character));
        }
        if text.len() > Self::MAX_LEN {
            return Err(HostnameError::TooLong);
        }
        for label in text.split('.') {
            if label.is_empty() {
                return Err(HostnameError::EmptyLabel);
            }
            if label.len() > Self::MAX_LABEL_LEN {
                return Err(HostnameError::LabelTooLong(label.to_owned()));
            }
            if label.starts_with('-') || label.ends_with('-') {
                return Err(HostnameError::HyphenAtLabelEdge(label.to_owned()));
            }
        }
        Ok(Self(text.to_owned()))
    }

    /// The hostname as it was given.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Hostname {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Hostname {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
