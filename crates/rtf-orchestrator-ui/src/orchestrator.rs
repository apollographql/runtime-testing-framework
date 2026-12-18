use axum::{
    extract::FromRequestParts,
    http::{HeaderValue, request::Parts},
};
use cached::cached;
use jiff::Timestamp;
use reqwest::{Method, RequestBuilder, StatusCode, Url, header::LOCATION, redirect::Policy};
use rtf_core::variables::VariableOverride;
use rtf_orchestrator_shared::{
    PurgeRequest,
    cluster_summary::ClusterSummaryResponse,
    event_queue::EventQueueSnapshot,
    graphql::{
        CurrentTriggerAcceptance, GraphQlError, TriggerAcceptance, current_trigger_acceptance,
    },
    http::{Auth, OrchestratorHttp, OrchestratorRequest, SendError},
    known_test_plan::{
        KnownTestPlanListParams, KnownTestPlanListResponse, KnownTestPlanRunsParams,
        KnownTestPlanSummary, UpdateKnownTestPlanRequest,
    },
    payload::TriggerPayload,
    summary::{TestExecutionSummary, TestRunListResponse, TestRunSummary},
    test_plan_details::{TestPlanDetails, TestPlanDetailsParams},
    whoami::WhoAmIResponse,
};
use std::{collections::HashMap, convert::Infallible};
use thiserror::Error;
use uuid::Uuid;

/// Set by Google IAP on authenticated requests, with a value of the form `prefix:email`.
pub(crate) const IAP_USER_EMAIL_HEADER: &str = "x-goog-authenticated-user-email";

#[derive(Debug, Error)]
pub enum Error {
    #[error("orchestrator returned {status} fetching run id {id}: {message}")]
    TestRunStatus {
        status: StatusCode,
        id: Uuid,
        message: String,
    },

    #[error("orchestrator returned {status} fetching execution id {id}: {message}")]
    TestExecutionStatus {
        status: StatusCode,
        id: Uuid,
        message: String,
    },

    #[error("orchestrator returned {status} listing test runs: {message}")]
    ListRuns { status: StatusCode, message: String },

    #[error("orchestrator returned {status} listing known test plans: {message}")]
    ListKnownTestPlans { status: StatusCode, message: String },

    #[error("orchestrator returned {status} fetching known test plan id {uuid}: {message}")]
    KnownTestPlanStatus {
        status: StatusCode,
        uuid: Uuid,
        message: String,
    },

    #[error(
        "orchestrator returned {status} fetching details for known test plan id {uuid}: {message}"
    )]
    TestPlanDetailsStatus {
        status: StatusCode,
        uuid: Uuid,
        message: String,
    },

    #[error(
        "orchestrator returned {status} listing test runs for known test plan id {uuid}: {message}"
    )]
    ListKnownTestPlanRuns {
        status: StatusCode,
        uuid: Uuid,
        message: String,
    },

    #[error("orchestrator returned {status} fetching the event queue snapshot: {message}")]
    EventQueueSnapshot { status: StatusCode, message: String },

    #[error("orchestrator returned {status} fetching the cluster summary: {message}")]
    ClusterSummary { status: StatusCode, message: String },

    #[error("orchestrator returned unexpected status {status} fetching {path}: {message}")]
    Download {
        status: StatusCode,
        path: String,
        message: String,
    },

    #[error("orchestrator returned {status} triggering a run: {message}")]
    Trigger { status: StatusCode, message: String },

    #[error("orchestrator returned {status} identifying the current user: {message}")]
    WhoAmI { status: StatusCode, message: String },

    #[error("orchestrator returned {status} updating known test plan id {uuid}: {message}")]
    UpdateKnownTestPlan {
        status: StatusCode,
        uuid: Uuid,
        message: String,
    },

    #[error(
        "orchestrator returned {status} updating registered variables for known test plan id {uuid}: {message}"
    )]
    RegisteredVariables {
        status: StatusCode,
        uuid: Uuid,
        message: String,
    },

    #[error("orchestrator returned {status} cancelling run id {id}: {message}")]
    CancelRun {
        status: StatusCode,
        id: Uuid,
        message: String,
    },

    #[error("fetching whether new test runs are paused: {0}")]
    TriggerAcceptance(GraphQlError<Infallible>),

    #[error(transparent)]
    Reqwest(#[from] reqwest::Error),

    #[error("{0}")]
    UnsupportedApiVersion(String),
}

