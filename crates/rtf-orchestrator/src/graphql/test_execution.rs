use crate::{
    db::{self, Queryable},
    graphql::{
        loaders::{ById, Status, StatusAll, load_one},
        test_run::TestRun,
    },
};
use async_graphql::{Context, ID, Object, Result};
use rtf_orchestrator_shared::{status::StatusUpdate, timestamp::GqlTimestamp};

pub struct TestExecution(pub db::TestExecution);

impl TestExecution {
    fn artifact_path(&self, file: &str) -> Option<String> {
        (self.0.has_file_upload() && self.0.is_complete())
            .then(|| format!("/test-execution/{}/{file}", self.0.uuid()))
    }
}

#[Object]
impl TestExecution {
    async fn id(&self) -> ID {
        self.0.uuid().into()
    }

    async fn name(&self) -> &str {
        self.0.name()
    }

    async fn exit_code(&self) -> Option<i32> {
        self.0.exit_code()
    }

    async fn started_at(&self) -> GqlTimestamp {
        self.0.started_at().into()
    }

    async fn completed_at(&self) -> Option<GqlTimestamp> {
        self.0.completed_at().map(Into::into)
    }

    async fn cluster(&self) -> Option<String> {
        self.0.workload_cluster().map(|c| c.to_string())
    }

    async fn current_status(&self, ctx: &Context<'_>) -> Result<StatusUpdate> {
        load_one::<Status<db::TestExecution>, _>(ctx, self.0.id())
            .await?
            .map(StatusUpdate::from)
            .ok_or_else(|| "no status recorded for test execution".into())
    }

    async fn status_history(&self, ctx: &Context<'_>) -> Result<Vec<StatusUpdate>> {
        let history = load_one::<StatusAll<db::TestExecution>, _>(ctx, self.0.id()).await?;

        Ok(history
            .unwrap_or_default()
            .into_iter()
            .map(StatusUpdate::from)
            .collect())
    }

    async fn test_run(&self, ctx: &Context<'_>) -> Result<TestRun> {
        load_one::<ById<db::TestRun>, _>(ctx, self.0.test_run_id())
            .await?
            .map(TestRun)
            .ok_or_else(|| "test run not found".into())
    }

    async fn log_url(&self) -> Option<String> {
        self.artifact_path("log.txt")
    }

    async fn output_zip_url(&self) -> Option<String> {
        self.artifact_path("output.zip")
    }
}
