use crate::{
    conn, db,
    graphql::{guards::AdminGuard, trigger_acceptance::TriggerAcceptance},
    iap_identity::extract_authenticated_user_email,
};
use async_graphql::{Context, Object, Result};
use axum::http::HeaderMap;
use tracing::info;

pub struct MutationRoot;

#[Object]
impl MutationRoot {
    /// Pause or resume new trigger requests. Setting the state it already has records a new
    /// change.
    #[graphql(guard = "AdminGuard")]
    async fn set_trigger_acceptance(
        &self,
        ctx: &Context<'_>,
        accepting: bool,
        reason: Option<String>,
    ) -> Result<TriggerAcceptance> {
        // AdminGuard has already identified an admin, so the IAP header is present.
        let email = extract_authenticated_user_email(ctx.data::<HeaderMap>()?)
            .ok_or("no authenticated user")?;

        let change = db::TriggerAcceptance::set(accepting, reason.clone(), &email, conn!()).await?;
        info!(accepting, ?reason, admin = %email, "Trigger acceptance changed");

        Ok(change.into())
    }
}

#[cfg(test)]
mod tests {
    use crate::{conn, iap_identity::IAP_USER_EMAIL_HEADER, test_helpers::TestServerState};
    use axum_test::TestResponse;
    use serde_json::json;
    use simple_test_case::test_case;
    use uuid::Uuid;

    const ADMIN_EMAIL: &str = "admin@test.com";

    // Always accepting: true, because tests that trigger runs share this DB and run in parallel.
    async fn set_acceptance(email: Option<&str>, reason: &str) -> TestResponse {
        let tss = TestServerState::new_with_admins(&[ADMIN_EMAIL]);
        let req = tss.test_server.post("/graphql").json(&json!({
            "query": "mutation($reason: String) { \
                setTriggerAcceptance(accepting: true, reason: $reason) { \
                    accepting reason changedBy \
                } \
            }",
            "variables": { "reason": reason },
        }));

        match email {
            Some(email) => {
                req.add_header(
                    IAP_USER_EMAIL_HEADER,
                    format!("accounts.google.com:{email}"),
                )
                .await
            }
            None => req.await,
        }
    }

    // Other tests commit changes in parallel, so the latest change may not be this test's.
    async fn changes_with_reason(reason: &str) -> anyhow::Result<i64> {
        let (count,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM trigger_acceptance_change WHERE reason = $1;")
                .bind(reason)
                .fetch_one(conn!())
                .await?;

        Ok(count)
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn set_trigger_acceptance_records_the_admin() -> anyhow::Result<()> {
        let reason = Uuid::new_v4().to_string();

        let resp = set_acceptance(Some(ADMIN_EMAIL), &reason).await;

        resp.assert_status_ok();
        resp.assert_json(&json!({
            "data": {
                "setTriggerAcceptance": {
                    "accepting": true,
                    "reason": reason,
                    "changedBy": ADMIN_EMAIL,
                }
            }
        }));
        assert_eq!(changes_with_reason(&reason).await?, 1);

        Ok(())
    }

    #[test_case(Some("user@test.com"); "user")]
    #[test_case(None; "unknown")]
    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn set_trigger_acceptance_rejects_non_admins(email: Option<&str>) -> anyhow::Result<()> {
        let reason = Uuid::new_v4().to_string();

        let resp = set_acceptance(email, &reason).await;

        resp.assert_status_ok();
        let body: serde_json::Value = resp.json();
        assert_eq!(body["data"], serde_json::Value::Null);
        assert_eq!(body["errors"][0]["extensions"]["code"], "FORBIDDEN");
        assert_eq!(changes_with_reason(&reason).await?, 0);

        Ok(())
    }
}
