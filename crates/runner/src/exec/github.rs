//! GitHub behind the runner's [`HostHub`]: its addresses, its credentials and
//! the requests that open, update, review and watch a pull request there.

use super::*;
use hulahoop_core::github_api;

mod checks;
mod hub;
mod pull_request;
mod repository;
mod reviews;

pub(super) use hub::Github;
#[cfg(test)]
pub(super) use repository::github_remote;
