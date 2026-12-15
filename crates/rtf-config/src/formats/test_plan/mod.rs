use crate::{
    checks::{self, Check},
    context::ResolutionContext,
    formats::{
        CustomProviderDeclaration, EnvironmentConfig, Executions, Generic, Prepare, PrepareOnly,
        Result, Run, ScenarioConfig,
    },
    inlining::ProviderCacheKey,
    providers::file::{SourceDir, StableSource},
    run::{Execute, RunEnvironment, RunProviders, RunScenario},
    templating::{self, Scalar, Template, TemplateContext},
};
use rtf_integrations::github::{self, Client};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    mem::take,
    path::{Path, PathBuf},
};

mod validation;

pub(crate) mod raw;
pub(crate) mod sources;

pub use raw::{RawMatrix, RawTestPlanConfig};
pub use sources::Sources;

// Namespace directories for containing the file provider output from each command section
pub const SETUP_PROVIDER_DIR: &str = "setup";
pub const SCENARIO_PROVIDER_DIR: &str = "scenario";
pub const TEARDOWN_PROVIDER_DIR: &str = "teardown";

/// The format for parsing a test plan config
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct TestPlan<P: Prepare> {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub executions: Executions,
    #[serde(default)]
    pub custom_providers: Vec<CustomProviderDeclaration>,
    pub scenario: ScenarioConfig<P::Scenario>,
    pub environment: EnvironmentConfig<P::Environment>,
}

/// Test plan that accepts any scenario/environment spec.
pub type TestPlanConfig = TestPlan<Generic>;

/// Test plans that can be prepared but not executed.
pub type PrepareOnlyTestPlanConfig = TestPlan<PrepareOnly>;

impl<P: Prepare> TestPlan<P> {
    /// Iterate over every execution of this test plan, as [expanded](Executions::try_expand)
    /// from its executions config.
    ///
    /// Each yielded test plan holds only that execution's variables. There is always at least
    /// one execution.
    pub fn try_iter_executions(&self) -> Result<impl Iterator<Item = (String, Self)>> {
        let expanded = self.executions.try_expand()?;

        Ok(expanded
            .into_iter()
            .map(|(name, variables)| (name, self.with_execution_variables(variables))))
    }

    fn with_execution_variables(&self, variables: HashMap<String, Scalar>) -> Self {
        Self {
            executions: Executions {
                variables,
                ..Default::default()
            },
            ..self.clone()
        }
    }

    /// Bulk template and check all executions within this test plan, discarding the templated
    /// output.
    ///
    /// This is intended for eagerly running static checks ahead of running any executions.
    pub fn try_template_and_check_executions(
        &self,
        variable_sources: &HashMap<String, StableSource>,
        check: bool,
        ctx: &impl ResolutionContext,
    ) -> Result<(templating::Result<()>, checks::Result<()>)> {
        let has_dimensions = self.executions.has_dimensions();
        let mut template_errs = templating::ErrorBuilder::new();
        let mut check_errs = checks::ErrorBuilder::new();

        for (name, mut execution) in self.try_iter_executions()? {
            let mut path = if has_dimensions {
                vec![name]
            } else {
                Vec::new()
            };

            let template_ctx = TemplateContext::new(
                take(&mut execution.executions.variables),
                variable_sources.clone(),
                ctx.custom_provider_definitions(),
            );

            let template_res =
                execution.try_template(&mut path.clone(), &StableSource::TestPlan, &template_ctx);

            if check && template_res.is_ok() {
                check_errs.append(execution.try_check(&mut path, ctx));
            }

            template_errs.append(template_res);
        }

        Ok((template_errs.into_result(()), check_errs.into_result(())))
    }

    /// Try to expand a single execution by index.
    ///
    /// Returns an error if expansion fails, otherwise `Ok(None)` if the index was out of bounds
    /// and `Ok(Some((execution_name, test_plan)))` if the index is valid.
    pub fn try_expand_execution(&self, index: usize) -> Result<Option<(String, Self)>> {
        // Expand every execution in order to ensure that the test plan as a whole is valid.
        let mut expanded = self.executions.try_expand()?;
        if index >= expanded.len() {
            return Ok(None);
        }

        let (name, variables) = expanded.swap_remove(index);

        Ok(Some((name, self.with_execution_variables(variables))))
    }

    pub async fn try_load_and_resolve_from_path(
        p: impl AsRef<Path>,
        ctx: &impl ResolutionContext,
    ) -> Result<LoadedTestPlan<P>> {
        let content = ctx.read_path_to_string(p.as_ref())?;
        let abs_path = ctx.canonicalize_path(p.as_ref())?;
        let tp_source = SourceDir::local(abs_path.parent().unwrap());

        RawTestPlanConfig::try_load(&content, tp_source, ctx).await
    }

    pub async fn try_load_and_resolve_from_github(
        org: &str,
        repo: &str,
        path: &str,
        git_ref: Option<String>,
        ctx: &impl ResolutionContext,
    ) -> Result<LoadedTestPlan<P>> {
        let client = match ctx.github_client() {
            Some(client) => client,
            None => return Err(github::Error::NoClient.into()),
        };

        let content = client
            .string_file_content(org, repo, path, git_ref.as_ref())
            .await?;

        let tp_source =
            SourceDir::github(org, repo, PathBuf::from(path).parent().unwrap(), git_ref);

        RawTestPlanConfig::try_load(&content, tp_source, ctx).await
    }

    /// Create an empty [TestPlanConfig] for tests
    #[cfg(test)]
    pub(crate) fn empty() -> TestPlanConfig {
        TestPlanConfig {
            name: Default::default(),
            description: Default::default(),
            executions: Default::default(),
            custom_providers: Default::default(),
            scenario: ScenarioConfig::empty(),
            environment: EnvironmentConfig::empty(),
        }
    }

    /// The full set of cache keys for file provider required by this [TestPlan].
    ///
    /// This will only produce the correct keys if this test plan has been successfully templated.
    pub fn file_provider_cache_keys(&self) -> HashSet<ProviderCacheKey> {
        self.environment
            .spec
            .file_provider_cache_keys()
            .chain(self.scenario.spec.file_provider_cache_keys())
            .collect()
    }
}

impl<R: Run> TestPlan<R>
where
    R::Scenario: RunScenario,
    R::Environment: RunEnvironment,
{
    pub async fn run_environment_setup(
        &self,
        out_dir: &Path,
        ctx: &mut impl ResolutionContext,
    ) -> Result<()> {
        self.environment
            .execute_setup(SETUP_PROVIDER_DIR, out_dir, ctx)
            .await?;

        Ok(())
    }

    pub async fn run_environment_teardown(
        &self,
        out_dir: &Path,
        ctx: &mut impl ResolutionContext,
    ) -> Result<()> {
        self.environment
            .execute_teardown(TEARDOWN_PROVIDER_DIR, out_dir, ctx)
            .await?;

        Ok(())
    }

    pub async fn run_scenario(
        &self,
        out_dir: &Path,
        ctx: &mut impl ResolutionContext,
    ) -> Result<()> {
        self.scenario
            .spec
            .run_providers_and_execute_for_output(SCENARIO_PROVIDER_DIR, out_dir, ctx)
            .await?;

        Ok(())
    }
}

impl<P: Prepare> Template for TestPlan<P> {
    fn required_variables(&self) -> Vec<String> {
        let mut vals = self.environment.required_variables();
        vals.extend(self.scenario.required_variables());

        vals
    }

