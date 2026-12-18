use crate::{
    endpoints::{render_body, to_response},
    orchestrator::{Client, OrchestratorClient},
    templates::TriggerPauseBannerTemplate,
    view::TriggerPauseBanner,
};
use axum::response::Response;
use reqwest::StatusCode;
use tracing::error;

pub async fn handler<C: Client>(OrchestratorClient(client): OrchestratorClient<C>) -> Response {
    // A failed fetch hides the banner rather than breaking every page; the trigger itself still
    // reports a pause.
    let banner = match client.trigger_acceptance().await {
        Ok(acceptance) => TriggerPauseBanner::for_acceptance(acceptance),
        Err(error) => {
            error!(%error, "failed to fetch whether new test runs are paused");
            None
        }
    };

    to_response(render_body(
        StatusCode::OK,
        TriggerPauseBannerTemplate { banner },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{endpoints::body_text, orchestrator::mocks::MockClient};
    use rtf_orchestrator_shared::{graphql::TriggerAcceptance, status::Status};
    use uuid::Uuid;

    fn client() -> MockClient {
        MockClient::with_test_run(Uuid::from_u128(1), Uuid::from_u128(2), Status::Running)
    }

    #[tokio::test]
    async fn handler_renders_nothing_while_accepting() {
        let resp = handler(OrchestratorClient(client())).await;

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_text(resp).await.trim(), "");
    }

    #[tokio::test]
    async fn handler_renders_nothing_when_the_fetch_fails() {
        let resp = handler(OrchestratorClient(
            client().with_failing_trigger_acceptance(),
        ))
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_text(resp).await.trim(), "");
    }

    #[tokio::test]
    async fn handler_renders_the_banner_while_paused() {
        let resp = handler(OrchestratorClient(client().with_trigger_acceptance(
            TriggerAcceptance {
                accepting: false,
                reason: Some("maintenance".into()),
                changed_by: None,
                changed_at: None,
            },
        )))
        .await;

        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            body_text(resp)
                .await
                .contains("New test runs are paused: maintenance"),
        );
    }
}