impl From<SendError> for Error {
    fn from(e: SendError) -> Self {
        match e {
            SendError::UnsupportedApiVersion(message) => Self::UnsupportedApiVersion(message),
            SendError::Http(e) => Self::Reqwest(e),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OrchestratorClient<C>(pub C);

impl<C: Client> FromRequestParts<C> for OrchestratorClient<C> {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, client: &C) -> Result<Self, Infallible> {
        let iap_user_email = parts.headers.get(IAP_USER_EMAIL_HEADER).cloned();

        Ok(Self(client.with_identity(iap_user_email)))
    }
}

pub trait Client: Send + Sync + Clone + 'static {
    fn with_identity(&self, iap_user_email: Option<HeaderValue>) -> Self;

    fn run_summary(
        &self,
        id: Uuid,
    ) -> impl Future<Output = Result<Option<TestRunSummary>, Error>> + Send;

    fn execution_summary(
        &self,
        id: Uuid,
    ) -> impl Future<Output = Result<Option<TestExecutionSummary>, Error>> + Send;

    fn execution_log(&self, id: Uuid) -> impl Future<Output = Result<Download, Error>> + Send;

    fn execution_output_zip(
        &self,
        id: Uuid,
    ) -> impl Future<Output = Result<Download, Error>> + Send;

    fn list_runs(
        &self,
        filter: &RunListFilter,
    ) -> impl Future<Output = Result<TestRunListResponse, Error>> + Send;

    fn list_known_test_plans(
        &self,
        filter: &KnownTestPlanListParams,
    ) -> impl Future<Output = Result<KnownTestPlanListResponse, Error>> + Send;

    fn known_test_plan_summary(
        &self,
        uuid: Uuid,
    ) -> impl Future<Output = Result<Option<KnownTestPlanSummary>, Error>> + Send;

    /// Cached for 5 minutes by [HttpClient].
    fn test_plan_details(
        &self,
        uuid: Uuid,
        params: &TestPlanDetailsParams,
    ) -> impl Future<Output = Result<Option<TestPlanDetails>, Error>> + Send;

    fn list_known_test_plan_runs(
        &self,
        uuid: Uuid,
        filter: &KnownTestPlanRunsParams,
    ) -> impl Future<Output = Result<TestRunListResponse, Error>> + Send;

    fn event_queue_snapshot(
        &self,
    ) -> impl Future<Output = Result<EventQueueSnapshot, Error>> + Send;

    fn cluster_summary(&self)
    -> impl Future<Output = Result<ClusterSummaryResponse, Error>> + Send;

    fn trigger(
        &self,
        payload: &TriggerPayload,
    ) -> impl Future<Output = Result<TestRunSummary, Error>> + Send;

    fn whoami(&self) -> impl Future<Output = Result<WhoAmIResponse, Error>> + Send;

    fn update_known_test_plan(
        &self,
        uuid: Uuid,
        req: &UpdateKnownTestPlanRequest,
    ) -> impl Future<Output = Result<KnownTestPlanSummary, Error>> + Send;

    fn put_registered_variables(
        &self,
        uuid: Uuid,
        name: &str,
        vars: &HashMap<String, VariableOverride>,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    fn delete_registered_variables(
        &self,
        uuid: Uuid,
        name: &str,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    fn cancel_run(&self, id: Uuid) -> impl Future<Output = Result<TestRunSummary, Error>> + Send;

    /// Not cached, so a pause or resume shows on the next page load.
    fn trigger_acceptance(&self) -> impl Future<Output = Result<TriggerAcceptance, Error>> + Send;
}

/// Forwards the IAP identity of the browser user the UI is acting for.
#[derive(Debug, Clone, Default)]
struct IapPassthrough(Option<HeaderValue>);

impl Auth for IapPassthrough {
    type Error = Infallible;

    async fn apply(&self, req: RequestBuilder) -> Result<RequestBuilder, Self::Error> {
        Ok(match &self.0 {
            Some(value) => req.header(IAP_USER_EMAIL_HEADER, value.clone()),
            None => req,
        })
    }
}

#[derive(Debug, Clone)]
pub struct HttpClient {
    http: OrchestratorHttp<IapPassthrough>,
}

impl HttpClient {
    pub fn try_new(orchestrator_url: String) -> anyhow::Result<Self> {
        // Redirects are relayed to the browser by `fetch_download`, not followed.
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .build()?;

        let http = OrchestratorHttp::new(
            client,
            Url::parse(&orchestrator_url)?,
            IapPassthrough::default(),
        )?;

        Ok(Self { http })
    }

    async fn request(&self, method: Method, segments: &[&str]) -> OrchestratorRequest {
        self.http
            .request(method, segments)
            .await
            .expect("segment paths are always valid and IapPassthrough cannot fail")
    }

    async fn fetch_download(&self, segments: &[&str]) -> Result<Download, Error> {
        let response = self.request(Method::GET, segments).await.send().await?;
        let status = response.status();
        let path = response.url().path().to_owned();

        if status.is_redirection() {
            let location = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
                .ok_or_else(|| Error::Download {
                    status,
                    path: path.clone(),
                    message: "redirect response had no usable Location header".to_owned(),
                })?;

            return Ok(Download::Redirect { status, location });
        }

        match status {
            StatusCode::OK => Ok(Download::Ready(response.bytes().await?.to_vec())),
            StatusCode::NOT_FOUND => Ok(Download::NotFound),
            StatusCode::CONFLICT => Ok(Download::NotReady),
            status => Err(Error::Download {
                status,
                path,
                message: error_message(response).await,
            }),
        }
    }
}

impl Client for HttpClient {
    fn with_identity(&self, iap_user_email: Option<HeaderValue>) -> Self {
        Self {
            http: self.http.with_auth(IapPassthrough(iap_user_email)),
        }
    }

    async fn run_summary(&self, id: Uuid) -> Result<Option<TestRunSummary>, Error> {
        let response = self
            .request(Method::GET, &["test-run", &id.to_string(), "status"])
            .await
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(Some(response.json().await?)),
            StatusCode::NOT_FOUND => Ok(None),
            status => Err(Error::TestRunStatus {
                status,
                id,
                message: error_message(response).await,
            }),
        }
    }

    async fn execution_summary(&self, id: Uuid) -> Result<Option<TestExecutionSummary>, Error> {
        let response = self
            .request(Method::GET, &["test-execution", &id.to_string(), "status"])
            .await
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(Some(response.json().await?)),
            StatusCode::NOT_FOUND => Ok(None),
            status => Err(Error::TestExecutionStatus {
                status,
                id,
                message: error_message(response).await,
            }),
        }
    }

    async fn execution_log(&self, id: Uuid) -> Result<Download, Error> {
        self.fetch_download(&["test-execution", &id.to_string(), "log.txt"])
            .await
    }

    async fn execution_output_zip(&self, id: Uuid) -> Result<Download, Error> {
        self.fetch_download(&["test-execution", &id.to_string(), "output.zip"])
            .await
    }

    async fn list_runs(&self, filter: &RunListFilter) -> Result<TestRunListResponse, Error> {
        let response = self
            .request(Method::GET, &["test-run"])
            .await
            .map(|b| b.query(filter))
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(response.json().await?),
            status => Err(Error::ListRuns {
                status,
                message: error_message(response).await,
            }),
        }
    }

