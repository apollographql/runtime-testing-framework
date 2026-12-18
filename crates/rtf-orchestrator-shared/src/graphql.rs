//! GraphQL operations against the Orchestrator.
//!
//! Each operation is a `.graphql` file in `resources/queries/`, checked at compile time against the
//! Orchestrator's checked-in schema. The Orchestrator's own tests keep that schema up to date, so a
//! schema change that breaks an operation here fails to build.
use crate::http::{Auth, OrchestratorHttp, RequestError, SendError};
use graphql_client::{GraphQLQuery, Response};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use thiserror::Error;

// graphql_client only tells cargo about the query files, so without this a schema change would
// not recheck the operations against it.
const _: &str = include_str!("../../rtf-orchestrator/resources/schema.graphql");

/// The schema's `DateTime` scalar, as the generated types refer to it.
type DateTime = jiff::Timestamp;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../rtf-orchestrator/resources/schema.graphql",
    query_path = "resources/queries/current_trigger_acceptance.graphql",
    response_derives = "Debug, Clone, PartialEq, Eq"
)]
pub struct CurrentTriggerAcceptance;

pub use current_trigger_acceptance::CurrentTriggerAcceptanceTriggerAcceptance as TriggerAcceptance;

/// Errors from running a GraphQL operation against the Orchestrator.
#[derive(Debug, Error)]
pub enum GraphQlError<E> {
    #[error(transparent)]
    Request(#[from] RequestError<E>),

    #[error(transparent)]
    Send(#[from] SendError),

    /// The Orchestrator rejected the request before running it, e.g. it could not be parsed.
    #[error("orchestrator returned {status}: {message}")]
    Status { status: StatusCode, message: String },

    #[error(
        "orchestrator returned GraphQL errors: {}",
        .errors.iter().map(|e| e.message.as_str()).collect::<Vec<_>>().join("; ")
    )]
    Errors { errors: Vec<graphql_client::Error> },

    #[error("orchestrator returned no GraphQL data")]
    NoData,

    #[error(transparent)]
    Http(#[from] reqwest::Error),
}

impl<A: Auth> OrchestratorHttp<A> {
    /// Run the operation `Q` against the Orchestrator's `/graphql` endpoint.
    pub async fn graphql<Q: GraphQLQuery>(
        &self,
        variables: Q::Variables,
    ) -> Result<Q::ResponseData, GraphQlError<A::Error>> {
        let response = self
            .request(Method::POST, &["graphql"])
            .await?
            .map(|b| b.json(&Q::build_query(variables)))
            .send()
            .await?;
        let status = response.status();

        if !status.is_success() {
            return Err(GraphQlError::Status {
                status,
                message: error_message(response).await,
            });
        }

        data_or_errors(response.json().await?)
    }
}

/// Any error fails the whole operation, even alongside partial data, so callers never act on an
/// incomplete result.
fn data_or_errors<T, E>(response: Response<T>) -> Result<T, GraphQlError<E>> {
    match response.errors {
        Some(errors) if !errors.is_empty() => Err(GraphQlError::Errors { errors }),
        _ => response.data.ok_or(GraphQlError::NoData),
    }
}

async fn error_message(response: reqwest::Response) -> String {
    #[derive(Deserialize)]
    struct ErrorBody {
        message: String,
    }

    let status = response.status();

    response
        .json::<ErrorBody>()
        .await
        .map(|body| body.message)
        .unwrap_or_else(|_| status.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::convert::Infallible;

    fn parse(body: &str) -> Result<u32, GraphQlError<Infallible>> {
        data_or_errors(serde_json::from_str(body).unwrap())
    }

    #[test]
    fn data_or_errors_returns_the_data() {
        assert_eq!(parse(r#"{ "data": 1 }"#).unwrap(), 1);
    }

    #[test]
    fn data_or_errors_fails_on_errors_even_with_data() {
        let err = parse(r#"{ "data": 1, "errors": [{ "message": "boom" }] }"#).unwrap_err();

        assert_eq!(
            err.to_string(),
            "orchestrator returned GraphQL errors: boom"
        );
    }

    #[test]
    fn data_or_errors_fails_without_data() {
        let err = parse(r#"{ "data": null }"#).unwrap_err();

        assert!(matches!(err, GraphQlError::NoData), "{err:?}");
    }

    #[test]
    fn data_or_errors_ignores_an_empty_errors_list() {
        assert_eq!(parse(r#"{ "data": 1, "errors": [] }"#).unwrap(), 1);
    }

    #[test]
    fn current_trigger_acceptance_parses_the_orchestrator_response() {
        let data: current_trigger_acceptance::ResponseData = serde_json::from_str(
            r#"{ "triggerAcceptance": {
                "accepting": false,
                "reason": "maintenance",
                "changedBy": "admin@test.com",
                "changedAt": "2026-12-18T10:00:00Z"
            } }"#,
        )
        .unwrap();

        assert_eq!(
            data.trigger_acceptance,
            TriggerAcceptance {
                accepting: false,
                reason: Some("maintenance".into()),
                changed_by: Some("admin@test.com".into()),
                changed_at: Some("2026-12-18T10:00:00Z".parse().unwrap()),
            }
        );
    }
}
