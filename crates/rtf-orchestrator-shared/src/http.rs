//! The HTTP layer shared by every Orchestrator client.
//!
//! Clients differ in how they authenticate, so each supplies an [Auth]. Everything else about the
//! shape of a request and the handling of its response lives here, so that all clients stay in
//! step with what the Orchestrator expects.
use reqwest::{Method, RequestBuilder, Response, Url};
use std::future::Future;
use thiserror::Error;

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

/// Builds and sends requests to the Orchestrator.
#[derive(Debug, Clone)]
pub struct OrchestratorHttp<A> {
    client: reqwest::Client,
    base_url: Url,
    auth: A,
}

impl<A: Auth> OrchestratorHttp<A> {
    /// The `client` is taken ready-built so callers can choose policies such as redirect handling.
    pub fn new(client: reqwest::Client, base_url: Url, auth: A) -> Self {
        Self {
            client,
            base_url,
            auth,
        }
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
        }
    }

    /// Start an authenticated request to `path`, resolved against the base URL.
    pub async fn request(
        &self,
        method: Method,
        path: &str,
    ) -> Result<OrchestratorRequest, RequestError<A::Error>> {
        let url = self.base_url.join(path)?;
        let builder = self
            .client
            .request(method, url)
            .header(API_VERSION_HEADER, API_VERSION);
        let builder = self.auth.apply(builder).await.map_err(RequestError::Auth)?;

        Ok(OrchestratorRequest(builder))
    }
}

/// A request to the Orchestrator, which can only be sent through [OrchestratorRequest::send] so
/// that every response is handled the same way.
#[derive(Debug)]
pub struct OrchestratorRequest(RequestBuilder);

impl OrchestratorRequest {
    /// Add to the request, e.g. a body or query parameters.
    pub fn map(self, f: impl FnOnce(RequestBuilder) -> RequestBuilder) -> Self {
        Self(f(self.0))
    }

    pub async fn send(self) -> reqwest::Result<Response> {
        self.0.send().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::AUTHORIZATION;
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
        );

        let req = http
            .request(Method::GET, "whoami")
            .await
            .unwrap()
            .0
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
        );

        let req = http
            .request(Method::GET, "whoami")
            .await
            .unwrap()
            .0
            .build()
            .unwrap();

        assert_eq!(req.headers()[API_VERSION_HEADER], API_VERSION.to_string());
    }
}
