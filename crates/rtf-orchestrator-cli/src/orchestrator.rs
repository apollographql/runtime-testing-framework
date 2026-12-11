use crate::retry::{Failure, RetryConfig};
use reqwest::{Method, RequestBuilder, Url};
use rtf_orchestrator_shared::{
    FILE_PROVIDERS_LABEL, LOG_COLLECTION_LABEL, OTEL_LABEL, OtelConfig, OutputCollectionResponse,
    REQUIRED_NODE_LABEL_KEY, REQUIRED_NODE_LABEL_VALUE, RTF_OTEL_COLLECTOR_GRPC_VAR,
    RTF_OTEL_COLLECTOR_HTTP_VAR,
    http::{Auth, OrchestratorHttp},
    payload::{GenerateUploadUrlsPayload, SetStatusPayload},
    status::Status,
    upload_urls::UploadUrls,
};
use std::{convert::Infallible, path::Path, process::ExitStatus};
use thiserror::Error;
use tracing::info;
use uuid::Uuid;

/// Errors produced when communicating with the RTF Orchestrator HTTP API.
#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to fetch {kind} config: {message}")]
    FetchConfig { kind: &'static str, message: String },

    #[error("failed to fetch prometheus queries: {message}")]
    FetchPrometheusQueries { message: String },

    #[error("failed to request artifact upload URLs: {message}")]
    GenerateUploadUrls { message: String },

    #[error("failed to upload artifact: {message}")]
    Upload { message: String },

    #[error("failed to update execution status: {message}")]
    UpdateStatus { message: String },
}

const KUSTOMIZE_PATCH: &str = include_str!("../resources/kustomization.yaml");

/// Kustomize patch fragment giving every environment pod a node to itself: required affinity
/// co-locates the pod with its own execution, required anti-affinity bars every other
/// execution's pods from that node.
const EXCLUSIVE_NODES_PATCH: &str = include_str!("../resources/exclusive-nodes-patch.yaml");

pub trait Client: Send + Sync {
    fn kustomize_patch_for_execution(
        &self,
        outdir: &Path,
        toolbox_image_pull_policy: &str,
        toolbox_image: &str,
        otel: &OtelConfig,
        resources: &[String],
        exclusive_nodes: bool,
    ) -> String;

    /// Update the [Status] of the current test execution, with an optional `message` to write to the database.
    ///
    /// If there was a subprocess associated with this status update, its [ExitStatus] may be included for additional context.
    fn update_status(
        &self,
        status: Status,
        exit_status: Option<ExitStatus>,
        message: Option<String>,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Request signed URLs from the orchestrator for uploading the log file and output zip
    /// associated with the current test execution.
    fn generate_upload_urls(&self) -> impl Future<Output = Result<UploadUrls, Error>> + Send;

    /// PUT `body` to a previously-issued signed upload URL.
    fn upload_to_signed_url(
        &self,
        url: &str,
        body: Vec<u8>,
    ) -> impl Future<Output = Result<(), Error>> + Send;

    /// Fetch the resolved environment YAML for the current test execution.
    fn fetch_environment_config(&self) -> impl Future<Output = Result<Vec<u8>, Error>> + Send;

    /// Fetch the resolved scenario YAML for the current test execution.
    fn fetch_scenario_config(&self) -> impl Future<Output = Result<Vec<u8>, Error>> + Send;

    /// Fetch the output collection for the current test execution.
    fn fetch_output_collection(
        &self,
    ) -> impl Future<Output = Result<OutputCollectionResponse, Error>> + Send;
}

/// Authenticates as the test execution this toolbox is running for.
struct ExecutionToken(Uuid);

impl Auth for ExecutionToken {
    type Error = Infallible;

