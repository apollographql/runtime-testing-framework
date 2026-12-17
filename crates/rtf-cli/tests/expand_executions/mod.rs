use crate::common::{UNKNOWN_KEYS_IN_FIXTURE, assert_warns_on_unknown_keys};
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::str::contains;
use serde_json::Value;
use simple_test_case::test_case;

#[test]
fn is_executable() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd.arg("expand-executions").assert();

    res.stderr(contains("Usage: rtf expand-executions"));
}

#[test_case("command-from-spec"; "command from spec")]
#[test_case("compound-dimensions"; "compound dimensions")]
#[test_case("custom-matrix-variant-names"; "custom matrix variant names")]
#[test_case("deprecated-executions-format"; "deprecated executions format")]
#[test_case("deprecated-matrix-short-form"; "deprecated matrix short form")]
#[test_case("deprecated-values-aliases"; "deprecated values aliases")]
#[test_case("matrix-variables"; "matrix variables")]
#[test_case("sanity-check"; "sanity check")]
#[test_case("variable-overrides"; "variable overrides")]
#[test]
fn pretty_formats_correctly(test_plan_dir: &str) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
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

#[test_case("command-from-spec"; "command from spec")]
#[test_case("compound-dimensions"; "compound dimensions")]
#[test_case("custom-matrix-variant-names"; "custom matrix variant names")]
#[test_case("deprecated-executions-format"; "deprecated executions format")]
#[test_case("deprecated-matrix-short-form"; "deprecated matrix short form")]
#[test_case("matrix-variables"; "matrix variables")]
#[test_case("sanity-check"; "sanity check")]
#[test_case("variable-overrides"; "variable overrides")]
#[test]
fn compact_formats_correctly(test_plan_dir: &str) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("expand-executions")
        .arg(format!(
            "resources/test-plans/valid/{test_plan_dir}/test-plan.yaml"
        ))
        .arg("--compact")
        .assert();

    let executions_json_str = std::fs::read_to_string(format!(
        "resources/test-plans/valid/{test_plan_dir}/executions.json"
    ))
    .expect("unable to load executions.json");
    let expected_json: Value = serde_json::from_str(&executions_json_str).unwrap();

    res.stdout(contains(serde_json::to_string(&expected_json).unwrap()));
}

#[test]
fn duplicate_variant_names_fails() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("expand-executions")
        .arg("resources/test-plans/invalid/expand-executions/duplicate-variant-names.yaml")
        .arg("--compact")
        .assert();

    res.failure().stderr(contains(
        "The `executions.name_template` produced duplicate names: [\"foo\"]",
    ));
}

#[test]
fn deprecated_expand_matrix_outputs_variants_and_shows_warning() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear()
        .arg("expand-matrix")
        .arg("resources/test-plans/valid/sanity-check/test-plan.yaml")
        .assert()
        .success()
        .stderr(contains(
            "`rtf expand-matrix` is deprecated and will be removed in a future release; use `rtf expand-executions` instead",
        ));

    let output: Value = serde_json::from_slice(&res.get_output().stdout).unwrap();
    let expected: Value = serde_json::from_str(
        &std::fs::read_to_string("resources/test-plans/valid/sanity-check/executions.json")
            .unwrap(),
    )
    .unwrap();

    assert_eq!(output["variants"], expected["executions"]);
    assert!(output.get("executions").is_none());
}

#[test]
fn warns_on_unknown_keys() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let output = cmd
        .env_clear()
        .arg("expand-executions")
        .arg("resources/test-plans/valid/unknown-keys/test-plan.yaml")
        .assert()
        .success();

    assert_warns_on_unknown_keys(output.get_output(), UNKNOWN_KEYS_IN_FIXTURE);
}
