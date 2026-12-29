//! OAuth sign-in for the subscription connectors, through Pi's own login.
//!
//! `pi auth login <provider> --no-browser` already knows each provider's OAuth
//! flow: it prints a link (and, for a device flow, a code), waits for the person,
//! and writes the login into `~/.pi/agent/auth.json`. It insists on a terminal,
//! so the server gives it a pseudo-terminal, points `HOME` at a fresh scratch
//! directory so the host's own login is never read or touched, relays the link
//! and the code to the Connectors screen, and seals the entry Pi wrote.
//!
//! The pseudo-terminal comes from `pty-process`: it spawns onto a pty with
//! tokio's process API on Linux and macOS, and adds little beyond `rustix`,
//! which the workspace already builds.

use crate::connectors;
use crate::connectors::KIND_SUBSCRIPTION;
use crate::engine::Engine;
use anyhow::{anyhow, bail, Result};
use async_graphql::{SimpleObject, ID};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time;
use uuid::Uuid;

mod homes;
mod login;
mod output;
mod registry;

pub(crate) use homes::private_home;
pub use homes::sweep;
pub use registry::Registry;

use homes::scratch_home;
use login::{drive, spawn_login, Login};
use registry::{Control, Session};

/// How long a sign-in may wait for the person before it is stopped.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long a GraphQL call waits for the next thing worth showing.
const ANSWER_WITHIN: Duration = Duration::from_secs(15);

/// The host settings Pi needs to reach a provider from behind a proxy or a
/// private certificate authority, and to print in the host's language. None
/// of them is a secret; everything else in the server's environment stays out.
const PASS_THROUGH_ENV: [&str; 10] = [
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "LANG",
];

/// The [`PASS_THROUGH_ENV`] variables the server has, for a Pi it starts.
pub(crate) fn pass_through_env() -> Vec<(&'static str, OsString)> {
    PASS_THROUGH_ENV
        .into_iter()
        .filter_map(|name| env::var_os(name).map(|value| (name, value)))
        .collect()
}

/// One sign-in as the Connectors screen sees it. The tokens never appear here.
#[derive(Debug, Clone, SimpleObject)]
pub struct SignIn {
    pub id: ID,
    pub connector_id: String,
    /// `starting`, `waiting`, `done`, `failed` or `cancelled`.
    pub state: String,
    /// The page the person opens to sign in.
    pub url: Option<String>,
    /// The code a device flow asks the person to enter on that page.
    pub user_code: Option<String>,
    /// Whether the provider shows a code the person pastes back here.
    pub needs_code: bool,
    pub error: Option<String>,
}

impl SignIn {
    fn is_finished(&self) -> bool {
        matches!(self.state.as_str(), "done" | "failed" | "cancelled")
    }

    fn is_showable(&self) -> bool {
        self.is_finished() || self.url.is_some() || self.user_code.is_some()
    }
}

/// The Pi provider a connector signs in to, for the entries that sign in.
fn provider_for(connector_id: &str) -> Result<(&'static str, &'static str)> {
    let entry = connectors::entry(connector_id)
        .ok_or_else(|| anyhow!("unknown connector `{connector_id}`"))?;
    match entry.pi_provider {
        Some(provider) if entry.kind == KIND_SUBSCRIPTION => Ok((entry.id, provider)),
        _ => bail!("`{}` connects with a key, not a sign-in", entry.name),
    }
}

fn parse_id(id: &ID) -> Result<Uuid> {
    Uuid::parse_str(id.as_str()).map_err(|_| anyhow!("unknown sign-in `{}`", id.as_str()))
}

/// Start a sign-in and answer once there is a link or a code to show, or the
/// login already ended.
pub async fn start(engine: &Arc<Engine>, connector_id: &str) -> Result<SignIn> {
    let (connector_id, provider) = provider_for(connector_id)?;
    let id = Uuid::now_v7();
    let home = scratch_home(&engine.db.data_dir, id)?;
    let spawned = spawn_login(&engine.pi_bin, provider, &home);
    let (child, pty) = match spawned {
        Ok(spawned) => spawned,
        Err(error) => {
            let _ = fs::remove_dir_all(&home);
            return Err(error);
        }
    };
    let (view, mut watcher) = watch::channel(SignIn {
        id: ID(id.to_string()),
        connector_id: connector_id.to_string(),
        state: "starting".into(),
        url: None,
        user_code: None,
        needs_code: false,
        error: None,
    });
    let (control, controls) = mpsc::unbounded_channel();
    let session = Arc::new(Session {
        connector_id,
        cancelled: AtomicBool::new(false),
        view,
        control,
        output: Mutex::default(),
    });
    engine.signins.begin(id, session.clone());
    tokio::spawn(drive(
        engine.clone(),
        id,
        session,
        Login {
            provider,
            home,
            child,
            pty,
        },
        controls,
    ));
    let _ = time::timeout(ANSWER_WITHIN, watcher.wait_for(SignIn::is_showable)).await;
    let view = watcher.borrow().clone();
    Ok(view)
}

/// A sign-in as it stands, for the screen's poll.
pub fn status(engine: &Engine, id: &ID) -> Result<Option<SignIn>> {
    let id = parse_id(id)?;
    Ok(engine
        .signins
        .get(id)
        .map(|session| session.view.borrow().clone()))
}

/// Pass the code the provider showed to Pi, then answer once the login ends or
/// asks again, within a bounded wait.
pub async fn submit_code(engine: &Engine, id: &ID, code: &str) -> Result<SignIn> {
    let session = engine
        .signins
        .get(parse_id(id)?)
        .ok_or_else(|| anyhow!("that sign-in has ended; start a new one"))?;
    let code = code.trim();
    if code.is_empty() || code.contains(['\r', '\n']) {
        bail!("paste the code the provider showed, on one line");
    }
    if session.view.borrow().is_finished() {
        bail!("that sign-in has ended; start a new one");
    }
    let mut watcher = session.view.subscribe();
    if let Ok(mut output) = session.output.lock() {
        output.submitted(code);
        session.view.send_modify(|view| view.needs_code = false);
    }
    session
        .control
        .send(Control::Code(code.to_string()))
        .map_err(|_| anyhow!("that sign-in has ended; start a new one"))?;
    let _ = time::timeout(
        ANSWER_WITHIN,
        watcher.wait_for(|view| view.is_finished() || view.needs_code),
    )
    .await;
    let view = watcher.borrow().clone();
    Ok(view)
}

/// Stop a sign-in. `false` when there is nothing left to stop.
pub fn cancel(engine: &Engine, id: &ID) -> Result<bool> {
    let Some(session) = engine.signins.get(parse_id(id)?) else {
        return Ok(false);
    };
    Ok(session.cancel())
}

#[cfg(test)]
mod tests;
