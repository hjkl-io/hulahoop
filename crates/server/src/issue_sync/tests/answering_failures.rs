//! What keeps a comment from being posted, each with its sentence and with
//! nothing written on either side, and what happens past the point where the
//! hub has accepted it.

use super::answering::{by, ANSWER};
use super::publish_problems::MAY_NOT_WRITE;
use super::world::{sync_world, SyncWorld};
use crate::hub::tests::memory::BOT;
use crate::issue_sync::IssueSync;
use crate::mentions::Commenter;
use anyhow::Result;
use std::time::Duration;
use tokio::time;
use uuid::Uuid;

/// Longer than a refusal takes, and than a post that waits for nobody.
const A_WHILE: Duration = Duration::from_secs(20);

impl SyncWorld {
    async fn try_post(&self, task: Uuid, body: &str) -> Result<Uuid> {
        let by = Commenter::Person(Some(self.user().await));
        self.base.engine.post_comment(task, by, body).await
    }

    /// The post is refused with `sentence`, and the task and its issue hold no
    /// comment. `sent` is what the hub was asked to write.
    async fn refuses(&self, task: Uuid, body: &str, sentence: &str, sent: &[&str]) {
        let refused = self.try_post(task, body).await.unwrap_err();
        assert_eq!(format!("{refused:#}"), sentence);
        assert_eq!(self.said(task).await, [], "{sentence}");
        assert_eq!(self.hub().issue_comments(8), [], "{sentence}");
        assert_eq!(self.writes(), sent, "{sentence}");
    }
}

#[tokio::test]
async fn a_blank_comment_is_refused_before_anything_else() {
    let w = sync_world().await;
    let task = w.reported().await;
    let plain = w.write_task("No issue", "", None).await.id;
    for task in [task, plain] {
        for blank in ["", " \n\t"] {
            w.refuses(task, blank, "a comment needs words", &[]).await;
        }
    }
}

#[tokio::test]
async fn a_task_without_an_issue_has_nowhere_to_post() {
    let w = sync_world().await;
    w.reported().await;
    let plain = w.write_task("No issue", "", None).await;
    let sentence = format!(
        "`{}` has no GitHub issue, so there is nowhere to post this.",
        plain.issue_key
    );
    w.refuses(plain.id, ANSWER, &sentence, &[]).await;
}

#[tokio::test]
async fn nothing_is_posted_while_the_sync_is_off() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.set(IssueSync::Off).await;
    let off = "Issue sync is off for `widgets`, so nothing is posted there.";
    w.refuses(task, ANSWER, off, &[]).await;
}

#[tokio::test]
async fn a_hub_that_is_not_reached_is_said_in_its_own_words() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.hub().hide_issues();
    let without = "The hub that holds `widgets` has no issues to read.";
    w.refuses(task, ANSWER, without, &[]).await;

    // On GitHub, for which no App is stored here.
    w.execute("update repos set hub = 'github', remote_url = 'https://github.com/acme/gadgets'")
        .await;
    let unreachable = "GitHub is not connected, or its App cannot reach `acme/gadgets`.";
    w.refuses(task, ANSWER, unreachable, &[]).await;
}

#[tokio::test]
async fn a_login_that_may_not_write_posts_nothing() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.hub().deny_issue_writes();
    w.refuses(task, ANSWER, MAY_NOT_WRITE, &[]).await;
}

#[tokio::test]
async fn a_comment_the_hub_refuses_is_not_stored_here() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.hub().refuse_issue_writes(Some(502));
    let sentence = "The comment was not posted to GitHub, and was not stored here: Memory refused comment_on_issue (502): Forbidden";
    w.refuses(task, ANSWER, sentence, &["comment_on_issue"])
        .await;

    w.hub().refuse_issue_writes(None);
    w.try_post(task, ANSWER).await.unwrap();
    assert_eq!(w.said(task).await, [by("human", ANSWER)]);
    assert_eq!(w.hub().issue_comments(8).len(), 1);
}

/// Nothing is lost: the next round brings it in as any hub comment.
#[tokio::test]
async fn a_posted_comment_that_cannot_be_stored_comes_in_with_the_next_round() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.execute(
        "create trigger full before insert on comments begin select raise(abort, 'no room'); end",
    )
    .await;
    let error = w.try_post(task, ANSWER).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "The comment is on GitHub, but could not be stored here"
    );
    w.execute("drop trigger full").await;
    assert_eq!(w.said(task).await, []);

    w.round().await;
    let signed = w.signed(ANSWER).await;
    assert_eq!(w.heard(8), [by(BOT, &signed)]);
    assert_eq!(w.said(task).await, [by("hub", &signed)]);
}

/// An error would make the person send it a second time.
#[tokio::test]
async fn a_posted_comment_whose_tie_cannot_be_stored_is_answered() {
    let w = sync_world().await;
    let task = w.reported().await;
    w.execute("create trigger full before insert on hub_issue_comments begin select raise(abort, 'no room'); end").await;
    let id = w.try_post(task, ANSWER).await.unwrap();
    assert_eq!(w.comments(task).await[0].id, id);
    assert_eq!(w.hub().issue_comments(8).len(), 1);
}

/// A round between the hub's write and the tie would bring the comment in.
#[tokio::test]
async fn a_post_waits_for_the_round_under_way_and_a_refusal_does_not() {
    let w = sync_world().await;
    let task = w.reported().await;
    let plain = w.write_task("No issue", "", None).await.id;
    let round = w.base.engine.issue_sync.running.lock().await;

    for (task, body) in [(task, " "), (plain, ANSWER)] {
        let refused = time::timeout(A_WHILE, w.try_post(task, body)).await;
        assert!(refused.expect("it waits for no round").is_err());
    }

    let post = w.try_post(task, ANSWER);
    tokio::pin!(post);
    let waited = time::timeout(Duration::from_millis(500), &mut post).await;
    assert!(waited.is_err(), "it waits");
    assert_eq!(w.writes(), [""; 0]);
    drop(round);
    time::timeout(A_WHILE, post).await.unwrap().unwrap();
    assert_eq!(w.writes(), ["comment_on_issue"]);
}