    fn validate_context(
        &self,
        path: &mut Vec<String>,
        _allowed_variables: &HashSet<&String>,
        _file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        let allowed_variables = self.allowed_variables();
        let mut errs = templating::ErrorBuilder::from(self.environment.validate_context_nested(
            path,
            "environment",
            &allowed_variables,
            &StableSource::Environment,
            ctx,
        ));
        errs.append(self.scenario.validate_context_nested(
            path,
            "scenario",
            &allowed_variables,
            &StableSource::Scenario,
            ctx,
        ));

        errs.into_result(())
    }

    fn try_template(
        &mut self,
        path: &mut Vec<String>,
        _source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        let mut errs = templating::ErrorBuilder::from(self.environment.try_template_nested(
            path,
            "environment",
            &StableSource::Environment,
            ctx,
        ));
        errs.append(self.scenario.try_template_nested(
            path,
            "scenario",
            &StableSource::Scenario,
            ctx,
        ));

        errs.into_result(())
    }
}

impl<P: Prepare> Check for TestPlan<P> {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let mut errs =
            checks::ErrorBuilder::from(self.environment.try_check_nested(path, "environment", ctx));
        errs.append(self.scenario.try_check_nested(path, "scenario", ctx));

        errs.into_result(())
    }
}

#[derive(Debug)]
pub struct LoadedTestPlan<P: Prepare> {
    test_plan: TestPlan<P>,
    sources: Sources,
    /// Dotted paths of keys in the test plan file that were ignored when
    /// parsing it, including inside inline `scenario` and `environment`
    /// sections, the files they reference with `from`, and their `overrides`.
    unknown_keys: Vec<String>,
    /// Messages about config that was accepted but should be changed, such as deprecated keys.
    /// Unlike `unknown_keys`, the config they describe still takes effect.
    config_warnings: Vec<String>,
}

impl<P: Prepare> LoadedTestPlan<P> {
    pub(crate) fn new(
        test_plan: TestPlan<P>,
        sources: Sources,
        unknown_keys: Vec<String>,
        config_warnings: Vec<String>,
    ) -> Self {
        Self {
            test_plan,
            sources,
            unknown_keys,
            config_warnings,
        }
    }

    pub fn test_plan(&self) -> &TestPlan<P> {
        &self.test_plan
    }

    pub fn unknown_keys(&self) -> &[String] {
        &self.unknown_keys
    }

    pub fn warnings(&self) -> Vec<String> {
        self.unknown_keys
            .iter()
            .map(|key| format!("Unknown or deprecated key \"{key}\""))
            .chain(self.config_warnings.iter().cloned())
            .collect()
    }

    pub fn into_parts(self) -> (TestPlan<P>, Sources) {
        (self.test_plan, self.sources)
    }
}

#[cfg(test)]
pub(super) mod test_helpers {
    /// Create a HashMap of variables from key-value pairs using try_from
    #[macro_export]
    macro_rules! variables_map {
        ($($k:expr => $v:expr),+) => {{
            let mut m = ::std::collections::HashMap::new();
            $( m.insert($k.to_string(), $crate::templating::Scalar::try_from($v).unwrap()); )+
            m
        }};
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        context::Context,
        formats::{
            Error,
            environment::{
                EnvironmentSpec, ScriptEnvironment, test_helpers::environment_with_fields,
            },
            scenario::{ScenarioSpec, test_helpers::scenario_with_fields},
            tests::{
                assert_check_errors, assert_template_errors, expected_error_details, p, r,
                templatable_file_providers, template_context, variable_definitions,
            },
        },
        providers::{
            command::{
                CommandProvider, CommandSection, CommandSpec,
                test_helpers::{cmd_with_inline_file, cmd_with_required_file},
            },
            file::{FileProvider, InlineFile, NamedFileProvider, RawSource},
        },
        templating::Field,
        variables_map,
    };
    use assert_fs::{
        TempDir,
        prelude::{FileWriteStr, PathChild, PathCreateDir},
    };
    use indoc::{formatdoc, indoc};
    use simple_test_case::test_case;
    use std::path::PathBuf;

    // Helper functions

    /// Create a TestPlanConfig for testing Template trait methods (has_pending_fields, required_variables)
    fn test_plan_with_fields(
        scenario_fields: &[Field<String>],
        environment_fields: &[Field<String>],
        custom_providers: &[CustomProviderDeclaration],
    ) -> TestPlanConfig {
        TestPlanConfig {
            custom_providers: custom_providers.to_vec(),
            scenario: scenario_with_fields(scenario_fields, &[]),
            environment: environment_with_fields(&[], environment_fields, &[]),
            ..TestPlanConfig::empty()
        }
    }

    // Tests for configuration parsing from inline YAML and external files

    const RAW_TEST_PLAN_WITH_CUSTOM_PROVIDERS: &str = indoc!(
        r#"
            name: test-plan-with-custom-providers
            description: test plan with custom providers
            custom_providers:
              - kind: local
                relative_path: ../providers
                using:
                  my_custom_provider: my_custom_provider.yaml
              - kind: github
                org: apollographql
                repo: test-providers
                path: /providers
                git_ref: main
                using:
                  another_provider: another_provider.yaml
            scenario:
              inline:
                name: scenario
                description: a scenario
                command:
                  name: scenario.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "Hello!"
            environment:
              inline:
                name: environment
                description: an environment
                setup:
                  command:
                    name: setup.sh
                    kind: inline
                    content: |
                      #!/usr/bin/env sh
                      echo "Setup!"
                teardown:
                  command:
                    name: teardown.sh
                    kind: inline
                    content: |
                      #!/usr/bin/env sh
                      echo "Teardown!"
        "#
    );

    const INLINE_TEST_PLAN: &str = indoc!(
        r#"
            name: inline-test-plan
            description: test plan with inline scenario and environment
            executions:
              variables:
                foo: "foo"
                bar: "bar"
            scenario:
              inline: 
                name: inline-scenario
                description: an inline scenario
                variable_definitions:
                  - name: foo
                    description: a value foo
                command: 
                  name: scenario.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "Hello, World!"
                env_vars:
                  FOO: "{{ foo }}"
            environment:
              inline:
                name: inline-environment
                description: an inline environment
                variable_definitions:
                  - name: bar
                    description: a value bar
                setup:
                  command:
                    name: setup.sh
                    kind: inline
                    content: |
                      #!/usr/bin/env sh
                      echo "Hello, world!"
                  env_vars:
                    BAR: "{{ bar }}"
                teardown:
                  command:
                    name: teardown.sh
                    kind: inline
                    content: |
                      #!/usr/bin/env sh
                      echo "Hello, world!"
                  env_vars:
                    BAZ: "{{ baz }}"
        "#
    );

    #[tokio::test]
    async fn parse_and_template_inline_config() {
        let raw_test_plan: RawTestPlanConfig =
            yaml_serde::from_str(INLINE_TEST_PLAN).expect("test plan config to parse");
        let ctx = Context::new();

        let expected_sources = Sources::with_custom_providers(
            SourceDir::Local {
                abs_path: "/".into(),
            },
            None,
            None,
            Default::default(),
            Default::default(),
        );

        let res = raw_test_plan
            .try_into_test_plan::<Generic>(
                SourceDir::Local {
                    abs_path: "/".into(),
                },
                Vec::new(),
                &ctx,
            )
            .await;
        assert!(res.is_ok(), "expected TestPlanConfig, got {res:?}");

        let LoadedTestPlan {
            test_plan, sources, ..
        } = res.unwrap();
        assert_eq!(
            sources, expected_sources,
            "test that sources are set correctly"
        );

        let res = test_plan.required_variables();
        assert_eq!(
            res,
            &["bar", "baz", "foo"],
            "check that test plan returns fields"
        )
    }

