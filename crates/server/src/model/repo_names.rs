//! The names a repository answers to: its short name, and `owner/name` when
//! it is on a hub.

use super::Repo;
use crate::hub::Hubs;

impl Repo {
    /// `owner/name` when the repository's url is one of its hub's.
    pub fn full_name(&self) -> Option<String> {
        // A row has no engine, so a kind a test registers on one is not known here.
        let kind = Hubs::default().get(&self.hub).ok()?;
        let (owner, name) = kind.split_remote(self.remote_url.as_deref()?)?;
        Some(format!("{owner}/{name}"))
    }

    /// Whether `wanted` names this repository, by its short name or its full
    /// one, ignoring ASCII case: an agent may write either.
    pub fn answers_to(&self, wanted: &str) -> bool {
        let wanted = wanted.trim();
        self.name.eq_ignore_ascii_case(wanted)
            || self
                .full_name()
                .is_some_and(|full| full.eq_ignore_ascii_case(wanted))
    }
}
