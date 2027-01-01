//! The tree the repository's commands and the agent run in: its environment,
//! the run's home and sandbox, and the setup command.

use super::*;
use crate::environment::{self, Environment, Machine};
use crate::exec::commands::{InTree, Recorded};
use crate::exec::turn::setup::SetupTurn;
use placed::Placed;

/// The tree the repository's commands and the agent run in.
pub(super) struct Tree {
    pub(super) recorded: Recorded,
    pub(super) env: Box<dyn Environment>,
    pub(super) home: PathBuf,
    /// The sandbox as it stands; `first_pass` tells it the harness's program.
    pub(super) confine: Option<Confinement>,
    /// The checkout's jj, inside the sandbox.
    pub(super) vcs: Vcs,
}

impl Tree {
    /// Where the repository's own commands run.
    pub(super) fn in_tree<'a>(&'a self, turn: &'a Turn<'_>) -> InTree<'a> {
        InTree {
            checkout: turn.checkout,
            artifact_dir: &turn.artifact_dir,
            watch: turn.watch,
            confine: self.confine.as_ref(),
            env: self.env.as_ref(),
        }
    }
}

impl Executor {
    /// Enters the repository's environment and makes the run's home and
    /// sandbox.
    pub(super) async fn enter_tree(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        vcs: Vcs,
        prepared: &mut Prepared,
    ) -> Result<Tree> {
        // After the carry: the working copy it builds starts from the base's tree,
        // which would drop what entering the environment writes before it.
        let recorded = Recorded::from_spec(turn.spec);
        let home_dir = host_home();
        let machine = Machine {
            home: home_dir.as_deref(),
            data_dir: &self.data_dir,
        };
        let env = environment::of(
            recorded.environment.as_deref(),
            turn.checkout,
            &recorded.tools,
            &machine,
        )?;
        {
            let _turn = placed.mirror_turn.lock().await;
            exclude_entered(&placed.mirror, env.as_ref())?;
        }
        env.enter(turn.checkout)?;

        self.client
            .event(
                turn.run_id,
                "checkout",
                json!({ "path": turn.checkout, "base": placed.base, "bookmark": turn.base_bookmark }),
            )
            .await
            .ok();
        prepared.lap(Step::Checkout);

        // The run has a home of its own, gone with the run. It and the sandbox come
        // before the first command that runs the checkout's code, setup included.
        let home = run_home(&self.data_dir, turn.run_id)?;
        let cache = repo_cache(&self.data_dir, turn.spec);
        let confine = confinement(
            turn.spec,
            &TurnPaths {
                workdir: turn.checkout,
                home: &home,
                artifact_dir: &turn.artifact_dir,
                mirror: Some(turn.repo_path),
                cache: cache.as_deref(),
            },
            &self.data_dir,
            env.as_ref(),
            &recorded,
        )?;
        prepared.lap(Step::Environment);
        let vcs = vcs.confined(confine.clone());
        Ok(Tree {
            recorded,
            env,
            home,
            confine,
            vcs,
        })
    }

    /// Runs the setup command and answers what the agent is told about it.
    /// `None` when the run ended there.
    pub(super) async fn set_up(
        &self,
        turn: &Turn<'_>,
        placed: &Placed,
        tree: &Tree,
        scaffold: &mut Option<String>,
        prepared: &mut Prepared,
    ) -> Result<Option<String>> {
        let setup_turn = SetupTurn {
            run_id: turn.run_id,
            spec: turn.spec,
            watch: turn.watch,
            command: &tree.recorded.setup,
            conflicts: placed.conflicts(),
            checkout: turn.checkout,
            vcs: &tree.vcs,
            start: &placed.base,
            mirror: &placed.mirror,
            mirror_turn: &placed.mirror_turn,
            scaffold,
        };
        let Some(setup_note) = self.run_setup(&tree.in_tree(turn), setup_turn).await? else {
            return Ok(None);
        };
        if !tree.recorded.setup.trim().is_empty() {
            prepared.lap(Step::Setup);
        }
        Ok(Some(setup_note))
    }
}
