//! Which failed write ends the pass, and which failure it then answers.

use crate::hub::HubError;
use crate::issue_sync::publish::Failures;
use anyhow::{anyhow, Error, Result};
use chrono::Utc;

fn refused(status: Option<u16>, message: &str) -> Result<()> {
    Err(Error::new(HubError {
        status,
        message: message.into(),
        rate_limited_until: None,
    })
    .context("`HUL-7` was not published"))
}

#[test]
fn a_refusal_of_one_task_is_kept_and_the_pass_goes_on() {
    for status in [410, 422, 502] {
        let mut failures = Failures::default();
        failures.take(refused(Some(status), "first")).unwrap();
        failures.take(Ok(())).unwrap();
        failures.take(refused(Some(status), "second")).unwrap();
        let first = failures.outcome().unwrap_err();
        assert_eq!(format!("{first:#}"), "`HUL-7` was not published: first");
    }
    Failures::default().outcome().unwrap();
}

#[test]
fn a_failure_the_next_task_would_meet_too_ends_the_pass() {
    let database = || Err(anyhow!("second"));
    for ending in [
        refused(Some(401), "second"),
        refused(Some(403), "second"),
        refused(Some(404), "second"),
        refused(None, "second"),
        database(),
    ] {
        let mut failures = Failures::default();
        failures.take(refused(Some(422), "first")).unwrap();
        let answered = failures.take(ending).unwrap_err();
        assert_eq!(answered.root_cause().to_string(), "first");
    }
    let alone = Failures::default().take(database()).unwrap_err();
    assert_eq!(alone.to_string(), "second");
}

#[test]
fn a_rate_limit_is_answered_itself_so_that_the_round_ends() {
    let until = Utc::now();
    let limited = Error::new(HubError {
        status: Some(403),
        message: "rate limit exceeded".into(),
        rate_limited_until: Some(until),
    });
    let mut failures = Failures::default();
    failures.take(refused(Some(422), "first")).unwrap();
    let answered = failures.take(Err(limited)).unwrap_err();
    assert_eq!(HubError::rate_limit(&answered), Some(until));
}

/// A noted failure concerns one thing only, whatever its status.
#[test]
fn a_noted_failure_is_kept_and_never_ends_the_pass() {
    let gone = || refused(Some(404), "gone").unwrap_err();
    let mut failures = Failures::default();
    failures.note(gone());
    failures.take(Ok(())).unwrap();
    failures.take(refused(Some(422), "second")).unwrap();
    let first = failures.outcome().unwrap_err();
    assert_eq!(first.root_cause().to_string(), "gone");

    let mut failures = Failures::default();
    failures.take(refused(Some(422), "first")).unwrap();
    failures.note(gone());
    let first = failures.outcome().unwrap_err();
    assert_eq!(first.root_cause().to_string(), "first");
}
