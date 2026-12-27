//! One turn of an agent: preparing the checkout, running the harness, streaming
//! what it says, and the reminder when a turn owes a tool call.

use super::*;
use std::sync::Arc;
use tokio::task::JoinHandle;
use tokio::{task, time};

pub(super) use first_words::FirstWords;
#[cfg(test)]
pub(super) use reminder::read_plan;

mod again;
mod ending;
mod first_words;
mod in_checkout;
mod prepared;
mod reminder;
mod room;
mod scratch;
mod setup;
mod start;
mod stream;
#[cfg(test)]
mod tests;

use prepared::{has_references, Prepared, Step};

impl Executor {
    pub(super) async fn run_run(&self, mut envelope: Value, watch: Arc<RunWatch>) -> Result<()> {
        // The agent reaches MCP at the address this runner reaches the server.
        envelope["spec"]["mcp_url"] = json!(self.client.mcp_url());
        let run = &envelope["run"];
        let spec = &envelope["spec"];
        let run_id = run["id"].as_str().context("run has no id")?.to_string();
        // The agent heartbeats while it works. Before it starts the run still
        // has to look alive: it may be fetching, waiting its turn at a mirror
        // another run is changing, or in the setup command, and the server reaps a
        // run that stays silent for half a minute. The reply says when the
        // server has stopped the run, cancelled or declared dead, and then
        // whatever works for it is killed.
        // However the run ends, nothing of it is left in its control group.
        let _group = CloseGroupOnDrop(watch.meter.clone());
        let keepalive = AbortOnDrop(self.keepalive(&run_id, watch.clone()));
        if spec["first_words"].as_bool() == Some(true) {
            watch.first_words.expect();
        }
        let result = self.execute_run(&run_id, spec, &watch).await;
        drop(keepalive);
        watch.meter.stopped();
        // A repo-less run's scratch directory is private to the run and goes the
        // moment it is over, whatever the outcome; its artifacts stay under
        // runs/<id>/ like any other run's. So does its harness home.
        if is_repo_less(spec) {
            remove_scratch(&self.data_dir, &run_id);
        }
        remove_run_home(&self.data_dir, &run_id);
        if watch.is_stopped() {
            tracing::info!(run_id, "the server stopped the run, so the runner did too");
            return Ok(());
        }
        if let Err(error) = &result {
            tracing::error!(%error, run_id, "run failed to execute");
            let reason = format!("the runner could not execute the run: {error}");
            if let Err(error) = self
                .post_completion(
                    &run_id,
                    watch
                        .meter
                        .attach(ended_before_agent(StopKind::RunnerError, &reason)),
                )
                .await
            {
                tracing::error!(%error, run_id, "the run's last report was not taken");
            }
        }
        result.map(|_| ())
    }

    /// Heartbeats for the run while it lives, stops it once the server says
    /// it is over, and now and then walks its checkout for the room it took.
    pub(super) fn keepalive(&self, run_id: &str, watch: Arc<RunWatch>) -> JoinHandle<()> {
        let (client, run_id) = (self.client.clone(), run_id.to_string());
        tokio::spawn(async move {
            let mut every = time::interval(Duration::from_secs(
                hulahoop_core::HEARTBEAT_INTERVAL_SECS as u64,
            ));
            let mut beats = 0u64;
            loop {
                every.tick().await;
                if let Ok(beat) = client.heartbeat(&run_id, None, None).await {
                    watch.heard(&run_id, &beat);
                }
                beats += 1;
                if beats.is_multiple_of(DISK_SAMPLE_EVERY) {
                    let meter = watch.meter.clone();
                    let _ = task::spawn_blocking(move || meter.sample_disk()).await;
                }
            }
        })
    }

    pub(super) async fn execute_run(
        &self,
        run_id: &str,
        spec: &Value,
        watch: &RunWatch,
    ) -> Result<()> {
        if is_repo_less(spec) {
            return self.execute_scratch_run(run_id, spec, watch).await;
        }
        let mut prepared = Prepared::start();
        let repo_path = host_repository(spec).await?;
        prepared.lap(Step::Fetch);
        self.prepare_references(run_id, spec).await;
        if has_references(spec) {
            prepared.lap(Step::References);
        }
        let checkout = owned_checkout(
            &self.data_dir,
            &spec["checkout_project_id"],
            &spec["issue_id"],
        )?;
        // One run at a time in a task's checkout. The server allows one live
        // run per task, but a run it has a moment ago cancelled or declared dead may
        // still be finishing here, and a cleanup must not delete the checkout
        // under a run; both wait for this.
        let checkout_lock = checkout_lock(&checkout);
        let _in_checkout = checkout_lock.lock().await;
        // The checkout is a workspace of the mirror, so the mirror stays while
        // the run lasts: forgetting it waits.
        let mirror_use = mirror_use(&repo_path);
        let _using_mirror = mirror_use.read().await;
        watch.go_on()?;
        let mut scaffold = None;
        let result = self
            .turn_in_checkout(
                run_id,
                spec,
                watch,
                &repo_path,
                &checkout,
                &mut scaffold,
                &mut prepared,
            )
            .await;
        // A turn that failed on the way still leaves its scaffolding merge
        // behind; it goes before the run is reported failed.
        if let Some(merge) = scaffold.take() {
            let lock = mirror_lock(&repo_path);
            let _turn = lock.lock().await;
            if let Ok(mirror) = Vcs::detect(&repo_path) {
                let _ = mirror.abandon(&merge);
            }
        }
        result
    }

    /// One heartbeat for the agent `pid`; the watch hears the reply.
    pub(super) async fn beat(&self, run_id: &str, pid: i64, watch: &RunWatch) {
        if let Ok(beat) = self.client.heartbeat(run_id, Some(pid), Some(pid)).await {
            watch.heard(run_id, &beat);
        }
    }

    /// Hand back a login the harness refreshed, before the home it is in
    /// goes. Best effort: a failed hand-back costs a sign-in later,
    /// never this run. The login itself is never logged.
    pub(super) async fn hand_back(&self, owner: &str, spec: &Value, home: &Path) {
        let Some((refresh, entry)) = refreshed_login(spec, home) else {
            return;
        };
        let body = json!({ "connector": refresh.connector, "row": refresh.row, "entry": entry });
        match self.client.hand_back_credential(owner, body).await {
            Ok(()) => {
                tracing::info!(owner, connector = %refresh.connector, "handed back a refreshed login")
            }
            Err(error) => tracing::warn!(owner, %error, "could not hand back a refreshed login"),
        }
    }
}
