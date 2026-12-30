//! `hulahoop up`: the server and the runner as two processes of this executable.

use super::platform_data_dir;
use crate::restart::{self, PidFile, Running};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Once;
use std::thread;
use std::time::{Duration, Instant};
use std::{env, fs, future, path};
use tokio::signal::unix;
use tokio::signal::unix::SignalKind;
use tokio::{signal, time};

/// The host that does the work runs two processes: the server owns the state, and
/// the runner owns the mirrors, the checkouts, and the agents. `up` starts both,
/// waits for the server's connection file, points the runner at it, and shuts the
/// other one down when either exits.
#[expect(
    clippy::too_many_lines,
    reason = "longer than the limit when it was set; split it"
)]
pub(super) async fn up(args: &[String]) -> Result<()> {
    restart::watch()?;
    let started = restart::Started::now(args)?;
    let mut data_dir: Option<PathBuf> = None;
    let mut listen: Option<String> = None;
    let mut port: Option<String> = None;
    let mut registration: Option<String> = None;
    let mut agent_sandbox: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--data-dir" => {
                index += 1;
                data_dir = Some(PathBuf::from(
                    args.get(index).context("--data-dir needs a path")?,
                ));
            }
            "--listen" => {
                index += 1;
                listen = Some(
                    args.get(index)
                        .context("--listen needs an address")?
                        .clone(),
                );
            }
            "--port" => {
                index += 1;
                port = Some(args.get(index).context("--port needs a number")?.clone());
            }
            "--registration" => {
                index += 1;
                registration = Some(
                    args.get(index)
                        .context("--registration needs closed, invite or open")?
                        .clone(),
                );
            }
            "--agent-sandbox" => {
                index += 1;
                agent_sandbox = Some(
                    args.get(index)
                        .context("--agent-sandbox needs on or off")?
                        .clone(),
                );
            }
            other => bail!("unknown argument {other}"),
        }
        index += 1;
    }

    let data_dir = match data_dir {
        Some(dir) => dir,
        None => platform_data_dir()?,
    };
    fs::create_dir_all(&data_dir)?;

    let mut server_args: Vec<String> = vec!["--data-dir".into(), data_dir.display().to_string()];
    if let Some(listen) = &listen {
        server_args.push("--listen".into());
        server_args.push(listen.clone());
    }
    if let Some(port) = &port {
        server_args.push("--port".into());
        server_args.push(port.clone());
    }

    if let Some(registration) = &registration {
        server_args.push("--registration".into());
        server_args.push(registration.clone());
    }

    if let Some(agent_sandbox) = &agent_sandbox {
        server_args.push("--agent-sandbox".into());
        server_args.push(agent_sandbox.clone());
    }

    let connection_path = data_dir.join("connection.json");

    // One data directory holds exactly one connection file, so it can hold exactly one
    // live server: a second one would overwrite the file the first one's clients are
    // using, and the token with it.
    if let Some((url, pid, running_port)) = already_running(&connection_path) {
        let wanted = port
            .as_deref()
            .and_then(|text| text.parse::<i64>().ok())
            .unwrap_or(running_port);
        if wanted == running_port {
            tracing::info!(
                "a server is already up on this data directory; nothing to do url={url} pid={pid} \
                 (stop it with `kill {pid}`)"
            );
            return Ok(());
        }
        bail!(
            "a server is already up on this data directory at {url} (pid {pid}, port {running_port}), \
             and the data directory holds one connection file. Stop it with `kill {pid}` first, \
             use that server, or pick another --data-dir."
        );
    }

    // Anything left here is stale, and a stale file reads like a live server.
    let _ = fs::remove_file(&connection_path);

    let mut server = spawn(&["serve"], &server_args, &[])?;

    let deadline = Instant::now() + Duration::from_secs(30);
    let connection = loop {
        if let Ok(bytes) = fs::read(&connection_path) {
            if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                break value;
            }
        }
        if let Some(status) = server.try_wait()? {
            bail!("the server exited with {status} before it was ready");
        }
        if Instant::now() > deadline {
            let _ = server.kill();
            bail!(
                "the server did not write {} within 30s",
                connection_path.display()
            );
        }
        thread::sleep(Duration::from_millis(100));
    };

    let pid_file = PidFile::write(&data_dir)?;
    let url = connection["url"]
        .as_str()
        .map(|url| url.to_string())
        .unwrap_or_else(|| format!("http://127.0.0.1:{}", connection["port"]));
    let token = connection["token"].as_str().unwrap_or_default().to_string();
    let mut runner = spawn(
        &["runner"],
        &runner_args(&data_dir, &url),
        &[("HULAHOOP_TOKEN", token.as_str())],
    )?;
    tracing::info!(
        server = %url,
        data_dir = %data_dir.display(),
        token_file = %connection_path.display(),
        "server and runner are up; the desktop needs the token in that file (jq -r .token …)"
    );

    // Ctrl-C in `just dev` reaches this process only, so the children have to be
    // stopped here. Otherwise the server keeps the port and the next `just dev`
    // fails with "Address already in use".
    loop {
        if let Some(status) = runner.try_wait()? {
            let _ = server.kill();
            let _ = server.wait();
            let _ = fs::remove_file(&connection_path);
            if !status.success() {
                bail!("the runner exited with {status}");
            }
            return Ok(());
        }
        if let Some(status) = server.try_wait()? {
            let _ = runner.kill();
            let _ = runner.wait();
            let _ = fs::remove_file(&connection_path);
            bail!("the server exited with {status}");
        }
        if interrupted() {
            let _ = runner.kill();
            let _ = server.kill();
            let _ = runner.wait();
            let _ = server.wait();
            // The server removes this itself on its own Ctrl-C; a SIGKILL leaves it
            // behind, and a stale file tells the next reader the wrong token.
            let _ = fs::remove_file(&connection_path);
            tracing::info!("stopped");
            return Ok(());
        }
        if restart::asked() {
            let running = Running {
                server: &mut server,
                runner: &mut runner,
                connection: &connection_path,
                pid_file,
            };
            return Err(restart::again(&started, running));
        }
        time::sleep(Duration::from_millis(500)).await;
    }
}

