//! Details of a test plan sourced from its file in GitHub, along with its run history.
//!
//! Maps are exposed as lists of entries with a `key` field and scalar template values as the JSON
//! scalar.
use async_graphql::{Enum, Json, Object, SimpleObject};
use rtf_config::templating::Scalar;
use rtf_core::variables::VariableOverride;
use rtf_orchestrator_shared::test_plan_details::{
    self as shared, ConfigSection, DayCounts, DurationHistogram, HistoryWindow, ManifestEntry,
    ManifestEnvironmentSummary, TestPlanSource,
};
use std::collections::HashMap;

fn json_scalars(values: &[Scalar]) -> Vec<Json<Scalar>> {
    values.iter().cloned().map(Json).collect()
}

#[derive(SimpleObject)]
pub struct ScalarEntry {
    key: String,
    value: Json<Scalar>,
}

impl ScalarEntry {
    fn from_map<'a>(map: impl IntoIterator<Item = (&'a String, &'a Scalar)>) -> Vec<Self> {
        let mut entries: Vec<Self> = map
            .into_iter()
            .map(|(key, value)| Self {
                key: key.clone(),
                value: Json(value.clone()),
            })
            .collect();
        entries.sort_by(|a, b| a.key.cmp(&b.key));

        entries
    }
}

#[derive(SimpleObject)]
pub struct ScalarListEntry {
    key: String,
    values: Vec<Json<Scalar>>,
}

#[derive(SimpleObject)]
pub struct CompoundGroupEntry {
    key: String,
    entries: Vec<Vec<ScalarEntry>>,
}

#[derive(SimpleObject)]
pub struct DayCountsEntry {
    /// The date, formatted as `YYYY-MM-DD`.
    date: String,
    #[graphql(flatten)]
    counts: DayCounts,
}

/// A variable override: exactly one of `scalar`, `array` or `compound` is set.
#[derive(SimpleObject)]
pub struct VariableOverrideEntry {
    key: String,
    scalar: Option<Json<Scalar>>,
    array: Option<Vec<Json<Scalar>>>,
    compound: Option<Vec<Vec<ScalarEntry>>>,
}

impl VariableOverrideEntry {
    pub fn from_map(map: &HashMap<String, VariableOverride>) -> Vec<Self> {
        let mut entries: Vec<Self> = map
            .iter()
            .map(|(key, value)| {
                let (scalar, array, compound) = match value {
                    VariableOverride::Scalar(s) => (Some(Json(s.clone())), None, None),
                    VariableOverride::Array(values) => (None, Some(json_scalars(values)), None),
                    VariableOverride::Compound(groups) => (
                        None,
                        None,
                        Some(groups.iter().map(ScalarEntry::from_map).collect()),
                    ),
                };

                Self {
                    key: key.clone(),
                    scalar,
                    array,
                    compound,
                }
            })
            .collect();
        entries.sort_by(|a, b| a.key.cmp(&b.key));

        entries
    }
}

pub struct TestPlanDetails(pub shared::TestPlanDetails);

#[Object]
impl TestPlanDetails {
    async fn source(&self) -> &TestPlanSource {
        &self.0.source
    }

    async fn variables(&self) -> Vec<TestPlanVariable> {
        self.0
            .variables
            .iter()
            .cloned()
            .map(TestPlanVariable)
            .collect()
    }

    async fn executions(&self) -> ExecutionsSummary {
        ExecutionsSummary(self.0.executions.clone())
    }

    async fn environment(&self) -> Option<EnvironmentSummary> {
        self.0.environment.clone().map(EnvironmentSummary)
    }

    /// Keys in the test plan's config that RTF doesn't recognise. `warnings` already lists them.
    async fn unknown_keys(&self) -> &[String] {
        &self.0.unknown_keys
    }

    /// Everything to show the test plan's owners about its config, including its unknown keys.
    async fn warnings(&self) -> &[String] {
        &self.0.warnings
    }
}

pub struct TestPlanVariable(shared::TestPlanVariable);

#[Object]
impl TestPlanVariable {
    async fn name(&self) -> &str {
        &self.0.name
    }

