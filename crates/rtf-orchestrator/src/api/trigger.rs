//! Triggering new test runs: resolving the requested test plan, applying validation and rate
//! limits, then initialising the run and submitting it to the event queue.
use crate::{
    api::test_plan::effective_test_plan_pool,
    api_version::ClientApiVersion,
    config::{Config, DEFAULT_POOL, DEFAULT_POOL_NAME},
    conn,
    context::OrchestratorContext,
    db::{
        KnownTestPlan, KnownTestPlanRun, PoolId, Queryable, Status, TestRun, TriggerAcceptance,
        UpdateHandle,
    },
    error::{Error, Result},
    event_loop::{EventQueueState, SubmitError},
    rate_limit,
    state::{TestRunWithPayload, UserType},
};
use rtf_core::variables::{VariableOverride, try_merge_variable_maps};
use rtf_orchestrator_shared::{
    payload::{GitHubPayload, PreparedGitHubPayload, PreparedPayload, TriggerPayload},
    workload_config::{WorkloadConfig, WorkloadConfigPatch},
};
use serde_json::Value;
use sqlx::PgConnection;
use std::collections::HashMap;
use tracing::{debug, info};

/// Admins can trigger while new trigger requests are paused, so they can run smoke tests during
/// maintenance.
fn check_trigger_acceptance(user: &UserType, acceptance: TriggerAcceptance) -> Result<()> {
    if acceptance.accepting || matches!(user, UserType::Admin(_)) {
        Ok(())
    } else {
        Err(Error::TriggersPaused {
            reason: acceptance.reason,
        })
    }
}

