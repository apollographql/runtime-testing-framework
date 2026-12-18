use crate::db;
use async_graphql::SimpleObject;
use rtf_orchestrator_shared::timestamp::GqlTimestamp;

/// Whether the Orchestrator is accepting new trigger requests. Admins can still trigger while it
/// isn't.
#[derive(Debug, Clone, PartialEq, Eq, SimpleObject)]
pub struct TriggerAcceptance {
    pub accepting: bool,
    pub reason: Option<String>,
    pub changed_by: Option<String>,
    pub changed_at: Option<GqlTimestamp>,
}

impl From<db::TriggerAcceptance> for TriggerAcceptance {
    fn from(ta: db::TriggerAcceptance) -> Self {
        Self {
            accepting: ta.accepting,
            reason: ta.reason,
            changed_by: ta.changed_by,
            changed_at: ta.changed_at.map(Into::into),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_accepting_with_no_change_recorded() {
        assert_eq!(
            TriggerAcceptance::from(db::TriggerAcceptance::default()),
            TriggerAcceptance {
                accepting: true,
                reason: None,
                changed_by: None,
                changed_at: None,
            }
        );
    }
}
