use crate::{
    api::db_limit_and_offset,
    conn,
    db::{self, StatusUpdate, TestExecution, TestRun},
    graphql::loaders::{LoadError, LoadResult, Status, StatusAll, load_one},
};
use async_graphql::{
    ComplexObject, Context, ID, InputObject, Json, Object, Result,
    connection::{Connection, CursorType, Edge},
    dataloader::Loader,
};
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

/// Keyed by `variables_id`.
pub struct TriggerVariables;

impl Loader<i32> for TriggerVariables {
    type Value = Value;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, Value> {
        Ok(db::variables_by_id(ids, conn!()).await?)
    }
}

/// Keyed by test run id.
pub struct RunExecutions;

impl Loader<i32> for RunExecutions {
    type Value = Vec<TestExecution>;
    type Error = LoadError;

    async fn load(&self, ids: &[i32]) -> LoadResult<i32, Vec<TestExecution>> {
        Ok(TestRun::executions_by_run_id(ids, conn!()).await?)
    }
}

#[ComplexObject]
impl TestRun {
    #[graphql(name = "id")]
    async fn graphql_id(&self) -> ID {
        self.uuid.into()
    }

    async fn pool(&self) -> &str {
        &self.workload_pool
    }

    async fn trigger_variables(&self, ctx: &Context<'_>) -> Result<Option<Json<Value>>> {
        let Some(id) = self.variables_id else {
            return Ok(None);
        };

        Ok(load_one::<TriggerVariables, _>(ctx, id).await?.map(Json))
    }

    #[graphql(name = "currentStatus")]
    async fn graphql_current_status(&self, ctx: &Context<'_>) -> Result<StatusUpdate> {
        load_one::<Status<TestRun>, _>(ctx, self.id)
            .await?
            .ok_or_else(|| "no status recorded for test run".into())
    }

    /// Newest first.
    #[graphql(name = "statusHistory")]
    async fn graphql_status_history(&self, ctx: &Context<'_>) -> Result<Vec<StatusUpdate>> {
        Ok(load_one::<StatusAll<TestRun>, _>(ctx, self.id)
            .await?
            .unwrap_or_default())
    }

    #[graphql(name = "executions")]
    async fn graphql_executions(&self, ctx: &Context<'_>) -> Result<Vec<TestExecution>> {
        Ok(load_one::<RunExecutions, _>(ctx, self.id)
            .await?
            .unwrap_or_default())
    }
}

#[derive(Debug, Default, InputObject)]
pub struct TestRunFilter {
    name: Option<String>,
    /// Case-insensitive substring match.
    initiated_by: Option<String>,
    started_after: Option<DateTime<Utc>>,
    started_before: Option<DateTime<Utc>>,
    test_plan_id: Option<ID>,
}

impl TryFrom<TestRunFilter> for db::TestRunFilter {
    type Error = uuid::Error;

    fn try_from(f: TestRunFilter) -> Result<Self, Self::Error> {
        Ok(Self {
            name: f.name,
            initiated_by: f.initiated_by,
            started_after: f.started_after,
            started_before: f.started_before,
            known_test_plan_uuid: f.test_plan_id.map(|id| Uuid::parse_str(&id)).transpose()?,
            known_test_plan_name: None,
        })
    }
}

/// Test runs matching a filter, newest first, paged using offset based cursors.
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
            .map(|(i, run)| Edge::new(start + i, run)),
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
