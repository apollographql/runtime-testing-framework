use rtf_orchestrator_shared::{
    payload::PreparedPayload, status::as_warning, workload_config::WorkloadConfig,
};
use serde::Serialize;
use sqlx::{AssertSqlSafe, Database, FromRow, PgConnection, Postgres};
use std::{borrow::Cow, collections::HashMap, fmt};
use thiserror::Error;
use tracing::error;
use uuid::Uuid;

pub mod cluster_history;
mod known_test_plan;
pub mod pool;
mod status;
mod test_execution;
pub mod test_plan_history;
mod test_run;
mod test_run_filter;
mod trigger_acceptance;
mod variables;
mod workload_config;

pub use known_test_plan::{KnownTestPlan, KnownTestPlanFilter, KnownTestPlanRun};
pub use status::{Status, StatusTracked, StatusUpdate};
pub use test_execution::TestExecution;
pub use test_run::TestRun;
pub use test_run_filter::TestRunFilter;
pub use trigger_acceptance::TriggerAcceptance;
pub use variables::{upsert_variables, variables_by_id};
pub use workload_config::{get_workload_config, upsert_workload_config};

#[macro_export]
macro_rules! conn {
    { } => {
        &mut *($crate::db::pool::get_conn().await?)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Error, Debug)]
pub enum Error {
    #[error(transparent)]
    Migration(#[from] sqlx::migrate::MigrateError),

    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),

    #[error("requested execution status ({requested}) does not follow current status ({current})")]
    InvalidExecutionStatus { current: Status, requested: Status },

    #[error("non-terminal status updates may not include a status code")]
    InvalidExitCode { status: Status, code: u8 },

    #[error("FAILED status updates must have a non-zero exit code")]
    InvalidFailedExitCode,

    #[error("a known test plan with this name, or this org/repo/path, is already registered")]
    KnownTestPlanAlreadyExists,

    #[error("the stored workload config for this test run is malformed: {0}")]
    MalformedWorkloadConfig(serde_json::Error),

    #[error("the stored workload config patch for this known test plan is malformed: {0}")]
    MalformedWorkloadConfigPatch(serde_json::Error),

    #[error("the stored variables {name:?} for this known test plan are malformed: {error}")]
    MalformedVariables {
        name: String,
        error: serde_json::Error,
    },

