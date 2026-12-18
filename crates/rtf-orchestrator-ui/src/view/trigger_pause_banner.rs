use crate::view::format_rfc3339;
use rtf_orchestrator_shared::graphql::TriggerAcceptance;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerPauseBanner {
    pub text: String,
}

impl TriggerPauseBanner {
    /// `None` while new test runs are accepted, so no banner is shown.
    pub fn for_acceptance(acceptance: TriggerAcceptance) -> Option<Self> {
        if acceptance.accepting {
            return None;
        }

        let mut text = "New test runs are paused".to_owned();
        if let Some(reason) = acceptance.reason {
            text.push_str(&format!(": {reason}"));
        }
        if let (Some(by), Some(at)) = (acceptance.changed_by, acceptance.changed_at) {
            text.push_str(&format!(" (by {by} at {})", format_rfc3339(at)));
        }

        Some(Self { text })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simple_test_case::test_case;

    fn acceptance(accepting: bool, reason: Option<&str>) -> TriggerAcceptance {
        TriggerAcceptance {
            accepting,
            reason: reason.map(Into::into),
            changed_by: Some("admin@test.com".into()),
            changed_at: Some("2026-12-18T10:00:00Z".parse().unwrap()),
        }
    }

    #[test]
    fn for_acceptance_has_no_banner_while_accepting() {
        assert_eq!(
            TriggerPauseBanner::for_acceptance(acceptance(true, None)),
            None
        );
    }

    #[test_case(
        Some("maintenance"),
        "New test runs are paused: maintenance (by admin@test.com at 2026-12-18T10:00:00Z)";
        "with a reason"
    )]
    #[test_case(
        None,
        "New test runs are paused (by admin@test.com at 2026-12-18T10:00:00Z)";
        "without a reason"
    )]
    #[test]
    fn for_acceptance_describes_the_pause(reason: Option<&str>, expected: &str) {
        let banner = TriggerPauseBanner::for_acceptance(acceptance(false, reason)).unwrap();

        assert_eq!(banner.text, expected);
    }
}