    #[test]
    fn parse_custom_providers() {
        let config: RawTestPlanConfig = yaml_serde::from_str(RAW_TEST_PLAN_WITH_CUSTOM_PROVIDERS)
            .expect("test plan config to parse");

        assert_eq!(config.custom_providers.len(), 2);

        let cp = &config.custom_providers[0];
        assert_eq!(
            cp.source,
            RawSource::Local {
                relative_path: PathBuf::from("../providers")
            }
        );
        assert_eq!(cp.using.len(), 1);
        assert_eq!(
            cp.using.get("my_custom_provider").unwrap(),
            "my_custom_provider.yaml"
        );

        let cp = &config.custom_providers[1];
        assert_eq!(
            cp.source,
            RawSource::Github {
                org: "apollographql".to_string(),
                repo: "test-providers".to_string(),
                path: PathBuf::from("/providers"),
                git_ref: Some("main".to_string())
            }
        );
        assert_eq!(cp.using.len(), 1);
        assert_eq!(
            cp.using.get("another_provider").unwrap(),
            "another_provider.yaml"
        );
    }

    #[tokio::test]
    async fn custom_providers_all_levels_integration() {
        let temp = TempDir::new().unwrap();

        let test_plan_providers = temp.child("test_plan_providers");
        test_plan_providers.create_dir_all().unwrap();

        let scenario_providers = temp.child("scenario_providers");
        scenario_providers.create_dir_all().unwrap();

        let environment_providers = temp.child("environment_providers");
        environment_providers.create_dir_all().unwrap();

        let test_plan_provider_yaml = indoc!(
            r#"
                name: test-plan-provider
                description: provider from test plan level
                variable_definitions: []
                command:
                  name: test-plan.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "test plan provider"
            "#
        );
        test_plan_providers
            .child("tp_provider.yaml")
            .write_str(test_plan_provider_yaml)
            .unwrap();

        let scenario_provider_yaml = indoc!(
            r#"
                name: scenario-provider
                description: provider from scenario level
                variable_definitions: []
                command:
                  name: scenario.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "scenario provider"
            "#
        );
        scenario_providers
            .child("sc_provider.yaml")
            .write_str(scenario_provider_yaml)
            .unwrap();

        let environment_provider_yaml = indoc!(
            r#"
                name: environment-provider
                description: provider from environment level
                variable_definitions: []
                command:
                  name: env.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "environment provider"
            "#
        );
        environment_providers
            .child("env_provider.yaml")
            .write_str(environment_provider_yaml)
            .unwrap();

        let test_plan_config = indoc!(
            r#"
                name: test-plan-with-all-levels
                description: test plan with custom providers at all levels
                custom_providers:
                  - kind: local
                    relative_path: test_plan_providers
                    using:
                      tp_provider: tp_provider.yaml
                scenario:
                  inline:
                    name: scenario
                    description: a scenario
                    custom_providers:
                      - kind: local
                        relative_path: scenario_providers
                        using:
                          sc_provider: sc_provider.yaml
                    command:
                      name: scenario.sh
                      kind: inline
                      content: |
                        #!/usr/bin/env sh
                        echo "Hello!"
                environment:
                  inline:
                    name: environment
                    description: an environment
                    custom_providers:
                      - kind: local
                        relative_path: environment_providers
                        using:
                          env_provider: env_provider.yaml
                    setup:
                      command:
                        name: setup.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Setup!"
                    teardown:
                      command:
                        name: teardown.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Teardown!"
            "#
        );

        let test_plan_file = temp.child("test-plan.yaml");
        test_plan_file.write_str(test_plan_config).unwrap();

        let ctx = Context::new();
        let res =
            TestPlanConfig::try_load_and_resolve_from_path(test_plan_file.to_path_buf(), &ctx)
                .await;

        assert!(res.is_ok(), "expected LoadedTestPlan, got {res:?}");

        let LoadedTestPlan {
            test_plan: _,
            sources,
            unknown_keys,
            config_warnings: _,
        } = res.unwrap();
        assert!(
            unknown_keys.is_empty(),
            "expected no unknown keys, got {unknown_keys:?}"
        );

        assert_eq!(sources.custom_providers().test_plan.len(), 1);
        assert!(
            sources
                .custom_providers()
                .test_plan
                .contains_key("tp_provider")
        );

        assert_eq!(sources.custom_providers().scenario.len(), 1);
        assert!(
            sources
                .custom_providers()
                .scenario
                .contains_key("sc_provider")
        );

        assert_eq!(sources.custom_providers().environment.len(), 1);
        assert!(
            sources
                .custom_providers()
                .environment
                .contains_key("env_provider")
        );
    }

    const CUSTOM_PROVIDER_WITH_NESTED: &str = indoc!(
        r#"
        name: invalid provider
        description: A custom provider with nested custom_providers
        variable_definitions: []
        command:
          name: script.sh
          kind: relative_path
          path: ./script.sh
        custom_providers:
          - kind: local
            relative_path: ./nested
            using:
              nested_provider: nested.yaml
        "#
    );

    #[tokio::test]
    async fn custom_providers_test_plan_level_missing_file_errors() {
        let temp = TempDir::new().unwrap();

        let providers_dir = temp.child("providers");
        providers_dir.create_dir_all().unwrap();

        let test_plan_config = indoc!(
            r#"
                name: test-plan-with-missing-provider
                description: test plan with missing provider file
                custom_providers:
                  - kind: local
                    relative_path: providers
                    using:
                      missing_provider: missing.yaml
                scenario:
                  inline:
                    name: scenario
                    description: a scenario
                    command:
                      name: scenario.sh
                      kind: inline
                      content: |
                        #!/usr/bin/env sh
                        echo "Hello!"
                environment:
                  inline:
                    name: environment
                    description: an environment
                    setup:
                      command:
                        name: setup.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Setup!"
                    teardown:
                      command:
                        name: teardown.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Teardown!"
            "#
        );

        let test_plan_file = temp.child("test-plan.yaml");
        test_plan_file.write_str(test_plan_config).unwrap();

        let ctx = Context::new();
        let res =
            TestPlanConfig::try_load_and_resolve_from_path(test_plan_file.to_path_buf(), &ctx)
                .await;

        assert!(res.is_err(), "expected error for missing file");

        match res {
            Err(Error::FailedCustomProviderDefinitions { errs }) => {
                assert_eq!(errs.len(), 1);
                assert!(
                    errs[0].contains("test plan:"),
                    "error should be prefixed with 'test plan:'"
                );
                assert!(
                    errs[0].contains("missing_provider"),
                    "error should mention the provider name"
                );
            }
            _ => panic!("expected FailedCustomProviderDefinitions error, got {res:?}"),
        }
    }

    #[tokio::test]
    async fn custom_providers_test_plan_level_invalid_yaml_errors() {
        let temp = TempDir::new().unwrap();

        let providers_dir = temp.child("providers");
        providers_dir.create_dir_all().unwrap();

        providers_dir
            .child("invalid.yaml")
            .write_str("not valid yaml: {{{]}")
            .unwrap();

        let test_plan_config = indoc!(
            r#"
                name: test-plan-with-invalid-provider
                description: test plan with invalid provider yaml
                custom_providers:
                  - kind: local
                    relative_path: providers
                    using:
                      invalid_provider: invalid.yaml
                scenario:
                  inline:
                    name: scenario
                    description: a scenario
                    command:
                      name: scenario.sh
                      kind: inline
                      content: |
                        #!/usr/bin/env sh
                        echo "Hello!"
                environment:
                  inline:
                    name: environment
                    description: an environment
                    setup:
                      command:
                        name: setup.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Setup!"
                    teardown:
                      command:
                        name: teardown.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Teardown!"
            "#
        );

        let test_plan_file = temp.child("test-plan.yaml");
        test_plan_file.write_str(test_plan_config).unwrap();

        let ctx = Context::new();
        let res =
            TestPlanConfig::try_load_and_resolve_from_path(test_plan_file.to_path_buf(), &ctx)
                .await;

        assert!(res.is_err(), "expected error for invalid YAML");

        match res {
            Err(Error::FailedCustomProviderDefinitions { errs }) => {
                assert_eq!(errs.len(), 1);
                assert!(
                    errs[0].contains("test plan:"),
                    "error should be prefixed with 'test plan:'"
                );
                assert!(
                    errs[0].contains("invalid_provider"),
                    "error should mention the provider name"
                );
            }
            _ => panic!("expected FailedCustomProviderDefinitions error, got {res:?}"),
        }
    }

