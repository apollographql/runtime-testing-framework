use crate::{
    db::{StatusUpdate, TestExecution, TestRun},
    graphql::loaders::{ById, Status, StatusAll, load_one},
};
use async_graphql::{ComplexObject, Context, ID, Result};

impl TestExecution {
    fn artifact_path(&self, file: &str) -> Option<String> {
        (self.has_file_upload && self.completed_at.is_some())
            .then(|| format!("/test-execution/{}/{file}", self.uuid))
    }
}

#[ComplexObject]
impl TestExecution {
    #[graphql(name = "id")]
    async fn graphql_id(&self) -> ID {
        self.uuid.into()
    }

    /// Only set once the execution has been assigned to a cluster.
    async fn cluster(&self) -> Option<&str> {
        self.workload_cluster.as_deref()
    }

    #[graphql(name = "currentStatus")]
    async fn graphql_current_status(&self, ctx: &Context<'_>) -> Result<StatusUpdate> {
        load_one::<Status<TestExecution>, _>(ctx, self.id)
            .await?
            .ok_or_else(|| "no status recorded for test execution".into())
    }

    /// Newest first.
    #[graphql(name = "statusHistory")]
    async fn graphql_status_history(&self, ctx: &Context<'_>) -> Result<Vec<StatusUpdate>> {
        Ok(load_one::<StatusAll<TestExecution>, _>(ctx, self.id)
            .await?
            .unwrap_or_default())
    }

    #[graphql(name = "testRun")]
    async fn graphql_test_run(&self, ctx: &Context<'_>) -> Result<TestRun> {
        load_one::<ById<TestRun>, _>(ctx, self.test_run_id)
            .await?
            .ok_or_else(|| "test run not found".into())
    }

    /// Path of the uploaded log file on this server, once the execution has completed with an
    /// upload.
    async fn log_url(&self) -> Option<String> {
        self.artifact_path("log.txt")
    }

    /// Path of the uploaded output zip on this server, once the execution has completed with an
    /// upload.
    async fn output_zip_url(&self) -> Option<String> {
        self.artifact_path("output.zip")
    }
}
