use crate::{
    db::{
        self, KnownTestPlan, PoolId, Queryable, Result,
        status::{Status, StatusTracked, StatusUpdate},
        test_execution::TestExecution,
    },
    state::KnownUser,
};
use jiff::Timestamp;
use jiff_sqlx::ToSqlx;
use rtf_orchestrator_shared::{
    payload::PreparedPayload, summary::TestRunSummary, workload_config::WorkloadConfig,
};
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use std::collections::HashMap;
use tracing::error;
use uuid::Uuid;

/// Reported in place of a `None` `initiated_by` when a [`TestRun`] is turned into a
/// [`TestRunSummary`]. Also used by [`super::TestRunFilter`] so that searching for this value
/// finds runs with no recorded initiator, matching what the UI actually displays for them.
pub(crate) const UNKNOWN_INITIATOR: &str = "unknown";

/// A `TestRun` denotes a single user-triggered set of tests that should be considered passing or
/// failing based on their combined status.
///
/// This is a logical construct that we use to make it easier to trigger and query the results of
/// workloads submitted to the orchestrator. Each [TestRun] contains one or more [TestExecution]s
/// which denote the actual tests being run.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct TestRun {
    id: i32,
    uuid: Uuid,
    name: String,
    initiated_by: Option<String>,
    started_at: jiff_sqlx::Timestamp,
    completed_at: Option<jiff_sqlx::Timestamp>,
    variables_id: Option<i32>,
    workload_pool: String,
    allow_k8s_write: bool,
    workload_config_id: Option<i32>,
}

impl Queryable for TestRun {
    const TABLE_NAME: &'static str = "test_run";

    fn id(&self) -> i32 {
        self.id
    }
}

impl StatusTracked for TestRun {
    const STATUS_TABLE: &'static str = "test_run_status";

    // No additional logic needed when recording status items
    async fn after_set_status(&self, _status: Status, _conn: &mut PgConnection) -> Result<()> {
        Ok(())
    }
}

impl TestRun {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    pub fn initiated_by(&self) -> Option<&str> {
        self.initiated_by.as_deref()
    }

    pub fn started_at(&self) -> Timestamp {
        self.started_at.to_jiff()
    }

    pub fn completed_at(&self) -> Option<Timestamp> {
        self.completed_at.map(|t| t.to_jiff())
    }

    pub fn variables_id(&self) -> Option<i32> {
        self.variables_id
    }

    pub fn workload_pool(&self) -> PoolId {
        PoolId::new(&self.workload_pool)
    }

    pub async fn workload_config(&self, conn: &mut PgConnection) -> Result<WorkloadConfig> {
        match self.workload_config_id {
            Some(id) => db::get_workload_config(id, conn).await,
            None => Ok(WorkloadConfig {
                allow_k8s_write: self.allow_k8s_write,
                ..Default::default()
            }),
        }
    }

    #[cfg(test)]
    pub fn create_stub(id: i32, name: &str) -> Self {
        Self::create_stub_with_initiator(id, name, None)
    }

    #[cfg(test)]
    pub fn create_stub_with_initiator(id: i32, name: &str, initiated_by: Option<&str>) -> Self {
        Self {
            id,
            uuid: Uuid::new_v4(),
            name: name.into(),
            initiated_by: initiated_by.map(str::to_owned),
            started_at: Timestamp::now().into(),
            completed_at: None,
            variables_id: None,
            workload_pool: "default".into(),
            allow_k8s_write: false,
            workload_config_id: None,
        }
    }

    pub async fn get_by_uuid(uuid: &Uuid, conn: &mut PgConnection) -> Result<Option<Self>> {
        Ok(sqlx::query_as("SELECT * FROM test_run WHERE uuid = $1;")
            .bind(uuid)
            .fetch_optional(conn)
            .await?)
    }

    pub async fn started_since(
        initiated_by: &str,
        pool: &PoolId,
        since: Timestamp,
        conn: &mut PgConnection,
    ) -> Result<i64> {
        Ok(sqlx::query_scalar(
            r#"
            SELECT
              COUNT(*)
            FROM
              test_run
            WHERE
              initiated_by = $1
            AND
              workload_pool = $2
            AND
              started_at >= $3;"#,
        )
        .bind(initiated_by)
        .bind(pool.as_str())
        .bind(since.to_sqlx())
        .fetch_one(conn)
        .await?)
    }

    pub async fn init(
        name: &str,
        variables: Option<Value>,
        initiated_by: Option<&str>,
        workload_pool: &PoolId,
        workload_config: &WorkloadConfig,
        conn: &mut PgConnection,
    ) -> Result<Self> {
        let variables_id = match variables {
            Some(data) => Some(db::upsert_variables(&data, conn).await?),
            None => None,
        };
        let workload_config_id = db::upsert_workload_config(workload_config, conn).await?;

        let tr: TestRun = sqlx::query_as(
            "INSERT INTO test_run (name, started_at, variables_id, initiated_by, workload_pool, workload_config_id)
             VALUES ($1, NOW(), $2, $3, $4, $5)
             RETURNING id, uuid, name, initiated_by, started_at, completed_at, variables_id, workload_pool, allow_k8s_write, workload_config_id;
            ",
        )
        .bind(name)
        .bind(variables_id)
        .bind(initiated_by)
        .bind(workload_pool.as_str())
        .bind(workload_config_id)
        .fetch_one(&mut *conn)
        .await?;

        tr.set_status(Status::Initialising, None, conn).await?;

        Ok(tr)
    }

