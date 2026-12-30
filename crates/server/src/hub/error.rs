//! [`HubError`]: why a call to a code hub failed, and when a rate limit lifts.

use anyhow::Error;
use chrono::{DateTime, Utc};
use std::error;
use std::fmt;
use std::fmt::{Display, Formatter};

/// Why a call to a hub failed, kept typed so callers can tell a pull request
/// that is gone (404/410) from one the hub would not show right now, and a rate
/// limit from everything else. `Display` is the message a person reads.
#[derive(Debug, Clone)]
pub struct HubError {
    /// The HTTP status, or `None` when the hub could not be reached at all.
    pub status: Option<u16>,
    /// The sentence a person reads, with the call and the hub's own reason.
    pub message: String,
    /// When the hub said to stop asking: the moment the limit lifts.
    pub rate_limited_until: Option<DateTime<Utc>>,
}

impl Display for HubError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl error::Error for HubError {}

impl HubError {
    /// The typed error behind an `anyhow` chain, if a hub produced it.
    pub fn of(error: &Error) -> Option<&HubError> {
        error
            .chain()
            .find_map(|cause| cause.downcast_ref::<HubError>())
    }

    /// The hub says the thing is not there (any more), as opposed to an outage,
    /// a timeout or a rate limit.
    pub fn is_gone(error: &Error) -> bool {
        matches!(Self::of(error).and_then(|e| e.status), Some(404 | 410))
    }

    /// The hub would not show this to the caller: the token cannot see it.
    pub fn is_denied(error: &Error) -> bool {
        matches!(
            Self::of(error).and_then(|e| e.status),
            Some(401 | 403 | 404)
        ) && Self::rate_limit(error).is_none()
    }

    /// When the refusal is a rate limit, the moment it lifts.
    pub fn rate_limit(error: &Error) -> Option<DateTime<Utc>> {
        Self::of(error).and_then(|e| e.rate_limited_until)
    }

    /// The hub's own reason for a refusal. Every hub's refusal is worded
    /// "<Hub> refused <call> (<status>): <reason>", so the reason is what
    /// follows the status; an error without a status is given whole.
    pub fn said(error: &Error) -> String {
        match Self::of(error) {
            Some(github) if github.status.is_some() => match github.message.split_once("): ") {
                Some((_, reason)) => reason.to_string(),
                None => github.message.clone(),
            },
            _ => format!("{error:#}"),
        }
    }
}
