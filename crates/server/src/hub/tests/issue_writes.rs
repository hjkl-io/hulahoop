//! What a caller that writes issues and milestones can lean on, shown on the
//! memory hub: a write is read back, and a refused one changes nothing.

use super::memory::{MemoryHub, MemoryKind, BOT, MEMORY};
use crate::db::Db;
use crate::engine::Engine;
use crate::hub::{
    CloseAs, Hub, HubError, HubIssue, HubIssues, HubKind, HubLogin, HubRepo, IssueChange, NewIssue,
    TokenUse,
};
use crate::services::testing::TestDb;
use anyhow::Result;
use async_trait::async_trait;
use std::fmt::Debug;
use std::slice;
use std::sync::Arc;

const GUIDE: &str = include_str!("../../../../../docs/HUBS.md");

const WOBBLE: NewIssue = NewIssue {
    title: "It wobbles",
    body: "Badly.",
    milestone: None,
};

fn issues(hub: &MemoryHub) -> &dyn HubIssues {
    hub.issues().expect("the memory hub has issues")
}

async fn create(hub: &MemoryHub, new: &NewIssue<'_>) -> Result<HubIssue> {
    issues(hub).create_issue("acme", "widgets", new).await
}

async fn change(hub: &MemoryHub, number: i64, change: &IssueChange<'_>) -> Result<HubIssue> {
    issues(hub)
        .change_issue("acme", "widgets", number, change)
        .await
}

async fn since(hub: &MemoryHub, moment: &str) -> Vec<HubIssue> {
    issues(hub)
        .issues_since("acme", "widgets", Some(moment))
        .await
        .unwrap()
}

/// The status a call was refused with.
fn refused<T: Debug>(answer: Result<T>) -> Option<u16> {
    let error = answer.unwrap_err();
    HubError::of(&error).expect("a hub's refusal").status
}

/// The titles the hub holds, by number.
fn titles(hub: &MemoryHub) -> Vec<(i64, String)> {
    hub.hub_milestones()
        .into_iter()
        .map(|milestone| (milestone.number, milestone.title))
        .collect()
}

#[tokio::test]
async fn a_created_issue_is_the_bot_s_and_is_listed() {
    let hub = MemoryHub::default();
    hub.file_issue(3, "Filed before", None, "ada");
    hub.open(7, "f00d", "ada");
    let beta = hub.file_milestone("Beta");
    let before = hub.moment();
    let new = NewIssue {
        milestone: Some(beta),
        ..WOBBLE
    };
    let created = create(&hub, &new).await.unwrap();
    assert_eq!(created.number, 8, "past every issue and pull request");
    assert_eq!(created.title, "It wobbles");
    assert_eq!(created.body.as_deref(), Some("Badly."));
    assert_eq!(created.state, "open");
    assert_eq!(created.author.login, BOT);
    assert!(created.author.bot);
    assert_eq!(created.milestone, Some(beta));
    assert!(created.created_at.is_some());
    assert_eq!(created.created_at, created.updated_at);
    assert_eq!(since(&hub, &before).await, slice::from_ref(&created));
    assert_eq!(hub.issue(8), created);

    let next = create(&hub, &WOBBLE).await.unwrap();
    assert_eq!((next.number, next.milestone), (9, None));
}