    #[tokio::test]
    async fn custom_providers_test_plan_level_nested_custom_providers_errors() {
        let temp = TempDir::new().unwrap();

        let providers_dir = temp.child("providers");
        providers_dir.create_dir_all().unwrap();

        providers_dir
            .child("nested.yaml")
            .write_str(CUSTOM_PROVIDER_WITH_NESTED)
            .unwrap();

        let test_plan_config = indoc!(
            r#"
                name: test-plan-with-nested-provider
                description: test plan with nested custom provider
                custom_providers:
                  - kind: local
                    relative_path: providers
                    using:
                      nested_provider: nested.yaml
                scenario:
                  inline:
                    name: scenario
                    description: a scenario
                    command:
                      name: scenario.sh
                      kind: inline
                      content: |
                        #!/usr/bin/env sh
                        echo "Hello!"
                environment:
                  inline:
                    name: environment
                    description: an environment
                    setup:
                      command:
                        name: setup.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Setup!"
                    teardown:
                      command:
                        name: teardown.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Teardown!"
            "#
        );

        let test_plan_file = temp.child("test-plan.yaml");
        test_plan_file.write_str(test_plan_config).unwrap();

        let ctx = Context::new();
        let res =
            TestPlanConfig::try_load_and_resolve_from_path(test_plan_file.to_path_buf(), &ctx)
                .await;

        assert!(res.is_err(), "expected error for nested custom providers");

        match res {
            Err(Error::FailedCustomProviderDefinitions { errs }) => {
                assert_eq!(errs.len(), 1);
                assert!(
                    errs[0].contains("test plan:"),
                    "error should be prefixed with 'test plan:'"
                );
                assert!(
                    errs[0].contains("nested_provider"),
                    "error should mention the provider name"
                );
            }
            _ => panic!("expected FailedCustomProviderDefinitions error, got {res:?}"),
        }
    }

    #[tokio::test]
    async fn custom_providers_mixed_levels_with_errors() {
        let temp = TempDir::new().unwrap();

        let test_plan_providers = temp.child("test_plan_providers");
        test_plan_providers.create_dir_all().unwrap();

        let scenario_providers = temp.child("scenario_providers");
        scenario_providers.create_dir_all().unwrap();

        let environment_providers = temp.child("environment_providers");
        environment_providers.create_dir_all().unwrap();

        scenario_providers
            .child("invalid.yaml")
            .write_str("not valid yaml: {{{]}")
            .unwrap();

        environment_providers
            .child("nested.yaml")
            .write_str(CUSTOM_PROVIDER_WITH_NESTED)
            .unwrap();

        let test_plan_config = indoc!(
            r#"
                name: test-plan-with-mixed-errors
                description: test plan with errors at all levels
                custom_providers:
                  - kind: local
                    relative_path: test_plan_providers
                    using:
                      missing_provider: missing.yaml
                scenario:
                  inline:
                    name: scenario
                    description: a scenario
                    custom_providers:
                      - kind: local
                        relative_path: scenario_providers
                        using:
                          invalid_provider: invalid.yaml
                    command:
                      name: scenario.sh
                      kind: inline
                      content: |
                        #!/usr/bin/env sh
                        echo "Hello!"
                environment:
                  inline:
                    name: environment
                    description: an environment
                    custom_providers:
                      - kind: local
                        relative_path: environment_providers
                        using:
                          nested_provider: nested.yaml
                    setup:
                      command:
                        name: setup.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Setup!"
                    teardown:
                      command:
                        name: teardown.sh
                        kind: inline
                        content: |
                          #!/usr/bin/env sh
                          echo "Teardown!"
            "#
        );

        let test_plan_file = temp.child("test-plan.yaml");
        test_plan_file.write_str(test_plan_config).unwrap();

        let ctx = Context::new();
        let res =
            TestPlanConfig::try_load_and_resolve_from_path(test_plan_file.to_path_buf(), &ctx)
                .await;

        match res {
            Err(Error::FailedCustomProviderDefinitions { errs }) => {
                assert_eq!(errs.len(), 3, "expected errors from all three levels");

                let has_test_plan_error = errs.iter().any(|e| e.contains("test plan:"));
                let has_scenario_error = errs.iter().any(|e| e.contains("scenario:"));
                let has_environment_error = errs.iter().any(|e| e.contains("environment:"));

                assert!(has_test_plan_error);
                assert!(has_scenario_error);
                assert!(has_environment_error);

                let error_str = errs.join("\n");
                assert!(error_str.contains("missing_provider"));
                assert!(error_str.contains("invalid_provider"));
                assert!(error_str.contains("nested_provider"));
            }

            _ => panic!("expected FailedCustomProviderDefinitions error, got {res:?}"),
        }
    }

    const TEST_PLAN_WITH_SCENARIO_CUSTOM_PROVIDER_OVERRIDE: &str = indoc!(
        r#"
            name: test-plan-scenario-override-custom-providers
            description: test plan with scenario overrides containing custom_providers
            scenario:
              from:
                kind: local
                relative_path: scenario.yaml
              overrides:
                custom_providers:
                  - kind: local
                    relative_path: providers
                    using:
                      my_provider: provider.yaml
            environment:
              inline:
                name: environment
                description: an environment
                setup:
                  command:
                    name: setup.sh
                    kind: inline
                    content: |
                      #!/usr/bin/env sh
                      echo "Setup!"
                teardown:
                  command:
                    name: teardown.sh
                    kind: inline
                    content: |
                      #!/usr/bin/env sh
                      echo "Teardown!"
        "#
    );

    const TEST_PLAN_WITH_ENVIRONMENT_CUSTOM_PROVIDER_OVERRIDE: &str = indoc!(
        r#"
            name: test-plan-environment-override-custom-providers
            description: test plan with environment overrides containing custom_providers
            scenario:
              inline:
                name: scenario
                description: a scenario
                command:
                  name: scenario.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "Hello!"
            environment:
              from:
                kind: local
                relative_path: environment.yaml
              overrides:
                custom_providers:
                  - kind: local
                    relative_path: providers
                    using:
                      my_provider: provider.yaml
        "#
    );

    #[test_case(TEST_PLAN_WITH_SCENARIO_CUSTOM_PROVIDER_OVERRIDE; "scenario overrides with custom providers")]
    #[test_case(TEST_PLAN_WITH_ENVIRONMENT_CUSTOM_PROVIDER_OVERRIDE; "environment overrides with custom providers")]
    #[tokio::test]
    async fn custom_providers_in_overrides_should_error(test_plan_yaml: &str) {
        let temp = TempDir::new().unwrap();

        let scenario_file = temp.child("scenario.yaml");
        scenario_file
            .write_str(&yaml_serde::to_string(&ScenarioConfig::empty()).unwrap())
            .unwrap();

        let environment_file = temp.child("environment.yaml");
        environment_file
            .write_str(&yaml_serde::to_string(&EnvironmentConfig::empty()).unwrap())
            .unwrap();

        let test_plan_file = temp.child("test-plan.yaml");
        test_plan_file.write_str(test_plan_yaml).unwrap();

        let ctx = Context::new();
        let res =
            TestPlanConfig::try_load_and_resolve_from_path(test_plan_file.to_path_buf(), &ctx)
                .await;

        match res {
            Err(Error::InvalidCustomProviderOverride) => (),
            _ => panic!("expected InvalidCustomProviderOverride error, got {res:?}"),
        }
    }