    async fn apply(&self, req: RequestBuilder) -> Result<RequestBuilder, Self::Error> {
        Ok(req.bearer_auth(self.0))
    }
}

pub struct HttpClient {
    http: OrchestratorHttp<ExecutionToken>,
    execution_id: Uuid,
    execution_token: Uuid,
    retry: RetryConfig,
}

impl HttpClient {
    /// Creates a new [HttpClient] that will report updates to `orchestrator_url` for the test execution associated
    /// with `execution_id`, authenticating requests with `execution_token` as a Bearer token.
    pub fn try_new(
        orchestrator_url: String,
        execution_id: Uuid,
        execution_token: Uuid,
        retry: RetryConfig,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            http: OrchestratorHttp::new(
                reqwest::Client::new(),
                Url::parse(&orchestrator_url)?,
                ExecutionToken(execution_token),
            )?,
            execution_id,
            execution_token,
            retry,
        })
    }

    async fn fetch_config(&self, kind: &'static str) -> Result<Vec<u8>, Error> {
        let (id, endpoint) = (self.execution_id.to_string(), format!("{kind}-config"));
        let path: &[&str] = &["test-execution", &id, &endpoint];

        info!(id=%self.execution_id, "fetching {kind} config");
        self.retry
            .run(|| async move {
                let err = |message| Error::FetchConfig { kind, message };

                let resp = self
                    .http
                    .request(Method::GET, path)
                    .await
                    .map_err(|e| Failure::permanent(err(e.to_string())))?
                    .send()
                    .await
                    .map_err(|e| Failure::from_send(err(e.to_string()), &e))?;

                let status_code = resp.status();
                if !status_code.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(Failure::from_status(
                        err(format!(
                            "{kind} fetch failed for {}; ({status_code}): {body}",
                            self.execution_id,
                        )),
                        status_code,
                    ));
                }

                resp.bytes()
                    .await
                    .map(|b| b.to_vec())
                    .map_err(|e| Failure::from_reqwest(err(e.to_string()), &e))
            })
            .await
    }
}

impl Client for HttpClient {
    fn kustomize_patch_for_execution(
        &self,
        outdir: &Path,
        toolbox_image_pull_policy: &str,
        toolbox_image: &str,
        otel: &OtelConfig,
        resources: &[String],
        exclusive_nodes: bool,
    ) -> String {
        let resources = resources
            .iter()
            .map(|r| format!("  - {r}"))
            .collect::<Vec<_>>()
            .join("\n");

        KUSTOMIZE_PATCH
            .replace("__RESOURCES__", &resources)
            .replace(
                "__EXCLUSIVE_NODES_PATCH__",
                if exclusive_nodes {
                    EXCLUSIVE_NODES_PATCH
                } else {
                    ""
                },
            )
            .replace("__ORCHESTRATOR_URL__", self.http.base_url().as_str())
            .replace("__EXECUTION_ID__", &self.execution_id.to_string())
            .replace("__EXECUTION_TOKEN__", &self.execution_token.to_string())
            .replace("__OUTDIR__", &outdir.to_string_lossy())
            .replace("__IMAGE_PULL_POLICY__", toolbox_image_pull_policy)
            .replace("__TOOLBOX_IMAGE__", toolbox_image)
            .replace("__FILE_PROVIDERS_LABEL__", FILE_PROVIDERS_LABEL)
            .replace("__LOG_COLLECTION_LABEL__", LOG_COLLECTION_LABEL)
            .replace("__OTEL_LABEL__", OTEL_LABEL)
            .replace("__REQUIRED_NODE_LABEL_KEY__", REQUIRED_NODE_LABEL_KEY)
            .replace(
                "__REQUIRED_NODE_LABEL_KEY_POINTER__",
                &REQUIRED_NODE_LABEL_KEY.replace('/', "~1"),
            )
            .replace(
                "__REQUIRED_NODE_LABEL_VALUE_POINTER__",
                &REQUIRED_NODE_LABEL_VALUE.replace('/', "~1"),
            )
            .replace(
                "__RTF_OTEL_COLLECTOR_GRPC_VAR__",
                RTF_OTEL_COLLECTOR_GRPC_VAR,
            )
            .replace(
                "__RTF_OTEL_COLLECTOR_HTTP_VAR__",
                RTF_OTEL_COLLECTOR_HTTP_VAR,
            )
            .replace("__RTF_OTEL_COLLECTOR_GRPC__", &otel.grpc)
            .replace("__RTF_OTEL_COLLECTOR_HTTP__", &otel.http)
    }

