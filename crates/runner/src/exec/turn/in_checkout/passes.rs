//! The agent's passes: what the first one starts with, the second try and the
//! reminder after it, and the sign-in handed back.

use super::*;
use crate::exec::turn::reminder::{may_remind, ReminderPass};
use crate::live::LiveDiffSource;
use held::Held;
use placed::Placed;
use tree::Tree;

/// What the first pass starts with.
pub(super) struct FirstPass {
    pub(super) message: String,
    pub(super) system_prompt: String,
    pub(super) prompt_file: PathBuf,
    pub(super) invocation: adapter::Invocation,
    pub(super) live_diff: Option<LiveDiffSource>,
}

impl Executor {
    /// Words the agent's message and prompt, and builds the command that
    /// starts it. Tells the tree's sandbox the harness's program.
    pub(super) async fn first_pass(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        tree: &mut Tree,
        held: &Held,
        setup_note: &str,
    ) -> Result<FirstPass> {
        let agent_name = turn.spec["agent_name"].as_str().unwrap_or_default();
        let mut message = adapter::message_for(agent_name, &turn.input_path, turn.checkout);
        if placed.resumed {
            message.push_str(unfinished_note());
        }
        let conflicts = placed.conflicts();
        if !conflicts.is_empty() {
            message.push_str(&conflict_note(
                turn.spec["repo_base_bookmark"].as_str().unwrap_or("main"),
                conflicts,
            ));
        }
        message.push_str(setup_note);

        // Every adapter goes through the same spawn path, the fake one included:
        // a test that does not exercise the real plumbing proves nothing about it.
        let system_prompt = format!(
            "{}{}",
            turn.system_prompt,
            adapter::repo_instructions(turn.adapter, turn.checkout)
        );
        let prompt_file = adapter::write_system_prompt(&turn.artifact_dir, &system_prompt)?;
        let session = adapter::Session {
            id: turn.run_id,
            home: &tree.home,
            pass: adapter::Pass::First,
        };
        let invocation = adapter::invocation(
            turn.adapter,
            &turn.model,
            &prompt_file,
            &message,
            held.run_tools.as_ref(),
            held.run_tools.as_ref().map(|_| &session),
        )?;
        let (invocation, confine) = confine_invocation(invocation, tree.confine.take())?;
        tree.confine = confine;
        // The base is resolved once, before the agent starts: from here on the
        // live diff only reads the checkout with git, never with jj.
        let resolved = {
            let _turn = placed.mirror_turn.lock().await;
            tree.vcs.resolve(&placed.base)
        };
        let live_diff = match resolved {
            Ok(commit) => LiveDiffSource::new(turn.checkout, &commit, tree.confine.clone()).await,
            Err(error) => {
                tracing::debug!(run_id = turn.run_id, %error, "could not resolve the live diff's base");
                None
            }
        };
        if live_diff.is_none() {
            tracing::info!(run_id = turn.run_id, checkout = %turn.checkout.display(), "git cannot read this checkout; no live diff for this run");
        }
        Ok(FirstPass {
            message,
            system_prompt,
            prompt_file,
            invocation,
            live_diff,
        })
    }

    /// Runs the agent to its end, then hands its sign-in back and removes the
    /// login files. An error when the run was stopped.
    pub(super) async fn run_agent(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        tree: &Tree,
        held: Held,
        first: FirstPass,
    ) -> Result<Outcome> {
        let started = Instant::now();
        let mut outcome = self
            .spawn_and_stream(
                turn.run_id,
                turn.checkout,
                &turn.artifact_dir,
                &first.invocation,
                &first.system_prompt,
                &first.message,
                &held.env,
                turn.wall_clock,
                first.live_diff.clone(),
                &held.redactor,
                turn.watch,
                tree.confine.as_ref(),
            )
            .await;
        // The second try and the reminder need the login files, so they come
        // before those go. A restore that fails ends the turn after the
        // hand-back, so the login files still go back.
        let mut restored = Ok(());
        if let (Ok(outcome), Some(tools)) = (outcome.as_mut(), held.run_tools.as_ref()) {
            let pass = ReminderPass {
                adapter: turn.adapter,
                model: &turn.model,
                prompt_file: &first.prompt_file,
                tools,
                mcp_url: turn.spec["mcp_url"].as_str().unwrap_or_default(),
                mcp_token: turn.spec["mcp_token"].as_str().unwrap_or_default(),
                home: &tree.home,
                first: &first.invocation,
                workdir: turn.checkout,
                artifact_dir: &turn.artifact_dir,
                system_prompt: &first.system_prompt,
                env: &held.env,
                redactor: &held.redactor,
                confine: tree.confine.as_ref(),
                wall_clock_minutes: turn.wall_clock,
                started,
                changed: false,
                live_diff: first.live_diff,
                login_sync: held.login_sync.as_ref(),
            };
            self.try_again_if_cut_off(turn.run_id, turn.watch, outcome, &pass)
                .await;
            let changed = may_remind(outcome, turn.watch) && {
                let _turn = placed.mirror_turn.lock().await;
                restored = leave_tracked(&tree.vcs, turn.checkout, &placed.tracked);
                // An error here only costs the reminder for a commit title:
                // the ending reads the checkout again and fails the turn if
                // jj still cannot answer.
                restored.is_ok()
                    && tree
                        .vcs
                        .changed_paths(turn.checkout, &placed.base)
                        .is_ok_and(|paths| !paths.is_empty())
            };
            let pass = ReminderPass { changed, ..pass };
            self.remind_if_owed(turn.run_id, turn.watch, outcome, pass)
                .await;
        }
        if let Some(login_sync) = held.login_sync {
            login_sync.stop().await;
        }
        self.hand_back(&format!("runs/{}", turn.run_id), turn.spec, &tree.home)
            .await;
        if let Some(host_login) = &held.host_login {
            host_login.keep(&tree.home);
        }
        drop(held.login);
        restored?;
        let outcome = outcome?;
        // A stopped run publishes nothing: the server has already ended it,
        // and the task may have moved on.
        turn.watch.go_on()?;
        Ok(outcome)
    }
}
