use crate::common::{
    assert_warns_on_unknown_keys, is_valid_test_plan, prepare_rtf_run,
    prepare_rtf_run_with_vars_file,
};
use assert_cmd::cargo::cargo_bin_cmd;
use assert_fs::prelude::*;
use predicates::{boolean::PredicateBooleanExt, str::contains};
use simple_test_case::test_case;

#[test]
fn is_executable() {
    let mut cmd = cargo_bin_cmd!("rtf");

    let res = cmd.arg("run").assert();

    res.stderr(contains(
        "the following required arguments were not provided:",
    ));
}

#[test]
fn basic_completes() {
    is_valid_test_plan("resources/test-plans/valid/sanity-check");
}

#[test]
fn backwards_compatible_variable_config() {
    is_valid_test_plan("resources/test-plans/valid/backwards-compatible-variable-config");
}

#[test]
fn matrix_completes() {
    is_valid_test_plan("resources/test-plans/valid/matrix-variables");
}

#[test]
fn command_from_spec_completes() {
    is_valid_test_plan("resources/test-plans/valid/command-from-spec");
}

#[test]
fn custom_provider_default_value_completes() {
    prepare_rtf_run("resources/test-plans/valid/custom-provider-default-value")
        .assert()
        .success()
        .stdout(contains("default custom provider text file"));
}

#[test]
fn custom_provider_templated_variable_completes() {
    prepare_rtf_run("resources/test-plans/valid/custom-provider-templated-variable")
        .assert()
        .success()
        .stdout(contains("scenario specified custom provider text file"));
}

#[test]
fn custom_provider_static_argument_completes() {
    prepare_rtf_run("resources/test-plans/valid/custom-provider-static-argument")
        .assert()
        .success()
        .stdout(contains("Project: my-test-project"));
}

#[test]
fn variables_override_works() {
    // default echo arg should be foo
    prepare_rtf_run("resources/test-plans/valid/variable-overrides")
        .assert()
        .success()
        .stdout(contains("foo"));

    // specifying as a command line variable should override
    prepare_rtf_run("resources/test-plans/valid/variable-overrides")
        .arg("--var")
        .arg("echo_me=bar")
        .assert()
        .success()
        .stdout(contains("bar"));

    // variables.json should override to baz
    prepare_rtf_run("resources/test-plans/valid/variable-overrides")
        .arg("--vars")
        .arg("resources/test-plans/valid/variable-overrides/variables.json")
        .assert()
        .success()
        .stdout(contains("baz"));
}

#[test]
fn variables_override_with_backwards_compatible_flag_works() {
    // default echo arg should be foo
    prepare_rtf_run("resources/test-plans/valid/variable-overrides")
        .assert()
        .success()
        .stdout(contains("foo"));

    // specifying as a command line variable should override
    prepare_rtf_run("resources/test-plans/valid/variable-overrides")
        .arg("--value")
        .arg("echo_me=bar")
        .assert()
        .success()
        .stdout(contains("bar"));

    // variables.json should override to baz
    prepare_rtf_run("resources/test-plans/valid/variable-overrides")
        .arg("--values")
        .arg("resources/test-plans/valid/variable-overrides/variables.json")
        .assert()
        .success()
        .stdout(contains("baz"));
}

#[test]
fn only_environment_setup_works() {
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--environment-up")
        .assert()
        .success()
        .stdout(contains("env-setup"))
        .stdout(contains("env-teardown").not())
        .stdout(contains("scenario").not());
}

#[test]
fn only_environment_teardown_works() {
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--environment-down")
        .assert()
        .success()
        .stdout(contains("env-setup").not())
        .stdout(contains("env-teardown"))
        .stdout(contains("scenario").not());
}

#[test]
fn only_scenario_works() {
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--scenario")
        .assert()
        .success()
        .stdout(contains("env-setup").not())
        .stdout(contains("env-teardown").not())
        .stdout(contains("scenario"));
}

#[test]
fn combining_run_target_flags_errors() {
    // up & down
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--environment-up")
        .arg("--environment-down")
        .assert()
        .failure();

    // up & scenario
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--environment-up")
        .arg("--scenario")
        .assert()
        .failure();

    // down & scenario
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--environment-down")
        .arg("--scenario")
        .assert()
        .failure();

    // all three
    prepare_rtf_run("resources/test-plans/valid/sanity-check")
        .arg("--environment-up")
        .arg("--environment-down")
        .arg("--scenario")
        .assert()
        .failure();
}

