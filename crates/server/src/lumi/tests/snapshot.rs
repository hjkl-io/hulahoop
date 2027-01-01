//! The snapshot's `today` is a calendar date in a zone, fixed here on moments
//! where the zone and UTC are on different days.

use crate::lumi::snapshot::today_in;
use chrono::{DateTime, Utc};
use chrono_tz::{Pacific, Tz};

fn at(moment: &str) -> DateTime<Utc> {
    moment.parse().unwrap()
}

/// Fourteen hours ahead: at noon UTC it is already tomorrow there.
#[test]
fn today_is_tomorrow_in_a_zone_far_ahead_of_utc() {
    let today = today_in(at("2027-01-01T12:00:00Z"), Pacific::Kiritimati);
    assert_eq!(today, "2027-01-02");
}

/// Eleven hours behind UTC, the day changes at 11:00 UTC.
#[test]
fn today_is_yesterday_in_a_zone_far_behind_utc_until_its_midnight() {
    let today = |moment: &str| today_in(at(moment), Pacific::Pago_Pago);
    assert_eq!(today("2027-01-01T05:00:00Z"), "2026-12-31");
    assert_eq!(today("2027-01-01T12:00:00Z"), "2027-01-01");
}

/// UTC, which an unset zone reads as, keeps its own date to the last second.
#[test]
fn today_in_utc_is_the_utc_date() {
    assert_eq!(today_in(at("2027-01-01T23:59:59Z"), Tz::UTC), "2027-01-01");
}
