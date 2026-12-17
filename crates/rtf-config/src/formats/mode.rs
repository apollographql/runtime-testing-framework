use crate::{
    formats::{EnvironmentPrepare, EnvironmentSpec, ScenarioSpec},
    run::{RunEnvironment, RunScenario, ValidateEnvironment, ValidateScenario},
};
use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Debug;

pub trait Prepare: Clone + Debug {
    type Scenario: ValidateScenario + DeserializeOwned + Serialize + Debug;
    type Environment: ValidateEnvironment + DeserializeOwned + Serialize + Debug;
}

pub trait Run: Prepare
where
    Self::Scenario: RunScenario,
    Self::Environment: RunEnvironment,
{
}

/// Marker for test plans that accept any scenario/environment spec.
#[derive(Debug, Clone, PartialEq)]
pub struct Generic;

impl Prepare for Generic {
    type Scenario = ScenarioSpec;
    type Environment = EnvironmentSpec;
}

impl Run for Generic {}

/// Test plans that can be prepared and validated, but not executed.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepareOnly;

impl Prepare for PrepareOnly {
    type Scenario = ScenarioSpec;
    type Environment = EnvironmentPrepare;
}
