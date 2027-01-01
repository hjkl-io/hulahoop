//! What the run's home holds for its agent: the sign-in, the tools, the
//! skills and the memories.

use super::*;
use crate::exec::login_sync::LoginSync;
use placed::Placed;
use tree::Tree;

/// What the run's home holds for its agent. Field order is drop order:
/// the login watcher stops before the login files go.
pub(super) struct Held {
    pub(super) env: Vec<(String, String)>,
    pub(super) host_login: Option<HostLogin>,
    pub(super) run_tools: Option<RunTools>,
    pub(super) redactor: Redactor,
    pub(super) login_sync: Option<LoginSync>,
    pub(super) login: LoginFiles,
}

impl Executor {
    /// Puts into the run's home and the checkout what the agent needs. `None`
    /// when the tools could not be reached and the run was reported.
    pub(super) async fn furnish(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        tree: &Tree,
        scaffold: &mut Option<String>,
    ) -> Result<Option<Held>> {
        // Its login files go however the turn ends, after the hand-back has
        // read them.
        let login = LoginFiles::new(turn.spec, &tree.home);
        let env = agent_env(
            turn.spec,
            turn.checkout,
            &self.data_dir,
            &tree.home,
            tree.confine.as_ref(),
            tree.env.as_ref(),
        )?;
        let host_login = HostLogin::take(
            turn.spec,
            &tree.home,
            &login_cache(turn.spec, &self.data_dir),
            host_home().as_deref(),
        );
        let run_tools = match self
            .prepare_tools(turn.spec, turn.adapter, &tree.home)
            .await?
        {
            Ok(run_tools) => run_tools,
            Err(error) => {
                // As for a failed setup: the scaffolding goes before the
                // server hears, since it starts the task's next turn at once.
                if let Some(merge) = scaffold.take() {
                    let _turn = placed.mirror_turn.lock().await;
                    let _ = placed.mirror.abandon(&merge);
                }
                self.stop_without_tools(turn.run_id, turn.watch, &error)
                    .await?;
                return Ok(None);
            }
        };
        let redactor = Redactor::new(turn.spec, &env);
        // Stopped before the hand-back, so it never writes a login file back
        // after the hand-back read it or `LoginFiles` removed it.
        let login_sync = LoginSync::spawn(
            self.client.clone(),
            format!("runs/{}", turn.run_id),
            turn.spec,
            &tree.home,
            redactor.clone(),
        );
        self.write_skills(turn.spec, turn.checkout)?;
        write_memories(turn.spec, turn.checkout)?;
        Ok(Some(Held {
            env,
            host_login,
            run_tools,
            redactor,
            login_sync,
            login,
        }))
    }
}