    /// Initialise a TestRun, setting `initiated_by`` to `None`
    pub async fn init_unknown_initiator(
        name: &str,
        variables: Option<Value>,
        workload_pool: &PoolId,
        conn: &mut PgConnection,
    ) -> Result<Self> {
        Self::init(
            name,
            variables,
            None,
            workload_pool,
            &WorkloadConfig::default(),
            conn,
        )
        .await
    }

    pub async fn init_execution(
        &self,
        name: &str,
        index: usize,
        conn: &mut PgConnection,
    ) -> Result<TestExecution> {
        TestExecution::init(name, self.id, index, conn).await
    }

    pub async fn executions(&self, conn: &mut PgConnection) -> Result<Vec<TestExecution>> {
        Ok(
            sqlx::query_as("SELECT * FROM test_execution WHERE test_run_id = $1 ORDER BY id;")
                .bind(self.id)
                .fetch_all(conn)
                .await?,
        )
    }

    pub async fn executions_by_run_id(
        run_ids: &[i32],
        conn: &mut PgConnection,
    ) -> Result<HashMap<i32, Vec<TestExecution>>> {
        let rows: Vec<TestExecution> =
            sqlx::query_as("SELECT * FROM test_execution WHERE test_run_id = ANY($1) ORDER BY id;")
                .bind(run_ids)
                .fetch_all(conn)
                .await?;

        let mut executions: HashMap<i32, Vec<TestExecution>> = HashMap::new();
        for ex in rows.into_iter() {
            executions.entry(ex.test_run_id()).or_default().push(ex);
        }

        Ok(executions)
    }

    async fn execution_statuses(&self, conn: &mut PgConnection) -> Result<Vec<Status>> {
        Ok(sqlx::query_scalar(
            r#"SELECT
               COALESCE(latest.status, $1)
             FROM
               test_execution te
             LEFT JOIN LATERAL (
               SELECT status
               FROM test_execution_status
               WHERE parent_id = te.id
               ORDER BY updated_at DESC
               LIMIT 1
             ) latest ON TRUE
             WHERE
               te.test_run_id = $2;"#,
        )
        .bind(Status::Initialising)
        .bind(self.id)
        .fetch_all(conn)
        .await?)
    }

    /// Following a status update for a child [TestExecution] we need to determine whether or not
    /// the overall status of this [TestRun] needs to be updated. This method will return
    /// `Some(change)` if the given `execution_status` triggers an update for the run as a whole,
    /// otherwise `None`.
    pub(super) async fn status_after_execution_update(
        &self,
        execution_status: Status,
        conn: &mut PgConnection,
    ) -> Result<Option<RunStatusChange>> {
        let StatusUpdate {
            status: run_status, ..
        } = self.current_status(conn).await?;

        RunStatusChange::after_execution_update(
            run_status,
            self.completed_at.is_some(),
            execution_status,
            async move || self.execution_statuses(conn).await,
        )
        .await
    }

    pub async fn try_into_summary(self, conn: &mut PgConnection) -> Result<TestRunSummary> {
        let trigger_variables = self.variables(conn).await?;
        let test_plan_id = self.test_plan_uuid(conn).await?;
        let status_history = self.status_history(conn).await?;

        self.into_summary(trigger_variables, test_plan_id, status_history)
    }

    pub async fn try_into_summaries(
        runs: Vec<Self>,
        conn: &mut PgConnection,
    ) -> Result<Vec<TestRunSummary>> {
        let ids: Vec<i32> = runs.iter().map(|tr| tr.id).collect();
        let variables_ids: Vec<i32> = runs.iter().filter_map(|tr| tr.variables_id).collect();

        let variables = db::variables_by_id(&variables_ids, conn).await?;
        let mut test_plan_ids = Self::test_plan_uuids(&ids, conn).await?;
        let mut status_histories = Self::status_histories(&ids, conn).await?;

        runs.into_iter()
            .map(|tr| {
                let trigger_variables = tr.variables_id.and_then(|id| variables.get(&id).cloned());
                let test_plan_id = test_plan_ids.remove(&tr.id);
                let status_history = status_histories.remove(&tr.id).unwrap_or_default();

                tr.into_summary(trigger_variables, test_plan_id, status_history)
            })
            .collect()
    }

    fn into_summary(
        self,
        trigger_variables: Option<Value>,
        test_plan_id: Option<Uuid>,
        status_history: Vec<StatusUpdate>,
    ) -> Result<TestRunSummary> {
        let current = status_history
            .first()
            .cloned()
            .ok_or(db::Error::Sqlx(sqlx::Error::RowNotFound))?;

        Ok(TestRunSummary {
            id: self.uuid,
            test_plan_id,
            name: self.name,
            pool: self.workload_pool,
            trigger_variables,
            current_status: current.status.into(),
            initiated_by: self
                .initiated_by
                .unwrap_or_else(|| UNKNOWN_INITIATOR.to_owned()),
            started_at: self.started_at.to_jiff(),
            updated_at: current.updated_at.to_jiff(),
            completed_at: self.completed_at.map(|t| t.to_jiff()),
            status_history: status_history.into_iter().map(Into::into).collect(),
            executions: Vec::new(),
        })
    }

