//! A code hub is the service that holds a repository's pull requests and
//! reviews: GitHub today. This module holds what the rest of the server reads
//! from a hub in the hub's own neutral shapes, and the error a hub call fails
//! with, so `pulls/` reads fields and never one hub's JSON.

mod error;
mod types;

pub use error::HubError;
pub use types::{ConflictCheck, HubPull, HubReview, HubUser, MergeState};
