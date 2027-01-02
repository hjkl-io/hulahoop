//! `Issue.hubIssue`, the hub as a comment's author, and `updateIssue` on a
//! task whose text belongs to the hub issue that created it.

use crate::db::Db;
use crate::engine::Engine;
use crate::gql::testing::schema_as_owner;
use crate::model::Issue;
use crate::services::tests::rows::{comment, hub_link, repository, task};
use crate::services::IssueService;
use async_graphql::Response;
use hulahoop_core::AuthorType;
use serde_json::{json, Value};
use std::fmt::{self, Debug};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::{env, fs};
use tracing::field::{Field, Visit};
use tracing::{subscriber, Event, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::{registry, Layer};
use uuid::Uuid;

/// A workspace with one repository and no task.
struct Board {
    engine: Arc<Engine>,
    directory: PathBuf,
    workspace: Uuid,
    repo: Uuid,
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

async fn board(tag: &str) -> Board {
    let directory = env::temp_dir().join(format!("hulahoop-gql-{tag}-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    let workspace = db.seed_local().await.unwrap();
    let repo = repository(&db, workspace).await;
    Board {
        engine: Arc::new(Engine::new(db)),
        directory,
        workspace,
        repo,
    }
}

impl Board {
    async fn task(&self, number: i64) -> Uuid {
        task(&self.engine.db, self.workspace, self.repo, number).await
    }

    /// A task tied to the hub issue of the same number.
    async fn linked(&self, number: i64, created_by: &str, outside: bool) -> Uuid {
        let issue = self.task(number).await;
        hub_link(
            &self.engine.db,
            issue,
            self.repo,
            number,
            created_by,
            outside,
        )
        .await;
        issue
    }

    async fn execute(&self, document: String) -> Response {
        schema_as_owner(self.engine.clone())
            .await
            .execute(document)
            .await
    }

    async fn data(&self, document: String) -> Value {
        let response = self.execute(document).await;
        assert!(response.errors.is_empty(), "{:?}", response.errors);
        response.data.into_json().unwrap()
    }

    /// `updateIssue` on the task with these arguments.
    async fn update(&self, issue: Uuid, arguments: &str) -> Response {
        self.execute(format!(
            r#"mutation {{ updateIssue(id: "{issue}", {arguments}) {{ id }} }}"#
        ))
        .await
    }

    async fn stored(&self, issue: Uuid) -> Issue {
        IssueService::new(&self.engine.db).get(issue).await.unwrap()
    }
}

#[tokio::test]
async fn a_linked_task_answers_its_hub_issue_and_another_null() {
    let board = board("hub-issue").await;
    let waiting = board.linked(41, "hub", true).await;
    let published = board.linked(42, "hulahoop", false).await;
    let plain = board.task(43).await;

    for (issue, hub_issue) in [
        (
            waiting,
            json!({
                "number": 41,
                "url": "https://github.com/acme/widgets/issues/41",
                "authorLogin": "octocat",
                "createdBy": "hub",
                "state": "open",
                "awaitingAcceptance": true,
            }),
        ),
        (
            published,
            json!({
                "number": 42,
                "url": "https://github.com/acme/widgets/issues/42",
                "authorLogin": "octocat",
                "createdBy": "hulahoop",
                "state": "open",
                "awaitingAcceptance": false,
            }),
        ),
        (plain, Value::Null),
    ] {
        let data = board
            .data(format!(
                r#"{{ issue(id: "{issue}") {{ hubIssue {{
                    number url authorLogin createdBy state awaitingAcceptance
                }} }} }}"#
            ))
            .await;
        assert_eq!(data["issue"]["hubIssue"], hub_issue);
    }
}

#[tokio::test]
async fn an_accepted_issue_no_longer_awaits_acceptance() {
    let board = board("hub-accepted").await;
    let issue = board.linked(41, "hub", true).await;
    sqlx::query("update hub_issues set accepted_at = created_at where issue_id = ?")
        .bind(issue)
        .execute(&board.engine.db.pool)
        .await
        .unwrap();
    let data = board
        .data(format!(
            r#"{{ issue(id: "{issue}") {{ hubIssue {{ awaitingAcceptance }} }} }}"#
        ))
        .await;
    assert_eq!(
        data["issue"]["hubIssue"],
        json!({ "awaitingAcceptance": false })
    );
}

/// Keeps the text of every statement sqlx reports that names `table`.
#[derive(Clone)]
pub(super) struct TableReads {
    table: &'static str,
    seen: Arc<Mutex<Vec<String>>>,
}