    pub async fn try_into_summary_with_executions(
        self,
        conn: &mut PgConnection,
    ) -> Result<TestRunSummary> {
        let raw_executions = self.executions(conn).await?;
        let mut summary = self.try_into_summary(conn).await?;
        summary.executions = TestExecution::try_into_summaries(raw_executions, conn).await?;

        Ok(summary)
    }

    /// Load all currently cached test plans into a map of test run UUID to ([TestRun], [PreparedPayload]).
    ///
    /// Returns DB level errors as `Err` but partitions off malformed test plan JSON errors into a
    /// [Vec] of [TestRun]s that it is the caller's responsibility to process. To evict malformed
    /// data from the cache use [TestRun::clear_cached_payload]. To evict the entire cache use
    /// [TestRun::clear_payload_cache].
    pub async fn load_payload_cache(
        conn: &mut PgConnection,
    ) -> Result<(HashMap<Uuid, (TestRun, PreparedPayload)>, Vec<TestRun>)> {
        let raw = CachedPayload::load_all(conn).await?;
        let mut map = HashMap::with_capacity(raw.len());
        let mut malformed = Vec::new();

        for CachedPayload { run_id, payload } in raw.into_iter() {
            let tr = TestRun::get_by_id_unchecked(run_id, conn).await?;
            match serde_json::from_value(payload) {
                Ok(tp) => {
                    map.insert(tr.uuid, (tr, tp));
                }

                Err(err) => {
                    error!(%err, run_id=%tr.uuid, "malformed cached test plan");
                    malformed.push(tr);
                }
            }
        }

        Ok((map, malformed))
    }

    /// Clear the entire test plan cache.
    ///
    /// This does _not_ alter the status of associated runs and executions.
    pub async fn clear_payload_cache(conn: &mut PgConnection) -> Result<()> {
        sqlx::query("DELETE FROM payload_cache;")
            .execute(conn)
            .await?;

        Ok(())
    }

    /// Cache the given [PreparedPayload] against this [TestRun]s ID.
    ///
    /// Used to recover event loop state on startup for ongoing executions.
    pub async fn cache_payload(
        &self,
        payload: &PreparedPayload,
        conn: &mut PgConnection,
    ) -> Result<()> {
        let val = serde_json::to_value(payload).expect("payload to serialize");

        sqlx::query(
            "INSERT INTO payload_cache (run_id, payload)
             VALUES ($1, $2);
            ",
        )
        .bind(self.id)
        .bind(val)
        .execute(conn)
        .await?;

        Ok(())
    }

    /// Evict the cached test plan associated with a given [TestRun] UUID.
    pub async fn clear_cached_payload(run_uuid: Uuid, conn: &mut PgConnection) -> Result<()> {
        sqlx::query(
            "DELETE FROM payload_cache
             WHERE run_id IN (SELECT id FROM test_run WHERE uuid = $1);",
        )
        .bind(run_uuid)
        .execute(conn)
        .await?;

        Ok(())
    }

    pub async fn test_plan_uuid(&self, conn: &mut PgConnection) -> Result<Option<Uuid>> {
        Ok(sqlx::query_scalar(
            r#"SELECT
               ktp.uuid
             FROM
               known_test_plan ktp
             JOIN
               known_test_plan_run ktpr
             ON
               ktpr.known_test_plan_id = ktp.id
             WHERE
               ktpr.test_run_id = $1;"#,
        )
        .bind(self.id)
        .fetch_optional(conn)
        .await?)
    }

    async fn test_plan_uuids(
        run_ids: &[i32],
        conn: &mut PgConnection,
    ) -> Result<HashMap<i32, Uuid>> {
        let rows: Vec<(i32, Uuid)> = sqlx::query_as(
            r#"SELECT
               ktpr.test_run_id, ktp.uuid
             FROM
               known_test_plan ktp
             JOIN
               known_test_plan_run ktpr
             ON
               ktpr.known_test_plan_id = ktp.id
             WHERE
               ktpr.test_run_id = ANY($1);"#,
        )
        .bind(run_ids)
        .fetch_all(conn)
        .await?;

        Ok(rows.into_iter().collect())
    }

    /// Whether this run is for a known test plan that requires a dedicated cluster.
    pub async fn requires_dedicated_cluster(&self, conn: &mut PgConnection) -> Result<bool> {
        Ok(sqlx::query_scalar(
            r#"SELECT
               ktp.requires_dedicated_cluster
             FROM
               known_test_plan ktp
             JOIN
               known_test_plan_run ktpr
             ON
               ktpr.known_test_plan_id = ktp.id
             WHERE
               ktpr.test_run_id = $1;"#,
        )
        .bind(self.id)
        .fetch_optional(conn)
        .await?
        .unwrap_or(false))
    }

