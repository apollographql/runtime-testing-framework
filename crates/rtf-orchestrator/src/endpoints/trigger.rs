use crate::{
    config::{Config, DEFAULT_POOL, DEFAULT_POOL_NAME},
    conn,
    context::OrchestratorContext,
    db::{KnownTestPlan, KnownTestPlanRun, PoolId, Queryable, TestRun},
    error::Error,
    event_loop::SubmitError,
    rate_limit,
    state::{ServerState, TestRunWithPayload, UserType},
};
use axum::{Json, extract::State, http::HeaderMap};
use rtf_core::variables::{VariableOverride, try_merge_variable_maps};
use rtf_orchestrator_shared::{
    payload::{GitHubPayload, PreparedPayload, TriggerPayload},
    summary::TestRunSummary,
    workload_config::{WorkloadConfig, WorkloadConfigPatch},
};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::HashMap;
use tracing::{debug, info};

pub async fn handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(trigger_payload): Json<TriggerPayload>,
) -> Result<Json<TestRunSummary>, Error> {
    let user = state.user_classifier.identify_user(&headers).await?;
    let cfg = Config::get();
    let payload = PayloadWithMeta::resolve(trigger_payload, &user, conn!()).await?;
    let per_user_cfg = cfg.per_user_execution_config(&payload.pool)?;

    payload.workload_config_patch.validate(
        payload
            .pinned_pool
            .as_ref()
            .map(|p| p.as_str())
            .unwrap_or_else(|| DEFAULT_POOL_NAME),
        payload.pinned_pool.is_some(),
        payload.requires_dedicated_cluster,
        &state.eq_state.dedicated_pools(),
    )?;

    let workload_config = cfg
        .workload_clusters
        .pool_workload_config(&payload.pool)
        .ok_or_else(|| Error::UnknownWorkloadPool {
            pool: payload.pool.to_string(),
        })?
        .clone()
        .patched(&payload.workload_config_patch);
    workload_config.validate()?;

    let queued_executions = rate_limit::apply_rate_limits(
        &state.eq_state,
        &per_user_cfg,
        &payload.pool,
        &user,
        conn!(),
    )
    .await?;

    let meta = payload.finish(cfg).await?;

    // The max queued executions limit can only be enforced once we have the actual test plan and
    // can check the number of executions it will result in.
    rate_limit::check_queued_executions(
        &per_user_cfg,
        &meta.pool,
        &user,
        queued_executions,
        meta.payload.test_plan.matrix.n_variants(),
    )?;

    let ctx = OrchestratorContext::new_from_inlined_files(
        cfg,
        meta.payload.relative_files.clone(),
        meta.payload.custom_providers.clone(),
        meta.payload.variable_sources.clone(),
    );

    debug!("validating test plan file provider usage");
    ctx.validate_environment_file_provider_usage(&meta.payload.test_plan)
        .await?;

    debug!("reserving pending executions");
    let claim = state
        .eq_state
        .try_reserve_pending_executions(&meta.payload.test_plan)
        .await
        .ok_or(Error::InsufficientCapacity)?;

    // Capture any runtime variable overrides before creating the run so the run is born with the
    // correct variables_id (NULL iff there were no overrides).
    let variables = meta
        .payload
        .variables
        .as_ref()
        .map(|v| serde_json::to_value(v).expect("variables to serialize"));

    let initiated_by = user.user_identity();

    debug!("initialising run");
    let (test_run, summary) =
        match init_run_and_build_summary(&meta, variables, initiated_by, &workload_config, conn!())
            .await
        {
            Ok((tr, s)) => (tr, s),
            Err(e) => {
                state.eq_state.release_pending_execution_claim(claim).await;
                return Err(e);
            }
        };

    if let Some(link) = meta.link {
        debug!("linking run to known test plan");
        let res = KnownTestPlanRun::link(
            link.known_test_plan_id,
            test_run.id(),
            link.git_sha.as_deref(),
            conn!(),
        )
        .await;

        if let Err(e) = res {
            state.eq_state.release_pending_execution_claim(claim).await;
            return Err(e.into());
        }
    }

    debug!("submitting test plan");
    match state
        .eq_state
        .try_submit_test_plan(
            claim,
            TestRunWithPayload {
                test_run,
                payload: meta.payload,
                requires_dedicated: meta.requires_dedicated_cluster,
                workload_config,
                initiated_by_user: user,
            },
        )
        .await
    {
        Ok(()) => Ok(Json(summary)),

        // Our claim gets released for us by try_submit_test_plan in this case so we are safe to
        // just return the error.
        Err(SubmitError::ResolveChannelClosed) => Err(Error::ResolverChannelClosed),

        Err(SubmitError::InvalidClaim) => {
            unreachable!("claim is made using the submitted test plan")
        }
    }
}

