use assert_cmd::cargo::cargo_bin_cmd;
use predicates::str::contains;
use serde_json::Value;

#[ignore = "requires a valid GitHub API Token"]
#[test]
fn pretty_formats_config_files() {
    let test_plan_dir = "github-config-files";

    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .arg("expand-executions")
        .arg(format!(
            "resources/test-plans/valid/{test_plan_dir}/test-plan.yaml"
        ))
        .assert();

    let executions_json_str = std::fs::read_to_string(format!(
        "resources/test-plans/valid/{test_plan_dir}/executions.json"
    ))
    .expect("unable to load executions.json");
    let expected_json: Value = serde_json::from_str(&executions_json_str).unwrap();

    res.stdout(contains(
        serde_json::to_string_pretty(&expected_json).unwrap(),
    ));
}

#[test]
fn pretty_formats_file() {
    let test_plan_dir = "github-file";

    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .arg("expand-executions")
        .arg(format!(
            "resources/test-plans/valid/{test_plan_dir}/test-plan.yaml"
        ))
        .assert();

    let executions_json_str = std::fs::read_to_string(format!(
        "resources/test-plans/valid/{test_plan_dir}/executions.json"
    ))
    .expect("unable to load executions.json");
    let expected_json: Value = serde_json::from_str(&executions_json_str).unwrap();

    res.stdout(contains(
        serde_json::to_string_pretty(&expected_json).unwrap(),
    ));
}