#[test]
fn regression_relative_path_from_variable() {
    // When using a variable from the test plan we should resolve relative to the directory
    // containing the test plan
    prepare_rtf_run("resources/test-plans/valid/regression-relative-path-from-template-variable")
        .assert()
        .success()
        .stdout(contains("from test plan dir"));

    // When using a variable from variables.json we should resolve relative to the directory
    // containing the variables file
    prepare_rtf_run("resources/test-plans/valid/regression-relative-path-from-template-variable")
        .arg("--vars")
        .arg("resources/test-plans/valid/regression-relative-path-from-template-variable/variables-dir/variables.json")
        .assert()
        .success()
        .stdout(contains("from variables.json dir"));

    // When using a command line variable we should resolve relative to the current working directory
    let mut cmd = prepare_rtf_run(
        "resources/test-plans/valid/regression-relative-path-from-template-variable",
    );
    let dir = cmd.child_path("cli-working-dir");

    cmd.current_dir(dir)
        .arg("--var")
        .arg("cat_path=cat-me.txt")
        .assert()
        .success()
        .stdout(contains("from cli working dir"));
}

#[test]
fn matrix_custom_variant_names_work() {
    let mut cmd = prepare_rtf_run("resources/test-plans/valid/custom-matrix-variant-names");
    cmd.assert().success();
    cmd.assert_path_exists("output/world!-mother");
    cmd.assert_path_exists("output/world!-father");
    cmd.assert_path_exists("output/sailor-mother");
    cmd.assert_path_exists("output/sailor-father");
}

#[test]
fn matrix_include_completes() {
    prepare_rtf_run("resources/test-plans/valid/matrix-include")
        .assert()
        .success()
        .stdout(contains("hello, world!"))
        .stdout(contains("hello, sailor"))
        .stdout(contains("hello, mother"))
        .stdout(contains("hello, father"))
        .stdout(contains("what a wonderful world!"))
        .stdout(contains("what a wonderful sailor"))
        .stdout(contains("what a wonderful mother"))
        .stdout(contains("what a wonderful father"));
}

#[test]
fn matrix_compound_override_replaces_the_whole_group() {
    prepare_rtf_run_with_vars_file(
        "resources/test-plans/valid/matrix-include",
        r#"{
            "include": [
                {"setup_subject": "fish", "scenario_subject": "chips"},
                {"setup_subject": "bread", "scenario_subject": "butter"}
            ]
        }"#,
    )
    .assert()
    .success()
    .stdout(contains("hello, fish"))
    .stdout(contains("hello, chips"))
    .stdout(contains("hello, bread"))
    .stdout(contains("hello, butter"))
    .stdout(contains("what a wonderful fish"))
    .stdout(contains("what a wonderful chips"))
    .stdout(contains("what a wonderful bread"))
    .stdout(contains("what a wonderful butter"));
}

#[test]
fn matrix_compound_override_removed_via_empty_array_frees_its_inner_variables() {
    prepare_rtf_run_with_vars_file(
        "resources/test-plans/valid/matrix-include",
        r#"{
            "include": [],
            "setup_subject": "beach",
            "scenario_subject": "towel"
        }"#,
    )
    .assert()
    .success()
    .stdout(contains("hello, beach"))
    .stdout(contains("hello, towel"))
    .stdout(contains("what a wonderful beach"))
    .stdout(contains("what a wonderful towel"));
}

#[test_case("setup-execution-fails", "Unable to execute the setup.sh command:"; "setup script execution fails")]
#[test_case("setup-file-provider-fails", "Unable to resolve and write frog-no.gif file: stream did not contain valid UTF-8"; "setup file provider fails")]
#[test_case("scenario-execution-fails", "Unable to execute the scenario.sh command:"; "scenario script execution fails")]
#[test_case("teardown-execution-fails", "Unable to execute the teardown.sh command:"; "teardown script execution fails")]
#[test]
fn execution_fails(test_plan_dir: &str, expected_err: &str) {
    prepare_rtf_run(&format!("resources/test-plans/invalid/run/{test_plan_dir}"))
        .assert()
        .failure()
        .stderr(contains(expected_err));
}

// Tests that the same Test Plan works correctly for non-execution based commands are found in the
// other integration test modules -- the parse error here is because we use a more restrictive
// environment enum when running.
#[test]
fn k8s_environments_dont_execute_locally() {
    prepare_rtf_run("resources/test-plans/valid/k8s-environment")
        .assert()
        .failure()
        .stderr(contains("Unable to parse test plan yaml:"));
}

