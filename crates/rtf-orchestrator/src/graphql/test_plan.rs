use crate::{
    api::test_plan::{effective_test_plan_pool, test_plan_details_from_github},
    config::Config,
    conn,
    db::{self, KnownTestPlan},
    graphql::test_run::{TestRunConnection, test_run_connection},
};
use async_graphql::{ComplexObject, ID, Result};
use chrono::Utc;
use rtf_orchestrator_shared::{
    graphql::{AssociatedUserEntry, RegisteredVariablesEntry, VariableOverrideEntry},
    test_plan_details::{
        DEFAULT_DAYS, DEFAULT_DAYS_BACK, TestPlanDetails, TestPlanDetailsParams, TestPlanHistory,
    },
    workload_config::WorkloadConfigPatch,
};

#[ComplexObject]
impl KnownTestPlan {
    #[graphql(name = "id")]
    async fn graphql_id(&self) -> ID {
        self.uuid.into()
    }

    /// The pool runs of this test plan execute in.
    async fn pool(&self) -> String {
        effective_test_plan_pool(self).to_string()
    }

    /// Changes to the workload cluster config that are applied when this test plan is run.
    #[graphql(name = "workloadConfigPatch")]
    async fn graphql_workload_config_patch(&self) -> Result<WorkloadConfigPatch> {
        Ok(self.workload_config_patch()?)
    }

    /// Users associated with this test plan.
    #[graphql(name = "associatedUsers")]
    async fn graphql_associated_users(&self) -> Result<Vec<AssociatedUserEntry>> {
        let users = self.associated_users(conn!()).await?;

        Ok(users
            .into_iter()
            .map(|(key, role)| AssociatedUserEntry {
                key,
                role: role.into(),
            })
            .collect())
    }

    /// Details of the test plan file in GitHub at the given git ref, or the default branch if not
    /// provided.
    async fn details(
        &self,
        #[graphql(name = "ref")] git_ref: Option<String>,
    ) -> Result<TestPlanDetails> {
        test_plan_details_from_github(self, git_ref, Config::get().server_context())
            .await
            .map_err(|e| e.to_string().into())
    }

    /// Outcomes of runs started within `days` days of `daysBack` days ago.
    async fn history(
        &self,
        #[graphql(default_with = "DEFAULT_DAYS_BACK")] days_back: u32,
        #[graphql(default_with = "DEFAULT_DAYS")] days: u32,
    ) -> Result<TestPlanHistory> {
        let params = TestPlanDetailsParams {
            days_back,
            days,
            git_ref: None,
        };

        Ok(self
            .test_plan_history(params.history_window(Utc::now()), conn!())
            .await?)
    }

    /// Variable sets registered for triggering this test plan, ordered by name.
    async fn registered_variables(&self) -> Result<Vec<RegisteredVariablesEntry>> {
        let all = self.all_variables(conn!()).await?;

        Ok(all
            .into_iter()
            .map(|(key, variables)| RegisteredVariablesEntry {
                key,
                variables: VariableOverrideEntry::from_map(&variables),
            })
            .collect())
    }

    async fn test_runs(
        &self,
        first: Option<u16>,
        after: Option<String>,
    ) -> Result<TestRunConnection> {
        let filter = db::TestRunFilter {
            known_test_plan_uuid: Some(self.uuid),
            ..Default::default()
        };

        test_run_connection(filter, first, after).await
    }
}