/// Trigger a new [TestRun] on behalf of `user`, returning the run as it was when initialised.
pub async fn trigger_test_run(
    user: UserType,
    trigger_payload: TriggerPayload,
    client_api_version: ClientApiVersion,
    eq_state: &EventQueueState,
) -> Result<TestRun> {
    check_trigger_acceptance(&user, TriggerAcceptance::current(conn!()).await?)?;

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
        &eq_state.dedicated_pools(),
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

    let queued_executions =
        rate_limit::apply_rate_limits(eq_state, &per_user_cfg, &payload.pool, &user, conn!())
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
    let claim = eq_state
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
    let test_run = match init_run(
        &meta,
        client_api_version,
        variables,
        initiated_by,
        &workload_config,
        conn!(),
    )
    .await
    {
        Ok(tr) => tr,
        Err(e) => {
            eq_state.release_pending_execution_claim(claim).await;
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
            eq_state.release_pending_execution_claim(claim).await;
            return Err(e.into());
        }
    }

    debug!("submitting test plan");
    match eq_state
        .try_submit_test_plan(
            claim,
            TestRunWithPayload {
                test_run: test_run.clone(),
                payload: meta.payload,
                requires_dedicated: meta.requires_dedicated_cluster,
                workload_config,
                initiated_by_user: user,
            },
        )
        .await
    {
        Ok(()) => Ok(test_run),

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
    unknown_keys_warning: Option<String>,
    payload: T,
    link: Option<KnownTestPlanLink>,
}

impl PayloadWithMeta<PreparedOrGitHub> {
    async fn resolve(
        trigger_payload: TriggerPayload,
        user: &UserType,
        conn: &mut PgConnection,
    ) -> Result<Self> {
        match trigger_payload {
            TriggerPayload::Prepared(payload) => Ok(Self {
                pool: DEFAULT_POOL.clone(),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                payload: PreparedOrGitHub::Prepared(payload),
                unknown_keys_warning: None,
            }),

            TriggerPayload::GitHub(payload) => Ok(Self {
                pool: DEFAULT_POOL.clone(),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                payload: PreparedOrGitHub::GitHub(payload),
                unknown_keys_warning: None,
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
    ) -> Result<Self> {
        let pinned_pool = known.pinned_workload_pool();
        let pool = effective_test_plan_pool(&known);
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
            unknown_keys_warning: None,
            link: Some(known_link),
        })
    }

    async fn finish(self, cfg: &Config) -> Result<PayloadWithMeta<PreparedPayload>> {
        Ok(match self.payload {
            PreparedOrGitHub::Prepared(payload) => PayloadWithMeta {
                pool: self.pool,
                pinned_pool: self.pinned_pool,
                workload_config_patch: self.workload_config_patch,
                requires_dedicated_cluster: self.requires_dedicated_cluster,
                link: self.link,
                unknown_keys_warning: None,
                payload,
            },

            PreparedOrGitHub::GitHub(payload) => {
                info!("attempting to pull test plan details from GitHub");
                let location = format!("{}/{}/{}", payload.org, payload.repo, payload.path);
                let PreparedGitHubPayload {
                    payload,
                    unknown_keys,
                } = payload.into_prepared(cfg.server_context()).await?;

                PayloadWithMeta {
                    pool: self.pool,
                    pinned_pool: self.pinned_pool,
                    workload_config_patch: self.workload_config_patch,
                    requires_dedicated_cluster: self.requires_dedicated_cluster,
                    link: self.link,
                    payload,
                    unknown_keys_warning: unknown_keys_warning(&location, &unknown_keys),
                }
            }
        })
    }
}

async fn init_run(
    meta: &PayloadWithMeta<PreparedPayload>,
    client_api_version: ClientApiVersion,
    variables: Option<Value>,
    initiated_by: Option<String>,
    workload_config: &WorkloadConfig,
    conn: &mut PgConnection,
) -> Result<TestRun> {
    let test_run = TestRun::init(
        &meta.payload.test_plan.name,
        variables,
        initiated_by.as_deref(),
        &meta.pool,
        workload_config,
        conn,
    )
    .await?;

    if let Some(message) = &meta.unknown_keys_warning {
        conn.record_run_warning(&test_run, Status::Initialising, message.clone())
            .await;
    }

    if let Some(message) = deprecated_api_version_warning(client_api_version) {
        conn.record_run_warning(&test_run, Status::Initialising, message)
            .await;
    }

    Ok(test_run)
}

/// Recorded on the run as well as returned to the client, because the client's own warning is
/// easily missed, e.g. in CI logs.
fn deprecated_api_version_warning(version: ClientApiVersion) -> Option<String> {
    version.is_deprecated().then(|| {
        format!(
            "triggered by a version of RTF using deprecated API version {}: upgrade RTF",
            version.0
        )
    })
}

fn unknown_keys_warning(location: &str, unknown_keys: &[String]) -> Option<String> {
    if unknown_keys.is_empty() {
        return None;
    }

    Some(format!(
        "unknown or deprecated keys in test plan {location}: {}",
        unknown_keys.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::stub_payload;
    use rtf_orchestrator_shared::{http::API_VERSION, status::Status};
    use simple_test_case::test_case;

    fn admin() -> UserType {
        UserType::Admin("admin@test.com".into())
    }

    fn user() -> UserType {
        UserType::User("user@test.com".into())
    }

    fn automation() -> UserType {
        UserType::Automation {
            email: "bot@test.com".into(),
            org: "org".into(),
            repo: "repo".into(),
        }
    }

    fn paused(reason: Option<&str>) -> TriggerAcceptance {
        TriggerAcceptance {
            accepting: false,
            reason: reason.map(Into::into),
            ..Default::default()
        }
    }

    // Tested without the DB: a committed pause would fail every test running in parallel that
    // triggers a run.
    #[test_case(admin(); "as admin")]
    #[test_case(user(); "as user")]
    #[test_case(automation(); "as automation")]
    #[test_case(UserType::Unknown; "as unknown")]
    #[test]
    fn check_trigger_acceptance_allows_everyone_while_accepting(user: UserType) {
        let res = check_trigger_acceptance(&user, TriggerAcceptance::default());

        assert!(res.is_ok(), "expected Ok, got {res:?}");
    }

    #[test]
    fn check_trigger_acceptance_allows_admins_while_paused() {
        let res = check_trigger_acceptance(&admin(), paused(Some("maintenance")));

        assert!(res.is_ok(), "expected Ok, got {res:?}");
    }

    #[test_case(user(); "as user")]
    #[test_case(automation(); "as automation")]
    #[test_case(UserType::Unknown; "as unknown")]
    #[test]
    fn check_trigger_acceptance_rejects_non_admins_while_paused(user: UserType) {
        let err = check_trigger_acceptance(&user, paused(Some("maintenance"))).unwrap_err();

        assert_eq!(err.to_string(), "new test runs are paused: maintenance");
    }

    #[test]
    fn check_trigger_acceptance_omits_a_missing_reason() {
        let err = check_trigger_acceptance(&user(), paused(None)).unwrap_err();

        assert_eq!(err.to_string(), "new test runs are paused");
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_run_persists_the_resolved_workload_pool() -> Result<()> {
        let test_run = init_run(
            &PayloadWithMeta {
                pool: PoolId::new("router_perf"),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                unknown_keys_warning: None,
                payload: stub_payload(),
            },
            ClientApiVersion(API_VERSION),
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

    #[test_case(None, &[]; "no unknown keys")]
    #[test_case(Some("unknown keys found"), &["unknown keys found"]; "unknown keys")]
    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_run_records_unknown_keys_warning(
        unknown_keys_warning: Option<&str>,
        expected_warnings: &[&str],
    ) -> Result<()> {
        let test_run = init_run(
            &PayloadWithMeta {
                pool: DEFAULT_POOL.clone(),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                unknown_keys_warning: unknown_keys_warning.map(String::from),
                payload: stub_payload(),
            },
            ClientApiVersion(API_VERSION),
            None,
            None,
            &Default::default(),
            conn!(),
        )
        .await?;
        let summary = test_run.try_into_summary_with_executions(conn!()).await?;

        assert!(
            summary
                .status_history
                .iter()
                .all(|u| u.status == Status::Initialising),
            "expected only Initialising updates, got {:?}",
            summary.status_history
        );

        let warnings: Vec<&str> = summary
            .status_history
            .iter()
            .filter_map(|u| u.warning())
            .collect();

        assert_eq!(warnings, expected_warnings);
        assert_eq!(summary.current_status, Status::Initialising);

        Ok(())
    }

    #[test_case(API_VERSION, &[]; "current version")]
    #[test_case(
        0,
        &["triggered by a version of RTF using deprecated API version 0: upgrade RTF"];
        "deprecated version"
    )]
    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn init_run_records_deprecated_api_version_warning(
        version: u32,
        expected_warnings: &[&str],
    ) -> Result<()> {
        let test_run = init_run(
            &PayloadWithMeta {
                pool: DEFAULT_POOL.clone(),
                pinned_pool: None,
                workload_config_patch: Default::default(),
                requires_dedicated_cluster: false,
                link: None,
                unknown_keys_warning: None,
                payload: stub_payload(),
            },
            ClientApiVersion(version),
            None,
            None,
            &Default::default(),
            conn!(),
        )
        .await?;
        let summary = test_run.try_into_summary_with_executions(conn!()).await?;

        let warnings: Vec<&str> = summary
            .status_history
            .iter()
            .filter_map(|u| u.warning())
            .collect();

        assert_eq!(warnings, expected_warnings);

        Ok(())
    }

    #[test]
    fn unknown_keys_warning_is_none_without_unknown_keys() {
        assert_eq!(unknown_keys_warning("org/repo/path", &[]), None);
    }

    #[test]
    fn unknown_keys_warning_lists_location_and_keys() {
        let keys = ["key0".to_string(), "key1".to_string()];

        assert_eq!(
            unknown_keys_warning("org/repo/path", &keys).as_deref(),
            Some("unknown or deprecated keys in test plan org/repo/path: key0, key1")
        );
    }
}