/// Ctrl-C or SIGTERM, watched once in the background: `timeout`, `kill`, and a
/// closed terminal all send the second one.
fn interrupted() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FLAG: AtomicBool = AtomicBool::new(false);
    static ONCE: Once = Once::new();

    ONCE.call_once(|| {
        tokio::spawn(async {
            #[cfg(unix)]
            {
                let mut term = unix::signal(SignalKind::terminate()).ok();
                tokio::select! {
                    _ = signal::ctrl_c() => {}
                    _ = async {
                        match term.as_mut() {
                            Some(stream) => {
                                stream.recv().await;
                            }
                            None => future::pending::<()>().await,
                        }
                    } => {}
                }
            }
            #[cfg(not(unix))]
            {
                let _ = tokio::signal::ctrl_c().await;
            }
            FLAG.store(true, Ordering::SeqCst);
        });
    });

    FLAG.load(Ordering::SeqCst)
}

/// The arguments `up` gives its runner. The token is not one of them: it goes
/// in `HULAHOOP_TOKEN`, because arguments show in `ps`.
pub(super) fn runner_args(data_dir: &path::Path, url: &str) -> Vec<String> {
    vec![
        "--data-dir".to_string(),
        data_dir.display().to_string(),
        "--server".to_string(),
        url.to_string(),
    ]
}

/// Starts another instance of this executable, so `up` needs no second binary.
/// `envs` is for secrets: unlike arguments, `ps` does not show them.
fn spawn(command: &[&str], args: &[String], envs: &[(&str, &str)]) -> Result<Child> {
    let exe = env::current_exe().context("locating this executable")?;
    Command::new(&exe)
        .args(command)
        .args(args)
        .envs(envs.iter().copied())
        .spawn()
        .with_context(|| format!("starting {}", command.join(" ")))
}

/// The url and pid of a server that is still alive on this data directory, if the
/// connection file names one and the requested port matches.
pub(super) fn already_running(path: &path::Path) -> Option<(String, i64, i64)> {
    let bytes = fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let pid = value.get("pid")?.as_i64()?;
    let port = value.get("port")?.as_i64()?;
    let alive = Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if !alive {
        return None;
    }
    let url = value.get("url")?.as_str()?.to_string();
    Some((url, pid, port))
}