#[expect(clippy::large_enum_variant)]
enum PreparedOrGitHub {
    Prepared(PreparedPayload),
    GitHub(GitHubPayload),
}

struct KnownTestPlanLink {
    known_test_plan_id: i32,
    git_sha: Option<String>,
}

struct PayloadWithMeta<T> {
    pool: PoolId,
    pinned_pool: Option<PoolId>,
    workload_config_patch: WorkloadConfigPatch,
    requires_dedicated_cluster: bool,
    payload: T,
    link: Option<KnownTestPlanLink>,
}

impl PayloadWithMeta<PreparedOrGitHub> {
    async fn resolve(
        trigger_payload: TriggerPayload,
        user: &UserType,
        conn: &mut PgConnection,
    ) -> Result<Self, Error> {
        match trigger_payload {
            TriggerPayload::Prepared(payload) => Ok(Self {
                pool: DEFAULT_POOL.clone(),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                payload: PreparedOrGitHub::Prepared(payload),
            }),

            TriggerPayload::GitHub(payload) => Ok(Self {
                pool: DEFAULT_POOL.clone(),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                payload: PreparedOrGitHub::GitHub(payload),
            }),

            TriggerPayload::KnownTestPlanUuid(kp) => {
                info!("attempting to look up a known test plan by UUID");
                let known = KnownTestPlan::get_by_uuid(&kp.test_plan_uuid, conn)
                    .await?
                    .ok_or_else(|| Error::UnknownTestPlan {
                        identifier: kp.test_plan_uuid.to_string(),
                    })?;

                if !known.user_can_trigger(user, conn).await? {
                    return Err(Error::Unauthorized);
                }

                Self::from_known(
                    known,
                    kp.git_ref,
                    kp.variables,
                    kp.registered_variables,
                    conn,
                )
                .await
            }

            TriggerPayload::KnownTestPlanName(kp) => {
                info!("attempting to look up a known test plan by name");
                let known = KnownTestPlan::get_by_name(&kp.test_plan_name, conn)
                    .await?
                    .ok_or_else(|| Error::UnknownTestPlan {
                        identifier: kp.test_plan_name.clone(),
                    })?;

                if !known.user_can_trigger(user, conn).await? {
                    return Err(Error::Unauthorized);
                }

                Self::from_known(
                    known,
                    kp.git_ref,
                    kp.variables,
                    kp.registered_variables,
                    conn,
                )
                .await
            }
        }
    }

