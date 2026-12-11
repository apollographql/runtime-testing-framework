use crate::{
    api::test_plan::{effective_test_plan_pool, test_plan_details_from_github},
    config::Config,
    conn,
    db::{self, KnownTestPlan},
    graphql::{
        test_plan_details::{TestPlanDetails, TestPlanHistory, VariableOverrideEntry},
        test_run::{TestRunConnection, test_run_connection},
    },
};
use async_graphql::{ID, Object, Result, SimpleObject};
use jiff::Timestamp;
use rtf_orchestrator_shared::{
    known_test_plan::Role,
    test_plan_details::{DEFAULT_DAYS, DEFAULT_DAYS_BACK, TestPlanDetailsParams},
    workload_config,
};

pub struct TestPlan(pub KnownTestPlan);

#[Object]
impl TestPlan {
    async fn id(&self) -> ID {
        self.0.uuid().into()
    }

    async fn name(&self) -> &str {
        self.0.name()
    }

    async fn description(&self) -> Option<String> {
        self.0.description()
    }

    async fn org(&self) -> &str {
        self.0.org()
    }

    async fn repo(&self) -> &str {
        self.0.repo()
    }

    async fn path(&self) -> &str {
        self.0.path()
    }

    async fn pool(&self) -> String {
        effective_test_plan_pool(&self.0).to_string()
    }

    async fn requires_dedicated_cluster(&self) -> bool {
        self.0.requires_dedicated_cluster()
    }

    async fn restrict_triggers(&self) -> bool {
        self.0.restrict_triggers()
    }

    async fn restrict_automated_triggers(&self) -> bool {
        self.0.restrict_automated_triggers()
    }

    async fn workload_config_patch(&self) -> Result<WorkloadConfigPatch> {
        Ok(WorkloadConfigPatch(self.0.workload_config_patch()?))
    }

    async fn associated_users(&self) -> Result<Vec<AssociatedUserEntry>> {
        let users = self.0.associated_users(conn!()).await?;

        Ok(users
            .into_iter()
            .map(|(email, role)| AssociatedUserEntry {
                email,
                role: role.into(),
            })
            .collect())
    }

    async fn details(
        &self,
        #[graphql(name = "ref")] git_ref: Option<String>,
    ) -> Result<TestPlanDetails> {
        test_plan_details_from_github(&self.0, git_ref, Config::get().server_context())
            .await
            .map(TestPlanDetails)
            .map_err(|e| e.to_string().into())
    }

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
        let history = self
            .0
            .test_plan_history(params.history_window(Timestamp::now()), conn!())
            .await?;

        Ok(TestPlanHistory(history))
    }

    async fn registered_variables(&self) -> Result<Vec<RegisteredVariablesEntry>> {
        let all = self.0.all_variables(conn!()).await?;

        Ok(all
            .into_iter()
            .map(|(name, variables)| RegisteredVariablesEntry {
                name,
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
            known_test_plan_uuid: Some(self.0.uuid()),
            ..Default::default()
        };

        test_run_connection(filter, first, after).await
    }
}

pub struct WorkloadConfigPatch(workload_config::WorkloadConfigPatch);

#[Object]
impl WorkloadConfigPatch {
    async fn allow_k8s_write(&self) -> Option<bool> {
        self.0.allow_k8s_write
    }

    async fn node_label_weights(&self) -> Option<Vec<NodeLabelWeightEntry>> {
        self.0.node_label_weights.as_ref().map(|weights| {
            weights
                .iter()
                .map(|(key, weight)| NodeLabelWeightEntry {
                    node_label: key.clone(),
                    weight: *weight,
                })
                .collect()
        })
    }
}

#[derive(SimpleObject)]
pub struct AssociatedUserEntry {
    email: String,
    role: Role,
}

#[derive(SimpleObject)]
pub struct RegisteredVariablesEntry {
    name: String,
    variables: Vec<VariableOverrideEntry>,
}

#[derive(SimpleObject)]
pub struct NodeLabelWeightEntry {
    node_label: String,
    weight: u32,
}
