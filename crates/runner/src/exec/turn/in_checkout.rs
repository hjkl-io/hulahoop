//! One turn in the task's checkout: the workspace, the setup command, the
//! agent, and what the turn left behind.

use super::prepared::{Prepared, Step};
use super::*;
use std::fs;

mod finish;
mod held;
mod passes;
mod placed;
mod tree;

/// What a turn was given, and what its spec asks for.
struct Turn<'a> {
    run_id: &'a str,
    spec: &'a Value,
    watch: &'a RunWatch,
    repo_path: &'a Path,
    checkout: &'a Path,
    adapter: Adapter,
    artifact_dir: PathBuf,
    base_bookmark: String,
    /// The revision the server resolved, else the bookmark's name.
    start: String,
    issue_id: String,
    attempt: i64,
    model: String,
    system_prompt: String,
    input_path: PathBuf,
    wall_clock: i64,
}

impl<'a> Turn<'a> {
    /// Reads the spec and makes the run's artifact directory.
    fn read(
        run_id: &'a str,
        spec: &'a Value,
        watch: &'a RunWatch,
        repo_path: &'a Path,
        checkout: &'a Path,
    ) -> Result<Self> {
        let adapter = Adapter::parse(spec["adapter"].as_str().unwrap_or_default())
            .ok_or_else(|| anyhow!("unknown adapter in spec"))?;
        let artifact_dir = PathBuf::from(spec["artifact_dir"].as_str().unwrap_or_default());
        fs::create_dir_all(&artifact_dir)?;
        let base_bookmark = spec["base_bookmark"].as_str().unwrap_or("main").to_string();
        // The server resolved the bookmark when it accepted the run. Using the name
        // again here would branch from wherever the bookmark has since moved, and the
        // diff would then blame the agent for commits it never wrote.
        let base_revision = spec["base_revision"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let start = if base_revision.is_empty() {
            base_bookmark.clone()
        } else {
            base_revision
        };
        let issue_id = spec["issue_id"].as_str().unwrap_or_default().to_string();
        let attempt = spec["attempt"].as_i64().unwrap_or(0);
        let model = spec["model"].as_str().unwrap_or_default().to_string();
        let system_prompt = spec["prompt"].as_str().unwrap_or_default().to_string();
        let input_path = PathBuf::from(spec["input_path"].as_str().unwrap_or_default());
        let wall_clock = spec["timeout_minutes"]
            .as_i64()
            .unwrap_or(hulahoop_core::AGENT_WALL_CLOCK_MINUTES);
        Ok(Turn {
            run_id,
            spec,
            watch,
            repo_path,
            checkout,
            adapter,
            artifact_dir,
            base_bookmark,
            start,
            issue_id,
            attempt,
            model,
            system_prompt,
            input_path,
            wall_clock,
        })
    }
}

impl Executor {
    /// One turn in the task's checkout, with the checkout to itself. The
    /// carried turn's scaffolding merge is left in `scaffold` until it is
    /// abandoned, so the caller abandons it on a path out that did not.
    #[expect(
        clippy::too_many_arguments,
        reason = "the timer runs across execute_run and this turn; it is not part of RunWatch"
    )]
    pub(super) async fn turn_in_checkout(
        &self,
        run_id: &str,
        spec: &Value,
        watch: &RunWatch,
        repo_path: &Path,
        checkout: &Path,
        scaffold: &mut Option<String>,
        prepared: &mut Prepared,
    ) -> Result<()> {
        let turn = Turn::read(run_id, spec, watch, repo_path, checkout)?;

        // What the checkout held before this turn; a task's first turn makes
        // the checkout, so all of it counts as the run's.
        let before = if checkout.exists() {
            dir_size(checkout)
        } else {
            0
        };
        watch.meter.watch_disk(checkout, before);

        let (placed, vcs) = placed::place(&turn, scaffold).await?;
        self.say_placed(&turn, &placed).await;
        let mut tree = self.enter_tree(&turn, &placed, vcs, prepared).await?;
        let Some(setup_note) = self
            .set_up(&turn, &placed, &tree, scaffold, prepared)
            .await?
        else {
            return Ok(());
        };
        let Some(held) = self.furnish(&turn, &placed, &tree, scaffold).await? else {
            return Ok(());
        };
        let first = self
            .first_pass(&turn, &placed, &mut tree, &held, &setup_note)
            .await?;
        prepared.lap(Step::Home);
        self.say_prepared(run_id, prepared).await;
        let outcome = self.run_agent(&turn, &placed, &tree, held, first).await?;
        self.finish(&turn, &placed, &tree, outcome, scaffold).await
    }
}
