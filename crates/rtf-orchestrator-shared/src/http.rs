//! The HTTP layer shared by every Orchestrator client.
//!
//! Clients differ in how they authenticate, so each supplies an [Auth]. Everything else about the
//! shape of a request and the handling of its response lives here, so that all clients stay in
//! step with what the Orchestrator expects.
use reqwest::{Method, RequestBuilder, Response, StatusCode, Url, header::HeaderMap};
use serde::Deserialize;
use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use thiserror::Error;
use tracing::warn;

/// Identifies the repo that known automation users are submitting workloads from.
pub const TRIGGER_REPO_HEADER: &str = "x-rtf-trigger-repo";

/// The Orchestrator API version for this build of RTF.
///
/// Starts at 1 so that clients that predate versioning, which send no header and are treated as
/// version 0, can be told apart from current ones. Bump only for changes that break clients.
pub const API_VERSION: u32 = 1;

/// Carries the client's [API_VERSION] on every request to the Orchestrator.
pub const API_VERSION_HEADER: &str = "x-rtf-api-version";

/// Set by the Orchestrator on responses to clients whose API version is still accepted but older
/// than its own, so they can warn the user to upgrade.
pub const API_DEPRECATED_HEADER: &str = "x-rtf-api-deprecated";

/// The Orchestrator's 426 response says how to upgrade, so that clients already released show
/// whatever guidance it gives when they are finally rejected. This is only used if that response
/// can't be read.
const FALLBACK_UNSUPPORTED_MESSAGE: &str =
    "the Orchestrator no longer supports this version of RTF: upgrade RTF to continue";

const DEPRECATED_MESSAGE: &str =
    "the Orchestrator will stop supporting this version of RTF in a future release: upgrade RTF";

/// What the Orchestrator's response says about the [API_VERSION] the client sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiVersionStatus {
    Current,
    Deprecated,
    Unsupported,
}

impl ApiVersionStatus {
    fn from_parts(status: StatusCode, headers: &HeaderMap) -> Self {
        if status == StatusCode::UPGRADE_REQUIRED {
            Self::Unsupported
        } else if headers.contains_key(API_DEPRECATED_HEADER) {
            Self::Deprecated
        } else {
            Self::Current
        }
    }
}

/// Authenticates a request to the Orchestrator.
pub trait Auth: Send + Sync {
    type Error;

    fn apply(
        &self,
        req: RequestBuilder,
    ) -> impl Future<Output = Result<RequestBuilder, Self::Error>> + Send;
}

/// Errors from building a request to the Orchestrator.
#[derive(Debug, Error)]
pub enum RequestError<E> {
    #[error("invalid Orchestrator URL: {0}")]
    InvalidUrl(#[from] url::ParseError),

    #[error(transparent)]
    Auth(E),
}

/// The Orchestrator URL has no path to add endpoints to, e.g. `localhost:8035`, which parses as
/// the scheme `localhost` rather than a host.
#[derive(Debug, Error)]
#[error("invalid Orchestrator URL {0}: expected a URL such as http://localhost:8035")]
pub struct InvalidBaseUrl(Url);

/// Errors from sending a request to the Orchestrator.
#[derive(Debug, Error)]
pub enum SendError {
    #[error("{0}")]
    UnsupportedApiVersion(String),