#[tokio::test]
async fn a_changed_issue_is_listed_again_and_keeps_what_was_not_given() {
    let hub = MemoryHub::default();
    let beta = hub.file_milestone("Beta");
    let created = create(&hub, &WOBBLE).await.unwrap();
    let number = created.number;

    let moment = hub.moment();
    let placing = IssueChange {
        milestone: Some(Some(beta)),
        ..IssueChange::default()
    };
    let placed = change(&hub, number, &placing).await.unwrap();
    assert_eq!(placed.milestone, Some(beta));
    assert_eq!(placed.title, created.title);
    assert_eq!(placed.body, created.body);
    assert_eq!(placed.created_at, created.created_at);
    assert_ne!(placed.updated_at, created.updated_at);
    assert_eq!(since(&hub, &moment).await, [placed]);

    let moment = hub.moment();
    let wording = IssueChange {
        title: Some("It wobbles a lot"),
        body: Some("Daily."),
        ..IssueChange::default()
    };
    let worded = change(&hub, number, &wording).await.unwrap();
    assert_eq!(worded.title, "It wobbles a lot");
    assert_eq!(worded.body.as_deref(), Some("Daily."));
    assert_eq!(worded.milestone, Some(beta), "not given, so kept");
    assert_eq!(since(&hub, &moment).await, [worded]);

    let taking_off = IssueChange {
        milestone: Some(None),
        ..IssueChange::default()
    };
    let off = change(&hub, number, &taking_off).await.unwrap();
    assert_eq!(off.milestone, None);
    assert_eq!(off.title, "It wobbles a lot");
    assert_eq!(hub.issue(number), off);
}

#[tokio::test]
async fn a_closed_issue_keeps_its_reason_until_it_is_opened_again() {
    let hub = MemoryHub::default();
    hub.file_issue(3, "Filed before", None, "ada");
    for reason in [CloseAs::Completed, CloseAs::NotPlanned] {
        assert_eq!(hub.closed_as(3), None);
        let closing = IssueChange {
            close: Some(reason),
            ..IssueChange::default()
        };
        let closed = change(&hub, 3, &closing).await.unwrap();
        assert_eq!(closed.state, "closed");
        assert_eq!(closed.title, "Filed before");
        change(&hub, 3, &IssueChange::default()).await.unwrap();
        assert_eq!(hub.issue(3).state, "closed", "not given, so kept");
        assert_eq!(hub.closed_as(3), Some(reason));
        hub.reopen_issue(3);
    }
}

#[tokio::test]
async fn an_issue_or_a_milestone_the_hub_does_not_hold_is_refused() {
    let hub = MemoryHub::default();
    hub.file_issue(3, "Filed before", None, "ada");
    let nothing = IssueChange::default();
    assert_eq!(refused(change(&hub, 99, &nothing).await), Some(404));
    let renamed = issues(&hub)
        .rename_milestone("acme", "widgets", 99, "Beta")
        .await;
    assert_eq!(refused(renamed), Some(404));

    let nowhere = NewIssue {
        milestone: Some(99),
        ..WOBBLE
    };
    assert_eq!(refused(create(&hub, &nowhere).await), Some(422));
    let moving = IssueChange {
        milestone: Some(Some(99)),
        ..IssueChange::default()
    };
    assert_eq!(refused(change(&hub, 3, &moving).await), Some(422));
    assert_eq!(hub.issue(3).milestone, None);
}

#[tokio::test]
async fn a_written_comment_is_the_bot_s_and_is_listed() {
    let hub = MemoryHub::default();
    hub.file_issue(3, "Filed before", None, "ada");
    hub.comment_on_issue(3, "Mine too.", "bob");
    let before = hub.moment();
    let issues = issues(&hub);
    let written = issues
        .comment_on_issue("acme", "widgets", 3, "Fixed.")
        .await
        .unwrap();
    assert_eq!((written.issue_number, written.body.as_str()), (3, "Fixed."));
    assert_eq!(written.author.login, BOT);
    assert!(written.author.bot);
    assert!(written.created_at.is_some());
    assert_eq!(hub.calls(), ["comment_on_issue"]);

    let listed = issues
        .issue_comments_since("acme", "widgets", Some(&before))
        .await;
    assert_eq!(listed.unwrap(), slice::from_ref(&written));
    assert_eq!(hub.issue_comments(3).len(), 2);
    assert_eq!(
        since(&hub, &before).await,
        [hub.issue(3)],
        "its issue changed"
    );
}