    const FROM_SAME_DIR_FILES_TEST_PLAN: &str = indoc!(
        r#"
            name: from-files-test-plan
            description: test plan with scenario and environment from files
            executions:
              variables:
                foo: "foo"
                bar: "bar"
            scenario:
              from:
                kind: local
                relative_path: scenario.yaml
            environment:
              from:
                kind: local
                relative_path: environment.yaml
        "#
    );

    const FROM_NESTED_FILE_PATHS_TEST_PLAN: &str = indoc!(
        r#"
            name: from-files-test-plan
            description: test plan with scenario and environment from files
            executions:
              variables:
                foo: "foo"
                bar: "bar"
            scenario:
              from:
                kind: local
                relative_path: ../../scenario.yaml
            environment:
              from:
                kind: local
                relative_path: ./nested/environment.yaml
        "#
    );

    #[test_case(FROM_SAME_DIR_FILES_TEST_PLAN, "", "", ""; "environment and scenario in same directory")]
    #[test_case(FROM_NESTED_FILE_PATHS_TEST_PLAN, "foo/bar/", "", "foo/bar/nested/"; "environment and scenario in nested directories")]
    #[tokio::test]
    async fn parse_test_plan_config_from_files(
        test_plan: &str,
        test_plan_path: &str,
        scenario_path: &str,
        environment_path: &str,
    ) {
        let temp = TempDir::new().unwrap();

        let tp_file = temp.child(format!("{}test-plan.yaml", test_plan_path));
        let scenario_file = temp.child(format!("{}scenario.yaml", scenario_path));
        let environment_file = temp.child(format!("{}environment.yaml", environment_path));

        tp_file
            .write_str(test_plan)
            .expect("failed to write test plan file");
        scenario_file
            .write_str(&yaml_serde::to_string(&ScenarioConfig::empty()).unwrap())
            .expect("failed to write scenario file");
        environment_file
            .write_str(&yaml_serde::to_string(&EnvironmentConfig::empty()).unwrap())
            .expect("failed to write environment file");

        let ctx = Context::new();

        let config_file_dir = |p: &Path| {
            ctx.canonicalize_path(p)
                .unwrap()
                .parent()
                .unwrap()
                .to_owned()
        };

        let expected_sources = Sources::with_custom_providers(
            SourceDir::Local {
                abs_path: config_file_dir(&tp_file),
            },
            Some(SourceDir::Local {
                abs_path: config_file_dir(&scenario_file),
            }),
            Some(SourceDir::Local {
                abs_path: config_file_dir(&environment_file),
            }),
            Default::default(),
            Default::default(),
        );

        let res = TestPlanConfig::try_load_and_resolve_from_path(tp_file.to_path_buf(), &ctx).await;
        assert!(res.is_ok(), "expected TestPlanConfig, got {res:?}");

        let LoadedTestPlan {
            test_plan,
            sources,
            unknown_keys,
            config_warnings: _,
        } = res.unwrap();
        assert_eq!(
            sources, expected_sources,
            "test that sources are set correctly"
        );
        assert!(
            unknown_keys.is_empty(),
            "expected no unknown keys, got {unknown_keys:?}"
        );

        let res = test_plan.required_variables();
        let expected_variables: &[&str] = &[];
        assert_eq!(
            res, expected_variables,
            "check that test plan returns fields"
        )
    }

    const OVERRIDES_TEST_PLAN: &str = indoc!(
        r#"
            name: from-files-test-plan
            description: test plan with scenario and environment from files
            executions:
              variables:
                foo: "foo"
                bar: "bar"
            scenario:
              from:
                kind: local
                relative_path: scenario.yaml
              overrides:
                name: scenario
                command: 
                  name: scenario.sh
                  kind: inline
                  content: |
                    #!/usr/bin/env sh
                    echo "Hello, World!"
            environment:
              from:
                kind: local
                relative_path: environment.yaml
              overrides:
                setup:
                  file_providers:
                    - name: file.txt
                      env_var: FILE
                      kind: inline
                      content: |
                        some inline text
        "#
    );

    #[tokio::test]
    async fn parse_with_overrides() {
        let temp = TempDir::new().unwrap();

        let tp_file = temp.child("test-plan.yaml");
        let scenario_file = temp.child("scenario.yaml");
        let environment_file = temp.child("environment.yaml");

        tp_file
            .write_str(OVERRIDES_TEST_PLAN)
            .expect("failed to write test plan file");
        scenario_file
            .write_str(&yaml_serde::to_string(&ScenarioConfig::empty()).unwrap())
            .expect("failed to write scenario file");
        environment_file
            .write_str(&yaml_serde::to_string(&EnvironmentConfig::empty()).unwrap())
            .expect("failed to write environment file");

        let expected_scenario_name = "scenario";
        let expected_scenario_command = ScenarioSpec::Script(CommandSection {
            command: CommandSpec {
                name: "scenario.sh".to_string(),
                args: Vec::new(),
                command_provider: CommandProvider::Inline(InlineFile::new(
                    "#!/usr/bin/env sh\necho \"Hello, World!\"\n",
                )),
            },
            ..CommandSection::empty()
        });
        let expected_env_files = vec![NamedFileProvider {
            name: "file.txt".to_string(),
            env_var: "FILE".to_string(),
            provider: FileProvider::Inline(InlineFile::new("some inline text\n")),
        }];

        let ctx = Context::new();

        let res = TestPlanConfig::try_load_and_resolve_from_path(tp_file.to_path_buf(), &ctx).await;
        assert!(res.is_ok(), "expected TestPlanConfig, got {res:?}");

        let LoadedTestPlan {
            test_plan,
            sources: _,
            unknown_keys,
            config_warnings: _,
        } = res.unwrap();
        assert!(
            unknown_keys.is_empty(),
            "expected no unknown keys, got {unknown_keys:?}"
        );
        let scenario_name = &test_plan.scenario.name;
        assert_eq!(
            scenario_name, &expected_scenario_name,
            "test the scenario name comes from overrides"
        );

        let scenario_command = &test_plan.scenario.spec;
        assert_eq!(
            scenario_command, &expected_scenario_command,
            "test the scenario command comes from overrides"
        );

        let script = match &test_plan.environment.spec {
            EnvironmentSpec::Script(script) => script,
            _ => panic!("Expected EnvironmentSpec::Script variant"),
        };
        let environment_files = &script.setup.file_providers;
        assert_eq!(
            environment_files, &expected_env_files,
            "test the environment setup files come from overrides"
        );

        let res = test_plan.required_variables();
        let expected_variables: &[&str] = &[];
        assert_eq!(
            res, expected_variables,
            "check that test plan returns fields"
        )
    }

    // Tests for the Template trait implementations and field resolution
    #[test_case(p("scenario"), p("environment"), &["environment", "scenario"]; "scenario and environment fields required")]
    #[test_case(p("scenario"), r("environment"), &["scenario"]; "scenario field required")]
    #[test_case(r("scenario"), p("environment"), &["environment"]; "environment field required")]
    #[test_case(r("scenario"), r("environment"), &[]; "no fields required")]
    #[test]
    fn required_variables(
        scenario_field: Field<String>,
        environment_field: Field<String>,
        expected: &[&str],
    ) {
        let test_plan = test_plan_with_fields(&[scenario_field], &[environment_field], &[]);

        let res = test_plan.required_variables();
        assert_eq!(
            res, expected,
            "tests that required_variables has expected value"
        )
    }