    async fn update_status(
        &self,
        status: Status,
        exit_status: Option<ExitStatus>,
        message: Option<String>,
    ) -> Result<(), Error> {
        let id = self.execution_id.to_string();
        let path: &[&str] = &["test-execution", &id, "status"];

        let payload = SetStatusPayload {
            status,
            exit_code: exit_status
                .and_then(|status| status.code())
                .map(|code| code as u8),
            message,
        };

        info!(id=%self.execution_id, %status, "updating execution status");
        let payload = &payload;
        self.retry
            .run(|| async move {
                let err = |message| Error::UpdateStatus { message };

                let resp = self
                    .http
                    .request(Method::POST, path)
                    .await
                    .map_err(|e| Failure::permanent(err(e.to_string())))?
                    .map(|b| b.json(payload))
                    .send()
                    .await
                    .map_err(|e| Failure::from_send(err(e.to_string()), &e))?;

                let status_code = resp.status();
                if status_code.is_success() {
                    info!(id=%self.execution_id, %status, "update successful");
                    Ok(())
                } else {
                    let body = match resp.text().await {
                        Ok(body) => body,
                        Err(err) => format!("[body could not be read: {err}]"),
                    };
                    Err(Failure::from_status(
                        err(format!(
                            "status update to {status} failed for {}; ({status_code}): {body}",
                            self.execution_id
                        )),
                        status_code,
                    ))
                }
            })
            .await
    }

    async fn generate_upload_urls(&self) -> Result<UploadUrls, Error> {
        let id = self.execution_id.to_string();
        let path: &[&str] = &["test-execution", &id, "generate-upload-urls"];

        info!(id=%self.execution_id, "requesting upload URLs");
        self.retry
            .run(|| async move {
                let err = |message| Error::GenerateUploadUrls { message };

                let resp = self
                    .http
                    .request(Method::POST, path)
                    .await
                    .map_err(|e| Failure::permanent(err(e.to_string())))?
                    .map(|b| b.json(&GenerateUploadUrlsPayload {}))
                    .send()
                    .await
                    .map_err(|e| Failure::from_send(err(e.to_string()), &e))?;

                let status_code = resp.status();
                if !status_code.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(Failure::from_status(
                        err(format!(
                            "generate-upload-urls failed for {}; ({status_code}): {body}",
                            self.execution_id,
                        )),
                        status_code,
                    ));
                }

                resp.json()
                    .await
                    .map_err(|e| Failure::from_reqwest(err(e.to_string()), &e))
            })
            .await
    }

    async fn upload_to_signed_url(&self, url: &str, body: Vec<u8>) -> Result<(), Error> {
        info!(id=%self.execution_id, "uploading artifact");
        let body = &body;
        self.retry
            .run(|| async move {
                let err = |message| Error::Upload { message };

                let resp = reqwest::Client::new()
                    .put(url)
                    .body(body.clone())
                    .send()
                    .await
                    .map_err(|e| Failure::from_reqwest(err(e.to_string()), &e))?;

                let status_code = resp.status();
                if !status_code.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(Failure::from_status(
                        err(format!("signed upload PUT failed ({status_code}): {body}")),
                        status_code,
                    ));
                }

                Ok(())
            })
            .await
    }

    async fn fetch_environment_config(&self) -> Result<Vec<u8>, Error> {
        self.fetch_config("environment").await
    }

    async fn fetch_scenario_config(&self) -> Result<Vec<u8>, Error> {
        self.fetch_config("scenario").await
    }

    async fn fetch_output_collection(&self) -> Result<OutputCollectionResponse, Error> {
        let id = self.execution_id.to_string();
        let path: &[&str] = &["test-execution", &id, "output-config"];

        info!(id=%self.execution_id, "fetching prometheus queries");
        self.retry
            .run(|| async move {
                let err = |message| Error::FetchPrometheusQueries { message };

                let resp = self
                    .http
                    .request(Method::GET, path)
                    .await
                    .map_err(|e| Failure::permanent(err(e.to_string())))?
                    .send()
                    .await
                    .map_err(|e| Failure::from_send(err(e.to_string()), &e))?;

                let status_code = resp.status();
                if !status_code.is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(Failure::from_status(
                        err(format!(
                            "prometheus queries fetch failed for {}; ({status_code}): {body}",
                            self.execution_id,
                        )),
                        status_code,
                    ));
                }

                resp.json()
                    .await
                    .map_err(|e| Failure::from_reqwest(err(e.to_string()), &e))
            })
            .await
    }
}

