use crate::common::{UNKNOWN_KEYS_IN_FIXTURE, assert_warns_on_unknown_keys};
use assert_cmd::cargo::cargo_bin_cmd;
use indoc::indoc;
use predicates::{
    boolean::PredicateBooleanExt,
    str::{contains, is_match},
};
use simple_test_case::test_case;

#[test]
fn is_executable() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd.arg("template").assert();

    res.stderr(contains(
        "error: the following required arguments were not provided:",
    ));
}

#[test_case("allowed-values-variable"; "allowed values variable")]
#[test_case("backwards-compatible-variable-config"; "backwards compatible variable config")]
#[test_case("command-from-spec"; "command from spec")]
#[test_case("compound-dimensions"; "compound dimensions")]
#[test_case("custom-matrix-variant-names"; "custom matrix variant names")]
#[test_case("custom-provider-default-value"; "custom provider default value")]
#[test_case("custom-provider-static-argument"; "custom provider static argument")]
#[test_case("custom-provider-templated-variable"; "custom provider templated variable")]
#[test_case("k8s-environment"; "k8s environment")]
#[test_case("matrix-variables"; "matrix variables")]
#[test_case("output-collection"; "output collection")]
#[test_case("sanity-check"; "sanity check")]
#[test_case("variable-overrides"; "variable overrides")]
// Template and check all valid test plans except the github and graphos test plans which are tested
// in their respective modules
#[test]
fn check_completes_basic(test_plan_dir: &str) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg(format!(
            "resources/test-plans/valid/{test_plan_dir}/test-plan.yaml"
        ))
        .arg("--check")
        .assert();

    // Check that a test plan gets printed to stdout
    res.success().stdout(contains("name:"));
}

#[test]
fn check_completes_with_cli_variables() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg("resources/test-plans/valid/sanity-check/test-plan.yaml")
        .arg("--check")
        .arg("--var")
        .arg("message=\"value from the cli\"")
        .assert();

    // Check that a test plan gets printed to stdout
    res.success().stdout(contains("name:"));
}

#[test]
fn check_fails_when_cli_variable_overrides_compound_group_member() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg("resources/test-plans/valid/compound-dimensions/test-plan.yaml")
        .arg("--check")
        .arg("--var")
        .arg("setup_subject=fish")
        .assert();

    res.failure().stderr(contains(
        "cannot override members of compound matrix groups (\"setup_subject\" is a member of \"subjects\"): override the whole group or remove it by setting it to an empty array",
    ));
}

#[test]
fn check_completes_with_backwards_compatible_cli_variables_flag() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg("resources/test-plans/valid/sanity-check/test-plan.yaml")
        .arg("--check")
        .arg("--value")
        .arg("message=\"value from the cli\"")
        .assert();

    // Check that a test plan gets printed to stdout
    res.success().stdout(contains("name:"));
}

#[test_case(
    "does-not-exist.yaml",
    "No such file or directory (os error 2)";
    "file does not exist"
)]
#[test_case(
    "not-yaml.txt",
    "Unable to parse test plan yaml: invalid type: string \"This is not a yaml file\", expected struct RawTestPlanConfig";
    "file is not yaml"
)]
#[test_case(
    "not-a-test-plan.yaml",
    "Unable to parse test plan yaml: missing field `name`";
    "file not test plan yaml"
)]
#[test_case(
    "missing-required-field.yaml",
    "Unable to parse test plan yaml: missing field `scenario`";
    "test plan missing required fields"
)]
#[test_case(
    "invalid-config-spec.yaml",
    "Unable to parse test plan yaml: expected valid inline config section or from with overrides";
    "invalid config spec"
)]
#[test_case(
    "malformed-environment.yaml",
    "malformed environment config section";
    "malformed environment"
)]
#[test_case(
    "malformed-scenario.yaml",
    "malformed scenario config section";
    "malformed scenario"
)]
#[test]
fn load_and_resolve_fails(file: &str, err_contains: &str) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg(format!(
            "resources/test-plans/invalid/load-and-resolve/{file}"
        ))
        .assert();

    res.stderr(contains(err_contains));
}

