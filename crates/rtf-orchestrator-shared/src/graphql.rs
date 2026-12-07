//! GraphQL representations of the shared orchestrator types.
//!
//! Maps are exposed as lists of entries with a `key` field and scalar template values as the JSON
//! scalar.
use crate::{
    known_test_plan::Role,
    test_plan_details::{
        DayCounts, EnvironmentSummary, ManifestEntry, ManifestEnvironmentSummary, MatrixSummary,
        TestPlanDetails, TestPlanHistory, VariableDeclaration, VariableValue,
    },
    workload_config::WorkloadConfigPatch,
};
use async_graphql::{ComplexObject, Enum, Json, Object, SimpleObject};
use rtf_config::templating::Scalar;
use rtf_core::variables::VariableOverride;
use std::collections::HashMap;

fn json_scalars(values: &[Scalar]) -> Vec<Json<Scalar>> {
    values.iter().cloned().map(Json).collect()
}

#[derive(SimpleObject)]
pub struct ScalarEntry {
    pub key: String,
    pub value: Json<Scalar>,
}

impl ScalarEntry {
    /// Ordered by key.
    pub fn from_map<'a>(map: impl IntoIterator<Item = (&'a String, &'a Scalar)>) -> Vec<Self> {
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
    pub key: String,
    pub values: Vec<Json<Scalar>>,
}

#[derive(SimpleObject)]
pub struct CompoundGroupEntry {
    pub key: String,
    pub entries: Vec<Vec<ScalarEntry>>,
}

#[derive(SimpleObject)]
pub struct DayCountsEntry {
    /// The day, formatted as `YYYY-MM-DD`.
    pub key: String,
    #[graphql(flatten)]
    pub counts: DayCounts,
}

#[derive(SimpleObject)]
pub struct NodeLabelWeightEntry {
    /// The node label value.
    pub key: String,
    pub weight: u32,
}

#[derive(SimpleObject)]
pub struct AssociatedUserEntry {
    /// The user's email.
    pub key: String,
    pub role: Role,
}

/// A variable override: exactly one of `scalar`, `array` or `compound` is set.
#[derive(SimpleObject)]
pub struct VariableOverrideEntry {
    pub key: String,
    pub scalar: Option<Json<Scalar>>,
    pub array: Option<Vec<Json<Scalar>>>,
    pub compound: Option<Vec<Vec<ScalarEntry>>>,
}

impl VariableOverrideEntry {
    /// Ordered by key.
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

#[derive(SimpleObject)]
pub struct RegisteredVariablesEntry {
    /// The name the variables are registered under.
    pub key: String,
    pub variables: Vec<VariableOverrideEntry>,
}

#[ComplexObject]
impl TestPlanDetails {
    /// What the environment deploys, resolved for the first matrix variant. Null if the
    /// environment is skipped entirely.
    async fn environment(&self) -> Option<&EnvironmentSummary> {
        self.environment.as_ref()
    }
}

/// Exactly one of `scalar` or `dimension` is set.
#[Object]
impl VariableValue {
    /// The value the test plan sets.
    async fn scalar(&self) -> Option<Json<Scalar>> {
        match self {
            Self::Scalar(s) => Some(Json(s.clone())),
            Self::Dimension(_) => None,
        }
    }

    /// The values of the matrix dimension supplying this variable.
    async fn dimension(&self) -> Option<Vec<Json<Scalar>>> {
        match self {
            Self::Scalar(_) => None,
            Self::Dimension(values) => Some(json_scalars(values)),
        }
    }
}

#[ComplexObject]
impl VariableDeclaration {
    async fn default(&self) -> Option<Json<Scalar>> {
        self.default.clone().map(Json)
    }

    async fn allowed_values(&self) -> Option<Vec<Json<Scalar>>> {
        self.allowed_values.as_deref().map(json_scalars)
    }
}

#[ComplexObject]
impl MatrixSummary {
    async fn dimensions(&self) -> Vec<ScalarListEntry> {
        self.dimensions
            .iter()
            .map(|(key, values)| ScalarListEntry {
                key: key.clone(),
                values: json_scalars(values),
            })
            .collect()
    }

    async fn compound_groups(&self) -> Vec<CompoundGroupEntry> {
        self.compound_groups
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

#[Object]
impl EnvironmentSummary {
    async fn kind(&self) -> EnvironmentKind {
        match self {
            Self::DockerCompose(_) => EnvironmentKind::DockerCompose,
            Self::K8s(_) => EnvironmentKind::K8s,
        }
    }

    /// In provider order, which is the order docker compose merges files in.
    async fn manifests(&self) -> &[ManifestEntry] {
        &self.manifest_summary().manifests
    }

    async fn manifests_vary_by_matrix(&self) -> bool {
        self.manifest_summary().manifests_vary_by_matrix
    }

    async fn resolved_for_variant(&self) -> Option<&str> {
        self.manifest_summary().resolved_for_variant.as_deref()
    }
}

impl EnvironmentSummary {
    fn manifest_summary(&self) -> &ManifestEnvironmentSummary {
        match self {
            Self::DockerCompose(s) | Self::K8s(s) => s,
        }
    }
}

#[ComplexObject]
impl TestPlanHistory {
    async fn runs_by_day(&self) -> Vec<DayCountsEntry> {
        self.runs_by_day
            .iter()
            .map(|(key, counts)| DayCountsEntry {
                key: key.clone(),
                counts: *counts,
            })
            .collect()
    }
}

#[ComplexObject]
impl WorkloadConfigPatch {
    async fn node_label_weights(&self) -> Option<Vec<NodeLabelWeightEntry>> {
        self.node_label_weights.as_ref().map(|weights| {
            weights
                .iter()
                .map(|(key, weight)| NodeLabelWeightEntry {
                    key: key.clone(),
                    weight: *weight,
                })
                .collect()
        })
    }
}