#[cfg(test)]
pub(crate) mod mocks {
    use super::*;
    use rtf_orchestrator_shared::{PrometheusQueries, status::Status};
    use std::{
        process::ExitStatus,
        sync::{RwLock, RwLockReadGuard},
    };

    pub struct UploadCall {
        pub url: String,
        pub body: Vec<u8>,
    }

    pub struct MockClient {
        status_updates: RwLock<Vec<Status>>,
        uploads: RwLock<Vec<UploadCall>>,
        update_should_fail: bool,
        prometheus_queries_should_fail: bool,
        log_file_url: String,
        output_zip_url: String,
        output: OutputCollectionResponse,
    }

    impl Default for MockClient {
        fn default() -> Self {
            Self {
                status_updates: RwLock::new(Vec::new()),
                uploads: RwLock::new(Vec::new()),
                update_should_fail: false,
                prometheus_queries_should_fail: false,
                log_file_url: "http://mock/log".to_owned(),
                output_zip_url: "http://mock/zip".to_owned(),
                output: OutputCollectionResponse {
                    execution_variables: String::new(),
                    prometheus: PrometheusQueries {
                        environment: Vec::new(),
                        scenario: Vec::new(),
                    },
                },
            }
        }
    }

    impl MockClient {
        pub fn failing() -> Self {
            Self {
                update_should_fail: true,
                ..Default::default()
            }
        }

        pub fn with_prometheus_queries(queries: PrometheusQueries) -> Self {
            Self {
                output: OutputCollectionResponse {
                    execution_variables: String::new(),
                    prometheus: queries,
                },
                ..Default::default()
            }
        }

        pub fn with_failing_output_collection() -> Self {
            Self {
                prometheus_queries_should_fail: true,
                ..Default::default()
            }
        }

        pub fn read_updates<F>(&self, closure: F)
        where
            F: FnOnce(RwLockReadGuard<Vec<Status>>),
        {
            let updates = self.status_updates.read().unwrap();
            closure(updates)
        }

        pub fn read_uploads<F>(&self, closure: F)
        where
            F: FnOnce(RwLockReadGuard<Vec<UploadCall>>),
        {
            let uploads = self.uploads.read().unwrap();
            closure(uploads)
        }
    }

    impl Client for MockClient {
        fn kustomize_patch_for_execution(
            &self,
            _outdir: &Path,
            _pull_policy: &str,
            _toolbox_image: &str,
            _otel: &OtelConfig,
            _resources: &[String],
            _exclusive_nodes: bool,
        ) -> String {
            KUSTOMIZE_PATCH.to_string()
        }

        async fn update_status(
            &self,
            status: Status,
            _exit_status: Option<ExitStatus>,
            _message: Option<String>,
        ) -> Result<(), Error> {
            if self.update_should_fail {
                return Err(Error::UpdateStatus {
                    message: "mock update failure".to_owned(),
                });
            }
            self.status_updates.write().unwrap().push(status);

            Ok(())
        }

        async fn generate_upload_urls(&self) -> Result<UploadUrls, Error> {
            if self.update_should_fail {
                return Err(Error::GenerateUploadUrls {
                    message: "mock upload urls failure".to_owned(),
                });
            }

            Ok(UploadUrls {
                log_file_url: self.log_file_url.clone(),
                output_zip_url: self.output_zip_url.clone(),
            })
        }

        async fn upload_to_signed_url(&self, url: &str, body: Vec<u8>) -> Result<(), Error> {
            if self.update_should_fail {
                return Err(Error::Upload {
                    message: "mock upload failure".to_owned(),
                });
            }
            self.uploads.write().unwrap().push(UploadCall {
                url: url.to_owned(),
                body,
            });

            Ok(())
        }

        async fn fetch_environment_config(&self) -> Result<Vec<u8>, Error> {
            if self.update_should_fail {
                return Err(Error::FetchConfig {
                    kind: "environment",
                    message: "mock fetch environment config failure".to_owned(),
                });
            }

            Ok(Vec::new())
        }

        async fn fetch_scenario_config(&self) -> Result<Vec<u8>, Error> {
            if self.update_should_fail {
                return Err(Error::FetchConfig {
                    kind: "scenario",
                    message: "mock fetch scenario config failure".to_owned(),
                });
            }

            Ok(Vec::new())
        }

