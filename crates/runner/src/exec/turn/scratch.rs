//! A run on a task with no repository: a scratch directory, the agent and
//! its closing message.

use super::super::commands::Recorded;
use super::super::login_sync::LoginSync;
use super::prepared::{has_references, Prepared, Step};
use super::reminder::{read_plan, ReminderPass};
use super::*;
use crate::environment;
use std::fs;

impl Executor {
    /// A run on a task with no repository: an empty scratch directory, the
    /// agent, and its closing message. No repository, lock, clone, workspace,
    /// setup, checks, diff, commit or push — there is nothing to change but the
    /// answer.
    #[expect(
        clippy::too_many_lines,
        reason = "longer than the limit when it was set; split it"
    )]
    pub(super) async fn execute_scratch_run(
        &self,
        run_id: &str,
        spec: &Value,
        watch: &RunWatch,
    ) -> Result<()> {
        let mut prepared = Prepared::start();
        let meter = &watch.meter;
        let adapter = Adapter::parse(spec["adapter"].as_str().unwrap_or_default())
            .ok_or_else(|| anyhow!("unknown adapter in spec"))?;
        let scratch = prepare_scratch(&self.data_dir, run_id)?;
        // The scratch directory starts empty, so all of it is the run's.
        meter.watch_disk(&scratch, 0);
        let artifact_dir = PathBuf::from(spec["artifact_dir"].as_str().unwrap_or_default());
        fs::create_dir_all(&artifact_dir)?;
        let model = spec["model"].as_str().unwrap_or_default().to_string();
        let system_prompt = spec["prompt"].as_str().unwrap_or_default().to_string();
        let input_path = PathBuf::from(spec["input_path"].as_str().unwrap_or_default());
        let wall_clock = spec["timeout_minutes"]
            .as_i64()
            .unwrap_or(hulahoop_core::AGENT_WALL_CLOCK_MINUTES);

        self.client
            .event(
                run_id,
                "checkout",
                json!({ "path": scratch, "scratch": true }),
            )
            .await
            .ok();

        self.prepare_references(run_id, spec).await;
        if has_references(spec) {
            prepared.lap(Step::References);
        }
        // The run has a home of its own, gone with the run; its login files
        // go however this function ends, after the hand-back has read them.
        let home = run_home(&self.data_dir, run_id)?;
        // With no repository there is nothing to set up or format, and the
        // tools are the host's.
        let tree_env = environment::host();
        let confine = confinement(
            spec,
            &TurnPaths {
                workdir: &scratch,
                home: &home,
                artifact_dir: &artifact_dir,
                mirror: None,
                cache: None,
            },
            &self.data_dir,
            tree_env,
            &Recorded::default(),
        )?;
        prepared.lap(Step::Environment);
        let login = LoginFiles::new(spec, &home);
        let env = agent_env(
            spec,
            &scratch,
            &self.data_dir,
            &home,
            confine.as_ref(),
            tree_env,
        )?;
        let host_login = HostLogin::take(
            spec,
            &home,
            &login_cache(spec, &self.data_dir),
            host_home().as_deref(),
        );
        let run_tools = match self.prepare_tools(spec, adapter, &home).await? {
            Ok(run_tools) => run_tools,
            Err(error) => return self.stop_without_tools(run_id, watch, &error).await,
        };
        let redactor = Redactor::new(spec, &env);
        // Stopped before the hand-back, so it never writes a login file back
        // after the hand-back read it or `LoginFiles` removed it.
        let login_sync = LoginSync::spawn(
            self.client.clone(),
            format!("runs/{run_id}"),
            spec,
            &home,
            redactor.clone(),
        );
        self.write_skills(spec, &scratch)?;
        write_memories(spec, &scratch)?;
        let agent_name = spec["agent_name"].as_str().unwrap_or_default();
        let message = adapter::scratch_message_for(agent_name, &input_path, &scratch);
        let prompt_file = adapter::write_system_prompt(&artifact_dir, &system_prompt)?;
        let session = adapter::Session {
            id: run_id,
            home: &home,
            pass: adapter::Pass::First,
        };
        let invocation = adapter::invocation(
            adapter,
            &model,
            &prompt_file,
            &message,
            run_tools.as_ref(),
            run_tools.as_ref().map(|_| &session),
        )?;
        let (invocation, confine) = confine_invocation(invocation, confine)?;
        prepared.lap(Step::Home);
        self.say_prepared(run_id, &prepared).await;
        let started = Instant::now();
        let mut outcome = self
            .spawn_and_stream(
                run_id,
                &scratch,
                &artifact_dir,
                &invocation,
                &system_prompt,
                &message,
                &env,
                wall_clock,
                None,
                &redactor,
                watch,
                confine.as_ref(),
            )
            .await;
        // The reminder pass needs the login files, so it comes before they go.
        if let (Ok(outcome), Some(tools)) = (outcome.as_mut(), run_tools.as_ref()) {
            let pass = ReminderPass {
                adapter,
                model: &model,
                prompt_file: &prompt_file,
                tools,
                mcp_url: spec["mcp_url"].as_str().unwrap_or_default(),
                mcp_token: spec["mcp_token"].as_str().unwrap_or_default(),
                home: &home,
                first: &invocation,
                workdir: &scratch,
                artifact_dir: &artifact_dir,
                system_prompt: &system_prompt,
                env: &env,
                redactor: &redactor,
                confine: confine.as_ref(),
                wall_clock_minutes: wall_clock,
                started,
                changed: false,
                live_diff: None,
                login_sync: login_sync.as_ref(),
            };
            self.try_again_if_cut_off(run_id, watch, outcome, &pass)
                .await;
            self.remind_if_owed(run_id, watch, outcome, pass).await;
        }
        if let Some(login_sync) = login_sync {
            login_sync.stop().await;
        }
        self.hand_back(&format!("runs/{run_id}"), spec, &home).await;
        if let Some(host_login) = &host_login {
            host_login.keep(&home);
        }
        drop(login);
        let outcome = outcome?;
        watch.go_on()?;
        meter.disk_after(dir_size(&scratch));

        let artifact_limit_hit = dir_size(&artifact_dir) > hulahoop_core::ARTIFACT_LIMIT_BYTES;
        self.post_completion(
            run_id,
            meter.attach(json!({
                "status": run_status(&outcome),
                "exit_code": outcome.exit_code,
                "error": outcome.error,
                "stop_kind": outcome.stop.map(StopKind::as_str),
                "diff": "",
                "changed_paths": Vec::<String>::new(),
                "commit": Value::Null,
                "body": outcome.final_text,
                "reminded": outcome.reminded,
                "tried_again": outcome.tried_again,
                "session_expired": outcome.session_expired,
                "plan": read_plan(&artifact_dir),
                "artifact_limit_hit": artifact_limit_hit,
                "transcript": transcript_tail(&outcome),
                "sandbox": sandbox_report(confine.as_ref()),
            })),
        )
        .await?;
        Ok(())
    }
}
