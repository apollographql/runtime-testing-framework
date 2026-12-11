use crate::timestamp::GqlTimestamp;
use async_graphql::{ComplexObject, Enum, SimpleObject};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display};

/// Marks a status message as a warning
pub const WARNING_PREFIX: &str = "[warning] ";

/// Status updates for test runs and executions are tracked as a time series, with the status of
/// the test run being driven by the statuses of the executions inside of it.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, SimpleObject)]
#[graphql(complex)]
pub struct StatusUpdate {
    pub status: Status,
    /// Human readable detail about the update.
    pub message: Option<String>,
    #[graphql(skip)]
    pub updated_at: Timestamp,
}

#[ComplexObject]
impl StatusUpdate {
    #[graphql(name = "updatedAt")]
    async fn gql_updated_at(&self) -> GqlTimestamp {
        self.updated_at.into()
    }
}

impl StatusUpdate {
    /// The message text without the [WARNING_PREFIX], if this update is a warning.
    pub fn warning(&self) -> Option<&str> {
        self.message.as_deref()?.strip_prefix(WARNING_PREFIX)
    }
}

/// Marks a status message as a warning, to be read back with [StatusUpdate::warning].
pub fn as_warning(msg: impl Display) -> String {
    format!("{WARNING_PREFIX}{msg}")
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

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    fn update(message: Option<String>) -> StatusUpdate {
        StatusUpdate {
            message,
            ..Default::default()
        }
    }

    #[test_case(None, None; "no message")]
    #[test_case(Some("plain message".to_string()), None; "plain message")]
    #[test_case(Some("not a [warning] message".to_string()), None; "marker not at start")]
    #[test_case(Some(as_warning("missing logs")), Some("missing logs"); "warning")]
    #[test_case(Some(as_warning("")), Some(""); "empty warning")]
    #[test]
    fn warning_returns_unmarked_warning_text(message: Option<String>, expected: Option<&str>) {
        assert_eq!(update(message).warning(), expected);
    }
}
