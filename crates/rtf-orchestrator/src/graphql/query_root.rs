use crate::{
    api::cluster::cluster_summary,
    config::Config,
    conn,
    db::{KnownTestPlan, TestExecution, TestRun},
    event_loop::EventQueueState,
    graphql::{
        test_run::{TestRunConnection, TestRunFilter, test_run_connection},
        user::User,
    },
    state::UserClassifier,
};
use async_graphql::{Context, ID, Object, Result};
use axum::http::HeaderMap;
use rtf_orchestrator_shared::{
    cluster_summary::ClusterSummaryResponse, event_queue::EventQueueSnapshot,
};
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

    /// The configured workload clusters along with their recent execution counts.
    async fn cluster_summary(&self) -> Result<ClusterSummaryResponse> {
        cluster_summary(&Config::get().workload_clusters)
            .await
            .map_err(|e| e.to_string().into())
    }

    /// The current state of the orchestrator event queue.
    async fn event_queue_snapshot(&self, ctx: &Context<'_>) -> Result<EventQueueSnapshot> {
        Ok(ctx.data::<EventQueueState>()?.event_queue_snapshot().await)
    }
}
