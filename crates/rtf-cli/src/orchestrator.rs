//! HTTP client for the RTF Orchestrator Service, authenticated through Google Cloud IAP.
use reqwest::{Method, StatusCode, Url};
use rtf_integrations::iap::{self, Credentials};
use rtf_orchestrator_shared::http::{
    Auth, OrchestratorHttp, OrchestratorRequest, RequestError, SendError, TRIGGER_REPO_HEADER,
};
use serde::{Serialize, de::DeserializeOwned};
use std::{env, str::FromStr};

/// The default base URL for the Orchestrator.
pub const DEFAULT_ORCHESTRATOR_URL: &str = "https://api.rtf.apollographql.com";

/// The environment variable that overrides the
/// [default Orchestrator URL][DEFAULT_ORCHESTRATOR_URL].
pub const ORCHESTRATOR_URL_ENV_VAR: &str = "RTF_ORCHESTRATOR_URL";

/// If set, becomes the value of [TRIGGER_REPO_HEADER] in requests to the Orchestrator.
/// This is only checked for known automation users.
pub const TRIGGER_REPO_ENV_VAR: &str = "APOLLO_RTF_TRIGGER_REPO";

/// Errors that can occur when building or using an [OrchestratorClient].
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A request to the Orchestrator failed
    #[error("got {status} response from Orchestrator: {body:?}")]
    FailedRequest {
        /// The status code returned by the Orchestrator
        status: StatusCode,
        /// The response body returned by the Orchestrator
        body: String,
    },

    /// The provided endpoint produced an invalid URL when combined with the client base URL.
    #[error("invalid URL: {0}")]
    InvalidUrl(String),

    /// Authenticating with IAP failed.
    #[error(transparent)]
    Iap(#[from] iap::Error),

    /// An HTTP transport error.
    #[error(transparent)]
    Http(#[from] reqwest::Error),

    /// The Orchestrator no longer supports this version of RTF.
    #[error("{0}")]
    UnsupportedApiVersion(String),
}

impl From<RequestError<iap::Error>> for Error {
    fn from(e: RequestError<iap::Error>) -> Self {
        match e {
            RequestError::Auth(e) => Self::Iap(e),
            RequestError::InvalidUrl(e) => Self::InvalidUrl(e.to_string()),
        }
    }
}

impl From<SendError> for Error {
    fn from(e: SendError) -> Self {
        match e {
            SendError::UnsupportedApiVersion(message) => Self::UnsupportedApiVersion(message),
            SendError::Http(e) => Self::Http(e),
        }
    }
}

/// Alias for a [Result][std::result::Result] where the error variant is an [Error].
pub type Result<T> = std::result::Result<T, Error>;

/// Authenticates as the user (or CI service account) that ADC resolves to.
#[derive(Debug)]
struct IapUser {
    credentials: Credentials,
    trigger_repo: Option<String>,
}

impl Auth for IapUser {
    type Error = iap::Error;

    async fn apply(
        &self,
        req: reqwest::RequestBuilder,
    ) -> std::result::Result<reqwest::RequestBuilder, Self::Error> {
        let mut req = req.bearer_auth(self.credentials.id_token().await?);
        if let Some(trigger_repo) = self.trigger_repo.as_ref() {
            req = req.header(TRIGGER_REPO_HEADER, trigger_repo);
        }

        Ok(req)
    }
}

/// Authenticated HTTP client for the RTF Orchestrator Service, protected by Google Cloud IAP.
#[derive(Debug)]
pub struct OrchestratorClient {
    http: OrchestratorHttp<IapUser>,
}

impl OrchestratorClient {
    /// Build a new client using the [default Orchestrator URL][DEFAULT_ORCHESTRATOR_URL].
    ///
    /// Loads Application Default Credentials from disk and fetches the IAP
    /// OAuth client credentials from Secret Manager.
    pub async fn new() -> Result<Self> {
        Self::new_with_base_url(
            Url::from_str(DEFAULT_ORCHESTRATOR_URL).expect("default URL is valid"),
            None,
        )
        .await
    }

    /// Build a new client using the [ORCHESTRATOR_URL_ENV_VAR] environment variable, falling
    /// back to the [default Orchestrator URL][DEFAULT_ORCHESTRATOR_URL] if it is unset.
    ///
    /// Loads Application Default Credentials from disk and fetches the IAP
    /// OAuth client credentials from Secret Manager.
    pub async fn new_from_env() -> Result<Self> {
        let base_url = match env::var(ORCHESTRATOR_URL_ENV_VAR) {
            Ok(url) => Url::from_str(&url).map_err(|e| Error::InvalidUrl(e.to_string()))?,
            Err(_) => Url::from_str(DEFAULT_ORCHESTRATOR_URL).expect("default URL is valid"),
        };
        let trigger_repo = env::var(TRIGGER_REPO_ENV_VAR).ok();

        Self::new_with_base_url(base_url, trigger_repo).await
    }

    /// Build a new client with a custom Orchestrator URL.
    ///
    /// Loads Application Default Credentials from disk and fetches the IAP
    /// OAuth client credentials from Secret Manager.
    pub async fn new_with_base_url(base_url: Url, trigger_repo: Option<String>) -> Result<Self> {
        let auth = IapUser {
            credentials: Credentials::load().await?,
            trigger_repo,
        };

        Ok(Self {
            http: OrchestratorHttp::new(reqwest::Client::new(), base_url, auth)
                .map_err(|e| Error::InvalidUrl(e.to_string()))?,
        })
    }

    /// The base URL of the Orchestrator this client sends requests to.
    pub fn base_url(&self) -> &Url {
        self.http.base_url()
    }

    /// Prepare a new authenticated request to the endpoint at `segments`.
    pub async fn request(&self, method: Method, segments: &[&str]) -> Result<OrchestratorRequest> {
        Ok(self.http.request(method, segments).await?)
    }

    /// Prepare a new authenticated request to a `path` supplied by the user, which may include a
    /// query string.
    pub async fn request_raw_path(
        &self,
        method: Method,
        path: &str,
    ) -> Result<OrchestratorRequest> {
        Ok(self.http.request_raw_path(method, path).await?)
    }

    /// Make a GET request to the Orchestrator, deserializing the response body from JSON.
    pub async fn get_json<T>(&self, segments: &[&str]) -> Result<T>
    where
        T: DeserializeOwned,
    {
        self.send_json(self.request(Method::GET, segments).await?)
            .await
    }

    /// Send a prepared request, deserializing the response body from JSON.
    pub async fn send_json<T>(&self, req: OrchestratorRequest) -> Result<T>
    where
        T: DeserializeOwned,
    {
        let resp = req.send().await?;
        let status = resp.status();

        if status.is_success() {
            Ok(resp.json().await?)
        } else {
            let body = resp.text().await?;

            Err(Error::FailedRequest { status, body })
        }
    }

    /// Make a GET request to the Orchestrator, returning the response as UTF-8 text.
    pub async fn get_text(&self, segments: &[&str]) -> Result<String> {
        let resp = self.request(Method::GET, segments).await?.send().await?;
        let status = resp.status();
        let body = resp.text().await?;

        if status.is_success() {
            Ok(body)
        } else {
            Err(Error::FailedRequest { status, body })
        }
    }

    /// Make a JSON POST request to the Orchestrator, deserializing the response body from JSON.
    pub async fn post_json<B, T>(&self, segments: &[&str], body: &B) -> Result<T>
    where
        B: Serialize,
        T: DeserializeOwned,
    {
        let req = self
            .request(Method::POST, segments)
            .await?
            .map(|req| req.json(body));

        self.send_json(req).await
    }
}