    async fn list_known_test_plans(
        &self,
        filter: &KnownTestPlanListParams,
    ) -> Result<KnownTestPlanListResponse, Error> {
        let response = self
            .request(Method::GET, &["test-plan"])
            .await
            .map(|b| b.query(filter))
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(response.json().await?),
            status => Err(Error::ListKnownTestPlans {
                status,
                message: error_message(response).await,
            }),
        }
    }

    async fn known_test_plan_summary(
        &self,
        uuid: Uuid,
    ) -> Result<Option<KnownTestPlanSummary>, Error> {
        let response = self
            .request(Method::GET, &["test-plan", &uuid.to_string()])
            .await
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(Some(response.json().await?)),
            StatusCode::NOT_FOUND => Ok(None),
            status => Err(Error::KnownTestPlanStatus {
                status,
                uuid,
                message: error_message(response).await,
            }),
        }
    }

    async fn test_plan_details(
        &self,
        uuid: Uuid,
        params: &TestPlanDetailsParams,
    ) -> Result<Option<TestPlanDetails>, Error> {
        let request = self
            .request(Method::GET, &["test-plan", &uuid.to_string(), "details"])
            .await;

        fetch_test_plan_details(request, uuid, params.clone()).await
    }

    async fn list_known_test_plan_runs(
        &self,
        uuid: Uuid,
        filter: &KnownTestPlanRunsParams,
    ) -> Result<TestRunListResponse, Error> {
        let response = self
            .request(Method::GET, &["test-plan", &uuid.to_string(), "runs"])
            .await
            .map(|b| b.query(filter))
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(response.json().await?),
            status => Err(Error::ListKnownTestPlanRuns {
                status,
                uuid,
                message: error_message(response).await,
            }),
        }
    }

    async fn event_queue_snapshot(&self) -> Result<EventQueueSnapshot, Error> {
        let response = self
            .request(Method::GET, &["event-queue-snapshot"])
            .await
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(response.json().await?),
            status => Err(Error::EventQueueSnapshot {
                status,
                message: error_message(response).await,
            }),
        }
    }

    async fn cluster_summary(&self) -> Result<ClusterSummaryResponse, Error> {
        let response = self
            .request(Method::GET, &["cluster-summary"])
            .await
            .send()
            .await?;

        match response.status() {
            StatusCode::OK => Ok(response.json().await?),
            status => Err(Error::ClusterSummary {
                status,
                message: error_message(response).await,
            }),
        }
    }

    async fn trigger(&self, payload: &TriggerPayload) -> Result<TestRunSummary, Error> {
        let response = self
            .request(Method::POST, &["test-run", "trigger"])
            .await
            .map(|b| b.json(payload))
            .send()
            .await?;
        let status = response.status();

        if status.is_success() {
            return Ok(response.json().await?);
        }

        Err(Error::Trigger {
            status,
            message: error_message(response).await,
        })
    }

    async fn whoami(&self) -> Result<WhoAmIResponse, Error> {
        let response = self.request(Method::GET, &["whoami"]).await.send().await?;

        match response.status() {
            StatusCode::OK => Ok(response.json().await?),
            status => Err(Error::WhoAmI {
                status,
                message: error_message(response).await,
            }),
        }
    }

    async fn update_known_test_plan(
        &self,
        uuid: Uuid,
        req: &UpdateKnownTestPlanRequest,
    ) -> Result<KnownTestPlanSummary, Error> {
        let response = self
            .request(Method::PUT, &["admin", "test-plan", &uuid.to_string()])
            .await
            .map(|b| b.json(req))
            .send()
            .await?;
        let status = response.status();

        if status.is_success() {
            let summary = response.json().await?;
            evict_test_plan_details(uuid).await;

            return Ok(summary);
        }

        Err(Error::UpdateKnownTestPlan {
            status,
            uuid,
            message: error_message(response).await,
        })
    }

    async fn put_registered_variables(
        &self,
        uuid: Uuid,
        name: &str,
        vars: &HashMap<String, VariableOverride>,
    ) -> Result<(), Error> {
        let resp = self
            .request(
                Method::PUT,
                &registered_variables_path(&uuid.to_string(), name),
            )
            .await
            .map(|b| b.json(vars))
            .send()
            .await?;

        handle_registered_variables_change(uuid, resp).await
    }

    async fn delete_registered_variables(&self, uuid: Uuid, name: &str) -> Result<(), Error> {
        let response = self
            .request(
                Method::DELETE,
                &registered_variables_path(&uuid.to_string(), name),
            )
            .await
            .send()
            .await?;

        handle_registered_variables_change(uuid, response).await
    }

    async fn cancel_run(&self, id: Uuid) -> Result<TestRunSummary, Error> {
        let response = self
            .request(Method::POST, &["admin", "purge-run"])
            .await
            .map(|b| b.json(&PurgeRequest { id }))
            .send()
            .await?;
        let status = response.status();

        if status.is_success() {
            return Ok(response.json().await?);
        }

        Err(Error::CancelRun {
            status,
            id,
            message: error_message(response).await,
        })
    }

    async fn trigger_acceptance(&self) -> Result<TriggerAcceptance, Error> {
        self.http
            .graphql::<CurrentTriggerAcceptance>(current_trigger_acceptance::Variables)
            .await
            .map(|data| data.trigger_acceptance)
            .map_err(Error::TriggerAcceptance)
    }
}