        async fn fetch_output_collection(&self) -> Result<OutputCollectionResponse, Error> {
            if self.update_should_fail || self.prometheus_queries_should_fail {
                return Err(Error::FetchPrometheusQueries {
                    message: "mock fetch prometheus queries failure".to_owned(),
                });
            }

            Ok(self.output.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrator::mocks::MockClient;
    use assert_fs::{TempDir, prelude::*};
    use indoc::indoc;
    use k8s_openapi::api::apps::v1::Deployment;
    use serde::Deserialize;
    use simple_test_case::test_case;
    use std::{fs, process::Command};
    use yaml_serde::Deserializer;

    fn otel() -> OtelConfig {
        OtelConfig {
            grpc: "http://otel:4317".to_string(),
            http: "http://otel:4318".to_string(),
        }
    }

    fn client() -> HttpClient {
        HttpClient::try_new(
            "http://localhost:8035".to_string(),
            Uuid::nil(),
            Uuid::nil(),
            RetryConfig::default(),
        )
        .unwrap()
    }

    #[test]
    fn kustomize_patch_for_execution_includes_exclusive_nodes_fragment_when_enabled() {
        let patch = client().kustomize_patch_for_execution(
            Path::new("/providers"),
            "IfNotPresent",
            "rtf-toolbox:edge",
            &otel(),
            &[],
            true,
        );

        assert!(patch.contains("podAntiAffinity"));
        assert!(!patch.contains("__EXCLUSIVE_NODES_PATCH__"));
        assert!(
            !patch.contains("__EXECUTION_ID__"),
            "unsubstituted placeholder: {patch}"
        );
        assert!(patch.contains(&format!("rtf.io/execution-id: \"{}\"", Uuid::nil())));
    }

    #[test]
    fn kustomize_patch_for_execution_omits_exclusive_nodes_fragment_when_disabled() {
        let patch = client().kustomize_patch_for_execution(
            Path::new("/providers"),
            "IfNotPresent",
            "rtf-toolbox:edge",
            &otel(),
            &[],
            false,
        );

        assert!(!patch.contains("podAntiAffinity"));
        assert!(!patch.contains("__EXCLUSIVE_NODES_PATCH__"));
    }

    #[test]
    fn kustomize_patch_for_execution_substitutes_required_node_label_constants() {
        let patch = client().kustomize_patch_for_execution(
            Path::new("/providers"),
            "IfNotPresent",
            "rtf-toolbox:edge",
            &otel(),
            &[],
            false,
        );

        assert!(patch.contains("rtf.io/required-node-label-key"));
        assert!(patch.contains("rtf.io~1required-node-label-key"));
        assert!(patch.contains("rtf.io~1required-node-label-value"));
        assert!(
            !patch.contains("__REQUIRED_NODE_LABEL"),
            "unsubstituted placeholder: {patch}"
        );
    }

    // Substring assertions above don't catch a malformed splice (e.g. the exclusive-nodes
    // fragment losing the leading indent it needs to land as a valid list item under
    // `patches:`) - only actually parsing the result does. Covers both flag states since the
    // indentation bug only manifested when the fragment was substituted in.
    #[test_case(true; "exclusive nodes enabled")]
    #[test_case(false; "exclusive nodes disabled")]
    #[test]
    fn kustomize_patch_for_execution_produces_valid_yaml(exclusive_nodes: bool) {
        let patch = client().kustomize_patch_for_execution(
            Path::new("/providers"),
            "IfNotPresent",
            "rtf-toolbox:edge",
            &otel(),
            &["router-deployment.yaml".to_string()],
            exclusive_nodes,
        );

        yaml_serde::from_str::<yaml_serde::Value>(&patch)
            .expect("substituted kustomization.yaml should be valid YAML");
    }

    #[test_case(false; "required node label only")]
    #[test_case(true; "required node label with exclusive nodes")]
    #[test]
    #[ignore = "requires kubectl/kustomize on the PATH"]
    fn kustomize_patch_for_execution_applies_required_node_label_affinity_via_real_kustomize(
        exclusive_nodes: bool,
    ) {
        let tmp = TempDir::new().unwrap();

        let deployment = indoc! {r#"
            apiVersion: apps/v1
            kind: Deployment
            metadata:
              name: router
              annotations:
                rtf.io/required-node-label-key: "rtf.io/node-allocation"
                rtf.io/required-node-label-value: "my-label"
            spec:
              selector:
                matchLabels:
                  app: router
              template:
                metadata:
                  labels:
                    app: router
                spec:
                  containers:
                    - name: router
                      image: nginx:alpine
            "#};
        tmp.child("router-deployment.yaml")
            .write_str(deployment)
            .unwrap();

        let kustomization = client().kustomize_patch_for_execution(
            tmp.path(),
            "IfNotPresent",
            "rtf-toolbox:edge",
            &otel(),
            &["router-deployment.yaml".to_string()],
            exclusive_nodes,
        );
        tmp.child("kustomization.yaml")
            .write_str(&kustomization)
            .unwrap();

        let output_file = tmp.child("out.yaml");
        let status = Command::new("kubectl")
            .args([
                "kustomize",
                tmp.path().to_str().unwrap(),
                "-o",
                output_file.path().to_str().unwrap(),
            ])
            .status()
            .expect("failed to run kubectl - is it on the PATH?");
        assert!(status.success(), "kubectl kustomize failed");

        let output = fs::read_to_string(output_file.path()).unwrap();
        let deployment: Deployment = Deserializer::from_str(&output)
            .map(|doc| yaml_serde::Value::deserialize(doc).expect("valid yaml document"))
            .find(|doc| doc.get("kind").and_then(|k| k.as_str()) == Some("Deployment"))
            .map(|doc| yaml_serde::from_value(doc).expect("valid Deployment manifest"))
            .expect("expected a Deployment in the kustomize output");

        let affinity = deployment
            .spec
            .and_then(|s| s.template.spec)
            .and_then(|s| s.affinity)
            .expect("expected an affinity block");

        let match_expr = affinity
            .node_affinity
            .as_ref()
            .and_then(|na| {
                na.required_during_scheduling_ignored_during_execution
                    .as_ref()
            })
            .and_then(|ns| ns.node_selector_terms.first())
            .and_then(|term| term.match_expressions.as_ref())
            .and_then(|exprs| exprs.first())
            .expect("expected a nodeAffinity matchExpression");

        assert_eq!(match_expr.key, "rtf.io/node-allocation");
        assert_eq!(match_expr.operator, "In");
        assert_eq!(
            match_expr.values.as_deref(),
            Some(["my-label".to_string()].as_slice())
        );

        if exclusive_nodes {
            assert!(
                affinity.pod_affinity.is_some(),
                "expected podAffinity to survive alongside nodeAffinity: {affinity:?}"
            );
            assert!(
                affinity.pod_anti_affinity.is_some(),
                "expected podAntiAffinity to survive alongside nodeAffinity: {affinity:?}"
            );
        }
    }

    #[tokio::test]
    async fn mock_generate_upload_urls_returns_canned_urls() {
        let client = MockClient::default();
        let urls = client.generate_upload_urls().await.unwrap();
        assert_eq!(urls.log_file_url, "http://mock/log");
        assert_eq!(urls.output_zip_url, "http://mock/zip");
    }

    #[tokio::test]
    async fn mock_upload_to_signed_url_records_calls() {
        let client = MockClient::default();
        client
            .upload_to_signed_url("http://mock/target", b"payload".to_vec())
            .await
            .unwrap();

        client.read_uploads(|uploads| {
            assert_eq!(uploads.len(), 1);
            assert_eq!(uploads[0].url, "http://mock/target");
            assert_eq!(uploads[0].body, b"payload");
        });
    }

    #[tokio::test]
    async fn mock_failing_client_fails_upload_methods() {
        let client = MockClient::failing();
        assert!(client.generate_upload_urls().await.is_err());
        assert!(
            client
                .upload_to_signed_url("url", Vec::new())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn mock_failing_client_fails_fetch_methods() {
        let client = MockClient::failing();
        assert!(client.fetch_environment_config().await.is_err());
        assert!(client.fetch_scenario_config().await.is_err());
        assert!(client.fetch_output_collection().await.is_err());
    }
}
