//! High level user commands for running the most common workflows and functionality exposed
//! through the rtf CLI.

mod docs;
mod new;
mod pull_output;
mod remote;
mod run;

pub use docs::open_docs;
pub use new::new_test_plan;
pub use pull_output::{pull_execution_output, pull_run_output};
pub use remote::{
    ci_run, ci_run_known, execution_log, execution_status, remote_run, remote_run_cancel,
    remote_run_known, run_status,
};
pub use run::check_and_run_test_plan;
