use crate::view::{
    KnownTestPlanRowView, RunListView, TestPlanDetailsView, TestPlanEditView, ViewerBadge,
};
use askama::Template;
// This isn't used explicitly anywhere in this file but we need to have it in scope in order to be
// able to derive Template on TestPlanDetailTemplate as we match on the different variants of
// ManifestEntry inside of the HTML template.
use rtf_orchestrator_shared::test_plan_details::ManifestEntry;

#[derive(Debug, Template)]
#[template(
    path = "test_plan_detail.html",
    blocks = ["warnings", "plan_header", "overview", "trigger_form", "runs"]
)]
pub struct TestPlanDetailTemplate {
    pub plan: KnownTestPlanRowView,
    pub details: Option<TestPlanDetailsView>,
    pub details_error: Option<String>,
    pub runs: Option<RunListView>,
    pub runs_error: Option<String>,
    pub trigger_git_ref: String,
    pub days_back: u32,
    pub days: u32,
    pub trigger_variables: String,
    pub trigger_error: Option<String>,
    pub badge: Option<ViewerBadge>,
    pub can_trigger: bool,
    pub edit: Option<TestPlanEditView>,
}

impl TestPlanDetailTemplate {
    /// Falls back to `HEAD` when details failed to load.
    pub fn github_url(&self) -> &str {
        self.details
            .as_ref()
            .map_or(&self.plan.github_url, |d| &d.github_url)
    }

    pub fn write_access_label(&self) -> &'static str {
        match self.plan.allow_k8s_write {
            Some(true) => "Enabled",
            Some(false) => "Disabled",
            None => "Pool default",
        }
    }
}

#[derive(Debug, Template)]
#[template(path = "test_plan_not_found.html")]
pub struct TestPlanNotFoundTemplate {
    pub uuid: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        orchestrator::mocks,
        preview::{self, OWNER_EMAIL, user},
        render_fragment,
    };
    use chrono::{TimeZone, Utc};
    use rtf_orchestrator_shared::{status::Status, summary::TestRunListResponse};
    use simple_test_case::test_case;
    use std::{env, fs};
    use uuid::Uuid;

    fn details_failed() -> TestPlanDetailTemplate {
        TestPlanDetailTemplate {
            details: None,
            details_error: Some("Could not load details for this test plan.".to_owned()),
            ..preview::test_plan_detail()
        }
    }

    #[test]
    fn github_url_uses_the_resolved_sha_when_details_loaded() {
        assert_eq!(
            preview::test_plan_detail().github_url(),
            "https://github.com/apollographql/runtime-testing-framework/blob/abc1234def5678/test-plans/example.yaml",
        );
    }

    #[test]
    fn github_url_falls_back_to_head_without_details() {
        assert_eq!(
            details_failed().github_url(),
            "https://github.com/apollographql/runtime-testing-framework/blob/HEAD/test-plans/example.yaml",
        );
    }

    #[test_case(None, "Pool default"; "unset defers to the pool")]
    #[test_case(Some(true), "Enabled"; "explicitly enabled")]
    #[test_case(Some(false), "Disabled"; "explicitly disabled")]
    #[test]
    fn write_access_label_reflects_the_plans_override(
        allow_k8s_write: Option<bool>,
        expected: &str,
    ) {
        let mut t = preview::test_plan_detail();
        t.plan.allow_k8s_write = allow_k8s_write;

        assert_eq!(t.write_access_label(), expected);
    }

    /// The JS unit tests (tests/js/) load this fixture as the page data, so they exercise exactly
    /// what the server sends. Run with `UPDATE_JS_FIXTURES=1` to regenerate it after a change.
    #[test]
    fn js_data_matches_the_js_test_fixture() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/js/fixtures/test-plan-details.json"
        );
        let t = preview::test_plan_detail();
        let details = t.details.as_ref().expect("preview has details");
        let actual = format!(
            "{}\n",
            serde_json::to_string_pretty(&details.js_data()).unwrap()
        );

        if env::var_os("UPDATE_JS_FIXTURES").is_some() {
            fs::write(path, &actual).unwrap();
        }

        let expected = fs::read_to_string(path).unwrap_or_default();

        assert_eq!(
            actual, expected,
            "page data no longer matches {path}: rerun with UPDATE_JS_FIXTURES=1 and check the JS tests still pass"
        );
    }

    #[test]
    fn plan_header_snapshot() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail().as_plan_header()
        ));
    }

    #[test]
    fn plan_header_snapshot_as_owner() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail_for_user(user(OWNER_EMAIL)).as_plan_header()
        ));
    }

    #[test]
    fn plan_header_snapshot_with_edit_error() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail_edit_error().as_plan_header()
        ));
    }

    #[test]
    fn plan_header_snapshot_without_details() {
        insta::assert_snapshot!(render_fragment!(details_failed().as_plan_header()));
    }

    #[test]
    fn overview_snapshot_docker_compose() {
        insta::assert_snapshot!(render_fragment!(preview::test_plan_detail().as_overview()));
    }

    #[test]
    fn overview_snapshot_k8s() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail_k8s().as_overview()
        ));
    }

    #[test]
    fn warnings_snapshot_unknown_keys() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail_unknown_keys().as_warnings()
        ));
    }

    #[test]
    fn overview_snapshot_details_failed() {
        insta::assert_snapshot!(render_fragment!(details_failed().as_overview()));
    }

    #[test]
    fn trigger_form_snapshot() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail().as_trigger_form()
        ));
    }

    #[test]
    fn trigger_form_snapshot_with_error_and_variables() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail_trigger_error().as_trigger_form()
        ));
    }

    #[test]
    fn trigger_form_snapshot_restricted() {
        insta::assert_snapshot!(render_fragment!(
            preview::test_plan_detail_for_user(user("foo@bar.com")).as_trigger_form()
        ));
    }

    #[test]
    fn trigger_form_is_omitted_without_details() {
        let body = details_failed().as_trigger_form().render().unwrap();
        assert!(body.trim().is_empty(), "got: {body}");
    }

    #[test]
    fn runs_snapshot() {
        let uuid = Uuid::from_u128(10);
        let started_at = Utc.with_ymd_and_hms(2024, 3, 15, 12, 0, 0).unwrap();
        let response = TestRunListResponse {
            runs: vec![rtf_orchestrator_shared::summary::TestRunSummary {
                started_at,
                updated_at: started_at,
                ..mocks::sample_summary(Uuid::from_u128(1), Uuid::from_u128(2), Status::Successful)
            }],
            total: 1,
        };
        let t = TestPlanDetailTemplate {
            runs: Some(RunListView::for_known_test_plan(response, 20, 0, uuid)),
            ..preview::test_plan_detail()
        };
        insta::assert_snapshot!(render_fragment!(t.as_runs()));
    }

    #[test]
    fn runs_snapshot_runs_failed() {
        let t = TestPlanDetailTemplate {
            runs: None,
            runs_error: Some("Could not load recent runs for this test plan.".to_owned()),
            ..preview::test_plan_detail()
        };
        insta::assert_snapshot!(render_fragment!(t.as_runs()));
    }
}