    async fn from_known(
        known: KnownTestPlan,
        git_ref: Option<String>,
        mut variables: Option<HashMap<String, VariableOverride>>,
        registered_variables: Option<String>,
        conn: &mut PgConnection,
    ) -> Result<Self, Error> {
        let pinned_pool = known.pinned_workload_pool();
        let pool = pinned_pool.clone().unwrap_or_else(|| DEFAULT_POOL.clone());
        let workload_config_patch = known.workload_config_patch()?;
        let requires_dedicated_cluster = known.requires_dedicated_cluster();
        let known_link = KnownTestPlanLink {
            known_test_plan_id: known.id(),
            git_sha: git_ref.clone(),
        };

        if let Some(name) = registered_variables {
            let base = known
                .variables_by_name(&name, conn)
                .await?
                .ok_or(Error::UnknownRegisteredVariables { name })?;

            variables = Some(try_merge_variable_maps(
                base,
                variables.unwrap_or_default(),
            )?);
        }

        let payload = GitHubPayload {
            org: known.org().to_owned(),
            repo: known.repo().to_owned(),
            path: known.path().to_owned(),
            git_ref,
            variables,
        };

        Ok(Self {
            pool,
            pinned_pool,
            workload_config_patch,
            requires_dedicated_cluster,
            payload: PreparedOrGitHub::GitHub(payload),
            link: Some(known_link),
        })
    }

    async fn finish(self, cfg: &Config) -> Result<PayloadWithMeta<PreparedPayload>, Error> {
        Ok(match self.payload {
            PreparedOrGitHub::Prepared(payload) => PayloadWithMeta {
                pool: self.pool,
                pinned_pool: self.pinned_pool,
                workload_config_patch: self.workload_config_patch,
                requires_dedicated_cluster: self.requires_dedicated_cluster,
                link: self.link,
                payload,
            },

            PreparedOrGitHub::GitHub(payload) => {
                info!("attempting to pull test plan details from GitHub");
                PayloadWithMeta {
                    pool: self.pool,
                    pinned_pool: self.pinned_pool,
                    workload_config_patch: self.workload_config_patch,
                    requires_dedicated_cluster: self.requires_dedicated_cluster,
                    link: self.link,
                    payload: payload.into_prepared(cfg.server_context()).await?,
                }
            }
        })
    }
}

