//! What a caller of `HubIssues` can lean on, shown on the memory hub: an entry
//! is answered again only after it changed, and a pull request never is.

use super::bare::BareHub;
use super::memory::{MemoryHub, BOT};
use crate::hub::{Hub, HubError, HubIssue, HubIssueComment};

const GUIDE: &str = include_str!("../../../../../docs/HUBS.md");

async fn issues(hub: &MemoryHub, since: Option<&str>) -> Vec<HubIssue> {
    let issues = hub.issues().expect("the memory hub has issues");
    issues.issues_since("acme", "widgets", since).await.unwrap()
}

async fn comments(hub: &MemoryHub, since: Option<&str>) -> Vec<HubIssueComment> {
    let issues = hub.issues().expect("the memory hub has issues");
    issues
        .issue_comments_since("acme", "widgets", since)
        .await
        .unwrap()
}

fn numbers(issues: &[HubIssue]) -> Vec<i64> {
    issues.iter().map(|issue| issue.number).collect()
}

/// The one issue changed since `since`, and a moment after which it has not.
async fn changed_once(hub: &MemoryHub, since: &str) -> (HubIssue, String) {
    let mut found = issues(hub, Some(since)).await;
    assert_eq!(numbers(&found), [8], "changed, so answered again");
    let next = hub.moment();
    assert_eq!(issues(hub, Some(&next)).await, [], "and then no more");
    (found.remove(0), next)
}

#[tokio::test]
async fn an_issue_is_answered_again_only_after_it_changes() {
    let hub = MemoryHub::default();
    hub.file_issue(8, "It wobbles", Some("Badly."), "ada");
    let filed = issues(&hub, None).await.remove(0);
    assert_eq!(filed.number, 8);
    assert_eq!(filed.title, "It wobbles");
    assert_eq!(filed.body.as_deref(), Some("Badly."));
    assert_eq!(filed.state, "open");
    assert_eq!(filed.author.login, "ada");
    assert!(filed.created_at.is_some());
    assert_eq!(filed.created_at, filed.updated_at);

    let since = hub.moment();
    assert_eq!(issues(&hub, Some(&since)).await, []);

    hub.edit_issue(8, "It wobbles a lot", None);
    let (edited, since) = changed_once(&hub, &since).await;
    assert_eq!(edited.title, "It wobbles a lot");
    assert_eq!(edited.body, None);
    assert_eq!(edited.created_at, filed.created_at);

    hub.close_issue(8);
    let (closed, since) = changed_once(&hub, &since).await;
    assert_eq!(closed.state, "closed");

    hub.reopen_issue(8);
    let (reopened, since) = changed_once(&hub, &since).await;
    assert_eq!(reopened.state, "open");

    hub.comment_on_issue(8, "Mine too.", "bob");
    changed_once(&hub, &since).await;
}

#[tokio::test]
async fn issues_come_least_recently_changed_first_and_since_is_inclusive() {
    let hub = MemoryHub::default();
    hub.file_issue(1, "First", None, "ada");
    hub.file_issue(2, "Second", None, BOT);
    hub.edit_issue(1, "First, edited", None);
    let all = issues(&hub, None).await;
    assert_eq!(numbers(&all), [2, 1]);
    assert!(all[0].author.bot);
    assert!(!all[1].author.bot);

    let last = all[1].updated_at.as_deref();
    assert_eq!(numbers(&issues(&hub, last).await), [1], "at or after");
}

#[tokio::test]
async fn a_comment_is_answered_once_per_change() {
    let hub = MemoryHub::default();
    hub.file_issue(8, "It wobbles", None, "ada");
    let since = hub.moment();
    let id = hub.comment_on_issue(8, "Mine too.", "bob");
    assert_eq!(id, "memory-1");
    let said = comments(&hub, Some(&since)).await;
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].id, id);
    assert_eq!(said[0].issue_number, 8);
    assert_eq!(said[0].body, "Mine too.");
    assert_eq!(said[0].author.login, "bob");

    let since = hub.moment();
    assert_eq!(comments(&hub, Some(&since)).await, []);

    hub.edit_issue_comment(&id, "Mine too, daily.");
    let edited = comments(&hub, Some(&since)).await;
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0].id, id);
    assert_eq!(edited[0].body, "Mine too, daily.");
    assert_eq!(edited[0].created_at, said[0].created_at);

    let since = hub.moment();
    assert_eq!(comments(&hub, Some(&since)).await, []);
}

#[tokio::test]
async fn comments_come_least_recently_changed_first() {
    let hub = MemoryHub::default();
    hub.file_issue(8, "It wobbles", None, "ada");
    let first = hub.comment_on_issue(8, "One.", "bob");
    let second = hub.comment_on_issue(8, "Two.", "bob");
    hub.edit_issue_comment(&first, "One, edited.");
    let said = comments(&hub, None).await;
    let ids: Vec<&str> = said.iter().map(|comment| comment.id.as_str()).collect();
    assert_eq!(ids, [second, first]);
}

#[tokio::test]
async fn a_pull_request_is_never_an_issue() {
    let hub = MemoryHub::default();
    hub.open(7, "f00d", "ada");
    hub.file_issue(8, "It wobbles", None, "ada");
    assert_eq!(numbers(&issues(&hub, None).await), [8]);
}

#[tokio::test]
async fn a_moment_the_memory_hub_cannot_read_is_refused() {
    let hub = MemoryHub::default();
    let answered = hub
        .issues()
        .unwrap()
        .issues_since("acme", "widgets", Some("yesterday"))
        .await;
    let error = answered.unwrap_err();
    assert_eq!(HubError::of(&error).unwrap().status, Some(422));
}

#[test]
fn a_bare_hub_has_no_issues_and_the_memory_hub_has() {
    assert!(BareHub::default().issues().is_none());
    let memory = MemoryHub::default();
    assert!(memory.issues().is_some());
    assert_eq!(memory.probes(), ["issues"]);
}

#[test]
fn the_guide_says_what_the_trait_is_and_what_a_hub_without_it_loses() {
    let row = GUIDE
        .lines()
        .find(|line| line.starts_with("| Issues and their comments |"))
        .expect("the operations table has a row for issues");
    assert!(row.contains("HubIssues"), "{row}");
    assert!(row.trim_end().ends_with("| yes |"), "optional: {row}");

    let (_, optional) = GUIDE.split_once("## Optional capabilities").unwrap();
    let optional = optional.split("\n## ").next().unwrap();
    let optional = optional.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(optional.contains("Without `HubIssues`"), "{optional}");
    assert!(optional.contains("issues are not synced"), "{optional}");

    assert!(!GUIDE.contains("Issues, their comments, milestones and closing are not here"));
}
