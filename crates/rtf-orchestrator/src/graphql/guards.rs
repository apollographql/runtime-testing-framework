use crate::{
    Error,
    state::{UserClassifier, UserType},
};
use async_graphql::{Context, ErrorExtensions, Guard, Result};
use axum::http::HeaderMap;

/// Allows only admins to resolve the guarded field.
pub struct AdminGuard;

impl Guard for AdminGuard {
    async fn check(&self, ctx: &Context<'_>) -> Result<()> {
        let user = ctx
            .data::<UserClassifier>()?
            .identify_user(ctx.data::<HeaderMap>()?)
            .await
            .map_err(|e| e.to_string())?;

        require_admin(&user)
    }
}

fn require_admin(user: &UserType) -> Result<()> {
    match user {
        UserType::Admin(_) => Ok(()),
        UserType::User(_) | UserType::Automation { .. } | UserType::Unknown => {
            Err(Error::AdminOnly
                .to_string()
                .extend_with(|_, e| e.set("code", "FORBIDDEN")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    #[test_case(UserType::User("user@test.com".into()); "user")]
    #[test_case(UserType::Automation {
        email: "bot@test.com".into(),
        org: "org".into(),
        repo: "repo".into(),
    }; "automation")]
    #[test_case(UserType::Unknown; "unknown")]
    #[test]
    fn require_admin_rejects_non_admins(user: UserType) {
        let err = require_admin(&user).unwrap_err();

        assert_eq!(err.message, "only admins can do this");
        assert_eq!(
            err.extensions.and_then(|e| e.get("code").cloned()),
            Some(async_graphql::Value::from("FORBIDDEN"))
        );
    }

    #[test]
    fn require_admin_accepts_admins() {
        let res = require_admin(&UserType::Admin("admin@test.com".into()));

        assert!(res.is_ok(), "expected Ok, got {res:?}");
    }
}