/// Serialized directly as the `GET /test-run` query string, so field names must match its params.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RunListFilter {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub initiated_by: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_after: Option<Timestamp>,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Clone)]
pub enum Download {
    Ready(Vec<u8>),
    /// The parent run/execution doesn't exist, or the artifact was never produced.
    NotFound,
    /// The parent run/execution exists, but the artifact isn't ready yet.
    NotReady,
    /// To be relayed to the browser verbatim rather than followed (e.g. a 307 to a signed GCS URL).
    Redirect {
        status: StatusCode,
        location: String,
    },
}

// The key must include every param that changes the response.
#[cached(
    ttl_secs = 300,
    key = "(Uuid, Option<String>, u32, u32)",
    convert = r#"{ (uuid, params.git_ref.clone(), params.days_back, params.days) }"#
)]
async fn fetch_test_plan_details(
    request: OrchestratorRequest,
    uuid: Uuid,
    params: TestPlanDetailsParams,
) -> Result<Option<TestPlanDetails>, Error> {
    let response = request.map(|b| b.query(&params)).send().await?;

    match response.status() {
        StatusCode::OK => Ok(Some(response.json().await?)),
        StatusCode::NOT_FOUND => Ok(None),
        status => Err(Error::TestPlanDetailsStatus {
            status,
            uuid,
            message: error_message(response).await,
        }),
    }
}

async fn evict_test_plan_details(uuid: Uuid) {
    FETCH_TEST_PLAN_DETAILS
        .write()
        .await
        .retain(|(id, ..), _| *id != uuid);
}

async fn handle_registered_variables_change(
    uuid: Uuid,
    resp: reqwest::Response,
) -> Result<(), Error> {
    let status = resp.status();
    if !status.is_success() {
        return Err(Error::RegisteredVariables {
            status,
            uuid,
            message: error_message(resp).await,
        });
    }

    evict_test_plan_details(uuid).await;

    Ok(())
}

async fn error_message(resp: reqwest::Response) -> String {
    let status = resp.status();

    return resp
        .json::<ErrorBody>()
        .await
        .map(|body| body.message)
        .unwrap_or_else(|_| status.to_string());

    // serde structs

    #[derive(Debug, serde::Deserialize)]
    struct ErrorBody {
        message: String,
    }
}

fn registered_variables_path<'a>(uuid: &'a str, name: &'a str) -> [&'a str; 5] {
    ["admin", "test-plan", uuid, "variables", name]
}

pub(crate) mod mocks {
    use super::*;
    use crate::preview::{OWNER_EMAIL, TRIGGER_USER_EMAIL};
    use jiff::{SignedDuration, Timestamp};
    use rtf_config::templating::Scalar;
    use rtf_orchestrator_shared::{
        cluster_summary::{
            ClusterExecutionSummary, HourlyCount, NodeMeta, NodesSummary, PerUserExecutionSummary,
            WorkloadClusterSummary, WorkloadPoolSummary,
        },
        event_queue::{
            ClusterClaimSummary, ClusterQueueState, EventSummary, PendingProvisionSummary,
            PoolQueueState, SnapshotSummary,
        },
        known_test_plan::Role,
        status::{Status, StatusUpdate},
        summary::TestExecutionSummary,
        test_plan_details::{
            ConfigSection, EnvironmentSummary, ManifestEntry, ManifestEnvironmentSummary,
            ManifestLocation, MatrixSummary, TestPlanHistory, TestPlanSource, TestPlanVariable,
            UnresolvedManifest, VariableDeclaration, VariableValue,
        },
        workload_config::WorkloadConfigPatch,
    };
    use std::collections::BTreeMap;

