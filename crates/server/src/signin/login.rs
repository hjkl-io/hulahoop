//! One login: starting Pi on a pseudo-terminal, driving it to its end and
//! sealing what it wrote.

use super::pass_through_env;
use super::registry::{Control, Session};
use crate::engine::Engine;
use anyhow::{Context as _, Result};
use hulahoop_core::credential;
use hulahoop_core::credential::PI_AUTH_FILE;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::result;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Child;
use tokio::sync::mpsc;
use tokio::time;
use uuid::Uuid;

/// How long a finished sign-in stays readable, so a screen polling it sees the end.
const KEEP_FINISHED: Duration = Duration::from_secs(10 * 60);

pub(super) struct Login {
    pub(super) provider: &'static str,
    pub(super) home: PathBuf,
    pub(super) child: Child,
    pub(super) pty: pty_process::Pty,
}

pub(super) fn spawn_login(
    pi: &Path,
    provider: &str,
    home: &Path,
) -> Result<(Child, pty_process::Pty)> {
    let (pty, pts) = pty_process::open().context("could not open a terminal for the sign-in")?;
    // Wide enough that Pi never wraps the sign-in link across lines.
    pty.resize(pty_process::Size::new(50, 2000))?;
    let child = pty_process::Command::new(pi)
        .args(["auth", "login", provider, "--no-browser"])
        .env_clear()
        .env("HOME", home)
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        .env("NO_COLOR", "1")
        .env("TERM", "dumb")
        .envs(pass_through_env())
        .current_dir(home)
        .kill_on_drop(true)
        .spawn(pts)
        .with_context(|| format!("could not start `{}`", pi.display()))?;
    Ok((child, pty))
}

/// Everything after the start: relay Pi's output, pass the code, stop on
/// cancel or timeout, and seal the login when Pi writes one.
pub(super) async fn drive(
    engine: Arc<Engine>,
    id: Uuid,
    session: Arc<Session>,
    login: Login,
    mut controls: mpsc::UnboundedReceiver<Control>,
) {
    let Login {
        provider,
        home,
        mut child,
        pty,
    } = login;
    let (mut reader, mut writer) = pty.into_split();
    let mut read_task = {
        let session = session.clone();
        tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            // A pty reports EIO once the child is gone; that is its end of file.
            while let Ok(size) = reader.read(&mut chunk).await {
                if size == 0 {
                    break;
                }
                let Ok(mut output) = session.output.lock() else {
                    break;
                };
                let parsed = output.push(&chunk[..size]);
                session.view.send_modify(|view| parsed.apply(view));
            }
        })
    };

    let deadline = time::sleep(engine.signins.timeout);
    tokio::pin!(deadline);
    let ending = loop {
        tokio::select! {
            status = child.wait() => break Ending::Exited(status.ok()),
            _ = &mut deadline => break Ending::Failed("Sign-in timed out".into()),
            control = controls.recv() => match control {
                Some(Control::Code(code)) => {
                    let line = format!("{code}\r");
                    if writer.write_all(line.as_bytes()).await.is_err() || writer.flush().await.is_err() {
                        break Ending::Failed("Pi stopped listening for the code".into());
                    }
                }
                Some(Control::Cancel) | None => break Ending::Cancelled,
            },
        }
    };
    if !matches!(ending, Ending::Exited(_)) {
        let _ = child.kill().await;
    }
    // The reader ends with the child. A grandchild still holding the terminal
    // would keep it reading, so a stuck one is stopped rather than left behind.
    if time::timeout(Duration::from_secs(2), &mut read_task)
        .await
        .is_err()
    {
        read_task.abort();
    }
    let result = match ending {
        Ending::Exited(Some(status)) if status.success() => {
            finish(&engine, id, &session, provider, &home).await
        }
        Ending::Exited(_) => {
            let message = session
                .output
                .lock()
                .map(|output| output.failure())
                .unwrap_or_default();
            Err(message)
        }
        Ending::Failed(message) => Err(message),
        Ending::Cancelled => Ok("cancelled"),
    };
    let _ = fs::remove_dir_all(&home);
    session.view.send_modify(|view| {
        view.needs_code = false;
        match result {
            Ok(state) => view.state = state.into(),
            Err(message) => {
                view.state = "failed".into();
                view.error = Some(message);
            }
        }
    });
    tokio::spawn(async move {
        time::sleep(KEEP_FINISHED).await;
        engine.signins.remove(id);
    });
}

enum Ending {
    Exited(Option<ExitStatus>),
    Failed(String),
    Cancelled,
}

/// Seal the login Pi wrote into the connector's row — unless the sign-in was
/// cancelled or a newer one for the connector started meanwhile, whose login
/// is the one the person is waiting for.
async fn finish(
    engine: &Engine,
    id: Uuid,
    session: &Session,
    provider: &str,
    home: &Path,
) -> result::Result<&'static str, String> {
    let connector_id = session.connector_id;
    let _store = engine.signins.store.lock().await;
    if session.cancelled.load(Ordering::SeqCst) || !engine.signins.is_current(connector_id, id) {
        return Ok("cancelled");
    }
    let auth = fs::read_to_string(home.join(PI_AUTH_FILE))
        .map_err(|_| "Pi finished without writing a login".to_string())?;
    let auth: serde_json::Value =
        serde_json::from_str(&auth).map_err(|_| "Pi wrote a login Hulahoop cannot read")?;
    let entry = auth
        .get(provider)
        .filter(|entry| credential::is_oauth(entry))
        .ok_or_else(|| format!("Pi finished without an OAuth login for {provider}"))?;
    let label = ["email", "accountEmail"]
        .into_iter()
        .find_map(|field| entry[field].as_str())
        .unwrap_or("signed in");
    engine
        .set_agent_oauth(connector_id, entry, label)
        .await
        .map(|_| "done")
        .map_err(|error| {
            tracing::warn!(%error, connector_id, "could not store a sign-in");
            "Hulahoop could not store the login".to_string()
        })
}
