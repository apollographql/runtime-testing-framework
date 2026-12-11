use crate::{
    api::db_limit_and_offset,
    conn,
    db::{self, Queryable},
    graphql::{
        loaders::{LoadError, LoadResult, Status, StatusAll, load_one},
        test_execution::TestExecution,
    },
};
use async_graphql::{
    Context, ID, InputObject, Json, Object, Result,
    connection::{Connection, CursorType, Edge},
    dataloader::Loader,
};
use rtf_orchestrator_shared::{status::StatusUpdate, timestamp::GqlTimestamp};
use serde_json::Value;
use uuid::Uuid;

pub struct TestRun(pub db::TestRun);

#[Object]
impl TestRun {
    async fn id(&self) -> ID {
        self.0.uuid().into()
    }

    async fn name(&self) -> &str {
        self.0.name()
    }

    async fn initiated_by(&self) -> Option<&str> {
        self.0.initiated_by()
    }

    async fn started_at(&self) -> GqlTimestamp {
        self.0.started_at().into()
    }

    async fn completed_at(&self) -> Option<GqlTimestamp> {
        self.0.completed_at().map(Into::into)
    }

    async fn pool(&self) -> String {
        self.0.workload_pool().to_string()
    }

    async fn trigger_variables(&self, ctx: &Context<'_>) -> Result<Option<Json<Value>>> {
        let Some(id) = self.0.variables_id() else {
            return Ok(None);
        };

        Ok(load_one::<TriggerVariables, _>(ctx, id).await?.map(Json))
    }

    async fn current_status(&self, ctx: &Context<'_>) -> Result<StatusUpdate> {
        load_one::<Status<db::TestRun>, _>(ctx, self.0.id())
            .await?
            .map(StatusUpdate::from)
            .ok_or_else(|| "no status recorded for test run".into())
    }

    async fn status_history(&self, ctx: &Context<'_>) -> Result<Vec<StatusUpdate>> {
        let history = load_one::<StatusAll<db::TestRun>, _>(ctx, self.0.id()).await?;

        Ok(history
            .unwrap_or_default()
            .into_iter()
            .map(StatusUpdate::from)
            .collect())
    }

    async fn executions(&self, ctx: &Context<'_>) -> Result<Vec<TestExecution>> {
        let executions = load_one::<RunExecutions, _>(ctx, self.0.id()).await?;

        Ok(executions
            .unwrap_or_default()
            .into_iter()
            .map(TestExecution)
            .collect())
    }
}

pub struct TriggerVariables;

impl Loader<i32> for TriggerVariables {
    type Value = Value;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, Value> {
        Ok(db::variables_by_id(ids, conn!()).await?)
    }
}

pub struct RunExecutions;

impl Loader<i32> for RunExecutions {
    type Value = Vec<db::TestExecution>;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, Vec<db::TestExecution>> {
        Ok(db::TestRun::executions_by_run_id(ids, conn!()).await?)
    }
}

#[derive(Debug, Default, InputObject)]
pub struct TestRunFilter {
    name: Option<String>,
    /// Case-insensitive substring match.
    initiated_by: Option<String>,
    started_after: Option<GqlTimestamp>,
    started_before: Option<GqlTimestamp>,
    test_plan_id: Option<ID>,
}

impl TryFrom<TestRunFilter> for db::TestRunFilter {
    type Error = uuid::Error;

    fn try_from(f: TestRunFilter) -> Result<Self, Self::Error> {
        Ok(Self {
            name: f.name,
            initiated_by: f.initiated_by,
            started_after: f.started_after.map(Into::into),
            started_before: f.started_before.map(Into::into),
            known_test_plan_uuid: f.test_plan_id.map(|id| Uuid::parse_str(&id)).transpose()?,
            known_test_plan_name: None,
        })
    }
}

pub type TestRunConnection = Connection<usize, TestRun, TestRunConnectionFields>;

pub async fn test_run_connection(
    filter: db::TestRunFilter,
    first: Option<u16>,
    after: Option<String>,
) -> Result<TestRunConnection> {
    let start = match after {
        Some(cursor) => usize::decode_cursor(&cursor)? + 1,
        None => 0,
    };
    let (limit, _) = db_limit_and_offset(first, None);

    let mut runs = filter
        .runs_matching(limit + 1, start as i64, conn!())
        .await?;
    let has_next_page = runs.len() as i64 > limit;
    runs.truncate(limit as usize);

    let mut connection = Connection::with_additional_fields(
        start > 0,
        has_next_page,
        TestRunConnectionFields { filter },
    );
    connection.edges.extend(
        runs.into_iter()
            .enumerate()
            .map(|(i, run)| Edge::new(start + i, TestRun(run))),
    );

    Ok(connection)
}

pub struct TestRunConnectionFields {
    pub filter: db::TestRunFilter,
}

#[Object]
impl TestRunConnectionFields {
    /// The number of runs matching the filter, ignoring pagination.
    async fn total_count(&self) -> Result<i64> {
        Ok(self.filter.n_matching(conn!()).await?)
    }
}
