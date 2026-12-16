//! Programmatic construction of test plans for the Apollo Runtime Testing Framework.
mod environment;
mod scenario;
mod test_plan;

use rtf_config::{
    context::{PathKind, ResolutionContext},
    formats::{
        EnvironmentConfig, EnvironmentPrepare, RawTestPlanConfig, ScenarioConfig, ScenarioExecution,
    },
};
use std::{
    io,
    path::{Path, PathBuf},
};

/// Errors that can occur while writing out a test plan.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// An IO error occurred while writing the test plan.
    #[error(transparent)]
    Io(#[from] io::Error),

    /// The target directory already exists and contains files.
    #[error("cannot create test plan directory {}: it already exists and is not empty", .0.display())]
    TargetDirectoryNotEmpty(PathBuf),

    /// The target path already exists and is a file.
    #[error("cannot create test plan directory {}: a file with that name already exists", .0.display())]
    TargetPathIsFile(PathBuf),

    /// A config file could not be serialized to YAML.
    #[error(transparent)]
    Yaml(#[from] yaml_serde::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

const TEST_PLAN_FILE: &str = "test-plan.yaml";
const ENVIRONMENT_FILE: &str = "environment.yaml";
const SCENARIO_FILE: &str = "scenario.yaml";
const DEFAULT_NAME: &str = "sample-test-plan";

/// Builds a test plan from typed config structs and writes it out to a new directory on disk.
///
/// Call [`TestPlanBuilder::write`] to create the test plan directory and the `test-plan.yaml`,
/// `environment.yaml` and `scenario.yaml` files inside it.
#[derive(Debug, Clone)]
pub struct TestPlanBuilder {
    test_plan: RawTestPlanConfig,
    environment: EnvironmentConfig<EnvironmentPrepare>,
    scenario: ScenarioConfig<ScenarioExecution>,
}

impl TestPlanBuilder {
    /// Start building a test plan.
    pub fn new() -> Self {
        Self::default()
    }

    /// Run the test plan against a kubernetes environment.
    pub fn k8s_environment(mut self) -> Self {
        self.environment = environment::k8s::default(DEFAULT_NAME);
        self
    }

    /// Creates a directory, `dir`, and writes all test plan files to it.
    ///
    /// The target directory must either not exist or be an empty directory.
    pub fn write(&self, dir: impl AsRef<Path>, ctx: &impl ResolutionContext) -> Result<()> {
        let dir = dir.as_ref();
        let files = [
            (TEST_PLAN_FILE, yaml_serde::to_string(&self.test_plan)?),
            (ENVIRONMENT_FILE, yaml_serde::to_string(&self.environment)?),
            (SCENARIO_FILE, yaml_serde::to_string(&self.scenario)?),
        ];

        match ctx.path_kind(dir) {
            PathKind::File => Err(Error::TargetPathIsFile(dir.to_path_buf())),
            PathKind::OccupiedDir => Err(Error::TargetDirectoryNotEmpty(dir.to_path_buf())),
            PathKind::Missing | PathKind::EmptyDir => {
                ctx.create_dir_all(dir)?;

                for (file_name, content) in files {
                    ctx.write(dir.join(file_name), &content)?;
                }

                Ok(())
            }
        }
    }
}

impl Default for TestPlanBuilder {
    /// A simple test plan: an alpine container that requests the welcome page of an nginx
    /// server running in docker compose.
    fn default() -> Self {
        Self {
            test_plan: test_plan::default(DEFAULT_NAME, SCENARIO_FILE, ENVIRONMENT_FILE),
            environment: environment::docker_compose::docker_compose(DEFAULT_NAME),
            scenario: scenario::default(DEFAULT_NAME),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use assert_fs::{TempDir, prelude::*};
    use rtf_config::{
        context::Context,
        formats::{LoadedTestPlan, PrepareOnlyTestPlanConfig},
    };
    use std::collections::HashMap;

    #[test]
    fn write_accepts_empty_directory() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.create_dir_all().unwrap();

        TestPlanBuilder::new()
            .write(target.path(), &Context::new())
            .unwrap();
    }

    #[test]
    fn write_creates_the_directory_and_the_three_config_files() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");

        TestPlanBuilder::new()
            .write(target.path(), &Context::new())
            .unwrap();

        for file in [TEST_PLAN_FILE, ENVIRONMENT_FILE, SCENARIO_FILE] {
            target.child(file).assert(predicates::path::is_file());
        }
    }

    #[test]
    fn write_errors_when_target_is_a_file() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.write_str("not a directory").unwrap();

        let err = TestPlanBuilder::new()
            .write(target.path(), &Context::new())
            .unwrap_err();

        assert!(
            matches!(err, Error::TargetPathIsFile(_)),
            "Expected Error::TargetPathIsFile, got: {err:?}"
        );
    }

    #[test]
    fn write_errors_without_modifying_a_non_empty_directory() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.child("existing.txt").write_str("keep me!").unwrap();

        let err = TestPlanBuilder::new()
            .write(target.path(), &Context::new())
            .unwrap_err();

        assert!(
            matches!(err, Error::TargetDirectoryNotEmpty(_)),
            "Expected Error::TargetDirectoryNotEmpty, got: {err:?}"
        );
        target.child("existing.txt").assert("keep me!");
        target
            .child(TEST_PLAN_FILE)
            .assert(predicates::path::missing());
    }

    async fn assert_loads_and_passes_static_checks(builder: TestPlanBuilder) {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("my-plan");
        let ctx = Context::new();
        builder.write(&dir, &ctx).unwrap();

        let LoadedTestPlan {
            test_plan,
            unknown_keys,
            ..
        } = PrepareOnlyTestPlanConfig::try_load_and_resolve_from_path(
            dir.join(TEST_PLAN_FILE),
            &ctx,
        )
        .await
        .unwrap();
        let (templated, checked) = test_plan
            .try_template_and_check_variants(&HashMap::new(), true, &ctx)
            .unwrap();

        assert!(unknown_keys.is_empty(), "unknown keys: {unknown_keys:?}");
        assert!(templated.is_ok(), "templating failed: {templated:?}");
        assert!(checked.is_ok(), "static checks failed: {checked:?}");
    }

    #[tokio::test]
    async fn docker_compose_plan_loads_and_passes_static_checks() {
        assert_loads_and_passes_static_checks(TestPlanBuilder::new()).await;
    }

    #[tokio::test]
    async fn k8s_plan_loads_and_passes_static_checks() {
        assert_loads_and_passes_static_checks(TestPlanBuilder::new().k8s()).await;
    }
}