    #[error("FAILED status updates must include an exit code")]
    MissingExitCode,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ClusterId(String);

impl ClusterId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ClusterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct PoolId(Cow<'static, str>);

impl PoolId {
    pub const fn new_static(s: &'static str) -> Self {
        Self(Cow::Borrowed(s))
    }

    pub fn new(s: impl Into<String>) -> Self {
        Self(Cow::Owned(s.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PoolId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Helper trait for common queries and semantics when interacting with the DB.
///
/// # Table requirements
/// - Must contain an integer "id" column
pub trait Queryable:
    Send + Sync + Unpin + for<'r> FromRow<'r, <Postgres as Database>::Row>
{
    const TABLE_NAME: &'static str;

    fn id(&self) -> i32;

    fn get_by_id(
        id: i32,
        conn: &mut PgConnection,
    ) -> impl Future<Output = Result<Option<Self>>> + Send {
        async move {
            Ok(sqlx::query_as(AssertSqlSafe(format!(
                "SELECT * FROM {} WHERE id = $1;",
                Self::TABLE_NAME
            )))
            .bind(id)
            .fetch_optional(conn)
            .await?)
        }
    }

    fn get_by_id_unchecked(
        id: i32,
        conn: &mut PgConnection,
    ) -> impl Future<Output = Result<Self>> + Send {
        async move {
            Ok(sqlx::query_as(AssertSqlSafe(format!(
                "SELECT * FROM {} WHERE id = $1;",
                Self::TABLE_NAME
            )))
            .bind(id)
            .fetch_one(conn)
            .await?)
        }
    }

    fn get_by_ids(
        ids: &[i32],
        conn: &mut PgConnection,
    ) -> impl Future<Output = Result<HashMap<i32, Self>>> + Send {
        async move {
            let rows: Vec<Self> = sqlx::query_as(AssertSqlSafe(format!(
                "SELECT * FROM {} WHERE id = ANY($1);",
                Self::TABLE_NAME
            )))
            .bind(ids)
            .fetch_all(conn)
            .await?;

            Ok(rows.into_iter().map(|r| (r.id(), r)).collect())
        }
    }
}

pub trait UpdateHandle: Send + Sync {
    fn init_execution(
        &mut self,
        tr: &TestRun,
        name: &str,
        index: usize,
    ) -> impl Future<Output = crate::Result<TestExecution>> + Send;

    fn executions_for_run(
        &mut self,
        tr: &TestRun,
    ) -> impl Future<Output = crate::Result<Vec<TestExecution>>> + Send;

    fn try_current_test_run_status(
        &mut self,
        tr: &TestRun,
    ) -> impl Future<Output = crate::Result<Option<StatusUpdate>>> + Send;

    fn try_current_test_execution_status(
        &mut self,
        ex: &TestExecution,
    ) -> impl Future<Output = crate::Result<Option<StatusUpdate>>> + Send;

    fn update_test_run_status_unchecked(
        &mut self,
        tr: &TestRun,
        status: Status,
        message: Option<String>,
    ) -> impl Future<Output = crate::Result<()>> + Send;

    fn update_test_execution_status_unchecked(
        &mut self,
        ex: &TestExecution,
        status: Status,
        message: Option<String>,
    ) -> impl Future<Output = crate::Result<()>> + Send;

    fn update_test_run_status(
        &mut self,
        tr: &TestRun,
        status: Status,
        message: Option<String>,
    ) -> impl Future<Output = crate::Result<()>> + Send {
        async move {
            if let Some(current) = self.try_current_test_run_status(tr).await? {
                current.status.validate_update(status, None)?;
            }

            self.update_test_run_status_unchecked(tr, status, message)
                .await
        }
    }

    fn update_test_execution_status(
        &mut self,
        ex: &TestExecution,
        status: Status,
        message: Option<String>,
    ) -> impl Future<Output = crate::Result<()>> + Send {
        async move {
            if let Some(current) = self.try_current_test_execution_status(ex).await? {
                current.status.validate_update(status, None)?;
            }

            self.update_test_execution_status_unchecked(ex, status, message)
                .await
        }
    }

    fn mark_run_as_resolving(
        &mut self,
        tr: &TestRun,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_run_status(tr, Status::Resolving, Some(message))
                .await
            {
                error!(id=%tr.uuid(), %err, "Unable to mark Test Run as resolving");
            }
        }
    }

    /// Record a warning against a test run. `status` should be the run's current status so that
    /// the warning doesn't change it.
    fn record_run_warning(
        &mut self,
        tr: &TestRun,
        status: Status,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async move {
            if let Err(err) = self
                .update_test_run_status(tr, status, Some(as_warning(message)))
                .await
            {
                error!(id=%tr.uuid(), %err, "Unable to record warning on Test Run");
            }
        }
    }

    fn mark_run_as_unrunnable(
        &mut self,
        tr: &TestRun,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_run_status(tr, Status::Unrunnable, Some(message))
                .await
            {
                error!(id=%tr.uuid(), %err, "Unable to mark Test Run as unrunnable");
            }
        }
    }

    fn mark_run_as_cancelled(
        &mut self,
        tr: &TestRun,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async move {
            let maybe_status = match self.try_current_test_run_status(tr).await {
                Ok(maybe_status) => maybe_status,
                Err(err) => {
                    error!(id=%tr.uuid(), %err, "Unable to fetch Test Run status while attempting to cancel");
                    return;
                }
            };

            if let Some(current) = maybe_status {
                // Cancelling a run is allowed to override a pre-emptive Unrunnable status we
                // bubble up from a child execution being marked as Unrunnable. This is the only
                // status update that flows in the opposite direction.
                if current.status != Status::Unrunnable
                    && let Err(err) = current.status.validate_update(Status::Cancelled, None)
                {
                    error!(id=%tr.uuid(), %err, "Invalid attempt to cancel test run");
                    return;
                }

                if let Err(err) = self
                    .update_test_run_status_unchecked(tr, Status::Cancelled, Some(message.clone()))
                    .await
                {
                    error!(id=%tr.uuid(), %err, "Unable to mark Test Run as cancelled");
                }
            }

            let executions = match self.executions_for_run(tr).await {
                Ok(executions) => executions,
                Err(err) => {
                    error!(id=%tr.uuid(), %err, "Unable to load executions for cancelled Test Run");
                    return;
                }
            };

            for ex in executions.iter() {
                let is_terminal = match self.try_current_test_execution_status(ex).await {
                    Ok(current) => current.is_some_and(|s| s.status.is_terminal()),
                    Err(err) => {
                        error!(id=%ex.uuid(), %err, "Unable to load status for Test Execution while cancelling parent run");
                        continue;
                    }
                };

                if !is_terminal {
                    self.mark_execution_as_cancelled(ex, message.clone()).await;
                }
            }
        }
    }

    fn mark_execution_as_resolving(
        &mut self,
        ex: &TestExecution,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_execution_status(ex, Status::Resolving, Some(message))
                .await
            {
                error!(id=%ex.uuid(), %err, "Unable to mark Test Execution as resolving");
            }
        }
    }

    fn mark_execution_as_provisioning(
        &mut self,
        ex: &TestExecution,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_execution_status(ex, Status::Provisioning, Some(message))
                .await
            {
                error!(id=%ex.uuid(), %err, "Unable to mark Test Execution as provisioning");
            }
        }
    }

    fn mark_execution_as_environment_ready(
        &mut self,
        ex: &TestExecution,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_execution_status(ex, Status::EnvironmentReady, Some(message))
                .await
            {
                error!(id=%ex.uuid(), %err, "Unable to mark Test Execution as environment_ready");
            }
        }
    }

    fn mark_execution_as_running(
        &mut self,
        ex: &TestExecution,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_execution_status(ex, Status::Running, Some(message))
                .await
            {
                error!(id=%ex.uuid(), %err, "Unable to mark Test Execution as running");
            }
        }
    }

