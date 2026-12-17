//! Programmatic construction of test plans for the Apollo Runtime Testing Framework.
use rtf_config::{
    context::{PathKind, ResolutionContext},
    formats::{RawTestPlanConfig, ScenarioConfig, ScenarioExecution},
};
use std::{
    io,
    path::{Path, PathBuf},
};

use crate::{environment::Environment, scenario::new_scenario, test_plan::new_test_plan};

pub(crate) const DATA_DIR: &str = "data";

mod environment;
mod scenario;
mod test_plan;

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

/// Builds a test plan from typed config structs and writes it out to a new directory on disk.
///
/// Call [`TestPlanBuilder::write`] to create the test plan directory containing `test-plan.yaml`,
/// `environment.yaml` and `scenario.yaml`. Resources the environment needs, such as a docker
/// compose file or Kubernetes manifest, are written to a `data` subdirectory and referenced
/// by relative path.
#[derive(Debug, Clone)]
pub struct TestPlanBuilder {
    name: String,
    test_plan: RawTestPlanConfig,
    environment: Environment,
    scenario: ScenarioConfig<ScenarioExecution>,
}

impl TestPlanBuilder {
    /// Start building a test plan with the given name.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();

        Self {
            test_plan: new_test_plan(&name),
            environment: Environment::new_docker_compose(&name),
            scenario: new_scenario(&name),
            name,
        }
    }

    /// Run the test plan against a kubernetes environment.
    pub fn k8s_environment(mut self) -> Self {
        self.environment = Environment::new_k8s(&self.name);
        self
    }

    /// Creates a directory, `dir`, and writes all test plan files to it.
    ///
    /// The target directory must either not exist or be an empty directory.
    pub fn write(&self, dir: impl AsRef<Path>, ctx: &impl ResolutionContext) -> Result<()> {
        let dir = dir.as_ref();
        let test_plan = self.test_plan_with_local_files();

        let mut files = vec![
            (
                TEST_PLAN_FILE.to_string(),
                yaml_serde::to_string(&test_plan)?,
            ),
            (
                ENVIRONMENT_FILE.to_string(),
                yaml_serde::to_string(self.environment.config())?,
            ),
            (
                SCENARIO_FILE.to_string(),
                yaml_serde::to_string(&self.scenario)?,
            ),
        ];
        files.extend(
            self.environment
                .files()
                .iter()
                .map(|file| (file.relative_path(), file.content.to_string())),
        );

        match ctx.path_kind(dir) {
            PathKind::File => Err(Error::TargetPathIsFile(dir.to_path_buf())),
            PathKind::OccupiedDir => Err(Error::TargetDirectoryNotEmpty(dir.to_path_buf())),
            PathKind::Missing | PathKind::EmptyDir => {
                ctx.create_dir_all(dir)?;

                for (relative_path, content) in files {
                    let path = dir.join(relative_path);
                    if let Some(parent) = path.parent() {
                        ctx.create_dir_all(parent)?;
                    }
                    ctx.write(path, &content)?;
                }

                Ok(())
            }
        }
    }

    /// Returns the test plan with its `scenario` and `environment` pointed at the files this
    /// builder writes, so the references can never be out of date.
    fn test_plan_with_local_files(&self) -> RawTestPlanConfig {
        let mut test_plan = self.test_plan.clone();
        test_plan.scenario = test_plan::with_local_file(test_plan.scenario, SCENARIO_FILE);
        test_plan.environment = test_plan::with_local_file(test_plan.environment, ENVIRONMENT_FILE);
        test_plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{
        docker_compose::COMPOSE_FILE,
        k8s::{MANIFEST, MANIFEST_FILE},
    };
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

        TestPlanBuilder::new("my-test-plan")
            .write(target.path(), &Context::new())
            .unwrap();
    }

    #[test]
    fn write_creates_the_directory_and_the_config_files() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");

        TestPlanBuilder::new("my-test-plan")
            .write(target.path(), &Context::new())
            .unwrap();

        for file in [
            TEST_PLAN_FILE,
            ENVIRONMENT_FILE,
            SCENARIO_FILE,
            &format!("{DATA_DIR}/{COMPOSE_FILE}"),
        ] {
            target.child(file).assert(predicates::path::is_file());
        }
    }

    #[test]
    fn write_references_the_environment_files_by_relative_path() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");

        TestPlanBuilder::new("my-test-plan")
            .k8s_environment()
            .write(target.path(), &Context::new())
            .unwrap();

        target.child(DATA_DIR).child(MANIFEST_FILE).assert(MANIFEST);
        target
            .child(ENVIRONMENT_FILE)
            .assert(predicates::str::contains("kind: relative_path"))
            .assert(predicates::str::contains("path: data/manifest.yaml"));
    }

    #[test]
    fn write_points_the_test_plan_at_the_files_it_writes() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        let mut builder = TestPlanBuilder::new("my-test-plan");
        builder.test_plan.scenario =
            test_plan::with_local_file(builder.test_plan.scenario, "wrong-scenario.yaml");
        builder.test_plan.environment =
            test_plan::with_local_file(builder.test_plan.environment, "wrong-environment.yaml");

        builder.write(target.path(), &Context::new()).unwrap();

        let test_plan = target.child(TEST_PLAN_FILE);
        test_plan.assert(predicates::str::contains("relative_path: scenario.yaml"));
        test_plan.assert(predicates::str::contains("relative_path: environment.yaml"));
    }

    #[test]
    fn write_errors_when_target_is_a_file() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.write_str("not a directory").unwrap();

        let err = TestPlanBuilder::new("my-test-plan")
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

        let err = TestPlanBuilder::new("my-test-plan")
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
        let mut ctx = Context::new();
        builder.write(&dir, &ctx).unwrap();

        let LoadedTestPlan {
            test_plan,
            sources,
            unknown_keys,
        } = PrepareOnlyTestPlanConfig::try_load_and_resolve_from_path(
            dir.join(TEST_PLAN_FILE),
            &ctx,
        )
        .await
        .unwrap();
        // Relative files are resolved against the sources, as `rtf template --check` does
        ctx.set_sources(sources);
        let (templated, checked) = test_plan
            .try_template_and_check_variants(&HashMap::new(), true, &ctx)
            .unwrap();

        assert!(unknown_keys.is_empty(), "unknown keys: {unknown_keys:?}");
        assert!(templated.is_ok(), "templating failed: {templated:?}");
        assert!(checked.is_ok(), "static checks failed: {checked:?}");
    }

    #[tokio::test]
    async fn docker_compose_plan_loads_and_passes_static_checks() {
        assert_loads_and_passes_static_checks(TestPlanBuilder::new("my-test-plan")).await;
    }

    #[tokio::test]
    async fn k8s_plan_loads_and_passes_static_checks() {
        assert_loads_and_passes_static_checks(
            TestPlanBuilder::new("my-test-plan").k8s_environment(),
        )
        .await;
    }
}