    async fn declarations(&self) -> Vec<VariableDeclaration> {
        self.0
            .declarations
            .iter()
            .cloned()
            .map(VariableDeclaration)
            .collect()
    }

    async fn current_value(&self) -> Option<VariableValue> {
        self.0.current_value.clone().map(VariableValue)
    }

    async fn required(&self) -> bool {
        self.0.required
    }
}

pub struct VariableDeclaration(shared::VariableDeclaration);

#[Object]
impl VariableDeclaration {
    async fn section(&self) -> ConfigSection {
        self.0.section
    }

    async fn description(&self) -> &str {
        &self.0.description
    }

    async fn default(&self) -> Option<Json<Scalar>> {
        self.0.default.clone().map(Json)
    }

    async fn allowed_values(&self) -> Option<Vec<Json<Scalar>>> {
        self.0.allowed_values.as_deref().map(json_scalars)
    }
}

pub struct VariableValue(shared::VariableValue);

/// Exactly one of `scalar` or `dimension` is set.
#[Object]
impl VariableValue {
    async fn scalar(&self) -> Option<Json<Scalar>> {
        match &self.0 {
            shared::VariableValue::Scalar(s) => Some(Json(s.clone())),
            shared::VariableValue::Dimension(_) => None,
        }
    }

    async fn dimension(&self) -> Option<Vec<Json<Scalar>>> {
        match &self.0 {
            shared::VariableValue::Scalar(_) => None,
            shared::VariableValue::Dimension(values) => Some(json_scalars(values)),
        }
    }
}

pub struct ExecutionsSummary(shared::ExecutionsSummary);

#[Object]
impl ExecutionsSummary {
    async fn n_executions(&self) -> usize {
        self.0.n_executions
    }

    async fn matrix_dimensions(&self) -> Vec<ScalarListEntry> {
        self.0
            .matrix_dimensions
            .iter()
            .map(|(key, values)| ScalarListEntry {
                key: key.clone(),
                values: json_scalars(values),
            })
            .collect()
    }

    async fn compound_dimensions(&self) -> Vec<CompoundGroupEntry> {
        self.0
            .compound_dimensions
            .iter()
            .map(|(key, groups)| CompoundGroupEntry {
                key: key.clone(),
                entries: groups.iter().map(ScalarEntry::from_map).collect(),
            })
            .collect()
    }
}

#[derive(Enum, Copy, Clone, PartialEq, Eq)]
pub enum EnvironmentKind {
    DockerCompose,
    K8s,
}

pub struct EnvironmentSummary(shared::EnvironmentSummary);

impl EnvironmentSummary {
    fn manifest_summary(&self) -> &ManifestEnvironmentSummary {
        match &self.0 {
            shared::EnvironmentSummary::DockerCompose(s) | shared::EnvironmentSummary::K8s(s) => s,
        }
    }
}

#[Object]
impl EnvironmentSummary {
    async fn kind(&self) -> EnvironmentKind {
        match &self.0 {
            shared::EnvironmentSummary::DockerCompose(_) => EnvironmentKind::DockerCompose,
            shared::EnvironmentSummary::K8s(_) => EnvironmentKind::K8s,
        }
    }

    async fn manifests(&self) -> &[ManifestEntry] {
        &self.manifest_summary().manifests
    }

    async fn manifests_vary_by_execution(&self) -> bool {
        self.manifest_summary().manifests_vary_by_execution
    }

    async fn resolved_for_execution(&self) -> Option<&str> {
        self.manifest_summary().resolved_for_execution.as_deref()
    }
}

pub struct TestPlanHistory(pub shared::TestPlanHistory);

#[Object]
impl TestPlanHistory {
    async fn window(&self) -> HistoryWindow {
        self.0.window
    }

    async fn runs_by_day(&self) -> Vec<DayCountsEntry> {
        self.0
            .runs_by_day
            .iter()
            .map(|(key, counts)| DayCountsEntry {
                date: key.clone(),
                counts: *counts,
            })
            .collect()
    }

    async fn execution_durations(&self) -> &DurationHistogram {
        &self.0.execution_durations
    }
}