    fn mark_execution_as_unrunnable(
        &mut self,
        ex: &TestExecution,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_execution_status(ex, Status::Unrunnable, Some(message))
                .await
            {
                error!(id=%ex.uuid(), %err, "Unable to mark Test Execution as unrunnable");
            }
        }
    }

    fn mark_execution_as_cancelled(
        &mut self,
        ex: &TestExecution,
        message: String,
    ) -> impl Future<Output = ()> + Send {
        async {
            if let Err(err) = self
                .update_test_execution_status(ex, Status::Cancelled, Some(message))
                .await
            {
                error!(id=%ex.uuid(), %err, "Unable to mark Test Execution as cancelled");
            }
        }
    }

    fn cache_payload_for_run(
        &mut self,
        tr: &TestRun,
        payload: &PreparedPayload,
    ) -> impl Future<Output = ()> + Send;

    fn clear_cached_payload_for_run(&mut self, run_uuid: Uuid) -> impl Future<Output = ()> + Send;

    fn run_requires_dedicated_cluster(
        &mut self,
        tr: &TestRun,
    ) -> impl Future<Output = crate::Result<bool>> + Send;

    fn run_workload_config(
        &mut self,
        tr: &TestRun,
    ) -> impl Future<Output = crate::Result<WorkloadConfig>> + Send;

    fn set_execution_workload_cluster(
        &mut self,
        ex: &mut TestExecution,
        cluster: &ClusterId,
    ) -> impl Future<Output = crate::Result<()>> + Send;
}

impl UpdateHandle for PgConnection {
    async fn init_execution(
        &mut self,
        tr: &TestRun,
        name: &str,
        index: usize,
    ) -> crate::Result<TestExecution> {
        Ok(tr.init_execution(name, index, self).await?)
    }

    async fn executions_for_run(&mut self, tr: &TestRun) -> crate::Result<Vec<TestExecution>> {
        Ok(tr.executions(self).await?)
    }

    async fn try_current_test_run_status(
        &mut self,
        tr: &TestRun,
    ) -> crate::Result<Option<StatusUpdate>> {
        Ok(tr.try_current_status(self).await?)
    }

    async fn try_current_test_execution_status(
        &mut self,
        ex: &TestExecution,
    ) -> crate::Result<Option<StatusUpdate>> {
        Ok(ex.try_current_status(self).await?)
    }

    async fn update_test_run_status_unchecked(
        &mut self,
        tr: &TestRun,
        status: Status,
        message: Option<String>,
    ) -> crate::Result<()> {
        Ok(tr.set_status(status, message, self).await?)
    }

    async fn update_test_execution_status_unchecked(
        &mut self,
        ex: &TestExecution,
        status: Status,
        message: Option<String>,
    ) -> crate::Result<()> {
        Ok(ex.set_status(status, message, self).await?)
    }

    async fn cache_payload_for_run(&mut self, tr: &TestRun, payload: &PreparedPayload) {
        if let Err(err) = tr.cache_payload(payload, self).await {
            error!(run_uuid=%tr.uuid(), %err, "Unable to cache payload for run");
        }
    }

