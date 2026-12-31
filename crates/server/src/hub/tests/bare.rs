//! A hub that can do neither of the optional things: it asks nobody for a
//! review and keeps no notes on its checks. It logs every call it is sent.

use crate::db::Db;
use crate::engine::Engine;
use crate::hub::{
    CheckDetails, CiRun, ConflictCheck, FailedRun, Hub, HubAccount, HubCheck, HubChecks, HubCi,
    HubFile, HubKind, HubLineComment, HubLogin, HubPull, HubRepoInfo, HubReview, HubUser, MergeHow,
    NewReview, ReviewerRequests,
};
use crate::services::personal_tokens::NewPersonalToken;
use crate::services::projects::NewProject;
use crate::services::repos::NewRepo;
use crate::services::{PersonalTokenService, ProjectService, RepoService};
use anyhow::{bail, Result};
use async_trait::async_trait;
use hulahoop_core::runspec::ReviewCommentInput;
use hulahoop_entity::prelude::Repos;
use hulahoop_entity::repos::Column;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::{env, fs};
use uuid::Uuid;

/// The name the kind is known by, in `repos.hub` and beside the token.
const BARE: &str = "bare";

/// The token stored for the person, which every client must be opened with.
const TOKEN: &str = "bare-token-1234";

/// The kind `bare`: remotes read `bare://owner/name`, and Hulahoop has no
/// login of its own there. Every client it hands out is the same hub.
struct BareKind(Arc<BareHub>);

#[async_trait]
impl HubKind for BareKind {
    fn name(&self) -> &'static str {
        BARE
    }

    fn split_remote(&self, remote: &str) -> Option<(String, String)> {
        let (owner, name) = remote.strip_prefix("bare://")?.split_once('/')?;
        Some((owner.to_string(), name.to_string()))
    }

    fn client(&self, _engine: &Engine, token: &str) -> Arc<dyn Hub> {
        self.0.tokens.lock().unwrap().push(token.to_string());
        self.0.clone()
    }

    async fn login(&self, _engine: &Engine) -> Result<Option<Arc<dyn HubLogin>>> {
        Ok(None)
    }
}

/// The hub: one pull request whose one check failed and says it has notes.
#[derive(Default)]
pub(super) struct BareHub {
    calls: Mutex<Vec<&'static str>>,
    tokens: Mutex<Vec<String>>,
}

impl BareHub {
    /// The name of every method called so far, in order.
    pub(super) fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    /// Fails unless a client was opened, and only with the person's token.
    /// Without this, a caller that never found the hub would look like one
    /// that made no request.
    pub(super) fn assert_opened(&self) {
        let tokens = self.tokens.lock().unwrap();
        assert!(!tokens.is_empty(), "no client of the bare hub was opened");
        assert!(tokens.iter().all(|token| token == TOKEN), "{tokens:?}");
    }

    fn log(&self, method: &'static str) {
        self.calls.lock().unwrap().push(method);
    }

    fn refuse<T>(&self, method: &'static str) -> Result<T> {
        self.log(method);
        bail!("the bare hub does not answer `{method}`")
    }
}

fn pull(number: i64) -> HubPull {
    HubPull {
        number,
        title: "Widen the widget".into(),
        url: format!("bare://acme/widgets/pull/{number}"),
        body: None,
        state: "open".into(),
        draft: false,
        merged: false,
        merged_at: None,
        closed_at: None,
        created_at: None,
        updated_at: None,
        merge_commit_sha: None,
        author: HubUser {
            login: "octo".into(),
            avatar_url: None,
            bot: false,
        },
        head_ref: "widen".into(),
        head_sha: "sha1".into(),
        head_repo: Some("acme/widgets".into()),
        base_ref: "main".into(),
        additions: None,
        deletions: None,
        changed_files: None,
        conflicts: ConflictCheck::Clean,
        requested_reviewers: Vec::new(),
    }
}

#[async_trait]
impl Hub for BareHub {
    async fn account(&self) -> Result<HubAccount> {
        self.refuse("account")
    }

    async fn repo_info(&self, _: &str, _: &str) -> Result<HubRepoInfo> {
        self.refuse("repo_info")
    }

    async fn has_commits(&self, _: &str, _: &str) -> Result<bool> {
        self.refuse("has_commits")
    }

    async fn can_list_pulls(&self, _: &str, _: &str) -> Result<()> {
        self.refuse("can_list_pulls")
    }

    async fn recent_pulls(&self, _: &str, _: &str) -> Result<Vec<HubPull>> {
        self.refuse("recent_pulls")
    }

    async fn open_pulls(&self, _: &str, _: &str) -> Result<Vec<HubPull>> {
        self.refuse("open_pulls")
    }

    async fn pull(&self, _: &str, _: &str, number: i64) -> Result<HubPull> {
        self.log("pull");
        Ok(pull(number))
    }

