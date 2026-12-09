//! Execute GraphQL operations against the orchestrator's GraphQL API, along with an Apollo Sandbox
//! page for exploring it.
use crate::{Error, Result, state::ServerState};
use async_graphql::http::receive_json;
use axum::{Json, body::Bytes, extract::State, http::HeaderMap, response::Html};
use rtf_orchestrator_shared::http::{API_VERSION, API_VERSION_HEADER};

pub async fn handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<async_graphql::Response>> {
    let mut req = receive_json(&*body).await?;

    req.parsed_query()
        .map_err(|e| Error::InvalidOperation { reason: e.message })?;

    let req = req
        .data(state.user_classifier.clone())
        .data(state.eq_state.clone())
        .data(headers);

    Ok(Json(state.graphql_schema.execute(req).await))
}

pub async fn graphiql() -> Html<String> {
    Html(
        SANDBOX_HTML
            .replace("{API_VERSION_HEADER}", API_VERSION_HEADER)
            .replace("{API_VERSION}", &API_VERSION.to_string()),
    )
}

const SANDBOX_HTML: &str = r#"<!DOCTYPE html>
<html>
<head><style>body{margin:0}#sandbox{height:100vh;width:100%}</style></head>
<body>
<div id="sandbox"></div>
<script src="https://embeddable-sandbox.cdn.apollographql.com/_latest/embeddable-sandbox.umd.production.min.js"></script>
<script>
  new window.EmbeddedSandbox({
    initialEndpoint: window.location.origin + window.location.pathname,
    target: '#sandbox',
    initialState: {
      pollForSchemaUpdates: false,
      document: `query WhoAmI {\n  user {\n    email\n    kind\n  }\n}`
    },
    handleRequest: (endpointUrl, options) =>
      fetch(endpointUrl, {
        ...options,
        headers: { ...options.headers, '{API_VERSION_HEADER}': '{API_VERSION}' },
        credentials: 'same-origin',
      }),
  });
</script>
</body>
</html>"#;

#[cfg(test)]
mod tests {
    use crate::{iap_identity::IAP_USER_EMAIL_HEADER, test_helpers::TestServerState};
    use reqwest::StatusCode;
    use serde_json::{Value, json};
    use simple_test_case::test_case;

    const ADMIN_EMAIL: &str = "admin@test.com";
    const USER_EMAIL: &str = "user@test.com";

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_returns_400_for_malformed_request() {
        let tss = TestServerState::new();

        let resp = tss
            .test_server
            .post("/graphql")
            .json(&json!({ "not_a_query": "query {" }))
            .await;

        resp.assert_status(StatusCode::BAD_REQUEST);
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn handler_returns_400_for_unparsable_operation() {
        let tss = TestServerState::new();

        let resp = tss
            .test_server
            .post("/graphql")
            .json(&json!({ "query": "query {" }))
            .await;

        resp.assert_status(StatusCode::BAD_REQUEST);
    }

    #[test_case(None, json!({ "kind": "UNKNOWN", "email": null }); "unknown")]
    #[test_case(Some(USER_EMAIL), json!({ "kind": "USER", "email": USER_EMAIL }); "user")]
    #[test_case(Some(ADMIN_EMAIL), json!({ "kind": "ADMIN", "email": ADMIN_EMAIL }); "admin")]
    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn user_identifies_the_requesting_user(email: Option<&str>, expected: Value) {
        let tss = TestServerState::new_with_admins(&[ADMIN_EMAIL]);
        let req = tss
            .test_server
            .post("/graphql")
            .json(&json!({ "query": "query { user { kind email } }" }));

        let resp = match email {
            Some(email) => {
                req.add_header(
                    IAP_USER_EMAIL_HEADER,
                    format!("accounts.google.com:{email}"),
                )
                .await
            }
            None => req.await,
        };

        resp.assert_status_ok();
        resp.assert_json(&json!({ "data": { "user": expected } }));
    }
}
