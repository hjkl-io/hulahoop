//! One binary, several jobs: `hulahoop up` runs the server and the runner,
//! `serve` and `runner` run one of them, and `seed`/`doctor` set a repo up and
//! check the machine. The server and runner are still separate *processes* —
//! `up` re-execs this same executable — because a crashed agent must not take the
//! server with it, and each run is killed by process group.

use anyhow::{bail, Result};
use doctor::doctor;
use hulahoop_server::user_cmd;
use seed::seed;
use std::env;
use std::path::PathBuf;
#[cfg(test)]
use up::runner_args;
use up::{already_running, up};

mod bundled;
mod doctor;
mod install;
mod parent;
mod prerequisites;
mod requirements;
mod restart;
mod seed;
mod up;
mod update;

#[tokio::main]
async fn main() -> Result<()> {
    bundled::put_tools_first();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("serve") => {
            parent::exit_with_parent();
            hulahoop_server::serve(args[1..].to_vec()).await
        }
        Some("runner") => {
            parent::exit_with_parent();
            hulahoop_runner::run(args[1..].to_vec()).await
        }
        Some("user") => user_cmd::run(args[1..].to_vec()).await,
        Some("up") => up(&args[1..]).await,
        Some("doctor") => doctor().await,
        Some("seed") => seed(&args[1..]).await,
        Some("install") => install::run(&args[1..]),
        Some("update") => update::run(&args[1..]).await,
        Some("help") | Some("--help") | Some("-h") | None => {
            println!(
                "hulahoop — the acceptance loop that keeps coding agents honest\n\
                 \n\
                 usage:\n  \
                 hulahoop up [--listen ADDR] [--port N] [--data-dir DIR]   server and runner\n  \
                 \x20                [--registration closed|invite|open]      (or HULAHOOP_REGISTRATION)\n  \
                 \x20                [--agent-sandbox on|off]                 (or HULAHOOP_AGENT_SANDBOX)\n  \
                 hulahoop serve [--data-dir DIR] [--port N]                just the server\n  \
                 hulahoop user create --owner --name N --email E           first owner, headless\n  \
                 hulahoop user setup-link                                  a fresh setup link\n  \
                 hulahoop runner [--server URL]                            just the runner\n  \
                 \x20                (token: HULAHOOP_TOKEN; --token T shows in ps)\n  \
                 hulahoop seed --repo URL|PATH [--name NAME]               register a repo\n  \
                 hulahoop doctor                                           check this machine\n  \
                 hulahoop install [--listen ADDR] [--port N] [--refresh-path]  a service (Linux)\n  \
                 \x20                [--install-packages] [--sandbox narrow|wide]  answer ahead\n  \
                 \x20                [--prerequisites-by-hand]                change nothing it needs\n  \
                 hulahoop update                                           install the latest release\n  \
                 hulahoop update --check                                   show the installed and the latest\n  \
                 hulahoop update --wait                                    wait for the work in flight first"
            );
            Ok(())
        }
        Some(other) => bail!("unknown command {other}; try `hulahoop help`"),
    }
}

fn platform_data_dir() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("HULAHOOP_DATA") {
        return Ok(PathBuf::from(dir));
    }
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        if cfg!(target_os = "macos") {
            return Ok(home.join("Library/Application Support/hulahoop"));
        }
        if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
            return Ok(PathBuf::from(xdg).join("hulahoop"));
        }
        return Ok(home.join(".local/share/hulahoop"));
    }
    bail!("cannot locate a data directory; pass --data-dir or set HULAHOOP_DATA")
}

#[cfg(test)]
#[path = "tests/secret_tests.rs"]
mod secret_tests;
