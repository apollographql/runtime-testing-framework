use crate::{
    api::db_limit_and_offset,
    conn,
    db::{self, TestExecution, TestRun},
    graphql::{
        test_run::{TestRunConnection, TestRunConnectionFields, TestRunFilter},
        user::User,
    },
    state::UserClassifier,
};
use async_graphql::{
    Context, ID, Object, Result,
    connection::{Connection, CursorType, Edge},
};
use axum::http::HeaderMap;
use uuid::Uuid;

pub struct QueryRoot;

#[Object]
impl QueryRoot {
    /// The user making this request.
    async fn user(&self, ctx: &Context<'_>) -> Result<User> {
        let user_classifier = ctx.data::<UserClassifier>()?;
        let headers = ctx.data::<HeaderMap>()?;

        let user = user_classifier
            .identify_user(headers)
            .await
            .map_err(|e| e.to_string())?;

        Ok(user.into())
    }

    async fn test_run(&self, id: ID) -> Result<Option<TestRun>> {
        let uuid = Uuid::parse_str(&id)?;

        Ok(TestRun::get_by_uuid(&uuid, conn!()).await?)
    }

    async fn test_runs(
        &self,
        filter: Option<TestRunFilter>,
        first: Option<u16>,
        after: Option<String>,
    ) -> Result<TestRunConnection> {
        let filter: db::TestRunFilter = filter.unwrap_or_default().try_into()?;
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

    async fn test_execution(&self, id: ID) -> Result<Option<TestExecution>> {
        let uuid = Uuid::parse_str(&id)?;

        Ok(TestExecution::get_by_uuid(&uuid, conn!()).await?)
    }
}
