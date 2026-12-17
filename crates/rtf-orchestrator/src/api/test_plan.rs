//! Details and management of known test plans.
//!
//! - Admins may update any field of a known test plan, owners a subset of them (see
//!   [KnownTestPlan::validate_and_update])
//! - Only admins and owners may modify a known test plan's registered variables
use crate::{
    Error, Result,
    config::DEFAULT_POOL,
    db::{KnownTestPlan, PoolId},
    event_loop::EventQueueState,
    state::KnownUser,
};
use cached::proc_macro::cached;
use rtf_config::context::ResolutionContext;
use rtf_core::variables::{VariableOverride, validate_keys};
use rtf_integrations::github::Client as _;
use rtf_orchestrator_shared::{
    known_test_plan::UpdateKnownTestPlanRequest,
    test_plan::OrchestratorTestPlan,
    test_plan_details::{
        EnvironmentSummary, ExecutionsSummary, TestPlanDetails, TestPlanSource, TestPlanVariable,
    },
};
use sqlx::PgConnection;
use std::collections::HashMap;
use uuid::Uuid;

/// The pool runs of this test plan execute in: its pinned pool if it has one, otherwise the
/// default pool.
pub fn effective_test_plan_pool(known: &KnownTestPlan) -> PoolId {
    known
        .pinned_workload_pool()
        .unwrap_or_else(|| DEFAULT_POOL.clone())
}

/// The parts of [TestPlanDetails] that are sourced from the test plan file in GitHub at the given
/// git ref (or the default branch if not provided).
///
/// Fields sourced from our own DB state (`pool`, `history` and `registered_variables`) are left
/// as their default values.
pub async fn test_plan_details_from_github(
    known: &KnownTestPlan,
    git_ref: Option<String>,
    ctx: impl ResolutionContext,
) -> Result<TestPlanDetails> {
    // Resolving the ref up front pins every file we go on to read to a single commit, rather than
    // racing a branch that could move mid-request.
    let sha = ctx
        .github_client()
        .expect("to have a github client")
        .commit_sha(known.org(), known.repo(), git_ref.as_deref())
        .await?;

    test_plan_details_from_github_at_sha(known, git_ref, sha, ctx).await
}

// We cache the details data pulled from GitHub based on the SHA the test plan was pulled from and
// the Test Plan UUID. The max size here is effectively arbitrary but in place to avoid unbounded
// growth of the cache if we end up registering a large number of test plans.
#[cached(
    max_size = 50,
    key = "String",
    convert = r#"{ format!("{}-{sha}", known.uuid()) }"#
)]
async fn test_plan_details_from_github_at_sha(
    known: &KnownTestPlan,
    git_ref: Option<String>,
    sha: String,
    mut ctx: impl ResolutionContext,
) -> Result<TestPlanDetails> {
    let (org, repo, path) = (known.org(), known.repo(), known.path());
    let loaded = OrchestratorTestPlan::try_load_and_resolve_from_github(
        org,
        repo,
        path,
        Some(sha.clone()),
        &ctx,
    )
    .await?;
    let warnings = loaded.warnings();
    let unknown_keys = loaded.unknown_keys().to_vec();
    let (test_plan, sources) = loaded.into_parts();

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
        executions: ExecutionsSummary::new(&test_plan.executions),
        environment: EnvironmentSummary::try_from_test_plan(&test_plan, &config_file_url, &ctx)
            .await?,
        pool: Default::default(),
        history: Default::default(),
        registered_variables: Default::default(),
        warnings,
        unknown_keys,
    })
}

pub async fn update_test_plan(
    user: &KnownUser,
    uuid: Uuid,
    req: UpdateKnownTestPlanRequest,
    eq_state: &EventQueueState,
    conn: &mut PgConnection,
) -> Result<KnownTestPlan> {
    let known = get_test_plan(uuid, conn).await?;

    known
        .validate_and_update(
            user,
            req,
            &eq_state.available_pools(),
            &eq_state.dedicated_pools(),
            conn,
        )
        .await
}

pub async fn put_registered_variables(
    user: &KnownUser,
    uuid: Uuid,
    name: &str,
    variables: &HashMap<String, VariableOverride>,
    conn: &mut PgConnection,
) -> Result<()> {
    let known = get_test_plan_if_can_manage(user, uuid, conn).await?;
    validate_keys(variables)?;
    known.add_variables(name, variables, conn).await?;

    Ok(())
}

pub async fn delete_registered_variables(
    user: &KnownUser,
    uuid: Uuid,
    name: &str,
    conn: &mut PgConnection,
) -> Result<()> {
    let known = get_test_plan_if_can_manage(user, uuid, conn).await?;
    known.remove_variables(name, conn).await?;

    Ok(())
}

async fn get_test_plan(uuid: Uuid, conn: &mut PgConnection) -> Result<KnownTestPlan> {
    KnownTestPlan::get_by_uuid(&uuid, conn)
        .await?
        .ok_or_else(|| Error::UnknownTestPlan {
            identifier: uuid.to_string(),
        })
}

async fn get_test_plan_if_can_manage(
    user: &KnownUser,
    uuid: Uuid,
    conn: &mut PgConnection,
) -> Result<KnownTestPlan> {
    let known = get_test_plan(uuid, conn).await?;

    match user {
        KnownUser::Admin(_) => Ok(known),
        KnownUser::User(email) => {
            if known.is_owner(email, conn).await? {
                Ok(known)
            } else {
                Err(Error::Unauthorized)
            }
        }
    }
}