#[tokio::test]
async fn a_comment_that_is_refused_is_not_held() {
    let hub = MemoryHub::default();
    hub.file_issue(3, "Filed before", None, "ada");
    let issues = issues(&hub);
    let nowhere = issues.comment_on_issue("acme", "widgets", 99, "Hi").await;
    assert_eq!(refused(nowhere), Some(404));
    hub.refuse_issue_writes(Some(403));
    let denied = issues.comment_on_issue("acme", "widgets", 3, "Hi").await;
    assert_eq!(refused(denied), Some(403));
    assert_eq!(hub.issue_comments(3), []);
    assert_eq!(hub.calls(), ["comment_on_issue"; 2], "a refusal is logged");
}

#[tokio::test]
async fn two_milestones_never_share_a_title() {
    let hub = MemoryHub::default();
    assert_eq!(hub.file_milestone("Alpha"), 1);
    let issues = issues(&hub);
    let beta = issues
        .create_milestone("acme", "widgets", "Beta")
        .await
        .unwrap();
    assert_eq!((beta.number, beta.title.as_str()), (2, "Beta"));
    assert_eq!(beta.state, "open");

    let again = issues.create_milestone("acme", "widgets", "Alpha").await;
    assert_eq!(refused(again), Some(422));
    let onto = issues.rename_milestone("acme", "widgets", 2, "Alpha").await;
    assert_eq!(refused(onto), Some(422));
    let held = [(1, "Alpha".to_string()), (2, "Beta".to_string())];
    assert_eq!(titles(&hub), held, "a refusal changes nothing");

    let own = issues.rename_milestone("acme", "widgets", 2, "Beta").await;
    assert_eq!(own.unwrap(), beta, "its own title is not another's");
    let renamed = issues.rename_milestone("acme", "widgets", 2, "Gamma").await;
    assert_eq!(renamed.unwrap().title, "Gamma");

    let listed = issues.milestones("acme", "widgets").await.unwrap();
    assert_eq!(listed, hub.hub_milestones());
    let held = [(1, "Alpha".to_string()), (2, "Gamma".to_string())];
    assert_eq!(titles(&hub), held);
}

#[tokio::test]
async fn refused_writes_leave_the_reads_working() {
    let hub = MemoryHub::default();
    hub.file_issue(3, "Filed before", None, "ada");
    hub.comment_on_issue(3, "Mine too.", "bob");
    hub.file_milestone("Alpha");
    hub.refuse_issue_writes(Some(403));
    let issues = issues(&hub);

    let edit = IssueChange {
        title: Some("Changed"),
        ..IssueChange::default()
    };
    assert_eq!(refused(create(&hub, &WOBBLE).await), Some(403));
    assert_eq!(refused(change(&hub, 3, &edit).await), Some(403));
    let created = issues.create_milestone("acme", "widgets", "Beta").await;
    assert_eq!(refused(created), Some(403));
    let renamed = issues.rename_milestone("acme", "widgets", 1, "Beta").await;
    assert_eq!(refused(renamed), Some(403));

    let listed = issues.issues_since("acme", "widgets", None).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title, "Filed before");
    let comments = issues.issue_comments_since("acme", "widgets", None).await;
    assert_eq!(comments.unwrap().len(), 1);
    let milestones = issues.milestones("acme", "widgets").await.unwrap();
    assert_eq!(milestones.len(), 1);
    assert_eq!(milestones[0].title, "Alpha");

    hub.refuse_issue_writes(None);
    assert_eq!(create(&hub, &WOBBLE).await.unwrap().number, 4);
}

#[tokio::test]
async fn refused_reads_refuse_the_milestones_and_not_the_writes() {
    let hub = MemoryHub::default();
    hub.refuse_issues(Some(403));
    let listed = issues(&hub).milestones("acme", "widgets").await;
    assert_eq!(refused(listed), Some(403));
    create(&hub, &WOBBLE).await.unwrap();
}

