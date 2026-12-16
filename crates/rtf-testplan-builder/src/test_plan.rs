//! The default `test-plan.yaml`: points at the scenario and environment files.
use rtf_config::{
    formats::{ConfigSpec, RawMatrix, RawTestPlanConfig},
    providers::file::RawSource,
};
use std::collections::HashMap;
use yaml_serde::Value;

pub(crate) fn default(
    name: &str,
    scenario_path: &str,
    environment_path: &str,
) -> RawTestPlanConfig {
    RawTestPlanConfig {
        name: name.to_string(),
        description: "Runs a scenario against a docker compose environment".to_string(),
        variables: HashMap::new(),
        matrix: RawMatrix::default(),
        custom_providers: Vec::new(),
        scenario: local_config(scenario_path),
        environment: local_config(environment_path),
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