    /// Admins can cancel any run, other users can only cancel runs they initiated or runs of a
    /// known test plan they own.
    pub async fn check_cancel_permitted(
        &self,
        user: &KnownUser,
        conn: &mut PgConnection,
    ) -> crate::Result<()> {
        let email = match user {
            KnownUser::Admin(_) => return Ok(()),
            KnownUser::User(email) => email,
        };

        if self.initiated_by() == Some(email.as_str()) {
            return Ok(());
        }

        let plan = match self.test_plan_uuid(conn).await? {
            Some(uuid) => KnownTestPlan::get_by_uuid(&uuid, conn).await?,
            None => None,
        };

        let is_owner = match plan {
            Some(plan) => plan.is_owner(email, conn).await?,
            None => false,
        };

        if is_owner {
            Ok(())
        } else {
            Err(crate::Error::Unauthorized)
        }
    }

    async fn variables(&self, conn: &mut PgConnection) -> Result<Option<Value>> {
        let id = match self.variables_id {
            Some(id) => id,
            None => return Ok(None),
        };

        Ok(
            sqlx::query_scalar("SELECT data from variables WHERE id = $1;")
                .bind(id)
                .fetch_one(conn)
                .await?,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RunStatusChange {
    pub(super) status: Status,
    pub(super) completed: bool,
}

impl RunStatusChange {
    fn ongoing(status: Status) -> Option<Self> {
        Some(Self {
            status,
            completed: false,
        })
    }

    async fn after_execution_update<F, Fut>(
        run_status: Status,
        run_completed: bool,
        execution_status: Status,
        get_sibling_statuses: F,
    ) -> Result<Option<Self>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<Status>>>,
    {
        use Status::*;

        let change = match (run_status, execution_status) {
            // Once at least one execution reports resolving, the run as a whole is resolving
            (Initialising, Resolving) => Self::ongoing(Resolving),

            // Once at least one execution reports provisioning, the run as a whole is provisioning
            (Initialising | Resolving, Provisioning) => Self::ongoing(Provisioning),

            // Once at least one execution reports environment_ready, the run as a whole is
            // environment_ready (Argo workflow completed, scenario job being set up)
            (Initialising | Resolving | Provisioning, EnvironmentReady) => {
                Self::ongoing(EnvironmentReady)
            }

            // Once at least one execution reports running, the run as a whole is running
            (Initialising | Resolving | Provisioning | EnvironmentReady, Running) => {
                Self::ongoing(Running)
            }

            // Cancelled is allowed to override a pre-emptive Unrunnable run status that was set from
            // the branch below.
            (Unrunnable, Cancelled) => {
                let execution_statuses = (get_sibling_statuses)().await?;
                let completed = execution_statuses.iter().all(Status::is_terminal);

                execution_statuses
                    .into_iter()
                    .reduce(|l, r| l.combine(r))
                    .filter(|&s| s == Cancelled)
                    .map(|status| Self { status, completed })
            }

            // A terminal execution status sets completed_at once all execution statuses are
            // terminal.
            (s_run, s_ex) if s_ex.is_terminal() && !run_completed => {
                let execution_statuses = (get_sibling_statuses)().await?;
                let completed = execution_statuses.iter().all(Status::is_terminal);

                if s_run.is_terminal() {
                    completed.then_some(Self {
                        status: s_run,
                        completed,
                    })
                } else {
                    execution_statuses
                        .into_iter()
                        .reduce(|l, r| l.combine(r))
                        .filter(|&s| s.is_terminal())
                        .map(|status| Self { status, completed })
                }
            }

            _ => None,
        };

        Ok(change)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
struct CachedPayload {
    run_id: i32,
    payload: Value,
}

impl Queryable for CachedPayload {
    const TABLE_NAME: &'static str = "payload_cache";

    fn id(&self) -> i32 {
        self.run_id
    }
}

impl CachedPayload {
    async fn load_all(conn: &mut PgConnection) -> Result<Vec<Self>> {
        Ok(sqlx::query_as("SELECT run_id, payload FROM payload_cache;")
            .fetch_all(conn)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{DEFAULT_POOL, DEFAULT_POOL_NAME},
        conn,
        db::{
            KnownTestPlan, KnownTestPlanRun,
            status::{Status, StatusTracked},
        },
        state::KnownUser,
        test_helpers::stub_payload,
    };
    use Status::*;
    use jiff::SignedDuration;
    use rtf_orchestrator_shared::known_test_plan::UpdateKnownTestPlanRequest;
    use serde_json::json;
    use simple_test_case::test_case;
    use std::collections::HashSet;

    fn perf_pool() -> PoolId {
        PoolId::new("perf")
    }

    fn unique(label: &str) -> String {
        format!("{label}-{}", Uuid::new_v4())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_creates_run_with_initialising_status() -> Result<()> {
        let c = conn!();
        let res = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await;
        assert!(res.is_ok(), "{res:?}");

        let tr = res.unwrap();
        assert_eq!(tr.name, "test", "{tr:?}");

        let current = tr.current_status(c).await?;
        assert_eq!(current.status, Status::Initialising);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_leaves_variables_id_null() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        assert_eq!(tr.variables_id, None);

        // Persisted as NULL too, not just on the returned struct.
        let fetched = TestRun::get_by_id_unchecked(tr.id, c).await?;
        assert_eq!(fetched.variables_id, None);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_leaves_initiated_by_none_by_default() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        assert_eq!(tr.initiated_by, None);

        // Persisted as a real NULL, not just on the returned struct.
        let fetched = TestRun::get_by_id_unchecked(tr.id, c).await?;
        assert_eq!(fetched.initiated_by, None);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_persists_workload_pool() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &perf_pool(), c).await?;
        assert_eq!(tr.workload_pool(), perf_pool());

        // Persisted, not just present on the returned struct.
        let fetched = TestRun::get_by_id_unchecked(tr.id, c).await?;
        assert_eq!(fetched.workload_pool(), perf_pool());

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn try_into_summary_reports_a_none_initiator_as_unknown() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;

        let summary = tr.try_into_summary(c).await?;
        assert_eq!(summary.initiated_by, "unknown");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_persists_and_dedupes_variables() -> Result<()> {
        let c = conn!();
        let vars = json!({ "region": "us", "tier": [1, 2, 3] });

        let tr =
            TestRun::init_unknown_initiator("test", Some(vars.clone()), &DEFAULT_POOL, c).await?;
        let captured = tr.variables_id;
        assert!(
            captured.is_some(),
            "a run with overrides should have a variables_id"
        );

        // Persisted, not just present on the returned struct.
        let fetched = TestRun::get_by_id_unchecked(tr.id, c).await?;
        assert_eq!(fetched.variables_id, captured);

        // Dedup: upserting the same blob directly yields the same id init stored.
        let direct = db::upsert_variables(&vars, c).await?;
        assert_eq!(
            captured,
            Some(direct),
            "identical overrides should dedupe to a single variables row"
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn get_by_id_returns_matching_run() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::get_by_id(tr1.id, c).await?;

        assert_eq!(Some(tr1), tr2);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn get_by_id_unchecked_returns_matching_run() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::get_by_id_unchecked(tr1.id, c).await?;

        assert_eq!(tr1, tr2);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn get_by_uuid_returns_matching_run() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::get_by_uuid(&tr1.uuid, c).await?;

        assert_eq!(Some(tr1), tr2);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn executions_returns_all_associated_executions() -> Result<()> {
        let c = conn!();

        let tr = TestRun::init_unknown_initiator("A", None, &DEFAULT_POOL, c).await?;
        let ex1 = tr.init_execution("a", 0, c).await?;
        let ex2 = tr.init_execution("b", 1, c).await?;

        let executions = tr.executions(c).await?;
        assert_eq!(executions.len(), 2, "wrong number of executions");
        assert_eq!(executions[0], ex1, "execution 1");
        assert_eq!(executions[1], ex2, "execution 2");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn get_by_ids_returns_matching_runs_by_id() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("a", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::init_unknown_initiator("b", None, &DEFAULT_POOL, c).await?;
        TestRun::init_unknown_initiator("not requested", None, &DEFAULT_POOL, c).await?;

        let runs = TestRun::get_by_ids(&[tr1.id, tr2.id], c).await?;

        assert_eq!(
            runs,
            HashMap::from([(tr1.id, tr1.clone()), (tr2.id, tr2.clone())])
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn executions_by_run_id_groups_executions_per_run_in_id_order() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("a", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::init_unknown_initiator("b", None, &DEFAULT_POOL, c).await?;
        let no_executions = TestRun::init_unknown_initiator("c", None, &DEFAULT_POOL, c).await?;
        let ex1 = tr1.init_execution("a", 0, c).await?;
        let ex2 = tr2.init_execution("b", 0, c).await?;
        let ex3 = tr1.init_execution("c", 1, c).await?;

        let executions =
            TestRun::executions_by_run_id(&[tr1.id, tr2.id, no_executions.id], c).await?;

        assert_eq!(
            executions,
            HashMap::from([(tr1.id, vec![ex1, ex3]), (tr2.id, vec![ex2])])
        );

        Ok(())
    }

    // Status of Initialising is checked in `init_creates_run_with_initialising_status` above
    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[test_case(Status::Resolving; "resolving")]
    #[test_case(Status::Provisioning; "provisioning")]
    #[test_case(Status::Running; "running")]
    #[test_case(Status::Successful; "successful")]
    #[test_case(Status::Failed; "failed")]
    #[test_case(Status::Unrunnable; "unrunnable")]
    #[tokio::test]
    async fn set_status_and_current_status_match(status: Status) -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;

        tr.set_status(status, None, c).await?;
        let current = tr.current_status(c).await?;

        assert_eq!(current.status, status);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn status_history_returns_entries_newest_first() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?; // sets Status::Initialising
        tr.set_status(Status::Running, None, c).await?;
        tr.set_status(Status::Successful, None, c).await?;

        let history = tr.status_history(c).await?;
        assert_eq!(history.len(), 3, "wrong number of history entries");
        assert_eq!(history[0].status, Status::Successful, "newest");
        assert_eq!(history[1].status, Status::Running, "second");
        assert_eq!(history[2].status, Status::Initialising, "oldest");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn status_histories_returns_entries_newest_first_per_id() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("first", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::init_unknown_initiator("second", None, &DEFAULT_POOL, c).await?;
        tr1.set_status(Status::Running, None, c).await?;

        let histories = TestRun::status_histories(&[tr1.id, tr2.id, -1], c).await?;

        assert_eq!(histories.len(), 2, "{histories:?}");
        assert_eq!(histories[&tr1.id], tr1.status_history(c).await?);
        assert_eq!(histories[&tr2.id], tr2.status_history(c).await?);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn current_statuses_returns_the_latest_status_per_id() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("first", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::init_unknown_initiator("second", None, &DEFAULT_POOL, c).await?;
        tr1.set_status(Status::Running, None, c).await?;

        let current = TestRun::current_statuses(&[tr1.id, tr2.id, -1], c).await?;

        assert_eq!(current.len(), 2, "{current:?}");
        assert_eq!(current[&tr1.id], tr1.current_status(c).await?);
        assert_eq!(current[&tr2.id], tr2.current_status(c).await?);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[test_case(Status::Successful; "successful")]
    #[test_case(Status::Failed; "failed")]
    #[test_case(Status::Unrunnable; "unrunnable")]
    #[tokio::test]
    async fn set_terminal_status_sets_completed_at(status: Status) -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        assert!(tr.completed_at.is_none());

        tr.set_status(status, None, c).await?;
        let tr = TestRun::get_by_id_unchecked(tr.id(), c).await?;
        assert!(tr.completed_at.is_some());

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[test_case(Status::Initialising; "initialising")]
    #[test_case(Status::Resolving; "resolving")]
    #[test_case(Status::Provisioning; "provisioning")]
    #[test_case(Status::Running; "running")]
    #[tokio::test]
    async fn set_non_terminal_status_does_not_set_completed_at(status: Status) -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        assert!(tr.completed_at.is_none());

        tr.set_status(status, None, c).await?;
        let tr = TestRun::get_by_id_unchecked(tr.id(), c).await?;
        assert!(tr.completed_at.is_none());

        Ok(())
    }

    // First execution to hit Resolving/Provisioning/Running should update
    #[test_case(Initialising, false, Resolving, &[], Some((Resolving, false)); "init to resolving")]
    #[test_case(Initialising, false, Provisioning, &[], Some((Provisioning, false)); "init to provisioning")]
    #[test_case(Initialising, false, Running, &[], Some((Running, false)); "init to running")]
    #[test_case(Resolving, false, Provisioning, &[], Some((Provisioning, false)); "resolving to provisioning")]
    #[test_case(Resolving, false, Running, &[], Some((Running, false)); "resolving to running")]
    #[test_case(Provisioning, false, Running, &[], Some((Running, false)); "provisioning to running")]
    // Moving to Resolving/Provisioning/Running should only happen once
    #[test_case(Resolving, false, Resolving, &[], None; "already resolving")]
    #[test_case(Provisioning, false, Provisioning, &[], None; "already provisioning")]
    #[test_case(Running, false, Running, &[], None; "already running")]
    // Successful while siblings are ongoing
    #[test_case(Running, false, Successful, &[Running], None; "successful sibling running")]
    // Non-successful terminal while siblings are ongoing: eagerly set without completing the run
    #[test_case(Running, false, Failed, &[Running, Successful], Some((Failed, false)); "failed sibling running")]
    #[test_case(Running, false, Unrunnable, &[Running, Successful], Some((Unrunnable, false)); "unrunnable sibling running")]
    // Last execution reporting terminal status
    #[test_case(Running, false, Successful, &[Successful], Some((Successful, true)); "final successful")]
    #[test_case(Running, false, Unrunnable, &[Successful], Some((Unrunnable, true)); "final unrunnable")]
    #[test_case(Running, false, Failed, &[Successful], Some((Failed, true)); "final failed")]
    // Failed and Unrunnable eagerly update run status, so terminal execution updates are ignored
    // until the last execution finishes
    #[test_case(Failed, false, Successful, &[Failed, Running], None; "successful but already failed and sibling running")]
    #[test_case(Unrunnable, false, Failed, &[Unrunnable, Running], None; "failed but already unrunnable and sibling running")]
    #[test_case(Failed, false, Successful, &[Failed], Some((Failed, true)); "final successful but already failed")]
    #[test_case(Unrunnable, false, Successful, &[Unrunnable], Some((Unrunnable, true)); "final successful but already unrunnable")]
    #[test_case(Unrunnable, false, Failed, &[Unrunnable], Some((Unrunnable, true)); "final failed but already unrunnable")]
    // Once the run is completed further updates are ignored
    #[test_case(Unrunnable, true, Successful, &[Unrunnable], None; "already completed")]
    // Cancelled is allowed to override an existing Unrunnable status
    #[test_case(Unrunnable, false, Cancelled, &[Unrunnable], Some((Cancelled, true)); "cancelled overrides unrunnable")]
    #[test_case(Unrunnable, false, Cancelled, &[Unrunnable, Running], Some((Cancelled, false)); "cancelled overrides unrunnable sibling running")]
    #[test_case(Unrunnable, false, Cancelled, &[Unrunnable, Failed], None; "failed sibling outranks cancelled")]
    #[tokio::test]
    async fn status_after_execution_update(
        run_status: Status,
        run_completed: bool,
        ex_status: Status,
        siblings: &[Status],
        expected: Option<(Status, bool)>,
    ) -> Result<()> {
        let mut ex_statuses = siblings.to_vec();
        ex_statuses.push(ex_status);

        let change = RunStatusChange::after_execution_update(
            run_status,
            run_completed,
            ex_status,
            async move || Ok(ex_statuses),
        )
        .await?;

        assert_eq!(change.map(|c| (c.status, c.completed)), expected);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn execution_statuses_reports_latest_status_per_execution() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        let ex1 = tr.init_execution("a", 0, c).await?;
        let ex2 = tr.init_execution("b", 1, c).await?;
        tr.init_execution("no-status", 2, c).await?;

        ex1.set_status(Running, None, c).await?;
        ex2.set_status(Running, None, c).await?;
        ex2.set_status(Unrunnable, None, c).await?;

        let mut statuses = tr.execution_statuses(c).await?;
        statuses.sort_by_key(|s| *s as i32);

        assert_eq!(statuses, vec![Initialising, Running, Unrunnable]);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn load_test_plan_cache_returns_cached_plans() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("run-a", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::init_unknown_initiator("run-b", None, &DEFAULT_POOL, c).await?;
        let uuid1 = tr1.uuid();
        let uuid2 = tr2.uuid();

        tr1.cache_payload(&stub_payload(), c).await?;
        tr2.cache_payload(&stub_payload(), c).await?;

        let (map, _) = TestRun::load_payload_cache(c).await?;
        assert!(map.contains_key(&uuid1), "run-a UUID not in cache");
        assert!(map.contains_key(&uuid2), "run-b UUID not in cache");
        assert!(map[&uuid1].0.uuid() == uuid1, "run-a TestRun in map");
        assert!(map[&uuid2].0.uuid() == uuid2, "run-b TestRun in map");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn load_test_plan_cache_partitions_malformed_json() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        let uuid = tr.uuid();

        // We don't expose an API for storing an arbitrary JSON blob like this, but we need to
        // guard against structural changes in OrchestratorTestPlan meaning that we somehow manage to have
        // old data that no longer parses present in the cache.
        sqlx::query("INSERT INTO payload_cache (run_id, payload) VALUES ($1, $2::jsonb)")
            .bind(tr.id())
            .bind(json!({"not": "a trigger payload"}))
            .execute(&mut *c)
            .await?;

        let (map, malformed) = TestRun::load_payload_cache(c).await?;
        assert!(!map.contains_key(&uuid), "present in map");
        assert!(
            malformed.iter().any(|r| r.uuid() == uuid),
            "present in malformed"
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn clear_cached_payload_removes_the_entry() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        let run_id = tr.id;

        // should be present in the cache after caching
        tr.cache_payload(&stub_payload(), c).await?;

        let cache = CachedPayload::load_all(c).await?;
        assert!(
            cache.iter().any(|elem| elem.run_id == run_id),
            "should be cached"
        );

        // should be removed from the cache after clearing
        TestRun::clear_cached_payload(tr.uuid(), c).await?;

        let cache = CachedPayload::load_all(c).await?;
        assert!(
            cache.iter().all(|elem| elem.run_id != run_id),
            "should not be cached"
        );

        Ok(())
    }

    #[tokio::test]
    #[ignore = "races with other tests that use the test plan cache"]
    async fn clear_test_plan_cache_removes_all_entries() -> Result<()> {
        let c = conn!();
        let tr1 = TestRun::init_unknown_initiator("run-a", None, &DEFAULT_POOL, c).await?;
        let tr2 = TestRun::init_unknown_initiator("run-b", None, &DEFAULT_POOL, c).await?;
        let uuid1 = tr1.uuid();
        let uuid2 = tr2.uuid();

        tr1.cache_payload(&stub_payload(), c).await?;
        tr2.cache_payload(&stub_payload(), c).await?;
        let (map, _) = TestRun::load_payload_cache(c).await?;
        assert!(
            map.contains_key(&uuid1),
            "run-a should be present before clearing"
        );
        assert!(
            map.contains_key(&uuid2),
            "run-b should be present before clearing"
        );

        TestRun::clear_payload_cache(c).await?;

        let (map, malformed) = TestRun::load_payload_cache(c).await?;
        assert!(map.is_empty(), "expected empty map after clear all");
        assert!(malformed.is_empty(), "unexpected malformed after clear all");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn try_into_summary_leaves_executions_empty() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        tr.init_execution("exec", 0, c).await?;

        let uuid = tr.uuid();
        let summary = tr.try_into_summary(c).await?;

        assert_eq!(summary.id, uuid);
        assert!(summary.executions.is_empty(), "{summary:?}");
        assert_eq!(summary.current_status, Status::Initialising.into());

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn try_into_summary_returns_trigger_variables() -> Result<()> {
        let c = conn!();
        let tr =
            TestRun::init_unknown_initiator("test", Some(json!({"foo": "bar"})), &DEFAULT_POOL, c)
                .await?;
        tr.init_execution("exec", 0, c).await?;

        let uuid = tr.uuid();
        let summary = tr.try_into_summary(c).await?;

        assert_eq!(summary.id, uuid);
        assert_eq!(summary.trigger_variables, Some(json!({"foo": "bar"})));

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn try_into_summary_with_executions_includes_executions() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        tr.init_execution("exec", 0, c).await?;

        let summary = tr.try_into_summary_with_executions(c).await?;
        assert_eq!(summary.executions.len(), 1, "{summary:?}");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn test_plan_uuid_returns_none_for_unlinked_run() -> Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;

        assert_eq!(tr.test_plan_uuid(c).await?, None);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn test_plan_uuid_returns_the_linked_known_test_plan() -> Result<()> {
        let c = conn!();
        let known =
            KnownTestPlan::register(&unique("run"), None, "org", "repo", &unique("path"), c)
                .await?;
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;
        KnownTestPlanRun::link(known.id(), tr.id(), None, c).await?;

        assert_eq!(tr.test_plan_uuid(c).await?, Some(known.uuid()));

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn try_into_summaries_matches_try_into_summary() -> Result<()> {
        let c = conn!();
        let known =
            KnownTestPlan::register(&unique("run"), None, "org", "repo", &unique("path"), c)
                .await?;
        let vars = json!({ "summaries": unique("vars") });
        let plain = TestRun::init_unknown_initiator("plain", None, &DEFAULT_POOL, c).await?;
        let with_vars =
            TestRun::init_unknown_initiator("vars", Some(vars.clone()), &DEFAULT_POOL, c).await?;
        let shared_vars =
            TestRun::init_unknown_initiator("shared", Some(vars), &DEFAULT_POOL, c).await?;
        let linked = TestRun::init_unknown_initiator("linked", None, &DEFAULT_POOL, c).await?;
        KnownTestPlanRun::link(known.id(), linked.id(), None, c).await?;
        plain.set_status(Status::Running, None, c).await?;

        let runs = vec![plain, with_vars, shared_vars, linked];
        let batched = TestRun::try_into_summaries(runs.clone(), c).await?;
        let mut individual = Vec::new();
        for tr in runs {
            individual.push(tr.try_into_summary(c).await?);
        }

        assert_eq!(batched, individual);

        Ok(())
    }

    #[test_case(None, false; "unlinked run")]
    #[test_case(Some(false), false; "linked plan without the requirement")]
    #[test_case(Some(true), true; "linked plan with the requirement")]
    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn requires_dedicated_cluster_follows_the_linked_known_test_plan(
        plan_requires: Option<bool>,
        expected: bool,
    ) -> crate::Result<()> {
        let c = conn!();
        let tr = TestRun::init_unknown_initiator("test", None, &DEFAULT_POOL, c).await?;

        if let Some(requires) = plan_requires {
            let known =
                KnownTestPlan::register(&unique("plan"), None, "org", "repo", &unique("path"), c)
                    .await?
                    .validate_and_update(
                        &KnownUser::Admin("alice@apollographql.com".into()),
                        UpdateKnownTestPlanRequest {
                            requires_dedicated_cluster: Some(requires),
                            ..Default::default()
                        },
                        &HashSet::from([DEFAULT_POOL_NAME]),
                        &HashSet::from([DEFAULT_POOL_NAME]),
                        c,
                    )
                    .await?;
            KnownTestPlanRun::link(known.id(), tr.id(), None, c).await?;
        }

        assert_eq!(tr.requires_dedicated_cluster(c).await?, expected);

        Ok(())
    }

    fn wcfg() -> WorkloadConfig {
        WorkloadConfig::default()
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn started_since_counts_only_runs_after_the_cutoff() -> Result<()> {
        let c = conn!();
        let user = unique("user");

        let old = TestRun::init("old", None, Some(&user), &DEFAULT_POOL, &wcfg(), c).await?;
        TestRun::init("recent", None, Some(&user), &DEFAULT_POOL, &wcfg(), c).await?;

        sqlx::query("UPDATE test_run SET started_at = NOW() - INTERVAL '2 hours' WHERE id = $1")
            .bind(old.id())
            .execute(&mut *c)
            .await?;

        let count = TestRun::started_since(
            &user,
            &DEFAULT_POOL,
            Timestamp::now() - SignedDuration::from_hours(1),
            c,
        )
        .await?;

        assert_eq!(count, 1);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn started_since_scopes_by_user_and_cluster() -> Result<()> {
        let c = conn!();
        let user = unique("user");
        let other_user = unique("other-user");
        let since = Timestamp::now() - SignedDuration::from_hours(1);

        TestRun::init("mine", None, Some(&user), &DEFAULT_POOL, &wcfg(), c).await?;
        TestRun::init(
            "someone-elses",
            None,
            Some(&other_user),
            &DEFAULT_POOL,
            &wcfg(),
            c,
        )
        .await?;
        TestRun::init("wrong-cluster", None, Some(&user), &perf_pool(), &wcfg(), c).await?;

        let count = TestRun::started_since(&user, &DEFAULT_POOL, since, c).await?;

        assert_eq!(count, 1);

        Ok(())
    }
}