    async fn files(&self, _: &str, _: &str, _: i64) -> Result<Vec<HubFile>> {
        self.refuse("files")
    }

    async fn reviews(&self, _: &str, _: &str, _: i64) -> Result<Vec<HubReview>> {
        self.refuse("reviews")
    }

    async fn line_comments(&self, _: &str, _: &str, _: i64) -> Result<Vec<HubLineComment>> {
        self.refuse("line_comments")
    }

    async fn unresolved_comments(
        &self,
        _: &str,
        _: &str,
        _: i64,
    ) -> Result<Vec<ReviewCommentInput>> {
        self.log("unresolved_comments");
        Ok(Vec::new())
    }

    async fn checks(&self, _: &str, _: &str, _: &str) -> Result<HubChecks> {
        self.log("checks");
        Ok(HubChecks {
            state: HubCi::Failing,
            checks: vec![HubCheck {
                id: Some(7),
                name: "lint".into(),
                status: "completed".into(),
                conclusion: Some("failure".into()),
                url: None,
                title: Some("2 problems".into()),
                summary: None,
                notes: 2,
            }],
        })
    }

    async fn behind_by(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Option<i64>> {
        self.refuse("behind_by")
    }

    async fn review(&self, _: &str, _: &str, _: i64, _: &NewReview<'_>) -> Result<HubReview> {
        self.refuse("review")
    }

    async fn merge(
        &self,
        _: &str,
        _: &str,
        _: i64,
        _: MergeHow,
        _: &str,
    ) -> Result<Option<String>> {
        self.refuse("merge")
    }

    async fn update_branch(&self, _: &str, _: &str, _: i64, _: &str) -> Result<()> {
        self.refuse("update_branch")
    }

    async fn branch_exists(&self, _: &str, _: &str, _: &str) -> Result<bool> {
        self.refuse("branch_exists")
    }

    async fn delete_branch(&self, _: &str, _: &str, _: &str) -> Result<()> {
        self.refuse("delete_branch")
    }

    async fn failed_ci_runs(&self, _: &str, _: &str, _: &str) -> Result<Vec<FailedRun>> {
        self.refuse("failed_ci_runs")
    }

    async fn ci_run(&self, _: &str, _: &str, _: i64) -> Result<CiRun> {
        self.refuse("ci_run")
    }

    async fn rerun_failed(&self, _: &str, _: &str, _: i64) -> Result<()> {
        self.refuse("rerun_failed")
    }

    fn reviewer_requests(&self) -> Option<&dyn ReviewerRequests> {
        None
    }

    fn check_details(&self) -> Option<&dyn CheckDetails> {
        None
    }
}

/// An engine that knows the bare hub, and one repository on it.
pub(super) struct BareWorld {
    pub(super) engine: Engine,
    pub(super) hub: Arc<BareHub>,
    pub(super) repo: Uuid,
    directory: PathBuf,
}

impl Drop for BareWorld {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

/// A world whose person has a token for the bare hub.
pub(super) async fn bare_world() -> BareWorld {
    let directory = env::temp_dir().join(format!("hulahoop-bare-hub-{}", Uuid::now_v7()));
    let db = Db::open(&directory).await.unwrap();
    let workspace = db.seed_local().await.unwrap();
    let repo = bare_repo(&db, workspace).await;
    let hub = Arc::new(BareHub::default());
    let mut engine = Engine::new(db);
    engine.hubs.add(Arc::new(BareKind(hub.clone())));
    let sealed = engine.vault().unwrap().seal_string(TOKEN).unwrap();
    let user = engine.db.local_user_id().await.unwrap();
    PersonalTokenService::new(&engine.db)
        .store(
            user,
            BARE,
            NewPersonalToken {
                secret_ciphertext: &sealed,
                login: "rez",
                name: None,
                avatar_url: None,
                token_hint: "…1234",
                problems: "[]",
                validated_at: "2026-01-01T00:00:00+00:00",
            },
        )
        .await
        .unwrap();
    BareWorld {
        engine,
        hub,
        repo,
        directory,
    }
}

/// A project's repository at `bare://acme/widgets`, its row naming the hub.
async fn bare_repo(db: &Db, workspace: Uuid) -> Uuid {
    let project = Uuid::now_v7();
    ProjectService::create_in(
        &db.orm,
        NewProject {
            id: project,
            workspace_id: workspace,
            name: "Widgets",
            prefix: "WID",
            color: "#336699",
        },
    )
    .await
    .unwrap();
    let repo = RepoService::new(db)
        .create(NewRepo {
            project_id: project,
            name: "widgets",
            remote_url: "bare://acme/widgets",
            vcs: "jj",
            base_bookmark: "main",
        })
        .await
        .unwrap();
    Repos::update_many()
        .col_expr(Column::Hub, Expr::value(BARE))
        .filter(Column::Id.eq(repo))
        .exec(&db.orm)
        .await
        .unwrap();
    repo
}