    async fn clear_cached_payload_for_run(&mut self, run_uuid: Uuid) {
        if let Err(err) = TestRun::clear_cached_payload(run_uuid, self).await {
            error!(%run_uuid, %err, "Unable to evict cached payload for run");
        }
    }

    async fn run_requires_dedicated_cluster(&mut self, tr: &TestRun) -> crate::Result<bool> {
        Ok(tr.requires_dedicated_cluster(self).await?)
    }

    async fn run_workload_config(&mut self, tr: &TestRun) -> crate::Result<WorkloadConfig> {
        Ok(tr.workload_config(self).await?)
    }

    async fn set_execution_workload_cluster(
        &mut self,
        ex: &mut TestExecution,
        cluster: &ClusterId,
    ) -> crate::Result<()> {
        Ok(ex.set_workload_cluster(cluster, self).await?)
    }
}

#[cfg(test)]
pub use update_handle::{MockUpdateHandle, TaggedStatusUpdate};

#[cfg(test)]
mod update_handle {
    use super::*;
    use crate::Error;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum TaggedStatusUpdate {
        Run(i32, StatusUpdate),
        Execution(i32, StatusUpdate),
    }

    impl Default for TaggedStatusUpdate {
        fn default() -> Self {
            TaggedStatusUpdate::Run(-1, Default::default())
        }
    }

    impl TaggedStatusUpdate {
        pub fn run(id: i32, status: Status, message: Option<impl Into<String>>) -> Self {
            Self::Run(
                id,
                StatusUpdate {
                    status,
                    message: message.map(Into::into),
                    ..Default::default()
                },
            )
        }

        pub fn execution(id: i32, status: Status, message: Option<impl Into<String>>) -> Self {
            Self::Execution(
                id,
                StatusUpdate {
                    status,
                    message: message.map(Into::into),
                    ..Default::default()
                },
            )
        }
    }

    #[derive(Debug, Default)]
    pub struct MockUpdateHandle {
        pub test_runs: Vec<TestRun>,
        pub test_executions: Vec<TestExecution>,
        pub status_updates: Vec<TaggedStatusUpdate>,
        pub cached_payloads: Vec<Uuid>,
        pub cleared_payload_caches: Vec<Uuid>,
        pub dedicated_runs: Vec<i32>,
        pub workload_configs: std::collections::HashMap<i32, WorkloadConfig>,
    }

    impl MockUpdateHandle {
        pub fn with_run(tr: TestRun) -> Self {
            Self {
                test_runs: vec![tr],
                ..Default::default()
            }
        }

        pub fn with_execution(ex: TestExecution) -> Self {
            Self {
                test_executions: vec![ex],
                ..Default::default()
            }
        }

        pub fn statuses(&self) -> Vec<Status> {
            self.status_updates
                .iter()
                .map(|u| match u {
                    TaggedStatusUpdate::Run(_, s) => s.status,
                    TaggedStatusUpdate::Execution(_, s) => s.status,
                })
                .collect()
        }
    }

    impl UpdateHandle for MockUpdateHandle {
        async fn init_execution(
            &mut self,
            tr: &TestRun,
            name: &str,
            index: usize,
        ) -> crate::Result<TestExecution> {
            if self.test_runs.iter().all(|elem| elem.id() != tr.id()) {
                return Err(Error::UnknownTestRun { id: tr.uuid() });
            }

            let ex =
                TestExecution::create_stub(self.test_executions.len() as i32, tr.id(), index, name);
            self.test_executions.push(ex.clone());

            Ok(ex)
        }

        async fn executions_for_run(&mut self, tr: &TestRun) -> crate::Result<Vec<TestExecution>> {
            Ok(self
                .test_executions
                .iter()
                .filter(|ex| ex.test_run_id() == tr.id())
                .cloned()
                .collect())
        }

        async fn try_current_test_run_status(
            &mut self,
            tr: &TestRun,
        ) -> crate::Result<Option<StatusUpdate>> {
            Ok(self
                .status_updates
                .iter()
                .rev()
                .filter_map(|u| match u {
                    TaggedStatusUpdate::Run(id, s) if *id == tr.id() => Some(s.clone()),
                    _ => None,
                })
                .next())
        }

