use crate::{
    api::cluster::cluster_summary,
    config::Config,
    conn,
    db::{self, KnownTestPlan},
    event_loop::EventQueueState,
    graphql::{
        cluster_summary::ClusterSummary,
        event_queue::EventQueueSnapshot,
        test_execution::TestExecution,
        test_plan::TestPlan,
        test_run::{TestRun, TestRunConnection, TestRunFilter, test_run_connection},
        trigger_acceptance::TriggerAcceptance,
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
        let run = db::TestRun::get_by_uuid(&uuid, conn!()).await?;

        Ok(run.map(TestRun))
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
        let execution = db::TestExecution::get_by_uuid(&uuid, conn!()).await?;

        Ok(execution.map(TestExecution))
    }

    async fn test_plan(&self, id: ID) -> Result<Option<TestPlan>> {
        let uuid = Uuid::parse_str(&id)?;
        let plan = KnownTestPlan::get_by_uuid(&uuid, conn!()).await?;

        Ok(plan.map(TestPlan))
    }

    async fn cluster_summary(&self) -> Result<ClusterSummary> {
        cluster_summary(&Config::get().workload_clusters)
            .await
            .map(ClusterSummary)
            .map_err(|e| e.to_string().into())
    }

    async fn event_queue_snapshot(&self, ctx: &Context<'_>) -> Result<EventQueueSnapshot> {
        let snapshot = ctx.data::<EventQueueState>()?.event_queue_snapshot().await;

        Ok(EventQueueSnapshot(snapshot))
    }

    async fn trigger_acceptance(&self) -> Result<TriggerAcceptance> {
        Ok(db::TriggerAcceptance::current(conn!()).await?.into())
    }
}
