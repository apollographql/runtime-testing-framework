use crate::state::UserType;
use async_graphql::{Enum, SimpleObject};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Enum)]
pub enum UserKind {
    Admin,
    User,
    Automation,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, SimpleObject)]
pub struct AutomationSource {
    pub org: String,
    pub repo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, SimpleObject)]
pub struct User {
    pub kind: UserKind,
    pub email: Option<String>,
    pub automation: Option<AutomationSource>,
}

impl From<UserType> for User {
    fn from(user: UserType) -> Self {
        let (kind, email, automation) = match user {
            UserType::Admin(email) => (UserKind::Admin, Some(email), None),
            UserType::User(email) => (UserKind::User, Some(email), None),
            UserType::Automation { email, org, repo } => (
                UserKind::Automation,
                Some(email),
                Some(AutomationSource { org, repo }),
            ),
            UserType::Unknown => (UserKind::Unknown, None, None),
        };

        Self {
            kind,
            email,
            automation,
        }
    }
}
