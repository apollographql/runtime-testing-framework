use crate::status;
use jiff::{SignedDuration, Timestamp};
use rtf_orchestrator_shared::status::Status;
use std::array;

mod dashboard;
mod execution_detail;
mod known_test_plan_list;
mod run;
mod run_list;
mod test_plan_details;
mod test_plan_edit;
mod trigger_pause_banner;
mod viewer_badge;

pub use dashboard::DashboardView;
pub use execution_detail::ExecutionDetailView;
pub use known_test_plan_list::{KnownTestPlanListRow, KnownTestPlanListView, KnownTestPlanRowView};
pub use run::RunView;
pub use run_list::RunListView;
pub use test_plan_details::TestPlanDetailsView;
pub use test_plan_edit::{PoolOptionView, TestPlanEditView};
pub use trigger_pause_banner::TriggerPauseBanner;
pub use viewer_badge::ViewerBadge;

fn format_rfc3339(dt: Timestamp) -> String {
    format!("{dt:.0}")
}

/// Formats whole seconds as e.g. `1h 2m 5s`.
fn format_secs(secs: i64) -> String {
    format!("{:#}", SignedDuration::from_secs(secs))
}

fn format_initiator(initiator: String) -> String {
    let mut parts = initiator.splitn(4, ':');

    match array::from_fn(|_| parts.next()) {
        [Some("automation"), Some(_email), Some(org), Some(repo)] => {
            format!("automation:{org}:{repo}")
        }
        _ => initiator,
    }
}

#[derive(Debug)]
pub struct StatusView {
    pub label: String,
    pub class: &'static str,
}

impl From<Status> for StatusView {
    fn from(value: Status) -> Self {
        Self {
            label: value.to_string(),
            class: status::css_class(value),
        }
    }
}

fn exit_code_label(exit_code: Option<i32>) -> String {
    match exit_code {
        Some(code) => code.to_string(),
        None => "—".to_owned(),
    }
}

#[derive(Debug)]
struct Pagination {
    total: i64,
    limit: i64,
    offset: i64,
    n_rows: usize,
}

impl Pagination {
    fn has_prev(&self) -> bool {
        self.offset > 0
    }

    fn has_next(&self) -> bool {
        self.offset + (self.n_rows as i64) < self.total
    }

    fn prev_offset(&self) -> i64 {
        if self.n_rows == 0 && self.total > 0 {
            ((self.total - 1) / self.limit) * self.limit
        } else {
            (self.offset - self.limit).max(0)
        }
    }

    fn next_offset(&self) -> i64 {
        self.offset + self.limit
    }

    fn showing_range(&self) -> Option<String> {
        if self.n_rows == 0 {
            return None;
        }
        let last = self.offset + self.n_rows as i64;
        Some(format!("{}-{} of {}", self.offset + 1, last, self.total))
    }
}

#[cfg(test)]
mod tests {
    use super::{Pagination, exit_code_label, format_initiator, format_rfc3339, format_secs};
    use simple_test_case::test_case;

    #[test_case(0, "0s"; "zero")]
    #[test_case(65, "1m 5s"; "minutes and seconds")]
    #[test_case(3725, "1h 2m 5s"; "hours minutes and seconds")]
    #[test_case(90_000, "25h"; "hours are the largest unit")]
    #[test]
    fn format_secs_cases(secs: i64, expected: &str) {
        assert_eq!(format_secs(secs), expected);
    }

    #[test]
    fn format_rfc3339_truncates_to_seconds() {
        let ts = "2024-03-15T12:30:45.987654Z".parse().unwrap();

        assert_eq!(format_rfc3339(ts), "2024-03-15T12:30:45Z");
    }

    #[test_case(
        "automation:release-tooling-rtf@runtime-testing-framework.iam.gserviceaccount.com:ORG:REPO",
        "automation:ORG:REPO";
        "an automation initiator collapses to org and repo"
    )]
    #[test_case("someone@apollographql.com", "someone@apollographql.com"; "a bare email address is left unchanged")]
    #[test_case("unknown", "unknown"; "unknown is left unchanged")]
    #[test]
    fn format_initiator_cases(initiator: &str, expected: &str) {
        assert_eq!(format_initiator(initiator.to_owned()), expected);
    }

    #[test_case(Some(0), "0"; "an exit code renders as its number")]
    #[test_case(None, "—"; "no exit code renders as an em dash")]
    #[test]
    fn exit_code_label_cases(exit_code: Option<i32>, expected: &str) {
        assert_eq!(exit_code_label(exit_code), expected);
    }

    #[test_case(20, 137, 20, 0, true, false; "more rows remain and first page")]
    #[test_case(20, 20, 20, 0, false, false; "last full page")]
    #[test_case(0, 15, 20, 40, false, true; "offset landed past the end")]
    #[test]
    fn has_next_and_has_prev(
        n_rows: usize,
        total: i64,
        limit: i64,
        offset: i64,
        expected_has_next: bool,
        expected_has_prev: bool,
    ) {
        let pagination = Pagination {
            total,
            limit,
            offset,
            n_rows,
        };
        assert_eq!(pagination.has_next(), expected_has_next);
        assert_eq!(pagination.has_prev(), expected_has_prev);
    }

    #[test_case(20, 137, 20, 40, 20; "steps back by limit normally")]
    // total=137, limit=20 -> last real page starts at offset 120 (rows 121-137).
    #[test_case(0, 137, 20, 500, 120; "jumps to the last real page when offset overshot")]
    #[test]
    fn prev_offset_cases(n_rows: usize, total: i64, limit: i64, offset: i64, expected: i64) {
        let pagination = Pagination {
            total,
            limit,
            offset,
            n_rows,
        };
        assert_eq!(pagination.prev_offset(), expected);
    }

    #[test]
    fn next_offset_steps_forward_by_limit() {
        let pagination = Pagination {
            total: 137,
            limit: 20,
            offset: 40,
            n_rows: 20,
        };
        assert_eq!(pagination.next_offset(), 60);
    }

    #[test_case(0, 0, 20, 0, None; "no matches at all")]
    #[test_case(0, 137, 20, 500, None; "offset landed past the end")]
    #[test_case(17, 137, 20, 120, Some("121-137 of 137"); "formats the current page")]
    #[test]
    fn showing_range_cases(
        n_rows: usize,
        total: i64,
        limit: i64,
        offset: i64,
        expected: Option<&str>,
    ) {
        let pagination = Pagination {
            total,
            limit,
            offset,
            n_rows,
        };
        assert_eq!(pagination.showing_range(), expected.map(str::to_owned));
    }
}