        async fn try_current_test_execution_status(
            &mut self,
            ex: &TestExecution,
        ) -> crate::Result<Option<StatusUpdate>> {
            Ok(self
                .status_updates
                .iter()
                .rev()
                .filter_map(|u| match u {
                    TaggedStatusUpdate::Execution(id, s) if *id == ex.id() => Some(s.clone()),
                    _ => None,
                })
                .next())
        }

        async fn update_test_run_status_unchecked(
            &mut self,
            tr: &TestRun,
            status: Status,
            message: Option<String>,
        ) -> crate::Result<()> {
            if self.test_runs.iter().all(|elem| elem.id() != tr.id()) {
                return Err(Error::UnknownTestRun { id: tr.uuid() });
            }

            self.status_updates
                .push(TaggedStatusUpdate::run(tr.id(), status, message));

            Ok(())
        }

        async fn update_test_execution_status_unchecked(
            &mut self,
            ex: &TestExecution,
            status: Status,
            message: Option<String>,
        ) -> crate::Result<()> {
            if self.test_executions.iter().all(|elem| elem.id() != ex.id()) {
                return Err(Error::UnknownTestExecution { id: ex.uuid() });
            }

            self.status_updates
                .push(TaggedStatusUpdate::execution(ex.id(), status, message));

            Ok(())
        }

        async fn cache_payload_for_run(&mut self, tr: &TestRun, _payload: &PreparedPayload) {
            self.cached_payloads.push(tr.uuid());
        }

        async fn clear_cached_payload_for_run(&mut self, run_uuid: Uuid) {
            self.cleared_payload_caches.push(run_uuid);
        }

        async fn run_requires_dedicated_cluster(&mut self, tr: &TestRun) -> crate::Result<bool> {
            Ok(self.dedicated_runs.contains(&tr.id()))
        }

        async fn run_workload_config(&mut self, tr: &TestRun) -> crate::Result<WorkloadConfig> {
            Ok(self
                .workload_configs
                .get(&tr.id())
                .cloned()
                .unwrap_or_default())
        }

        async fn set_execution_workload_cluster(
            &mut self,
            ex: &mut TestExecution,
            cluster: &ClusterId,
        ) -> crate::Result<()> {
            for known_ex in self.test_executions.iter_mut() {
                if known_ex.id() == ex.id() {
                    known_ex.set_in_memory_workload_cluster(cluster);
                    ex.set_in_memory_workload_cluster(cluster);

                    return Ok(());
                }
            }

            Err(Error::UnknownTestExecution { id: ex.uuid() })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    // accepted
    #[test_case(Status::Initialising, true; "initialising")]
    #[test_case(Status::Resolving, true; "resolving")]
    #[test_case(Status::Provisioning, true; "provisioning")]
    #[test_case(Status::EnvironmentReady, true; "environment ready")]
    #[test_case(Status::Running, true; "running")]
    #[test_case(Status::Unrunnable, true; "unrunnable")]
    // rejected
    #[test_case(Status::Successful, false; "successful")]
    #[test_case(Status::Failed, false; "failed")]
    #[test_case(Status::Cancelled, false; "cancelled")]
    #[tokio::test]
    async fn mark_run_as_cancelled_gates_correctly(current: Status, should_update: bool) {
        let tr = TestRun::create_stub(0, "run");
        let mut mock = MockUpdateHandle::with_run(tr.clone());
        mock.status_updates
            .push(TaggedStatusUpdate::run(tr.id(), current, None::<String>));

        mock.mark_run_as_cancelled(&tr, "cancelled by test".into())
            .await;

        let (expected_status, expected_num_updates) = if should_update {
            (Status::Cancelled, 2)
        } else {
            (current, 1)
        };

        let statuses = mock.statuses();

        assert_eq!(statuses.last(), Some(&expected_status));
        assert_eq!(statuses.len(), expected_num_updates);
    }

    #[tokio::test]
    async fn record_run_warning_uses_the_given_status() {
        let tr = TestRun::create_stub(0, "run");
        let mut mock = MockUpdateHandle::with_run(tr.clone());
        mock.status_updates.push(TaggedStatusUpdate::run(
            tr.id(),
            Status::Initialising,
            None::<String>,
        ));

        mock.record_run_warning(&tr, Status::Initialising, "something to know".into())
            .await;

        assert_eq!(
            mock.status_updates.last(),
            Some(&TaggedStatusUpdate::run(
                tr.id(),
                Status::Initialising,
                Some(as_warning("something to know"))
            ))
        );
    }
}