impl TableReads {
    /// Begins keeping them, for the rest of the process. sqlx reports a
    /// statement from its connection's own thread, so the subscriber is the
    /// process's; nextest gives each test its own process.
    pub(super) fn begin(table: &'static str) -> Self {
        let reads = Self {
            table,
            seen: Arc::default(),
        };
        subscriber::set_global_default(registry().with(reads.clone())).unwrap();
        reads
    }

    pub(super) fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

/// An event's fields as one text.
#[derive(Default)]
struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        let _ = fmt::write(&mut self.0, format_args!("{field}={value:?} "));
    }
}

impl<S: Subscriber> Layer<S> for TableReads {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() != "sqlx::query" {
            return;
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        if fields.0.contains(self.table) {
            self.seen.lock().unwrap().push(fields.0);
        }
    }
}

#[tokio::test]
async fn a_list_of_tasks_reads_the_links_in_one_statement() {
    let board = board("hub-list").await;
    for number in 1..=5 {
        board.linked(number, "hub", false).await;
    }
    board.task(6).await;
    // The change feed looks up each row written above, in the same table.
    board.engine.db.changes.settled().await;

    let reads = TableReads::begin("hub_issues");
    let data = board
        .data(format!(
            r#"{{ issues(workspaceId: "{}") {{ number hubIssue {{ number }} }} }}"#,
            board.workspace
        ))
        .await;

    let mut listed: Vec<(i64, Option<i64>)> = data["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| {
            (
                issue["number"].as_i64().unwrap(),
                issue["hubIssue"]["number"].as_i64(),
            )
        })
        .collect();
    listed.sort_unstable();
    let mut expected: Vec<(i64, Option<i64>)> = (1..=5).map(|n| (n, Some(n))).collect();
    expected.push((6, None));
    assert_eq!(listed, expected);
    let reads = reads.seen();
    assert_eq!(reads.len(), 1, "{reads:#?}");
}

#[tokio::test]
async fn a_comment_from_the_hub_is_by_its_login() {
    assert_eq!(
        AuthorType::parse("hub").map(AuthorType::as_str),
        Some("hub")
    );
    let board = board("hub-author").await;
    let issue = board.task(41).await;
    // A login can be any name, Lumi's own included.
    for login in ["octocat", "lumi"] {
        comment(&board.engine.db, issue, "hub", login).await;
    }
    let data = board
        .data(format!(
            r#"{{ issue(id: "{issue}") {{ comments(newestFirst: false) {{ author authorType }} }} }}"#
        ))
        .await;
    assert_eq!(
        data["issue"]["comments"],
        json!([
            { "author": "octocat", "authorType": "hub" },
            { "author": "lumi", "authorType": "hub" },
        ])
    );
}

#[tokio::test]
async fn the_text_of_a_task_the_hub_created_is_not_edited_here() {
    let board = board("hub-owned").await;
    let issue = board.linked(41, "hub", false).await;
    for arguments in [
        r#"title: "Mine""#,
        r#"body: "Mine.""#,
        r#"priority: "urgent", dueDate: "2027-02-01", title: "Mine""#,
    ] {
        let refused = board.update(issue, arguments).await;
        assert_eq!(refused.errors.len(), 1, "{arguments} is refused");
        assert_eq!(
            refused.errors[0].message,
            "`HUB-41`'s title and description come from GitHub issue #41. Edit them there."
        );
        let stored = board.stored(issue).await;
        assert_eq!(
            (stored.title.as_str(), stored.body.as_str()),
            ("As filed", "The text.")
        );
        assert_ne!(stored.priority, "urgent", "a refused call changes nothing");
        assert_eq!(stored.due_date, None, "a refused call changes nothing");
    }
}

#[tokio::test]
async fn the_rest_of_a_hub_task_and_the_text_of_a_published_one_are_edited_here() {
    let board = board("hub-open").await;
    let from_hub = board.linked(41, "hub", false).await;
    let changed = board.update(from_hub, r#"priority: "urgent""#).await;
    assert!(changed.errors.is_empty(), "{:?}", changed.errors);
    assert_eq!(board.stored(from_hub).await.priority, "urgent");

    let published = board.linked(42, "hulahoop", false).await;
    let plain = board.task(43).await;
    for issue in [published, plain] {
        let changed = board.update(issue, r#"title: "Mine", body: "Mine.""#).await;
        assert!(changed.errors.is_empty(), "{:?}", changed.errors);
        let stored = board.stored(issue).await;
        assert_eq!(
            (stored.title.as_str(), stored.body.as_str()),
            ("Mine", "Mine.")
        );
    }
}