    #[error(transparent)]
    Http(#[from] reqwest::Error),
}

/// Builds and sends requests to the Orchestrator.
#[derive(Debug, Clone)]
pub struct OrchestratorHttp<A> {
    client: reqwest::Client,
    base_url: Url,
    auth: A,
    /// Shared with every request and copy of this client, so the warning is logged once rather
    /// than on every response from commands that poll.
    deprecation_warned: Arc<AtomicBool>,
}

impl<A: Auth> OrchestratorHttp<A> {
    /// The `client` is taken ready-built so callers can choose policies such as redirect handling.
    pub fn new(client: reqwest::Client, base_url: Url, auth: A) -> Result<Self, InvalidBaseUrl> {
        if base_url.cannot_be_a_base() {
            return Err(InvalidBaseUrl(base_url));
        }

        Ok(Self {
            client,
            base_url,
            auth,
            deprecation_warned: Arc::default(),
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    /// A copy of this client that authenticates with `auth` instead.
    pub fn with_auth<B: Auth>(&self, auth: B) -> OrchestratorHttp<B> {
        OrchestratorHttp {
            client: self.client.clone(),
            base_url: self.base_url.clone(),
            auth,
            deprecation_warned: self.deprecation_warned.clone(),
        }
    }

    /// The URL of the endpoint at `segments`, appended to the base URL's path.
    ///
    /// Each segment is percent-encoded, so a value containing `/` stays one segment.
    pub fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.base_url.clone();
        url.path_segments_mut()
            .expect("checked in new")
            .pop_if_empty()
            .extend(segments);

        url
    }

    /// Start an authenticated request to the endpoint at `segments`.
    pub async fn request(
        &self,
        method: Method,
        segments: &[&str],
    ) -> Result<OrchestratorRequest, RequestError<A::Error>> {
        self.request_url(method, self.url(segments)).await
    }

    /// Start an authenticated request to `path`, resolved against the base URL as given.
    ///
    /// For paths supplied by a user, which may carry a query string. Code should use
    /// [OrchestratorHttp::request], which encodes each segment.
    pub async fn request_raw_path(
        &self,
        method: Method,
        path: &str,
    ) -> Result<OrchestratorRequest, RequestError<A::Error>> {
        let url = self.base_url.join(path)?;

        self.request_url(method, url).await
    }

    async fn request_url(
        &self,
        method: Method,
        url: Url,
    ) -> Result<OrchestratorRequest, RequestError<A::Error>> {
        let builder = self
            .client
            .request(method, url)
            .header(API_VERSION_HEADER, API_VERSION);
        let builder = self.auth.apply(builder).await.map_err(RequestError::Auth)?;

        Ok(OrchestratorRequest {
            builder,
            deprecation_warned: self.deprecation_warned.clone(),
        })
    }
}

/// A request to the Orchestrator, which can only be sent through [OrchestratorRequest::send] so
/// that every response is handled the same way.
#[derive(Debug)]
pub struct OrchestratorRequest {
    builder: RequestBuilder,
    deprecation_warned: Arc<AtomicBool>,
}

impl OrchestratorRequest {
    /// Add to the request, e.g. a body or query parameters.
    pub fn map(self, f: impl FnOnce(RequestBuilder) -> RequestBuilder) -> Self {
        Self {
            builder: f(self.builder),
            ..self
        }
    }

    /// Send the request, failing if the Orchestrator no longer supports this [API_VERSION] and
    /// warning if it will stop doing so in a future release.
    pub async fn send(self) -> Result<Response, SendError> {
        let resp = self.builder.send().await?;

        match ApiVersionStatus::from_parts(resp.status(), resp.headers()) {
            ApiVersionStatus::Unsupported => {
                let body = resp.bytes().await.unwrap_or_default();
                return Err(SendError::UnsupportedApiVersion(unsupported_message(&body)));
            }
            ApiVersionStatus::Deprecated
                if !self.deprecation_warned.swap(true, Ordering::Relaxed) =>
            {
                warn!("{DEPRECATED_MESSAGE}");
            }
            _ => (),
        }

        Ok(resp)
    }
}

fn unsupported_message(body: &[u8]) -> String {
    #[derive(Deserialize)]
    struct ErrorBody {
        message: String,
    }

    serde_json::from_slice::<ErrorBody>(body)
        .map(|body| body.message)
        .unwrap_or_else(|_| FALLBACK_UNSUPPORTED_MESSAGE.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{AUTHORIZATION, HeaderValue};
    use std::convert::Infallible;

    struct BearerAuth;

    impl Auth for BearerAuth {
        type Error = Infallible;

        async fn apply(&self, req: RequestBuilder) -> Result<RequestBuilder, Self::Error> {
            Ok(req.bearer_auth("token"))
        }
    }

    #[tokio::test]
    async fn request_applies_auth() {
        let http = OrchestratorHttp::new(
            reqwest::Client::new(),
            Url::parse("http://orchestrator.test").unwrap(),
            BearerAuth,
        )
        .unwrap();

        let req = http
            .request(Method::GET, &["whoami"])
            .await
            .unwrap()
            .builder
            .build()
            .unwrap();

        assert_eq!(req.headers()[AUTHORIZATION], "Bearer token");
    }

    #[tokio::test]
    async fn request_sends_api_version() {
        let http = OrchestratorHttp::new(
            reqwest::Client::new(),
            Url::parse("http://orchestrator.test").unwrap(),
            BearerAuth,
        )
        .unwrap();

        let req = http
            .request(Method::GET, &["whoami"])
            .await
            .unwrap()
            .builder
            .build()
            .unwrap();

        assert_eq!(req.headers()[API_VERSION_HEADER], API_VERSION.to_string());
    }

    #[test]
    fn api_version_status_is_unsupported_on_upgrade_required() {
        let status = ApiVersionStatus::from_parts(StatusCode::UPGRADE_REQUIRED, &HeaderMap::new());

        assert_eq!(status, ApiVersionStatus::Unsupported);
    }

    #[test]
    fn api_version_status_is_deprecated_when_flagged() {
        let mut headers = HeaderMap::new();
        headers.insert(API_DEPRECATED_HEADER, HeaderValue::from_static("true"));

        let status = ApiVersionStatus::from_parts(StatusCode::OK, &headers);

        assert_eq!(status, ApiVersionStatus::Deprecated);
    }

    #[test]
    fn api_version_status_is_current_otherwise() {
        let status = ApiVersionStatus::from_parts(StatusCode::OK, &HeaderMap::new());

        assert_eq!(status, ApiVersionStatus::Current);
    }

    #[test]
    fn unsupported_message_is_taken_from_the_response() {
        let message =
            unsupported_message(br#"{"error": "UPGRADE_REQUIRED", "message": "upgrade"}"#);

        assert_eq!(message, "upgrade");
    }

    #[test]
    fn unsupported_message_falls_back_for_an_unexpected_body() {
        let message = unsupported_message(b"<html>Upgrade Required</html>");

        assert_eq!(message, FALLBACK_UNSUPPORTED_MESSAGE);
    }

    #[test]
    fn url_keeps_each_segment_whole() {
        let http = OrchestratorHttp::new(
            reqwest::Client::new(),
            Url::parse("http://orchestrator.test").unwrap(),
            BearerAuth,
        )
        .unwrap();

        let url = http.url(&["variables", r"a/b c\d?e#f%g"]);

        assert_eq!(url.path(), "/variables/a%2Fb%20c%5Cd%3Fe%23f%25g");
        assert!(url.query().is_none() && url.fragment().is_none());
    }

    #[test]
    fn url_keeps_the_base_url_path() {
        let http = OrchestratorHttp::new(
            reqwest::Client::new(),
            Url::parse("http://orchestrator.test/api/").unwrap(),
            BearerAuth,
        )
        .unwrap();

        let url = http.url(&["test-run", "trigger"]);

        assert_eq!(
            url.as_str(),
            "http://orchestrator.test/api/test-run/trigger"
        );
    }

    #[test]
    fn new_rejects_a_base_url_that_cannot_have_a_path() {
        let res = OrchestratorHttp::new(
            reqwest::Client::new(),
            Url::parse("localhost:8035").unwrap(),
            BearerAuth,
        );

        assert!(res.is_err());
    }
}
