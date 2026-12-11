//! Summary details for a registered test plan: the variables a run can be triggered with, the
//! services each execution deploys, and how previous runs have gone.
//!
//! Data pulled from GitHub is cached (see [test_plan_details_from_github]) while DB data is
//! pulled every time as it changes more frequently and the queries against our own DB are cheap.
use crate::{
    Error, Result,
    api::test_plan::{effective_test_plan_pool, test_plan_details_from_github},
    config::Config,
    conn,
    db::KnownTestPlan,
};
use axum::{
    Json,
    extract::{Path, Query},
};
use jiff::Timestamp;
use rtf_config::context::ResolutionContext;
use rtf_orchestrator_shared::test_plan_details::{TestPlanDetails, TestPlanDetailsParams};
use sqlx::PgConnection;
use uuid::Uuid;

pub async fn handler(
    Path(uuid): Path<Uuid>,
    Query(params): Query<TestPlanDetailsParams>,
) -> Result<Json<TestPlanDetails>> {
    let conn = conn!();
    let known = KnownTestPlan::get_by_uuid(&uuid, conn)
        .await?
        .ok_or_else(|| Error::UnknownTestPlan {
            identifier: uuid.to_string(),
        })?;

    let details = build_details(&known, params, Config::get().server_context(), conn!()).await?;

    Ok(Json(details))
}

async fn build_details(
    known: &KnownTestPlan,
    params: TestPlanDetailsParams,
    ctx: impl ResolutionContext,
    conn: &mut PgConnection,
) -> Result<TestPlanDetails> {
    let mut details = test_plan_details_from_github(known, params.git_ref.clone(), ctx).await?;

    details.pool = effective_test_plan_pool(known).to_string();
    details.history = known
        .test_plan_history(params.history_window(Timestamp::now()), conn)
        .await?;
    details.registered_variables = known.all_variables(conn).await?;

    Ok(details)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::TestServerState;
    use reqwest::StatusCode;

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_returns_404_for_an_unknown_test_plan() -> anyhow::Result<()> {
        let tss = TestServerState::new();

        let resp = tss
            .test_server
            .get(&format!("/test-plan/{}/details", Uuid::new_v4()))
            .await;

        assert_eq!(resp.status_code(), StatusCode::NOT_FOUND);

        Ok(())
    }
}
