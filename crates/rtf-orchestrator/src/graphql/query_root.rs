use crate::{
    conn,
    db::{KnownTestPlan, TestExecution, TestRun},
    graphql::{
        test_run::{TestRunConnection, TestRunFilter, test_run_connection},
        user::User,
    },
    state::UserClassifier,
};
use async_graphql::{Context, ID, Object, Result};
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
        test_run_connection(filter.unwrap_or_default().try_into()?, first, after).await
    }

    async fn test_execution(&self, id: ID) -> Result<Option<TestExecution>> {
        let uuid = Uuid::parse_str(&id)?;

        Ok(TestExecution::get_by_uuid(&uuid, conn!()).await?)
    }

    async fn test_plan(&self, id: ID) -> Result<Option<KnownTestPlan>> {
        let uuid = Uuid::parse_str(&id)?;

        Ok(KnownTestPlan::get_by_uuid(&uuid, conn!()).await?)
    }
}