#[test]
fn load_and_resolve_from_invalid_github_uri_fails() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("run")
        .arg("--github")
        .arg("not a valid github uri")
        .assert();

    res.failure().stderr(contains("invalid GitHub uri: \"not a valid github uri\" - GitHub uri must be in format ORG/REPO/PATH"));
}

#[test]
fn load_and_resolve_from_github_missing_token_fails() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("run")
        .arg("--github")
        .arg("org/repo/path")
        .assert();

    res.failure().stderr(contains("no GitHub client available"));
}

#[test]
fn from_command_writes_to_correct_providers_directory() {
    let mut cmd = prepare_rtf_run("resources/test-plans/valid/from-command-provider-dir");
    cmd.assert().success();

    cmd.list_files(); // Debug output to check the paths we ended up with

    // input.txt and generate-file.sh are coming from file providers that the from_command provider
    // is using to generate its output, so they should be in the namespaced directory for the
    // from_command provider
    cmd.assert_path_exists(
        "output/providers/scenario_providers/from_command_output_providers/input.txt",
    );
    cmd.assert_path_exists(
        "output/providers/scenario_providers/from_command_output_providers/generate-file.sh",
    );
    // from_command_output.txt is the output file so it should be in the namedspaced directory for
    // the command section containing the from_command provider. In this case, the scenario.
    cmd.assert_path_exists("output/providers/scenario_providers/from_command_output.txt");
}

#[test]
fn allowed_values_variable_completes() {
    // Test plan specifies env_type: "dev" which is in allowed_values ["dev", "staging", "prod"]
    prepare_rtf_run("resources/test-plans/valid/allowed-values-variable")
        .assert()
        .success()
        .stdout(contains("Environment: dev"));
}

#[test]
fn allowed_values_var_override_valid() {
    // Override with a valid allowed value via --var
    prepare_rtf_run("resources/test-plans/valid/allowed-values-variable")
        .arg("--var")
        .arg("env_type=prod")
        .assert()
        .success()
        .stdout(contains("Environment: prod"));
}

#[test]
fn allowed_values_var_override_invalid_fails() {
    // Override with an invalid value via --var should fail
    prepare_rtf_run("resources/test-plans/valid/allowed-values-variable")
        .arg("--var")
        .arg("env_type=invalid")
        .assert()
        .failure()
        .stderr(contains("Variable value not in allowed values"))
        .stderr(contains("variable 'env_type' has value 'invalid'"));
}

#[test]
fn allowed_values_vars_file_override_invalid_fails() {
    // Override with an invalid value via --vars file should fail
    prepare_rtf_run_with_vars_file(
        "resources/test-plans/valid/allowed-values-variable",
        r#"{"env_type": "invalid"}"#,
    )
    .assert()
    .failure()
    .stderr(contains("Variable value not in allowed values"))
    .stderr(contains("variable 'env_type' has value 'invalid'"));
}

#[test]
fn run_with_existing_outdir_fails() {
    let mut cmd = prepare_rtf_run("resources/test-plans/valid/sanity-check");
    let out_dir = cmd.child("output");
    out_dir.create_dir_all().unwrap();
    out_dir.child("existing.txt").write_str("content").unwrap();

    cmd.assert()
        .failure()
        .stderr(contains("already exists and is non-empty"));
}

#[test]
fn run_with_existing_outdir_and_force_succeeds() {
    let mut cmd = prepare_rtf_run("resources/test-plans/valid/sanity-check");
    let out_dir = cmd.child("output");
    out_dir.create_dir_all().unwrap();
    out_dir.child("existing.txt").write_str("content").unwrap();

    cmd.arg("--force").assert().success();
}

#[test]
fn check_errors_in_a_later_execution_fail_before_any_variant_executes() {
    prepare_rtf_run("resources/test-plans/invalid/run/matrix-later-variant-fails-check")
        .env("APOLLO_KEY", "dummy")
        .assert()
        .failure()
        .stderr(contains("(execution_2.scenario.SUPERGRAPH)"))
        .stdout(contains("variant has executed").not());
}

#[test]
fn warns_on_unknown_keys() {
    let mut cmd = prepare_rtf_run("resources/test-plans/valid/unknown-keys");
    let output = cmd.assert().success();

    assert_warns_on_unknown_keys(
        output.get_output(),
        &[
            "custom_provider",
            "scenario.from.git_ref",
            "scenario.override",
            "environment.relative_path",
        ],
    );
}