#[tokio::test]
async fn the_login_says_whether_it_may_write_issues() {
    let db = TestDb::bare("issue-writes").await;
    let engine = Engine::new(Db::open(&db.data_dir).await.unwrap());
    let hub = Arc::new(MemoryHub::default());
    let login = MemoryKind(hub.clone(), MEMORY).login(&engine).await;
    let login = login.unwrap().expect("the memory hub has a login");
    assert!(login.may_write_issues("acme", "widgets").await.unwrap());
    hub.deny_issue_writes();
    assert!(!login.may_write_issues("acme", "widgets").await.unwrap());
    assert_eq!(hub.calls(), ["may_write_issues", "may_write_issues"]);
    create(&hub, &WOBBLE)
        .await
        .expect("denying is the login's answer, not a refusal of the write");
}

#[tokio::test]
async fn every_call_is_logged_by_name_and_what_a_test_does_is_not() {
    let hub = MemoryHub::default();
    hub.file_milestone("Alpha");
    hub.hub_milestones();
    let issues = issues(&hub);
    let number = create(&hub, &WOBBLE).await.unwrap().number;
    hub.issue(number);
    let nothing = IssueChange::default();
    change(&hub, number, &nothing).await.unwrap();
    issues.milestones("acme", "widgets").await.unwrap();
    let beta = issues.create_milestone("acme", "widgets", "Beta").await;
    let beta = beta.unwrap().number;
    let renamed = issues
        .rename_milestone("acme", "widgets", beta, "Gamma")
        .await;
    renamed.unwrap();
    let expected = [
        "create_issue",
        "change_issue",
        "milestones",
        "create_milestone",
        "rename_milestone",
    ];
    assert_eq!(hub.calls(), expected);
}

/// A login that says nothing about issues.
struct PlainLogin;

#[async_trait]
impl HubLogin for PlainLogin {
    async fn repositories(&self) -> Result<Vec<HubRepo>> {
        Ok(Vec::new())
    }

    async fn token(&self, _: &str, _: &str, _: TokenUse) -> Result<String> {
        Ok(String::new())
    }

    fn job_grant(&self) -> Result<String> {
        Ok(String::new())
    }

    fn bot_login(&self) -> Option<String> {
        None
    }
}

#[tokio::test]
async fn a_login_that_cannot_tell_answers_that_it_may() {
    let may = PlainLogin.may_write_issues("acme", "widgets").await;
    assert!(may.unwrap());
}

#[test]
fn the_guide_lists_the_writes() {
    let row = GUIDE
        .lines()
        .find(|line| line.starts_with("| Write issues and milestones |"))
        .expect("the operations table has a row for the writes");
    for name in [
        "create_issue",
        "change_issue",
        "milestones",
        "create_milestone",
        "rename_milestone",
        "may_write_issues",
        "IssueChange::close",
    ] {
        assert!(row.contains(name), "{name}: {row}");
    }
    assert!(!GUIDE.contains("Milestones, and writing and closing an issue, are not here"));
    assert!(!GUIDE.contains("Closing an issue and commenting on one are not here yet"));
}

#[test]
fn the_guide_lists_the_comment_and_how_a_reporter_is_answered() {
    let row = GUIDE
        .lines()
        .find(|line| line.starts_with("| Comment on an issue |"))
        .expect("the operations table has a row for the comment");
    assert!(row.contains("HubIssues::comment_on_issue"), "{row}");
    assert!(!GUIDE.contains("Commenting on an issue is not here yet"));
    assert!(GUIDE.contains("\n## Answering a reporter\n"));
    let sentences = GUIDE
        .lines()
        .find(|line| line.contains("`issue_sync/answer.rs` |"))
        .expect("the sentences that name GitHub have a row for the post");
    for sentence in [
        "has no GitHub issue, so there is nowhere to post this.",
        "The comment was not posted to GitHub, and was not stored here",
        "The comment is on GitHub, but could not be stored here",
    ] {
        assert!(sentences.contains(sentence), "{sentence}: {sentences}");
    }
}
