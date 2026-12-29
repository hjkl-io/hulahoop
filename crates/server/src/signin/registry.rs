//! The sign-ins in progress: the registry that holds them and one session.

use super::output::Output;
use super::{SignIn, SIGN_IN_TIMEOUT};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync;
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

pub(super) enum Control {
    Code(String),
    Cancel,
}

pub(super) struct Session {
    pub(super) connector_id: &'static str,
    /// Set the moment the sign-in is cancelled or replaced, so a login that
    /// finishes at the same instant is not stored anyway.
    pub(super) cancelled: AtomicBool,
    pub(super) view: watch::Sender<SignIn>,
    pub(super) control: mpsc::UnboundedSender<Control>,
    /// Pi's output so far. The view changes only under this lock, so a code
    /// being passed and a prompt being read never cross.
    pub(super) output: Mutex<Output>,
}

/// The sign-ins in progress and recently finished, by id. Held in memory: a
/// sign-in does not survive a server restart, and the person starts another.
pub struct Registry {
    sessions: Mutex<Sessions>,
    /// Held while a finished sign-in checks it is still the connector's
    /// current one and stores its login, so an older sign-in can never write
    /// over a newer one.
    pub(super) store: sync::Mutex<()>,
    /// How long a sign-in may wait; a field so a test need not wait ten minutes.
    pub timeout: Duration,
}

#[derive(Default)]
struct Sessions {
    by_id: HashMap<Uuid, Arc<Session>>,
    /// The newest sign-in of each connector: the only one whose login is kept.
    current: HashMap<&'static str, Uuid>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            sessions: Mutex::default(),
            store: AsyncMutex::default(),
            timeout: SIGN_IN_TIMEOUT,
        }
    }
}

impl Registry {
    pub(super) fn get(&self, id: Uuid) -> Option<Arc<Session>> {
        self.sessions.lock().ok()?.by_id.get(&id).cloned()
    }

    /// Make a sign-in its connector's current one, cancelling the one before
    /// it, in one step: two starts at once cannot both stay live.
    pub(super) fn begin(&self, id: Uuid, session: Arc<Session>) {
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        if let Some(previous) = sessions
            .current
            .insert(session.connector_id, id)
            .and_then(|previous| sessions.by_id.get(&previous).cloned())
        {
            previous.cancel();
        }
        sessions.by_id.insert(id, session);
    }

    pub(super) fn is_current(&self, connector_id: &str, id: Uuid) -> bool {
        self.sessions
            .lock()
            .is_ok_and(|sessions| sessions.current.get(connector_id) == Some(&id))
    }

    pub(super) fn remove(&self, id: Uuid) {
        if let Ok(mut sessions) = self.sessions.lock() {
            if let Some(session) = sessions.by_id.remove(&id) {
                if sessions.current.get(session.connector_id) == Some(&id) {
                    sessions.current.remove(session.connector_id);
                }
            }
        }
    }
}

impl Session {
    /// Stop this sign-in. `false` when it had already ended.
    pub(super) fn cancel(&self) -> bool {
        self.cancelled.store(true, Ordering::SeqCst);
        !self.view.borrow().is_finished() && self.control.send(Control::Cancel).is_ok()
    }
}