    pub(crate) fn sample_execution(run_id: Uuid, ex_id: Uuid) -> TestExecutionSummary {
        TestExecutionSummary {
            id: ex_id,
            test_run_id: Some(run_id),
            cluster: Some("alpha".to_owned()),
            name: "exec-alpha".to_owned(),
            current_status: Status::Successful,
            exit_code: Some(0),
            status_history: vec![
                StatusUpdate {
                    status: Status::Successful,
                    message: Some("execution finished".to_owned()),
                    updated_at: Timestamp::now(),
                },
                StatusUpdate {
                    status: Status::Running,
                    message: None,
                    updated_at: Timestamp::now(),
                },
            ],
            ..Default::default()
        }
    }

    pub(crate) fn sample_summary_with_initiator(
        run_id: Uuid,
        ex_id: Uuid,
        status: Status,
        initiator: &str,
    ) -> TestRunSummary {
        TestRunSummary {
            id: run_id,
            name: "my-test-run".to_owned(),
            pool: "default".to_owned(),
            current_status: status,
            initiated_by: initiator.to_owned(),
            started_at: Timestamp::now(),
            executions: vec![TestExecutionSummary {
                test_run_id: None,
                cluster: Some("alpha".into()),
                ..sample_execution(run_id, ex_id)
            }],
            ..Default::default()
        }
    }

    /// Starts at `Timestamp::now()`, so whether it polls depends only on `status`.
    pub(crate) fn sample_summary(run_id: Uuid, ex_id: Uuid, status: Status) -> TestRunSummary {
        sample_summary_with_initiator(run_id, ex_id, status, "someone@apollographql.com")
    }

    pub(crate) fn sample_known_test_plan(uuid: Uuid) -> KnownTestPlanSummary {
        KnownTestPlanSummary {
            uuid,
            name: "my-known-test-plan".to_owned(),
            description: Some("a sample known test plan".to_owned()),
            org: "apollographql".to_owned(),
            repo: "runtime-testing-framework".to_owned(),
            path: "test-plans/example.yaml".to_owned(),
            pinned_workload_pool: Some("dedicated".to_owned()),
            associated_users: BTreeMap::from([
                (OWNER_EMAIL.to_owned(), Role::Owner),
                (TRIGGER_USER_EMAIL.to_owned(), Role::CanTrigger),
            ]),
            workload_config_patch: WorkloadConfigPatch {
                allow_k8s_write: Some(true),
                node_label_weights: Some(vec![
                    ("rtf.io/node-pool-a".to_owned(), 3),
                    ("rtf.io/node-pool-b".to_owned(), 1),
                ]),
            },
            requires_dedicated_cluster: true,
            restrict_triggers: true,
            restrict_automated_triggers: true,
        }
    }

