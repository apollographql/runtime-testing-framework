//! The default `test-plan.yaml`: points at the scenario and environment files.
use crate::{ENVIRONMENT_FILE, SCENARIO_FILE};
use rtf_config::{
    formats::{ConfigSpec, RawMatrix, RawTestPlanConfig},
    providers::file::RawSource,
};
use std::collections::HashMap;
use yaml_serde::Value;

pub(crate) fn new_test_plan(name: &str) -> RawTestPlanConfig {
    RawTestPlanConfig {
        name: name.to_string(),
        description: "Requests the welcome page of an nginx server".to_string(),
        variables: HashMap::new(),
        matrix: RawMatrix::default(),
        custom_providers: Vec::new(),
        scenario: local_config(SCENARIO_FILE),
        environment: local_config(ENVIRONMENT_FILE),
    }
}

/// Point a scenario or environment section at a file, relative to the test plan.
///
/// The builder uses this when writing so the references always match the files it writes, even
/// for a test plan that was built or loaded elsewhere. Any `overrides` are kept. A section defined
/// `inline` has no file to point at, so it is left as it is.
pub(crate) fn with_local_file(spec: ConfigSpec, relative_path: &str) -> ConfigSpec {
    match spec {
        ConfigSpec::From { overrides, .. } => ConfigSpec::From {
            from: RawSource::Local {
                relative_path: relative_path.into(),
            },
            overrides,
        },
        ConfigSpec::Inline { .. } => spec,
    }
}

fn local_config(relative_path: &str) -> ConfigSpec {
    ConfigSpec::From {
        from: RawSource::Local {
            relative_path: relative_path.into(),
        },
        overrides: Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_local_file_replaces_the_source_and_keeps_overrides() {
        let overrides: Value = yaml_serde::from_str("description: overridden").unwrap();
        let spec = ConfigSpec::From {
            from: RawSource::Local {
                relative_path: "somewhere/else.yaml".into(),
            },
            overrides: overrides.clone(),
        };

        assert_eq!(
            with_local_file(spec, "scenario.yaml"),
            ConfigSpec::From {
                from: RawSource::Local {
                    relative_path: "scenario.yaml".into()
                },
                overrides,
            }
        );
    }
}