    #[test_case(&["scenario"], &["setup"], &["teardown"]; "scenario and setup and teardown have fields")]
    #[test_case(&["scenario"], &["setup"], &[]; "scenario and setup have fields")]
    #[test_case(&[], &["setup"], &["teardown"]; "setup and teardown have fields")]
    #[test_case(&["scenario"], &[], &["teardown"]; "scenario and teardown have fields")]
    #[test_case(&["scenario"], &[], &[]; "scenario has fields")]
    #[test_case(&[], &["setup"], &[]; "setup has fields")]
    #[test_case(&[], &[], &["teardown"]; "teardown has fields")]
    #[test_case(&[], &[], &[]; "no fields")]
    #[test_case(&["foo", "bar", "baz"], &[], &[]; "scenario multi variable and no environment")]
    #[test_case(&[], &["foo", "bar"], &[]; "setup multi variable and no teardown")]
    #[test_case(&[], &[], &["foo", "bar"]; "teardown multi variable and no setup")]
    #[test_case(&["s1", "s2"], &["setup1", "setup2"], &[]; "scenario and setup multi variable")]
    #[test_case(&["s1", "s2"], &[], &["teardown1", "teardown2"]; "scenario and teardown multi variable")]
    #[test_case(&[], &["setup1", "setup2"], &["teardown1", "teardown2"]; "setup and teardown multi variable")]
    #[test_case(&["s1", "s2"], &["setup1", "setup2"], &["teardown1", "teardown2"]; "all sections multi variable")]
    #[test]
    fn try_template_succeeds(
        scenario_fields: &[&str],
        setup_fields: &[&str],
        teardown_fields: &[&str],
    ) {
        let mut env_fields = setup_fields.to_vec();
        env_fields.extend_from_slice(teardown_fields);
        let mut all_fields = scenario_fields.to_vec();
        all_fields.extend(&env_fields);

        let mut test_plan = TestPlanConfig {
            scenario: ScenarioConfig {
                variable_definitions: variable_definitions(scenario_fields),
                spec: ScenarioSpec::Script(CommandSection {
                    file_providers: templatable_file_providers(scenario_fields),
                    ..CommandSection::empty()
                }),
                ..ScenarioConfig::empty()
            },
            environment: EnvironmentConfig {
                variable_definitions: variable_definitions(env_fields.as_slice()),
                spec: EnvironmentSpec::Script(ScriptEnvironment {
                    setup: CommandSection::empty(),
                    teardown: CommandSection {
                        file_providers: templatable_file_providers(env_fields.as_slice()),
                        ..CommandSection::empty()
                    },
                }),
                ..EnvironmentConfig::empty()
            },
            ..TestPlanConfig::empty()
        };
        let result = test_plan.try_template(
            &mut Vec::new(),
            &StableSource::TestPlan,
            &template_context(all_fields.as_slice()),
        );

        assert!(
            result.is_ok(),
            "expected templating to succeed, got {:?}",
            result
        );
    }

    /// Helper for creating a test plan for Template tests
    fn template_test_plan(
        scenario_variable_defs: &[&str],
        scenario_fields: &[&str],
        env_variable_defs: &[&str],
        env_fields: &[&str],
    ) -> TestPlanConfig {
        TestPlanConfig {
            scenario: ScenarioConfig {
                variable_definitions: variable_definitions(scenario_variable_defs),
                spec: ScenarioSpec::Script(CommandSection {
                    file_providers: templatable_file_providers(scenario_fields),
                    ..CommandSection::empty()
                }),
                ..ScenarioConfig::empty()
            },
            environment: EnvironmentConfig {
                variable_definitions: variable_definitions(env_variable_defs),
                spec: EnvironmentSpec::Script(ScriptEnvironment {
                    setup: CommandSection::empty(),
                    teardown: CommandSection {
                        file_providers: templatable_file_providers(env_fields),
                        ..CommandSection::empty()
                    },
                }),
                ..EnvironmentConfig::empty()
            },
            ..TestPlanConfig::empty()
        }
    }

    /// Helper function for asserting template errors are as expected
    fn assert_test_plan_template_errors(
        test_plan: &mut TestPlanConfig,
        ctx: TemplateContext,
        expected_scenario_err_fields: &[&str],
        expected_env_err_fields: &[&str],
    ) {
        let (mut expected_err_messages, mut expected_err_paths) =
            expected_error_details(expected_scenario_err_fields, "scenario");
        let (expected_messages, expected_paths) =
            expected_error_details(expected_env_err_fields, "environment.teardown");
        expected_err_messages.extend(expected_messages);
        expected_err_paths.extend(expected_paths);
        expected_err_messages.sort();
        expected_err_paths.sort();

        assert_template_errors(test_plan, ctx, expected_err_messages, expected_err_paths);
    }

    #[test_case(&["missing"], &["scenario"], &["scenario"]; "single field defined and missing definition")]
    #[test_case(&["missing1", "missing2"], &["scenario1", "scenario2"], &["scenario1", "scenario2"]; "multiple fields defined and both missing definition")]
    #[test_case(&["scenario1", "missing2"], &["scenario1", "scenario2"], &["scenario2"]; "multiple fields defined and one missing definition")]
    #[test_case(&["not_provided"], &["not_provided"], &["not_provided"]; "single field defined with definition but variable not provided")]
    #[test_case(&["not_provided1", "not_provided2"], &["not_provided1", "not_provided2"], &["not_provided1", "not_provided2"]; "multiple fields defined with definition but variables not provided")]
    #[test]
    fn try_template_scenario_missing_variable_definitions(
        variable_defs: &[&str],
        fields: &[&str],
        expected_err_fields: &[&str],
    ) {
        let ctx = template_context(&["scenario", "scenario1", "scenario2"]);
        let mut test_plan = template_test_plan(variable_defs, fields, &[], &[]);

        assert_test_plan_template_errors(&mut test_plan, ctx, expected_err_fields, &[]);
    }

    #[test_case(&["missing"], &["environment"], &["environment"]; "single field defined and missing definition")]
    #[test_case(&["missing1", "missing2"], &["environment1", "environment2"], &["environment1", "environment2"]; "multiple fields defined and both missing definition")]
    #[test_case(&["environment1", "missing2"], &["environment1", "environment2"], &["environment2"]; "multiple fields defined and one missing definition")]
    #[test_case(&["not_provided"], &["not_provided"], &["not_provided"]; "single field defined with definition but variable not provided")]
    #[test_case(&["not_provided1", "not_provided2"], &["not_provided1", "not_provided2"], &["not_provided1", "not_provided2"]; "multiple fields defined with definition but variables not provided")]
    #[test]
    fn try_template_environment_missing_variable_definitions(
        variable_defs: &[&str],
        fields: &[&str],
        expected_err_fields: &[&str],
    ) {
        let ctx = template_context(&["environment", "environment1", "environment2"]);
        let mut test_plan = template_test_plan(&[], &[], variable_defs, fields);

        assert_test_plan_template_errors(&mut test_plan, ctx, &[], expected_err_fields);
    }

    #[test]
    fn try_template_missing_scenario_and_environment_variable_definitions() {
        let ctx = template_context(&["scenario", "environment"]);
        let mut test_plan = template_test_plan(&[], &["scenario"], &[], &["environment"]);

        assert_test_plan_template_errors(&mut test_plan, ctx, &["scenario"], &["environment"]);
    }