    pub(crate) fn sample_test_plan_details(uuid: Uuid) -> TestPlanDetails {
        TestPlanDetails {
            uuid,
            name: "my-known-test-plan".to_owned(),
            description: Some("a sample known test plan".to_owned()),
            pool: "default".to_owned(),
            source: TestPlanSource {
                org: "apollographql".to_owned(),
                repo: "runtime-testing-framework".to_owned(),
                path: "test-plans/example.yaml".to_owned(),
                git_ref: None,
                sha: "abc1234def5678".to_owned(),
            },
            variables: vec![
                TestPlanVariable {
                    name: "duration".to_owned(),
                    declarations: vec![VariableDeclaration {
                        section: ConfigSection::Scenario,
                        description: "Main test duration".to_owned(),
                        default: Some(Scalar::from("5m")),
                        allowed_values: None,
                    }],
                    current_value: Some(VariableValue::Scalar(Scalar::from("60s"))),
                    required: false,
                },
                TestPlanVariable {
                    name: "region".to_owned(),
                    declarations: vec![VariableDeclaration {
                        section: ConfigSection::Environment,
                        description: "Where to run".to_owned(),
                        default: None,
                        allowed_values: None,
                    }],
                    current_value: Some(VariableValue::Dimension(vec![
                        Scalar::from("us-east-1"),
                        Scalar::from("eu-west-1"),
                    ])),
                    required: false,
                },
                TestPlanVariable {
                    name: "tier".to_owned(),
                    declarations: vec![VariableDeclaration {
                        section: ConfigSection::Environment,
                        description: "Service tier".to_owned(),
                        default: Some(Scalar::from("free")),
                        allowed_values: Some(vec![
                            Scalar::from("free"),
                            Scalar::from("paid"),
                            Scalar::from("enterprise"),
                        ]),
                    }],
                    current_value: None,
                    required: false,
                },
                TestPlanVariable {
                    name: "worker_overlay".to_owned(),
                    declarations: vec![VariableDeclaration {
                        section: ConfigSection::Environment,
                        description: "Compose file layering the worker on top".to_owned(),
                        default: None,
                        allowed_values: None,
                    }],
                    current_value: None,
                    required: true,
                },
            ],
            matrix: MatrixSummary {
                n_executions: 8,
                dimensions: BTreeMap::from([(
                    "region".to_owned(),
                    vec![Scalar::from("us-east-1"), Scalar::from("eu-west-1")],
                )]),
                compound_groups: BTreeMap::from([
                    (
                        "subjects".to_owned(),
                        vec![
                            BTreeMap::from([
                                ("setup_subject".to_owned(), Scalar::from("world!")),
                                ("scenario_subject".to_owned(), Scalar::from("sailor")),
                            ]),
                            BTreeMap::from([
                                ("setup_subject".to_owned(), Scalar::from("mother")),
                                ("scenario_subject".to_owned(), Scalar::from("father")),
                            ]),
                        ],
                    ),
                    (
                        "colours".to_owned(),
                        vec![
                            BTreeMap::from([
                                ("foreground".to_owned(), Scalar::from("red")),
                                ("background".to_owned(), Scalar::from("blue")),
                            ]),
                            BTreeMap::from([
                                ("foreground".to_owned(), Scalar::from("black")),
                                ("background".to_owned(), Scalar::from("white")),
                            ]),
                        ],
                    ),
                ]),
            },
            environment: Some(EnvironmentSummary::DockerCompose(
                ManifestEnvironmentSummary {
                    manifests: vec![
                        ManifestEntry::Resolved(ManifestLocation::gh(
                            "docker-compose.yaml",
                            "https://github.com/apollographql/runtime-testing-framework/blob/main/compose/docker-compose.yaml",
                        )),
                        ManifestEntry::Unresolved(UnresolvedManifest {
                            name: "worker.yaml".to_owned(),
                            required_variables: vec!["worker_overlay".to_owned()],
                        }),
                        ManifestEntry::Resolved(ManifestLocation::inline(
                            "overrides.yaml",
                            "https://github.com/apollographql/runtime-testing-framework/blob/main/test-plans/example.yaml",
                        )),
                    ],
                    manifests_vary_by_matrix: false,
                    resolved_for_variant: Some("region_us-east-1".to_owned()),
                },
            )),
            history: TestPlanHistory::default(),
            registered_variables: BTreeMap::from([(
                "perf-graph".to_owned(),
                HashMap::from([(
                    "graph_ref".to_owned(),
                    VariableOverride::Scalar(Scalar::from("my-graph@current")),
                )]),
            )]),
            unknown_keys: Vec::new(),
        }
    }

    pub(crate) fn sample_k8s_test_plan_details(uuid: Uuid) -> TestPlanDetails {
        TestPlanDetails {
            environment: Some(EnvironmentSummary::K8s(ManifestEnvironmentSummary {
                manifests: vec![
                    ManifestEntry::Resolved(ManifestLocation::gh(
                        "deployment.yaml",
                        "https://github.com/apollographql/runtime-testing-framework/blob/main/k8s/deployment.yaml",
                    )),
                    ManifestEntry::Unresolved(UnresolvedManifest {
                        name: "worker.yaml".to_owned(),
                        required_variables: vec!["worker_overlay".to_owned()],
                    }),
                    ManifestEntry::Resolved(ManifestLocation::gh(
                        "service.yaml",
                        "https://github.com/apollographql/runtime-testing-framework/blob/main/k8s/service.yaml",
                    )),
                    ManifestEntry::Resolved(ManifestLocation::inline(
                        "kustomization.yaml",
                        "https://github.com/apollographql/runtime-testing-framework/blob/main/test-plans/example.yaml",
                    )),
                ],
                manifests_vary_by_matrix: true,
                resolved_for_variant: Some("region_us-east-1".to_owned()),
            })),
            ..sample_test_plan_details(uuid)
        }
    }

    pub(crate) fn sample_event_queue_snapshot() -> EventQueueSnapshot {
        let event = |n: u128, event: &str| EventSummary {
            execution_id: Uuid::from_u128(n),
            event: event.to_owned(),
        };

        let pending = |ex: u128, run: u128, requires_dedicated| PendingProvisionSummary {
            execution_id: Uuid::from_u128(ex),
            run_id: Uuid::from_u128(run),
            requires_dedicated,
        };

        EventQueueSnapshot {
            summary: SnapshotSummary {
                running: 3,
                queued: 4,
                pending_non_provisions: 1,
            },
            pools: BTreeMap::from([
                (
                    "default".to_owned(),
                    PoolQueueState {
                        pending_provisions: vec![pending(3, 100, false), pending(4, 100, false)],
                    },
                ),
                (
                    "dedicated".to_owned(),
                    PoolQueueState {
                        pending_provisions: vec![pending(6, 200, true)],
                    },
                ),
            ]),
            clusters: BTreeMap::from([
                (
                    "alpha".to_owned(),
                    ClusterQueueState {
                        running_executions: vec![Uuid::from_u128(1), Uuid::from_u128(2)],
                        pending_non_provisions: vec![event(1, "WaitForScenarioJob")],
                        claim: None,
                    },
                ),
                (
                    "beta".to_owned(),
                    ClusterQueueState {
                        running_executions: vec![Uuid::from_u128(5)],
                        claim: Some(ClusterClaimSummary::Reserved {
                            run_id: Uuid::from_u128(200),
                            initiated_by: Some("alice".to_owned()),
                            executions_to_wait_for: 1,
                        }),
                        ..Default::default()
                    },
                ),
            ]),
            ..Default::default()
        }
    }

