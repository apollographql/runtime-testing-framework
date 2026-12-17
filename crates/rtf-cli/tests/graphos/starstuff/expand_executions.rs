use assert_cmd::cargo::cargo_bin_cmd;
use predicates::str::contains;
use serde_json::Value;

#[test]
fn pretty_offline_license() {
    let test_plan_dir = "graphos-offline-license";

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
