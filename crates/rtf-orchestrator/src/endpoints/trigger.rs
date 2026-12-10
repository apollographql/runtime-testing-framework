//! Trigger a new test run.
use crate::{
    api::trigger::trigger_test_run, api_version::ClientApiVersion, conn, error::Result,
    state::ServerState,
};
use axum::{Extension, Json, extract::State, http::HeaderMap};
use rtf_orchestrator_shared::{payload::TriggerPayload, summary::TestRunSummary};

pub async fn handler(
    State(state): State<ServerState>,
    Extension(client_api_version): Extension<ClientApiVersion>,
    headers: HeaderMap,
    Json(trigger_payload): Json<TriggerPayload>,
) -> Result<Json<TestRunSummary>> {
    let user = state.user_classifier.identify_user(&headers).await?;
    let test_run =
        trigger_test_run(user, trigger_payload, client_api_version, &state.eq_state).await?;

    Ok(Json(
        test_run.try_into_summary_with_executions(conn!()).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::{Config, DEFAULT_POOL},
        db::TestRun,
        test_helpers::TestServerState,
    };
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