#[test_case(
    "conflicting-keys.yaml",
    "(test_plan) Conflicting variable and matrix definitions\nfoo";
    "conflicting keys"
)]
#[test_case(
    "custom-provider-invalid-allowed-values/test-plan.yaml",
    "(custom_providers.invalid_provider.variable_definitions.env_type) Default value for variable not in its allowed values\nvariable 'env_type' has default 'test' not in allowed values";
    "custom provider default not in allowed values"
)]
#[test_case(
    "default-not-in-allowed-values.yaml",
    "(scenario.variable_definitions.foo) Default value for variable not in its allowed values\nvariable 'foo' has default 'c' not in allowed values";
    "default not in allowed values"
)]
#[test_case(
    "empty-allowed-values.yaml",
    "(scenario.variable_definitions.foo) Empty array for variable allowed values";
    "empty allowed values"
)]
#[test_case(
    "empty-matrix.yaml",
    "(test_plan) Empty array for matrix variable\nfoo";
    "empty matrix"
)]
#[test_case(
    "inconsistent-matrix-variables.yaml",
    "(test_plan) Inconsistent types for matrix variable\nfoo";
    "inconsistent matrix variables"
)]
#[test_case(
    "inconsistent-compound-dimensions.yaml",
    "(executions.compound_dimensions.pairs) Inconsistent compound dimension entries\ncompound dimension \"pairs\" entries must set the same variables with the same types";
    "inconsistent compound dimensions"
)]
#[test_case(
    "missing-variables.yaml",
    indoc!(r#"
    (environment.setup.env_vars.BAR) Missing template variables definition. Make sure the variable is defined in the scenario or environment config variable definitions
      - bar: "BAR"
    
    (environment.teardown.env_vars.BAZ) Missing template variables definition. Make sure the variable is defined in the scenario or environment config variable definitions
      - baz: "BAZ"
    
    (scenario.env_vars.FOO) Missing template variables definition. Make sure the variable is defined in the scenario or environment config variable definitions
      - foo: "FOO"
    "#);
    "missing variables"
)]
#[test_case(
    "unknown-variables.yaml",
    "(environment.teardown.env_vars.FOO) Unknown templating variable. Make sure a value is defined for this variable to resolve to.\nfoo";
    "unknown variables"
)]
#[test_case(
    "value-not-in-allowed-values.yaml",
    "(executions.variables.foo) Variable value not in allowed values\ntest plan variable 'foo' has value 'c' not in allowed";
    "value not in allowed values"
)]
#[test_case(
    "incompatible-allowed-values.yaml",
    "(foo) Incompatible allowed values across variable definitions\nvariable 'foo' has incompatible allowed_values (no common values)";
    "incompatible allowed values"
)]
#[test_case(
    "matrix-value-not-in-allowed.yaml",
    "(executions.matrix_dimensions.foo) Variable value not in allowed values\nmatrix dimension 'foo' has value 'x' not in allowed";
    "matrix value not in allowed"
)]
#[test]
fn templating_fails(file: &str, err_contains: &str) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg(format!("resources/test-plans/invalid/templating/{file}"))
        .assert();

    res.stderr(contains(format!("Templating failed\n{err_contains}")));
}

#[test]
fn duplicate_variant_names_fails() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .arg("template")
        .arg("resources/test-plans/invalid/templating/duplicate-variant-names.yaml")
        .assert();

    res.stderr(contains(
        "The `executions.name_template` produced duplicate names: [\"foo\"]",
    ));
}

#[test]
fn double_brace_name_template_fails() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .arg("template")
        .arg("resources/test-plans/invalid/templating/double-brace-name-template.yaml")
        .assert();

    res.failure().stderr(contains(
        "The `executions.name_template` \"run_{{ foo }}\" contains `{{`: it uses `${variable}` substitution, not `{{ variable }}` templating",
    ));
}

#[test_case(
    "missing-graphos-key.yaml",
    "(scenario.LICENSE_FILE) No API key provided for calling the Apollo GraphOS API\nexpected os env key APOLLO_KEY";
    "missing graphos key"
)]
#[test_case(
    "missing-github-key.yaml",
    "(scenario.RTF_README) No API key provided for calling the GitHub API\nexpected os env key GITHUB_TOKEN";
    "missing github key"
)]
#[test_case(
    "required-file.yaml",
    "(scenario.REQUIRED) A required file has not been defined\nthis will cause a check failure";
    "required file"
)]
#[test_case(
    "duplicate-variable-names.yaml",
    "(scenario.variables) Non-unique variable names found\nfoo";
    "duplicate variable names"
)]
#[test_case(
    "duplicate-env-vars.yaml",
    "(scenario) Non-unique environment variables found\nFOO";
    "duplicate env vars"
)]
#[test_case(
    "invalid-promql.yaml",
    "(scenario.output_collection.prometheus) The provided query is invalid PromQL\nThe \"query\" query is invalid";
    "invalid promql"
)]
#[test_case(
    "duplicate-prometheus-names.yaml",
    "(scenario.prometheus) Non-unique Prometheus query names found\nmy-query";
    "duplicate prometheus names"
)]
#[test_case(
    "reserved-namespace-label.yaml",
    "(scenario.output_collection.prometheus) The 'namespace' label is reserved and must not appear in PromQL selectors\nselector 'metric{namespace=\"abc\"}' in `namespace-query` contains a reserved 'namespace' label matcher";
    "reserved namespace label"
)]
#[test]
fn check_fails(file: &str, err_contains: &str) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg(format!("resources/test-plans/invalid/checks/{file}"))
        .arg("--check")
        .assert();

    res.stderr(contains(format!(
        "Static analysis checks failed\n{err_contains}"
    )));
}

