//! Tests of the runner's API, one file per subject.

use super::credentials::RefreshedCredential;
use super::job_spec::build_job_spec;
use super::spec::build_run_spec;
use super::*;

mod claim_spec;
mod completion_size;
mod fetch_spec;
mod hand_back;
mod hub_spec;
mod login_sync;
mod onboarding;
mod onboarding_run;
mod outside_spec;
mod project_repos;
mod repository;
mod started_by;
mod task_files;
mod update;
