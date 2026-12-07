use async_graphql::{Enum, SimpleObject};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Status updates for test runs and executions are tracked as a time series, with the status of
/// the test run being driven by the statuses of the executions inside of it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, SimpleObject)]
pub struct StatusUpdate {
    pub status: Status,
    /// Human readable detail about the update.
    pub message: Option<String>,
    pub updated_at: DateTime<Utc>,
}

/// An individual lifecycle status for a test run or execution.
///
/// Statuses only ever move forward through the order listed here, though an entity may receive
/// repeated updates with its current status to record progress messages. `SUCCESSFUL`, `FAILED`,
/// `UNRUNNABLE` and `CANCELLED` are terminal.
///
/// See the documentation on the sibling `Status` enum in the `rtf_orchestrator` crate for details
/// on how test run statuses are driven by those of their executions.
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Deserialize, Serialize, Enum)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Status {
    /// Acknowledged by the orchestrator but not yet acted on.
    #[default]
    Initialising,
    /// The test plan is being resolved and validated.
    Resolving,
    /// The per-execution namespace and its resources are being created.
    Provisioning,
    /// The environment is deployed and the scenario is ready to start.
    EnvironmentReady,
    /// The scenario is running.
    Running,
    /// The scenario exited with a 0 exit code.
    Successful,
    /// The scenario exited with a non-0 exit code.
    Failed,
    /// A non-recoverable error prevented the execution from running, such as an internal error or
    /// the environment or scenario failing to provision.
    Unrunnable,
    /// Cancelled before running to completion.
    Cancelled,
}

impl Status {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Successful | Self::Failed | Self::Unrunnable | Self::Cancelled
        )
    }

    /// The coarse lifecycle bucket this status falls into, e.g. for presenting a handful of visual
    /// states (colours, icons) instead of every individual status.
    pub fn category(&self) -> StatusCategory {
        use Status::*;

        match self {
            Initialising | Resolving | Provisioning => StatusCategory::Pending,
            EnvironmentReady | Running => StatusCategory::Active,
            Successful => StatusCategory::Success,
            Failed => StatusCategory::Failed,
            Unrunnable => StatusCategory::Unrunnable,
            Cancelled => StatusCategory::Cancelled,
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Status::*;

        match self {
            Initialising => write!(f, "INITIALISING"),
            Resolving => write!(f, "RESOLVING"),
            Provisioning => write!(f, "PROVISIONING"),
            EnvironmentReady => write!(f, "ENV_READY"),
            Running => write!(f, "RUNNING"),
            Successful => write!(f, "SUCCESSFUL"),
            Failed => write!(f, "FAILED"),
            Unrunnable => write!(f, "UNRUNNABLE"),
            Cancelled => write!(f, "CANCELLED"),
        }
    }
}

/// A coarse grouping of [Status] values, for presentation contexts that distinguish only a handful
/// of visual states rather than every individual status.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum StatusCategory {
    Pending,
    Active,
    Success,
    Failed,
    Unrunnable,
    Cancelled,
}