// We need to test the error from relative file using a regex match as the error message contains
// the absolute path to the missing file which will be different on each system that runs the test
#[test]
fn check_fails_missing_relative_file() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
        .arg("resources/test-plans/invalid/checks/missing-relative-file.yaml")
        .arg("--check")
        .assert();

    res.stderr(
        is_match(
            r#"Static analysis checks failed
\(scenario\.command\.command_provider\) The requested file did not exist
provided path was file://.*/resources/test-plans/invalid/checks/does-not-exist\.sh"#,
        )
        .unwrap(),
    );
}

#[test]
fn load_and_resolve_from_invalid_github_uri_fails() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear() // Clear the environment to ensure no keys have been provided
        .arg("template")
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
        .arg("template")
        .arg("--github")
        .arg("org/repo/path")
        .assert();

    res.failure().stderr(contains("no GitHub client available"));
}

#[test]
fn check_fails_for_execution_that_is_not_the_first() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear()
        .env("APOLLO_KEY", "dummy")
        .arg("template")
        .arg("resources/test-plans/invalid/checks/matrix-later-variant-invalid-graph-ref.yaml")
        .arg("--check")
        .assert();

    res.failure()
        .stderr(contains(
            "(execution_2.scenario.SUPERGRAPH) The provided string was not a valid graph ref",
        ))
        .stderr(contains("execution_1.").not());
}

#[test_case(
    "backwards-compatible-variable-config",
    "`variables` is deprecated: move it under `executions` before support is removed";
    "backwards compatible variable config"
)]
#[test_case(
    "deprecated-executions-format",
    "`variables` and `matrix` are deprecated: move them under `executions` before support is removed";
    "deprecated executions format"
)]
#[test_case(
    "deprecated-matrix-short-form",
    "`matrix` is deprecated: move it under `executions` before support is removed";
    "deprecated matrix short form"
)]
#[test]
fn warns_on_deprecated_executions_format(test_plan_dir: &str, warning: &str) {
    let path = format!("resources/test-plans/valid/{test_plan_dir}/test-plan.yaml");
    let mut cmd = cargo_bin_cmd!("rtf");
    let res = cmd
        .env_clear()
        .arg("template")
        .arg(&path)
        .arg("--check")
        .assert();

    res.success()
        .stderr(contains("WARN").and(contains(format!("Test plan {path}: {warning}"))));
}

#[test]
fn warns_on_unknown_keys() {
    let mut cmd = cargo_bin_cmd!("rtf");
    let output = cmd
        .env_clear()
        .arg("template")
        .arg("resources/test-plans/valid/unknown-keys/test-plan.yaml")
        .arg("--check")
        .assert()
        .success();

    assert_warns_on_unknown_keys(output.get_output(), UNKNOWN_KEYS_IN_FIXTURE);
}

#[test_case("all-sections-relative-paths", &[]; "all sections relative paths")]
#[test_case("allowed-values-variable", &[]; "allowed values variable")]
#[test_case("backwards-compatible-variable-config", &["values", "scenario.inline.values", "environment.inline.values"]; "backwards compatible variable config")]
#[test_case("command-from-spec", &[]; "command from spec")]
#[test_case("compound-dimensions", &[]; "compound dimensions")]
#[test_case("custom-matrix-variant-names", &[]; "custom matrix variant names")]
#[test_case("custom-provider-default-value", &[]; "custom provider default value")]
#[test_case("custom-provider-static-argument", &[]; "custom provider static argument")]
#[test_case("custom-provider-templated-variable", &[]; "custom provider templated variable")]
#[test_case("deprecated-executions-format", &[]; "deprecated executions format")]
#[test_case("deprecated-matrix-short-form", &[]; "deprecated matrix short form")]
#[test_case("docker-all", &[]; "docker all")]
#[test_case("docker-compose-environment", &[]; "docker compose environment")]
#[test_case("docker-compose-environment-with-label", &[]; "docker compose environment with label")]
#[test_case("docker-compose-environment-with-label-matrix", &[]; "docker compose environment with label matrix")]
#[test_case("docker-compose-inline-dir", &[]; "docker compose inline dir")]
#[test_case("docker-scenario", &[]; "docker scenario")]
#[test_case("from-command-provider-dir", &[]; "from command provider dir")]
#[test_case("k8s-environment", &[]; "k8s environment")]
#[test_case("matrix-variables", &[]; "matrix variables")]
#[test_case("output-collection", &[]; "output collection")]
#[test_case("regression-relative-path-from-template-variable", &[]; "regression relative path from template variable")]
#[test_case("remote-prepare", &[]; "remote prepare")]
#[test_case("sanity-check", &[]; "sanity check")]
#[test_case("variable-overrides", &[]; "variable overrides")]
// GitHub and GraphOS test plans are checked in their respective modules
#[test]
fn only_expected_unknown_key_warnings(test_plan_dir: &str, expected: &[&str]) {
    let mut cmd = cargo_bin_cmd!("rtf");
    let output = cmd
        .env_clear()
        .arg("template")
        .arg(format!(
            "resources/test-plans/valid/{test_plan_dir}/test-plan.yaml"
        ))
        .arg("--check")
        .assert()
        .success();

    assert_warns_on_unknown_keys(output.get_output(), expected);
}
