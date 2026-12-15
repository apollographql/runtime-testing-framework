use crate::view::RunView;
use askama::Template;

#[derive(Debug, Template)]
#[template(path = "run.html", blocks = ["warnings", "back_links", "cancel", "run"])]
pub struct RunTemplate {
    pub run: RunView,
}

#[derive(Debug, Template)]
#[template(path = "run_not_found.html")]
pub struct RunNotFoundTemplate {
    pub id: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{links::sample_config, render_fragment};
    use jiff::{SignedDuration, Timestamp};
    use rtf_orchestrator_shared::{
        status::{Status, StatusUpdate, as_warning},
        summary::{TestExecutionSummary, TestRunSummary},
    };
    use serde_json::json;
    use uuid::Uuid;

    fn fixed_now() -> Timestamp {
        "2024-03-15T12:30:00Z".parse::<Timestamp>().unwrap()
    }

    /// Has a test plan, trigger variables and an active execution filter.
    fn running_run() -> RunTemplate {
        let started = "2024-03-15T12:00:00Z".parse::<Timestamp>().unwrap();

        let run = TestRunSummary {
            id: Uuid::from_u128(1),
            test_plan_id: Some(Uuid::from_u128(2)),
            name: "nightly-smoke".to_owned(),
            pool: "default".to_owned(),
            trigger_variables: Some(json!({"foo": "bar", "baz": [1, 2, 3]})),
            current_status: Status::Running,
            initiated_by: "someone@apollographql.com".to_owned(),
            started_at: started,
            updated_at: started + SignedDuration::from_mins(5),
            status_history: vec![
                StatusUpdate {
                    status: Status::Running,
                    message: Some("run started".to_owned()),
                    updated_at: started + SignedDuration::from_mins(1),
                },
                StatusUpdate {
                    status: Status::Initialising,
                    message: Some(as_warning(
                        r#"Test plan org/repo/test-plan.yaml: Unknown or deprecated key "scenario.typo""#,
                    )),
                    updated_at: started,
                },
            ],
            executions: vec![
                TestExecutionSummary {
                    id: Uuid::from_u128(3),
                    name: "exec-ok".to_owned(),
                    current_status: Status::Successful,
                    exit_code: Some(0),
                    started_at: started,
                    updated_at: started + SignedDuration::from_mins(3),
                    completed_at: Some(started + SignedDuration::from_mins(3)),
                    ..Default::default()
                },
                TestExecutionSummary {
                    id: Uuid::from_u128(4),
                    name: "exec-broke".to_owned(),
                    current_status: Status::Failed,
                    exit_code: Some(1),
                    started_at: started,
                    updated_at: started + SignedDuration::from_mins(4),
                    completed_at: Some(started + SignedDuration::from_mins(4)),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        RunTemplate {
            run: RunView::new(run, fixed_now(), &sample_config(), "FAILED".to_owned()),
        }
    }

    fn terminal_run_without_test_plan() -> RunTemplate {
        let started = "2024-03-15T09:00:00Z".parse::<Timestamp>().unwrap();
        let completed = started + SignedDuration::from_mins(12);

        let run = TestRunSummary {
            id: Uuid::from_u128(1),
            test_plan_id: None,
            name: "release-check".to_owned(),
            pool: "alpha".to_owned(),
            current_status: Status::Successful,
            initiated_by: "someone@apollographql.com".to_owned(),
            started_at: started,
            updated_at: completed,
            completed_at: Some(completed),
            executions: vec![TestExecutionSummary {
                id: Uuid::from_u128(3),
                name: "exec-alpha".to_owned(),
                current_status: Status::Successful,
                exit_code: Some(0),
                started_at: started,
                updated_at: completed,
                completed_at: Some(completed),
                ..Default::default()
            }],
            ..Default::default()
        };

        RunTemplate {
            run: RunView::new(run, fixed_now(), &sample_config(), String::new()),
        }
    }

    #[test]
    fn warnings_snapshot() {
        insta::assert_snapshot!(render_fragment!(running_run().as_warnings()));
    }

    #[test]
    fn warnings_container_is_rendered_without_warnings() {
        // Only the empty `#warnings` element is expected here, which is invisible to users. It
        // must still exist so polling has a target to swap new warnings into (see run.html).
        let rendered = terminal_run_without_test_plan()
            .as_warnings()
            .render()
            .unwrap();

        assert!(rendered.contains(r#"id="warnings""#), "{rendered}");
    }

    #[test]
    fn back_links_snapshot_with_test_plan() {
        insta::assert_snapshot!(render_fragment!(running_run().as_back_links()));
    }

    #[test]
    fn back_links_snapshot_without_test_plan() {
        insta::assert_snapshot!(render_fragment!(
            terminal_run_without_test_plan().as_back_links()
        ));
    }

    #[test]
    fn run_snapshot_running_with_mixed_statuses_and_active_filter() {
        insta::assert_snapshot!(render_fragment!(running_run().as_run()));
    }

    #[test]
    fn run_snapshot_terminal_without_test_plan() {
        insta::assert_snapshot!(render_fragment!(terminal_run_without_test_plan().as_run()));
    }

    fn cancellable_run() -> RunTemplate {
        let mut t = running_run();
        t.run.can_cancel = true;
        t.run.cancel_error = Some("run is no longer in flight".to_owned());

        t
    }

    #[test]
    fn cancel_snapshot_cancellable_with_error() {
        insta::assert_snapshot!(render_fragment!(cancellable_run().as_cancel()));
    }

    #[test]
    fn cancel_block_is_empty_when_not_cancellable() {
        let rendered = running_run().as_cancel().render().unwrap();

        assert!(rendered.trim().is_empty(), "{rendered}");
    }

    #[test]
    fn run_snapshot_cancellable() {
        insta::assert_snapshot!(render_fragment!(cancellable_run().as_run()));
    }
}
