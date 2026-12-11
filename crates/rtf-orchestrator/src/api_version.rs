//! Rejects clients too old for this Orchestrator, and tells clients that are falling behind to
//! upgrade.
use crate::Error;
use axum::{
    extract::{Request, State},
    http::{HeaderValue, Method},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rtf_orchestrator_shared::http::{API_DEPRECATED_HEADER, API_VERSION, API_VERSION_HEADER};

/// The oldest API version clients may use. Raise it to force clients to upgrade.
pub const MIN_SUPPORTED_API_VERSION: u32 = 0;

/// Middleware that checks the client's API version against `min`, the oldest version accepted.
pub(crate) async fn check(State(min): State<u32>, req: Request, next: Next) -> Response {
    // Browsers never send custom headers on CORS preflights.
    if req.method() == Method::OPTIONS {
        return next.run(req).await;
    }

    let version = match client_version(&req) {
        Ok(version) => version,
        Err(e) => return e.into_response(),
    };

    if version < min {
        return Error::UnsupportedApiVersion { version, min }.into_response();
    }

    let mut resp = next.run(req).await;
    if version < API_VERSION {
        resp.headers_mut()
            .insert(API_DEPRECATED_HEADER, HeaderValue::from_static("true"));
    }

    resp
}

/// Clients that predate versioning send no header, so they are version 0.
fn client_version(req: &Request) -> Result<u32, Error> {
    let Some(value) = req.headers().get(API_VERSION_HEADER) else {
        return Ok(0);
    };

    value
        .to_str()
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::InvalidApiVersion {
            value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, middleware::from_fn_with_state, routing::post};
    use axum_test::TestServer;
    use reqwest::{RequestBuilder, StatusCode};
    use rtf_orchestrator_shared::http::{Auth, OrchestratorHttp, SendError};
    use std::convert::Infallible;

    fn server(min: u32) -> TestServer {
        let router = Router::new()
            .route("/", post(|| async { "ok" }))
            .route_layer(from_fn_with_state(min, check));

        TestServer::new(router)
    }

    struct NoAuth;

    impl Auth for NoAuth {
        type Error = Infallible;

        async fn apply(&self, req: RequestBuilder) -> Result<RequestBuilder, Self::Error> {
            Ok(req)
        }
    }

    #[tokio::test]
    async fn clients_show_the_message_from_an_unsupported_version_response() {
        let min = API_VERSION + 1;
        let router = Router::new()
            .route("/", post(|| async { "ok" }))
            .route_layer(from_fn_with_state(min, check));
        let server = TestServer::builder().http_transport().build(router);
        let http = OrchestratorHttp::new(
            reqwest::Client::new(),
            server.server_address().unwrap(),
            NoAuth,
        );

        let err = http
            .request(Method::POST, "/")
            .await
            .unwrap()
            .send()
            .await
            .unwrap_err();

        let expected = Error::UnsupportedApiVersion {
            version: API_VERSION,
            min,
        }
        .to_string();
        assert!(matches!(err, SendError::UnsupportedApiVersion(message) if message == expected));
    }

    #[tokio::test]
    async fn check_treats_a_missing_header_as_version_0() {
        let resp = server(0).post("/").await;
        assert_eq!(resp.status_code(), StatusCode::OK);
        assert!(resp.headers().contains_key(API_DEPRECATED_HEADER));

        let resp = server(1).post("/").await;
        assert_eq!(resp.status_code(), StatusCode::UPGRADE_REQUIRED);
    }

    #[tokio::test]
    async fn check_rejects_an_invalid_header() {
        let resp = server(0)
            .post("/")
            .add_header(API_VERSION_HEADER, "latest")
            .await;

        assert_eq!(resp.status_code(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn check_rejects_versions_below_the_minimum() {
        let resp = server(API_VERSION + 1)
            .post("/")
            .add_header(API_VERSION_HEADER, API_VERSION.to_string())
            .await;

        assert_eq!(resp.status_code(), StatusCode::UPGRADE_REQUIRED);
        assert!(resp.text().contains("upgrade RTF"));
    }

    #[tokio::test]
    async fn check_flags_versions_below_current_as_deprecated() {
        let resp = server(0)
            .post("/")
            .add_header(API_VERSION_HEADER, (API_VERSION - 1).to_string())
            .await;

        assert_eq!(resp.status_code(), StatusCode::OK);
        assert!(resp.headers().contains_key(API_DEPRECATED_HEADER));
    }

    #[tokio::test]
    async fn check_accepts_the_current_version() {
        let resp = server(API_VERSION)
            .post("/")
            .add_header(API_VERSION_HEADER, API_VERSION.to_string())
            .await;

        assert_eq!(resp.status_code(), StatusCode::OK);
        assert!(!resp.headers().contains_key(API_DEPRECATED_HEADER));
    }

    #[tokio::test]
    async fn check_is_skipped_for_cors_preflights() {
        let resp = server(API_VERSION).method(Method::OPTIONS, "/").await;

        assert_ne!(resp.status_code(), StatusCode::UPGRADE_REQUIRED);
    }

    mod routes {
        use super::*;
        use crate::test_helpers::TestServerState;

        #[cfg_attr(not(feature = "db_tests"), ignore)]
        #[tokio::test]
        async fn version_is_checked_on_api_routes() {
            let tss = TestServerState::new();

            let resp = tss
                .test_server
                .get("/whoami")
                .add_header(API_VERSION_HEADER, "latest")
                .await;

            assert_eq!(resp.status_code(), StatusCode::BAD_REQUEST);
        }

        #[cfg_attr(not(feature = "db_tests"), ignore)]
        #[tokio::test]
        async fn version_is_checked_on_graphql_operations() {
            let tss = TestServerState::new();

            let resp = tss
                .test_server
                .post("/graphql")
                .add_header(API_VERSION_HEADER, "latest")
                .await;

            assert_eq!(resp.status_code(), StatusCode::BAD_REQUEST);
        }

        #[cfg_attr(not(feature = "db_tests"), ignore)]
        #[tokio::test]
        async fn version_is_not_checked_on_the_sandbox_page() {
            let tss = TestServerState::new();

            let resp = tss
                .test_server
                .get("/graphql")
                .add_header(API_VERSION_HEADER, "latest")
                .await;

            assert_eq!(resp.status_code(), StatusCode::OK);
            assert!(
                resp.text()
                    .contains(&format!("'{API_VERSION_HEADER}': '{API_VERSION}'"))
            );
        }

        #[cfg_attr(not(feature = "db_tests"), ignore)]
        #[tokio::test]
        async fn version_is_not_checked_on_health() {
            let tss = TestServerState::new();

            let resp = tss
                .test_server
                .get("/health")
                .add_header(API_VERSION_HEADER, "latest")
                .await;

            assert_eq!(resp.status_code(), StatusCode::OK);
        }
    }
}
