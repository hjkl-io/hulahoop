//! The kinds of hub this server knows, found by the name a row holds.

use super::HubKind;
use crate::github::GithubKind;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::sync::Arc;

/// Every kind of hub the server can talk to, by [`HubKind::name`].
pub struct Hubs {
    kinds: HashMap<&'static str, Arc<dyn HubKind>>,
}

impl Default for Hubs {
    fn default() -> Self {
        let mut hubs = Self {
            kinds: HashMap::new(),
        };
        hubs.add(Arc::new(GithubKind));
        hubs
    }
}

impl Hubs {
    /// The kind called `name`, or a refusal that names it.
    pub fn get(&self, name: &str) -> Result<Arc<dyn HubKind>> {
        self.kinds
            .get(name)
            .cloned()
            .ok_or_else(|| anyhow!("no hub is called `{name}`"))
    }

    /// Adds a kind under its own name, replacing one of the same name.
    pub fn add(&mut self, kind: Arc<dyn HubKind>) {
        self.kinds.insert(kind.name(), kind);
    }
}
