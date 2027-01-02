//! Issue sync: whether the issues on a repository's hub come in as tasks, and
//! whether tasks go out as issues. An
//! owner chooses it per repository; the choice is stored in `repos.issue_sync`.
//! A task that is such an issue has a link to it (`services/hub_issues.rs`);
//! when the hub created it, its title and description are edited there. A poll
//! reads every syncing repository's issues and comments (`poll.rs`), closes the
//! issues of finished tasks (`close.rs`), and on Two-way publishes tasks
//! (`publish.rs`) and their milestones (`milestones.rs`). A person's comment is
//! posted to the task's issue when they ask for it (`answer.rs`). Why a task is
//! not such an issue is told by `hint.rs`.

mod answer;
mod close;
mod comments;
mod hint;
mod import;
mod milestones;
mod mode;
mod owned_text;
mod poll;
mod publish;
mod setting;

pub use hint::Hint;
pub use mode::IssueSync;
pub use poll::IssueSyncSignal;

#[cfg(test)]
mod tests;