    /// Nodes given as `(name, instance type, zone)` all in the region `us-east-1`.
    pub(crate) fn sample_nodes(nodes: &[(&str, &str, &str)]) -> NodesSummary {
        let mut by_instance_type = BTreeMap::new();
        for (_, instance_type, _) in nodes {
            *by_instance_type
                .entry(instance_type.to_string())
                .or_insert(0) += 1;
        }

        NodesSummary {
            by_instance_type,
            nodes: nodes
                .iter()
                .map(|(name, instance_type, zone)| NodeMeta {
                    name: name.to_string(),
                    instance_type: instance_type.to_string(),
                    region: "us-east-1".to_owned(),
                    zone: zone.to_string(),
                })
                .collect(),
        }
    }

    /// Hourly counts are for the 24 hours up to a fixed time so rendered output is stable.
    pub(crate) fn sample_cluster_summary() -> ClusterSummaryResponse {
        let last_hour: Timestamp = "2026-01-01T12:00:00Z".parse().unwrap();
        let hourly = |counts: [u64; 24]| {
            counts
                .into_iter()
                .enumerate()
                .map(|(i, count)| HourlyCount {
                    hour: last_hour - SignedDuration::from_hours(23 - i as i64),
                    count,
                })
                .collect()
        };
        let cluster = |name: &str, max_concurrent, counts| WorkloadClusterSummary {
            name: name.to_owned(),
            execution: ClusterExecutionSummary {
                max_concurrent,
                failed_execution_ttl_secs: 3600,
                retry_window_secs: 300,
                poll_interval_secs: 5,
                exclusive_nodes: false,
                scenario_node_selector: BTreeMap::new(),
                namespace_cleanup_timeout_secs: 90,
            },
            hourly_executions: hourly(counts),
            nodes: None,
        };
        let per_user = PerUserExecutionSummary {
            max_concurrent_runs: 1,
            max_queued_runs: 5,
            max_queued_executions: 100,
            max_runs_per_hour: 10,
        };

        ClusterSummaryResponse {
            max_queued_executions: 20,
            pools: vec![
                WorkloadPoolSummary {
                    name: "default".to_owned(),
                    supports_dedicated: false,
                    per_user: per_user.clone(),
                    clusters: vec![WorkloadClusterSummary {
                        nodes: Some(sample_nodes(&[
                            ("node-a1", "m5.large", "us-east-1a"),
                            ("node-a2", "m5.large", "us-east-1b"),
                            ("node-a3", "c5.xlarge", "us-east-1a"),
                        ])),
                        ..cluster(
                            "alpha",
                            10,
                            [
                                0, 0, 1, 2, 4, 3, 5, 8, 6, 7, 9, 10, 8, 6, 5, 4, 6, 7, 5, 3, 2, 1,
                                0, 2,
                            ],
                        )
                    }],
                },
                WorkloadPoolSummary {
                    name: "dedicated".to_owned(),
                    supports_dedicated: true,
                    per_user,
                    clusters: vec![WorkloadClusterSummary {
                        execution: ClusterExecutionSummary {
                            exclusive_nodes: true,
                            scenario_node_selector: BTreeMap::from([(
                                "rtf.io/node-pool".to_owned(),
                                "beta".to_owned(),
                            )]),
                            ..cluster("beta", 2, [0; 24]).execution
                        },
                        ..cluster(
                            "beta",
                            2,
                            [
                                0, 0, 0, 1, 1, 0, 0, 2, 1, 0, 0, 0, 1, 2, 2, 1, 0, 0, 0, 0, 1, 1,
                                0, 0,
                            ],
                        )
                    }],
                },
            ],
        }
    }

    /// Always succeeds with canned data.
    #[cfg(test)]
    #[derive(Debug, Clone)]
    pub struct MockClient {
        test_run_summary: TestRunSummary,
        test_execution_summary: TestExecutionSummary,
        service_status_fails: bool,
        cancel_fails: bool,
        whoami: WhoAmIResponse,
        trigger_acceptance: TriggerAcceptance,
        trigger_acceptance_fails: bool,
    }

    #[cfg(test)]
    impl MockClient {
        pub fn with_test_run(run_id: Uuid, ex_id: Uuid, status: Status) -> Self {
            Self {
                test_run_summary: sample_summary(run_id, ex_id, status),
                test_execution_summary: sample_execution(run_id, ex_id),
                service_status_fails: false,
                cancel_fails: false,
                whoami: WhoAmIResponse::Unknown,
                trigger_acceptance: TriggerAcceptance {
                    accepting: true,
                    reason: None,
                    changed_by: None,
                    changed_at: None,
                },
                trigger_acceptance_fails: false,
            }
        }

        pub fn with_whoami(self, whoami: WhoAmIResponse) -> Self {
            Self { whoami, ..self }
        }

        /// Fails the event queue snapshot and cluster summary requests.
        pub fn with_failing_service_status(self) -> Self {
            Self {
                service_status_fails: true,
                ..self
            }
        }