async fn init_run_and_build_summary(
    meta: &PayloadWithMeta<PreparedPayload>,
    variables: Option<Value>,
    initiated_by: Option<String>,
    workload_config: &WorkloadConfig,
    conn: &mut PgConnection,
) -> Result<(TestRun, TestRunSummary), Error> {
    let test_run = TestRun::init(
        &meta.payload.test_plan.name,
        variables,
        initiated_by.as_deref(),
        &meta.pool,
        workload_config,
        conn,
    )
    .await?;
    let summary = test_run
        .clone()
        .try_into_summary_with_executions(conn)
        .await?;

    Ok((test_run, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::{TestServerState, stub_payload};
    use reqwest::StatusCode;
    use rtf_orchestrator_shared::status::Status;
    use uuid::Uuid;

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_rejects_invalid_compose_file_provider_usage() -> anyhow::Result<()> {
        let tss = TestServerState::new();
        let payload = tss.minimal_invalid_compose_trigger_payload();

        let resp = tss
            .test_server
            .post("/test-run/trigger")
            .json(&payload)
            .await;

        assert_eq!(resp.status_code(), StatusCode::BAD_REQUEST);
        assert!(
            tss.resolver_rx.is_empty(),
            "should not have submitted the test plan"
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_initialises_a_new_run_and_submits_to_resolver() -> anyhow::Result<()> {
        let mut tss = TestServerState::new();
        let payload = tss.minimal_trigger_payload();

        // The request itself should return 200
        let resp = tss
            .test_server
            .post("/test-run/trigger")
            .add_header(
                "x-goog-authenticated-user-email",
                "accounts.google.com:ci@my-project.iam.gserviceaccount.com",
            )
            .json(&payload)
            .await;
        assert_eq!(resp.status_code(), StatusCode::OK);

        // A test plan should have been submitted to the resolver
        let res = tss.resolver_rx.try_recv();
        assert!(res.is_ok(), "{res:?}");

        // The run should be initialising
        let summary: TestRunSummary = resp.json();
        assert_eq!(summary.current_status, Status::Initialising);
        assert_eq!(
            summary.initiated_by,
            "ci@my-project.iam.gserviceaccount.com"
        );

        // The run should be in the DB, with the initiator captured from the IAP header
        let maybe_run = TestRun::get_by_uuid(&summary.id, conn!()).await.unwrap();
        let run = maybe_run.expect("test run ID did not map to a known run in the DB");
        assert_eq!(
            run.initiated_by(),
            Some("ci@my-project.iam.gserviceaccount.com")
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_defaults_new_run_to_the_default_pool() -> anyhow::Result<()> {
        let tss = TestServerState::new();
        let payload = tss.minimal_trigger_payload();

        let resp = tss
            .test_server
            .post("/test-run/trigger")
            .json(&payload)
            .await;
        assert_eq!(resp.status_code(), StatusCode::OK);

        let summary: TestRunSummary = resp.json();
        let tr = TestRun::get_by_uuid(&summary.id, conn!())
            .await?
            .expect("test run should be in the DB");

        assert_eq!(tr.workload_pool(), DEFAULT_POOL);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_records_unknown_when_the_iap_header_is_absent() -> anyhow::Result<()> {
        let tss = TestServerState::new();
        let payload = tss.minimal_trigger_payload();

        let resp = tss
            .test_server
            .post("/test-run/trigger")
            .json(&payload)
            .await;
        assert_eq!(resp.status_code(), StatusCode::OK);

        let summary: TestRunSummary = resp.json();
        assert_eq!(summary.initiated_by, "unknown");

        let tr = TestRun::get_by_uuid(&summary.id, conn!())
            .await?
            .expect("test run should be in the DB");
        assert_eq!(tr.initiated_by(), None);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_returns_service_unavailable_when_queue_is_full() -> anyhow::Result<()> {
        let mut cfg = Config::get().clone();
        cfg.workload_clusters.max_queued_executions = 0;

        let tss = TestServerState::new_with_config(&cfg);
        let payload = tss.minimal_trigger_payload();

        let resp = tss
            .test_server
            .post("/test-run/trigger")
            .json(&payload)
            .await;

        assert_eq!(resp.status_code(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            tss.resolver_rx.is_empty(),
            "should not have submitted the test plan"
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_run_and_build_summary_persists_the_resolved_workload_pool() -> Result<(), Error> {
        let (test_run, _) = init_run_and_build_summary(
            &PayloadWithMeta {
                pool: PoolId::new("router_perf"),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                payload: stub_payload(),
            },
            None,
            None,
            &Default::default(),
            conn!(),
        )
        .await?;

        assert_eq!(test_run.workload_pool().as_str(), "router_perf");

        let fetched = TestRun::get_by_uuid(&test_run.uuid(), conn!())
            .await
            .unwrap()
            .expect("test run should be in the DB");
        assert_eq!(fetched.workload_pool().as_str(), "router_perf");

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_rejects_when_max_runs_per_hour_exceeded() -> anyhow::Result<()> {
        let tss = TestServerState::new();
        let payload = tss.minimal_trigger_payload();
        let bare_email = format!(
            "rate-limited-{}@my-project.iam.gserviceaccount.com",
            Uuid::new_v4()
        );
        let header_email = format!("accounts.google.com:{bare_email}");

        // The default per-user limit is 10 runs/hour, so this pushes the user right up to it.
        for _ in 0..10 {
            TestRun::init(
                "prior",
                None,
                Some(&bare_email),
                &DEFAULT_POOL,
                &Default::default(),
                conn!(),
            )
            .await?;
        }

        let resp = tss
            .test_server
            .post("/test-run/trigger")
            .add_header("x-goog-authenticated-user-email", header_email)
            .json(&payload)
            .await;

        assert_eq!(resp.status_code(), StatusCode::TOO_MANY_REQUESTS);
        assert!(
            tss.resolver_rx.is_empty(),
            "should not have submitted the test plan"
        );

        let body: serde_json::Value = resp.json();
        assert_eq!(body["reason"]["kind"], "runs_per_hour");
        assert_eq!(body["reason"]["current"], 10);
        assert_eq!(body["reason"]["max"], 10);
        assert_eq!(body["pool"], "default");

        Ok(())
    }
}
