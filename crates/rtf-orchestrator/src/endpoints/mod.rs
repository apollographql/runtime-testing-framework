//! Request handlers for the orchestrator axum server
use crate::{
    Error,
    state::{ServerState, UserType},
};
use axum::{
    body::Body,
    extract::FromRequestParts,
    http::{HeaderValue, Method, Request, request::Parts},
    middleware::Next,
    response::Response,
};
use axum_extra::{
    TypedHeader,
    headers::{Authorization, authorization::Bearer},
};
use rtf_orchestrator_shared::http::API_VERSION_HEADER;
use tracing::warn;
use uuid::Uuid;

pub mod admin;
pub mod cluster_summary;
pub mod event_queue_snapshot;
pub mod execution_artifacts;
pub mod execution_config;
pub mod execution_status;
pub mod generate_upload_urls;
pub mod graphql;
pub mod health;
pub mod known_test_plans;
pub mod list_runs;
pub mod run_status;
pub mod test_plan_details;
pub mod trigger;
pub mod whoami;

/// Axum extractor that only admits callers that `identify_user` resolves to
/// [UserType::Admin], rejecting everyone else with [Error::Unauthorized].
pub struct AdminUser(pub String);

impl FromRequestParts<ServerState> for AdminUser {
    type Rejection = Error;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &ServerState,
    ) -> Result<Self, Self::Rejection> {
        match state.user_classifier.identify_user(&parts.headers).await? {
            UserType::Admin(email) => Ok(Self(email)),
            UserType::User(_) | UserType::Automation { .. } | UserType::Unknown => {
                Err(Error::Unauthorized)
            }
        }
    }
}

/// Axum extractor that parses the `Authorization: Bearer <token>` header.
///
/// The extracted token should be validated against the per-execution token stored in the
/// database using [BearerToken::verify].
pub struct BearerToken(String);

impl BearerToken {
    pub fn verify(&self, expected: Uuid) -> crate::Result<()> {
        let provided: Uuid = self.0.parse().map_err(|_| {
            warn!("Provided bearer token is not a valid UUID, returning 403");
            Error::Unauthorized
        })?;
        if provided == expected {
            Ok(())
        } else {
            Err(Error::Unauthorized)
        }
    }
}

impl<S> FromRequestParts<S> for BearerToken
where
    S: Send + Sync,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let TypedHeader(Authorization(bearer)) =
            TypedHeader::<Authorization<Bearer>>::from_request_parts(parts, state)
                .await
                .map_err(|err| {
                    warn!(%err, "Failed to parse bearer token, returning 403");
                    Error::Unauthorized
                })?;

        Ok(Self(bearer.token().to_owned()))
    }
}

pub(crate) async fn cors(req: Request<Body>, next: Next) -> Response {
    let set_allowed_methods = req.method() == Method::OPTIONS;

    let mut resp = next.run(req).await;
    resp.headers_mut()
        .insert("Access-Control-Allow-Origin", HeaderValue::from_static("*"));
    let allowed_headers = HeaderValue::try_from(format!("Content-Type, {API_VERSION_HEADER}"))
        .expect("header names are valid header values");
    resp.headers_mut()
        .insert("Access-Control-Allow-Headers", allowed_headers);

    if set_allowed_methods {
        resp.headers_mut().insert(
            "Access-Control-Allow-Methods",
            HeaderValue::from_static("POST, OPTIONS"),
        );
    }

    resp
}
