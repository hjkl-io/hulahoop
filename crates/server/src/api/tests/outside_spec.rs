//! A run's input says which text someone outside the workspace wrote:
//! `from_outside` holds their hub login, on the task, on a comment and on the
//! parent. Everything else has no such key.

use super::build_run_spec;
use crate::db::{now_rfc3339, Db};
use crate::engine::Engine;
use crate::services::tests::rows::{comment, hub_comment, hub_link, repository, task};
use crate::services::{HubIssueService, IssueLinkService, RunService};
use chrono::{Duration, Utc};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{env, fs};
use uuid::Uuid;

struct Fixture {
    directory: PathBuf,
    engine: Engine,
    workspace: Uuid,
    repo: Uuid,
    agent: Uuid,
    /// The person who owns the workspace.
    user: Uuid,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

async fn fixture() -> Fixture {
    let directory = env::temp_dir().join(format!("hulahoop-outside-spec-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    let workspace = db.seed_local().await.unwrap();
    let repo = repository(&db, workspace).await;
    let user = db.local_user_id().await.unwrap();
    let agent = Uuid::now_v7();
    let now = now_rfc3339();
    sqlx::query("insert into agents (id, workspace_id, name, adapter, model, created_at, updated_at) values (?,?, 'Developer','fake','fake',?,?)")
        .bind(agent).bind(workspace).bind(&now).bind(&now).execute(&db.pool).await.unwrap();
    Fixture {
        directory,
        engine: Engine::new(db),
        workspace,
        repo,
        agent,
        user,
    }
}

impl Fixture {
    fn db(&self) -> &Db {
        &self.engine.db
    }

    /// The task `HUB-{number}`, which is no hub issue.
    async fn plain(&self, number: i64) -> Uuid {
        task(self.db(), self.workspace, self.repo, number).await
    }

    /// The task `HUB-{number}`, tied to a hub issue of the same number.
    async fn linked(&self, number: i64, created_by: &str, outside: bool) -> Uuid {
        let issue = self.plain(number).await;
        hub_link(self.db(), issue, self.repo, number, created_by, outside).await;
        issue
    }

    /// A run of the Developer on `issue` with no checkout, started `ago`.
    async fn run(&self, issue: Uuid, status: &str, ago: Duration) -> Uuid {
        let run = Uuid::now_v7();
        let artifacts = self.directory.join(run.to_string());
        fs::create_dir_all(&artifacts).unwrap();
        let at = Utc::now() - ago;
        sqlx::query("insert into runs (id, issue_id, repo_id, agent_id, attempt, base_bookmark, prompt_revision, artifact_dir, status, model, started_at, created_at) values (?,?,null,?,1,'','prompt',?,?,'fake',?,?)")
            .bind(run).bind(issue).bind(self.agent)
            .bind(artifacts.to_string_lossy().to_string()).bind(status).bind(at).bind(at)
            .execute(&self.db().pool).await.unwrap();
        run
    }

    /// The envelope and the `input.json` that `run` is handed.
    async fn claim(&self, run: Uuid) -> (Value, Value) {
        let run = RunService::new(self.db()).get(run).await.unwrap();
        let envelope = build_run_spec(&self.engine, &run).await.unwrap();
        let input = fs::read_to_string(Path::new(&run.artifact_dir).join("input.json")).unwrap();
        (envelope, serde_json::from_str(&input).unwrap())
    }

    /// The `input.json` of a new run on `issue`.
    async fn input(&self, issue: Uuid) -> Value {
        let run = self.run(issue, "running", Duration::zero()).await;
        self.claim(run).await.1
    }
}

/// The one comment by `author` in a run's input.
fn by<'a>(input: &'a Value, author: &str) -> &'a Value {
    let comments = input["comments"].as_array().unwrap();
    let found: Vec<&Value> = comments.iter().filter(|c| c["author"] == author).collect();
    assert_eq!(found.len(), 1, "one comment by {author}: {comments:?}");
    found[0]
}

#[tokio::test]
async fn an_outside_task_and_its_outside_comments_carry_the_login() {
    let fixture = fixture().await;
    let issue = fixture.linked(1, "hub", true).await;
    fixture.run(issue, "succeeded", Duration::seconds(30)).await;
    hub_comment(fixture.db(), issue, fixture.repo, "stranger", true).await;
    hub_comment(fixture.db(), issue, fixture.repo, "maintainer", false).await;

    let input = fixture.input(issue).await;

    assert_eq!(input["issue"]["from_outside"], "octocat");
    let outside = by(&input, "stranger");
    assert_eq!(outside["from_outside"], "stranger");
    assert_eq!(outside["body"], "Same here.");
    assert!(by(&input, "maintainer").get("from_outside").is_none());
}

#[tokio::test]
async fn text_from_inside_has_no_from_outside_key() {
    let fixture = fixture().await;
    for issue in [
        fixture.plain(1).await,
        fixture.linked(2, "hub", false).await,
        fixture.linked(3, "hulahoop", true).await,
    ] {
        let user = fixture.user.to_string();
        comment(fixture.db(), issue, "human", &user).await;
        hub_comment(fixture.db(), issue, fixture.repo, "maintainer", false).await;

        let input = fixture.input(issue).await;

        assert_eq!(input["comments"].as_array().unwrap().len(), 2, "{input}");
        assert!(!input.to_string().contains("from_outside"), "{input}");
    }
}

#[tokio::test]
async fn an_accepted_task_still_says_who_wrote_it() {
    let fixture = fixture().await;
    let issue = fixture.linked(1, "hub", true).await;
    let accepted = HubIssueService::new(fixture.db())
        .accept(issue, fixture.user, &now_rfc3339())
        .await
        .unwrap();
    assert!(accepted);

    let input = fixture.input(issue).await;

    assert_eq!(input["issue"]["from_outside"], "octocat");
}

#[tokio::test]
async fn a_sub_task_is_told_its_parent_came_from_outside() {
    let fixture = fixture().await;
    let links = IssueLinkService::new(fixture.db());
    let outside = fixture.linked(1, "hub", true).await;
    let ordinary = fixture.plain(2).await;
    let (first, second) = (fixture.plain(3).await, fixture.plain(4).await);
    for (child, parent) in [(first, outside), (second, ordinary)] {
        links
            .place_under(child, parent, &now_rfc3339())
            .await
            .unwrap();
    }

    let input = fixture.input(first).await;
    assert_eq!(input["part_of"]["key"], "HUB-1");
    assert_eq!(input["part_of"]["from_outside"], "octocat");
    assert!(input["issue"].get("from_outside").is_none());

    let input = fixture.input(second).await;
    assert_eq!(input["part_of"]["key"], "HUB-2");
    assert!(input["part_of"].get("from_outside").is_none());
}

/// Whatever stamps the run, a hub comment is not a person's word to reply to.
#[tokio::test]
async fn a_hub_comment_is_never_started_by() {
    let fixture = fixture().await;
    for (number, outside) in [(1, true), (2, false)] {
        let issue = fixture.linked(number, "hub", outside).await;
        let said = hub_comment(fixture.db(), issue, fixture.repo, "stranger", outside).await;
        let run = fixture.run(issue, "running", Duration::zero()).await;
        let stamped = RunService::new(fixture.db())
            .set_reply_to(run, said)
            .await
            .unwrap();
        assert!(stamped);

        let (envelope, input) = fixture.claim(run).await;

        assert!(
            input.get("started_by").is_none_or(Value::is_null),
            "{input}"
        );
        assert_ne!(envelope["first_words"], Value::Bool(true));
    }
}

#[tokio::test]
async fn a_hub_comment_does_not_answer_a_blocked_task() {
    let fixture = fixture().await;
    let issue = fixture.linked(1, "hub", true).await;
    let agent = fixture.agent.to_string();
    let question = comment(fixture.db(), issue, "agent", &agent).await;
    sqlx::query("update issues set pinned_comment_id = ? where id = ?")
        .bind(question)
        .bind(issue)
        .execute(&fixture.db().pool)
        .await
        .unwrap();
    hub_comment(fixture.db(), issue, fixture.repo, "stranger", true).await;

    let run = fixture.run(issue, "running", Duration::zero()).await;
    let (_, input) = fixture.claim(run).await;
    assert!(input["blocked_answer"].is_null(), "{input}");

    let user = fixture.user.to_string();
    comment(fixture.db(), issue, "human", &user).await;
    let (_, input) = fixture.claim(run).await;
    assert!(
        input["blocked_answer"].is_object(),
        "a person's comment does answer it: {input}"
    );
}
