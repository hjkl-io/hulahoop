//! The poll that brings a repository's hub issues in as tasks.

use crate::engine::Engine;
use anyhow::Result;
use uuid::Uuid;

impl Engine {
    /// One round over every repository whose issues are synced, or over `only`.
    pub async fn sync_issues(&self, _only: Option<Uuid>) -> Result<()> {
        // A stub: the tests in `issue_sync/tests/` say what a round does.
        Ok(())
    }
}