        pub fn with_trigger_acceptance(self, trigger_acceptance: TriggerAcceptance) -> Self {
            Self {
                trigger_acceptance,
                ..self
            }
        }

        /// Fails requests for whether new test runs are paused.
        pub fn with_failing_trigger_acceptance(self) -> Self {
            Self {
                trigger_acceptance_fails: true,
                ..self
            }
        }

        /// Fails requests to cancel a run.
        pub fn with_failing_cancel(self) -> Self {
            Self {
                cancel_fails: true,
                ..self
            }
        }
    }

    #[cfg(test)]
    impl Client for MockClient {
        fn with_identity(&self, _iap_user_email: Option<HeaderValue>) -> Self {
            self.clone()
        }

        async fn run_summary(&self, _id: Uuid) -> Result<Option<TestRunSummary>, Error> {
            Ok(Some(self.test_run_summary.clone()))
        }

        async fn execution_summary(
            &self,
            _id: Uuid,
        ) -> Result<Option<TestExecutionSummary>, Error> {
            Ok(Some(self.test_execution_summary.clone()))
        }

        async fn execution_log(&self, _id: Uuid) -> Result<Download, Error> {
            Ok(Download::Ready(b"log contents".to_vec()))
        }

        async fn execution_output_zip(&self, _id: Uuid) -> Result<Download, Error> {
            Ok(Download::Ready(b"output zip contents".to_vec()))
        }

        async fn list_runs(&self, _filter: &RunListFilter) -> Result<TestRunListResponse, Error> {
            Ok(TestRunListResponse {
                runs: vec![self.test_run_summary.clone()],
                total: 1,
            })
        }

        async fn list_known_test_plans(
            &self,
            _filter: &KnownTestPlanListParams,
        ) -> Result<KnownTestPlanListResponse, Error> {
            Ok(KnownTestPlanListResponse {
                test_plans: vec![sample_known_test_plan(Uuid::new_v4())],
                total: 1,
            })
        }

        async fn known_test_plan_summary(
            &self,
            uuid: Uuid,
        ) -> Result<Option<KnownTestPlanSummary>, Error> {
            Ok(Some(sample_known_test_plan(uuid)))
        }

        async fn test_plan_details(
            &self,
            uuid: Uuid,
            _params: &TestPlanDetailsParams,
        ) -> Result<Option<TestPlanDetails>, Error> {
            Ok(Some(sample_test_plan_details(uuid)))
        }

        async fn list_known_test_plan_runs(
            &self,
            _uuid: Uuid,
            _filter: &KnownTestPlanRunsParams,
        ) -> Result<TestRunListResponse, Error> {
            Ok(TestRunListResponse {
                runs: vec![self.test_run_summary.clone()],
                total: 1,
            })
        }

        async fn event_queue_snapshot(&self) -> Result<EventQueueSnapshot, Error> {
            if self.service_status_fails {
                return Err(Error::EventQueueSnapshot {
                    status: StatusCode::BAD_GATEWAY,
                    message: "bad gateway".to_owned(),
                });
            }

            Ok(sample_event_queue_snapshot())
        }

        async fn cluster_summary(&self) -> Result<ClusterSummaryResponse, Error> {
            if self.service_status_fails {
                return Err(Error::ClusterSummary {
                    status: StatusCode::BAD_GATEWAY,
                    message: "bad gateway".to_owned(),
                });
            }

            Ok(sample_cluster_summary())
        }

        async fn trigger(&self, _payload: &TriggerPayload) -> Result<TestRunSummary, Error> {
            Ok(self.test_run_summary.clone())
        }

        async fn whoami(&self) -> Result<WhoAmIResponse, Error> {
            Ok(self.whoami.clone())
        }

        async fn update_known_test_plan(
            &self,
            uuid: Uuid,
            _req: &UpdateKnownTestPlanRequest,
        ) -> Result<KnownTestPlanSummary, Error> {
            Ok(sample_known_test_plan(uuid))
        }

        async fn put_registered_variables(
            &self,
            _uuid: Uuid,
            _name: &str,
            _vars: &HashMap<String, VariableOverride>,
        ) -> Result<(), Error> {
            Ok(())
        }

        async fn delete_registered_variables(&self, _uuid: Uuid, _name: &str) -> Result<(), Error> {
            Ok(())
        }

        async fn cancel_run(&self, id: Uuid) -> Result<TestRunSummary, Error> {
            if self.cancel_fails {
                return Err(Error::CancelRun {
                    status: StatusCode::BAD_REQUEST,
                    id,
                    message: "run is no longer in flight".to_owned(),
                });
            }

            Ok(TestRunSummary {
                current_status: Status::Cancelled,
                ..self.test_run_summary.clone()
            })
        }

        async fn trigger_acceptance(&self) -> Result<TriggerAcceptance, Error> {
            if self.trigger_acceptance_fails {
                return Err(Error::TriggerAcceptance(GraphQlError::NoData));
            }

            Ok(self.trigger_acceptance.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_new_rejects_a_url_that_cannot_have_a_path() {
        assert!(HttpClient::try_new("localhost:8035".to_string()).is_err());
    }
}