    #[test]
    fn try_template_missing_scenario_and_environment_variables_not_provided() {
        let ctx = template_context(&[]);
        let mut test_plan = template_test_plan(
            &["scenario"],
            &["scenario"],
            &["environment"],
            &["environment"],
        );

        assert_test_plan_template_errors(&mut test_plan, ctx, &["scenario"], &["environment"]);
    }

    // Tests for matrix expansion, variants, and matrix-related functionality

    fn test_plan_from_matrix_parts(
        variables: &[&str],
        dimensions: &[(&str, Vec<&str>)],
        include: &[HashMap<String, Scalar>],
    ) -> TestPlanConfig {
        let variables = template_context(variables);
        let dimensions: HashMap<String, Vec<Scalar>> = dimensions
            .iter()
            .map(|(k, v)| (k.to_string(), v.iter().map(|s| Scalar::from(*s)).collect()))
            .collect();

        TestPlanConfig {
            executions: Executions {
                name_template: None,
                variables: variables.variables().clone(),
                matrix_dimensions: dimensions,
                compound_dimensions: HashMap::from([("include".to_string(), include.to_vec())]),
            },
            ..TestPlanConfig::empty()
        }
    }

    #[test_case(
        &[],
        &[],
        &[],
        &[
            HashMap::new()
        ];
        "empty everything"
    )]
    #[test_case(
        &["foo", "bar"],
        &[],
        &[],
        &[
            variables_map!("foo" => "foo", "bar" => "bar")
        ];
        "just variables"
    )]
    #[test_case(
        &[],
        &[("key", vec!["a", "b", "c"])],
        &[],
        &[
            variables_map!("key" => "a"),
            variables_map!("key" => "b"), 
            variables_map!("key" => "c")
        ];
        "just matrix dimensions"
    )]
    #[test_case(
        &[],
        &[],
        &[variables_map!("foo" => "foo", "bar" => "bar")],
        &[variables_map!("foo" => "foo", "bar" => "bar")];
        "just include"
    )]
    #[test_case(
        &["foo"],
        &[("key", vec!["a", "b", "c"])],
        &[],
        &[
            variables_map!("foo" => "foo", "key" => "a"),
            variables_map!("foo" => "foo", "key" => "b"), 
            variables_map!("foo" => "foo", "key" => "c")
        ];
        "single key matrix with multiple entries and one variable"
    )]
    #[test_case(
        &[],
        &[("key1", vec!["a", "b", "c"]), ("key2", vec!["1", "2"])],
        &[],
        &[
            variables_map!("key1" => "a", "key2" => "1"),
            variables_map!("key1" => "a", "key2" => "2"),
            variables_map!("key1" => "b", "key2" => "1"),
            variables_map!("key1" => "b", "key2" => "2"),
            variables_map!("key1" => "c", "key2" => "1"),
            variables_map!("key1" => "c", "key2" => "2")
        ];
        "multiple keys with multiple entries and no variables"
    )]
    #[test_case(
        &["foo"],
        &[],
        &[variables_map!("bar" => "bar")],
        &[variables_map!("foo" => "foo", "bar" => "bar")];
        "single include and one variable"
    )]
    #[test_case(
        &[],
        &[("key1", vec!["a", "b", "c"])],
        &[variables_map!("bar" => "bar")],
        &[
            variables_map!("bar" => "bar", "key1" => "a"),
            variables_map!("bar" => "bar", "key1" => "b"),
            variables_map!("bar" => "bar", "key1" => "c"),
        ];
        "single include and single key matrix with multiple entries"
    )]
    #[test_case(
        &["foo"],
        &[("key1", vec!["a", "b", "c"])],
        &[variables_map!("bar" => "bar")],
        &[
            variables_map!("foo" => "foo", "bar" => "bar", "key1" => "a"),
            variables_map!("foo" => "foo", "bar" => "bar", "key1" => "b"),
            variables_map!("foo" => "foo", "bar" => "bar", "key1" => "c"),
        ];
        "single include single key matrix with multiple entries and one variable"
    )]
    #[test]
    fn matrix_expansion(
        variables: &[&str],
        dimensions: &[(&str, Vec<&str>)],
        include: &[HashMap<String, Scalar>],
        expected_variables_maps: &[HashMap<String, Scalar>],
    ) {
        let test_plan = test_plan_from_matrix_parts(variables, dimensions, include);

        let executions: Vec<_> = test_plan.try_iter_executions().unwrap().collect();
        assert_eq!(
            executions.len(),
            expected_variables_maps.len(),
            "test the executions from try_iter_executions have the expected combination count"
        );
        assert!(
            executions
                .iter()
                .all(|(_, e)| !e.executions.has_dimensions()),
            "expected all executions to have no dimensions"
        );

        let n_executions = test_plan.executions.n_executions();
        assert_eq!(
            n_executions,
            expected_variables_maps.len(),
            "test that the number of executions generated using try_iter_executions matches n_executions"
        );

        // Get the expanded variables to make sure this outputs the same variables as try_iter_executions
        let expanded_variables = test_plan
            .executions
            .try_expand()
            .expect("expansion to succeed");

        // Check each execution has the expected combinations in the order expected
        for (i, (_, execution)) in executions.iter().enumerate() {
            let expected_variables = expected_variables_maps[i].clone();
            let expanded = expanded_variables[i].1.clone();

            assert_eq!(
                execution.executions.variables, expected_variables,
                "test the combination matches the expected one"
            );
            assert_eq!(
                execution.executions.variables, expanded,
                "test the combination from try_iter_executions matches the combination from try_expand"
            );
        }
    }

    #[test_case(0, true; "first execution")]
    #[test_case(1, true; "second execution")]
    #[test_case(2, true; "third execution")]
    #[test_case(3, false; "index is n_executions")]
    #[test_case(9, false; "index greater than n_executions")]
    #[test]
    fn try_expand_execution_returns_expected_output(index: usize, is_some: bool) {
        let tp = test_plan_from_matrix_parts(
            &["foo"],
            &[("key1", vec!["a", "b", "c"])],
            &[variables_map!("bar" => "bar")],
        );

        assert_eq!(tp.executions.n_executions(), 3, "num executions");

        let res = tp.try_expand_execution(index);
        assert!(res.is_ok(), "{res:?}");

        assert_eq!(res.unwrap().is_some(), is_some, "is_some");
    }

    #[test]
    fn check_success() {
        let test_plan = TestPlanConfig {
            scenario: ScenarioConfig {
                spec: ScenarioSpec::Script(cmd_with_inline_file()),
                ..ScenarioConfig::empty()
            },
            environment: EnvironmentConfig {
                spec: EnvironmentSpec::Script(ScriptEnvironment {
                    setup: CommandSection::empty(),
                    teardown: cmd_with_inline_file(),
                }),
                ..EnvironmentConfig::empty()
            },
            ..TestPlanConfig::empty()
        };

        let ctx = Context::new();

        let res = test_plan.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}");
    }

    #[test_case(
        cmd_with_required_file(),
        CommandSection::empty(),
        &[checks::ErrorKind::RequiredFileMissing];
        "scenario only"
    )]
    #[test_case(
        CommandSection::empty(),
        cmd_with_required_file(),
        &[checks::ErrorKind::RequiredFileMissing];
        "environment only"
    )]
    #[test_case(
        cmd_with_required_file(),
        cmd_with_required_file(),
        &[checks::ErrorKind::RequiredFileMissing, checks::ErrorKind::RequiredFileMissing];
        "scenario and environment"
    )]
    #[test]
    fn try_check_errors(
        scenario_cmd: CommandSection,
        environment_cmd: CommandSection,
        expected_err_kinds: &[checks::ErrorKind],
    ) {
        let test_plan = TestPlanConfig {
            scenario: ScenarioConfig {
                spec: ScenarioSpec::Script(scenario_cmd),
                ..ScenarioConfig::empty()
            },
            environment: EnvironmentConfig {
                spec: EnvironmentSpec::Script(ScriptEnvironment {
                    setup: CommandSection::empty(),
                    teardown: environment_cmd,
                }),
                ..EnvironmentConfig::empty()
            },
            ..TestPlanConfig::empty()
        };

        let ctx = Context::new();

        assert_check_errors(test_plan, &ctx, expected_err_kinds);
    }

    const VALID_SCENARIO: &str = indoc!(
        r#"
            name: scenario
            description: a scenario
            command:
              name: scenario.sh
              kind: inline
              content: "echo hi"
        "#
    );

    const VALID_ENVIRONMENT: &str = indoc!(
        r#"
            name: environment
            description: an environment
            setup:
              command:
                name: setup.sh
                kind: inline
                content: "echo up"
            teardown:
              command:
                name: teardown.sh
                kind: inline
                content: "echo down"
        "#
    );

    fn indent(s: &str) -> String {
        s.lines().map(|l| format!("    {l}\n")).collect::<String>()
    }

    /// Load a test plan whose scenario and environment sections are the given YAML snippets,
    /// writing `scenario.yaml` and `environment.yaml` alongside it for `from` sections.
    async fn unknown_keys_for(
        scenario_section: &str,
        environment_section: &str,
        scenario_file: &str,
        environment_file: &str,
    ) -> Vec<String> {
        let temp = TempDir::new().unwrap();
        let tp = format!(
            "name: tp\ndescription: tp\nscenario:\n{}environment:\n{}",
            indent(scenario_section),
            indent(environment_section),
        );
        temp.child("test-plan.yaml").write_str(&tp).unwrap();
        temp.child("scenario.yaml")
            .write_str(scenario_file)
            .unwrap();
        temp.child("environment.yaml")
            .write_str(environment_file)
            .unwrap();

        let loaded = TestPlanConfig::try_load_and_resolve_from_path(
            temp.child("test-plan.yaml").to_path_buf(),
            &Context::new(),
        )
        .await
        .unwrap_or_else(|e| panic!("test plan failed to load: {e}\n{tp}"));

        let mut keys = loaded.unknown_keys;
        keys.sort();
        keys
    }

    fn inline(content: &str) -> String {
        format!("inline:\n{}", indent(content))
    }

    const FROM_SCENARIO: &str = "from:\n  kind: local\n  relative_path: scenario.yaml\n";
    const FROM_ENVIRONMENT: &str = "from:\n  kind: local\n  relative_path: environment.yaml\n";

    #[tokio::test]
    async fn all_warnings_lists_each_unknown_key_then_warnings() {
        let temp = TempDir::new().unwrap();
        let tp = format!(
            "name: tp\ndescription: tp\ntypo: 1\nmatrix:\n  foo: [a, b]\nscenario:\n{}environment:\n{}",
            indent(&inline(&format!("{VALID_SCENARIO}typo: 1\n"))),
            indent(&inline(VALID_ENVIRONMENT)),
        );
        temp.child("test-plan.yaml").write_str(&tp).unwrap();

        let loaded = TestPlanConfig::try_load_and_resolve_from_path(
            temp.child("test-plan.yaml").to_path_buf(),
            &Context::new(),
        )
        .await
        .unwrap_or_else(|e| panic!("test plan failed to load: {e}\n{tp}"));

        assert_eq!(
            loaded.warnings(),
            [
                r#"Unknown or deprecated key "typo""#,
                r#"Unknown or deprecated key "scenario.inline.typo""#,
                "`matrix` is deprecated: move it under `executions` before support is removed",
            ]
        );
    }

    #[tokio::test]
    async fn unknown_keys_in_inline_sections_are_reported() {
        let scenario = inline(&format!("{VALID_SCENARIO}typo: 1\n"));
        let environment = inline(&format!("{VALID_ENVIRONMENT}typo: 1\n"));

        let keys = unknown_keys_for(&scenario, &environment, "", "").await;

        assert_eq!(keys, ["environment.inline.typo", "scenario.inline.typo"]);
    }

    #[tokio::test]
    async fn unknown_keys_in_nested_inline_section_are_reported() {
        let environment =
            inline(&VALID_ENVIRONMENT.replacen("  command:", "  typo: 1\n  command:", 1));

        let keys = unknown_keys_for(&inline(VALID_SCENARIO), &environment, "", "").await;

        assert_eq!(keys, ["environment.inline.setup.typo"]);
    }

    #[tokio::test]
    async fn unknown_keys_in_from_files_are_reported() {
        let scenario_file = format!("{VALID_SCENARIO}typo: 1\n");
        let environment_file = format!("{VALID_ENVIRONMENT}typo: 1\n");

        let keys = unknown_keys_for(
            FROM_SCENARIO,
            FROM_ENVIRONMENT,
            &scenario_file,
            &environment_file,
        )
        .await;

        assert_eq!(
            keys,
            [
                "environment[environment.yaml].typo",
                "scenario[scenario.yaml].typo"
            ]
        );
    }

    #[tokio::test]
    async fn unknown_keys_in_overrides_are_reported() {
        let scenario = format!("{FROM_SCENARIO}overrides:\n  typo: 1\n");
        let environment = format!("{FROM_ENVIRONMENT}overrides:\n  setup:\n    typo: 1\n");

        let keys =
            unknown_keys_for(&scenario, &environment, VALID_SCENARIO, VALID_ENVIRONMENT).await;

        assert_eq!(
            keys,
            [
                "environment.overrides.setup.typo",
                "scenario.overrides.typo"
            ]
        );
    }

    #[tokio::test]
    async fn unknown_keys_are_attributed_to_base_file_or_overrides() {
        let scenario_file = format!("{VALID_SCENARIO}base_typo: 1\n");
        let scenario = format!("{FROM_SCENARIO}overrides:\n  override_typo: 1\n");

        let keys =
            unknown_keys_for(&scenario, &inline(VALID_ENVIRONMENT), &scenario_file, "").await;

        assert_eq!(
            keys,
            [
                "scenario.overrides.override_typo",
                "scenario[scenario.yaml].base_typo"
            ]
        );
    }

    #[tokio::test]
    async fn unknown_keys_in_override_sequence_items_use_override_index() {
        // The items differ in shape so that matching the override item against the base item,
        // which `merge_yaml` puts first, would wrongly report `path` as unknown.
        let scenario_file = formatdoc!(
            r#"
                {VALID_SCENARIO}file_providers:
                  - name: base.txt
                    env_var: BASE
                    kind: inline
                    content: x
            "#
        );
        let scenario = formatdoc!(
            r#"
                {FROM_SCENARIO}overrides:
                  file_providers:
                    - name: override.txt
                      env_var: OVERRIDE
                      kind: relative_path
                      path: override.txt
                      typo: 1
            "#
        );

        let keys =
            unknown_keys_for(&scenario, &inline(VALID_ENVIRONMENT), &scenario_file, "").await;

        assert_eq!(keys, ["scenario.overrides.file_providers[0].typo"]);
    }

    #[tokio::test]
    async fn valid_overrides_report_no_unknown_keys() {
        let scenario = format!("{FROM_SCENARIO}overrides:\n  name: renamed\n");

        let keys =
            unknown_keys_for(&scenario, &inline(VALID_ENVIRONMENT), VALID_SCENARIO, "").await;

        assert!(keys.is_empty(), "got {keys:?}");
    }
}
