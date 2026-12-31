//! Issue sync: whether the issues on a repository's hub come in as tasks. An
//! owner chooses it per repository; the choice is stored in `repos.issue_sync`.

mod mode;
mod setting;

pub use mode::IssueSync;

#[cfg(test)]
mod tests;
