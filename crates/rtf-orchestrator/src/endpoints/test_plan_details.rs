//! Summary details for a registered test plan: the variables a run can be triggered with, the
//! services each execution deploys, and how previous runs have gone.
//!
//! See the comment on `build_details_without_history` for more information around caching
//! behaviour.
use crate::{
    Error, Result,
    config::{Config, DEFAULT_POOL},
    conn,
    db::KnownTestPlan,
};
use axum::{
    Json,
    extract::{Path, Query},
};
use cached::cached;
use chrono::Utc;
use rtf_config::{context::ResolutionContext, formats::LoadedTestPlan};
use rtf_integrations::github::Client as _;
use rtf_orchestrator_shared::{
    test_plan::OrchestratorTestPlan,
    test_plan_details::{
        EnvironmentSummary, MatrixSummary, TestPlanDetails, TestPlanDetailsParams, TestPlanSource,
        TestPlanVariable,
    },
};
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
    // Resolving the ref up front pins every file we go on to read to a single commit, rather than
    // racing a branch that could move mid-request.
    let git_ref = params.git_ref.clone();
    let sha = ctx
        .github_client()
        .expect("to have a github client")
        .commit_sha(known.org(), known.repo(), git_ref.as_deref())
        .await?;

    let mut details = build_details_without_history(known, git_ref, sha, ctx).await?;

    details.pool = known
        .pinned_workload_pool()
        .unwrap_or_else(|| DEFAULT_POOL.clone())
        .to_string();
    details.history = known
        .test_plan_history(params.history_window(Utc::now()), conn)
        .await?;
    details.registered_variables = known.all_variables(conn).await?;

    Ok(details)
}

// We cache the details data pulled from GitHub based on the SHA the test plan was pulled from and
// the Test Plan UUID. DB data is pulled every time as it changes more frequently and the queries
// against our own DB are cheap. The max size here is effectively arbitrary but in place to avoid
// unbounded growth of the cache if we end up registering a large number of test plans.
#[cached(
    max_size = 50,
    key = "String",
    convert = r#"{ format!("{}-{sha}", known.uuid()) }"#
)]
async fn build_details_without_history(
    known: &KnownTestPlan,
    git_ref: Option<String>,
    sha: String,
    mut ctx: impl ResolutionContext,
) -> Result<TestPlanDetails> {
    let (org, repo, path) = (known.org(), known.repo(), known.path());
    let LoadedTestPlan {
        test_plan,
        sources,
        unknown_keys: _,
    } = OrchestratorTestPlan::try_load_and_resolve_from_github(
        org,
        repo,
        path,
        Some(sha.clone()),
        &ctx,
    )
    .await?;

    ctx.set_sources(sources);

    let config_file_url = format!(
        "https://github.com/{org}/{repo}/blob/{}/{path}",
        git_ref.as_deref().unwrap_or("HEAD")
    );

    Ok(TestPlanDetails {
        uuid: known.uuid(),
        name: known.name().to_string(),
        description: known.description(),
        source: TestPlanSource {
            org: org.to_string(),
            repo: repo.to_string(),
            path: path.to_string(),
            git_ref,
            sha,
        },
        variables: TestPlanVariable::from_test_plan(&test_plan),
        matrix: MatrixSummary::new(&test_plan.matrix),
        environment: EnvironmentSummary::try_from_test_plan(&test_plan, &config_file_url, &ctx)
            .await?,
        // set from DB state in build_details
        pool: Default::default(),
        history: Default::default(),
        registered_variables: Default::default(),
    })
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
