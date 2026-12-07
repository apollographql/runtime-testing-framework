use crate::workload_config::WorkloadConfigPatch;
use async_graphql::Enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// A Test Plan registered with the orchestrator, identifiable by UUID or name for triggering and
/// for querying its historic runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownTestPlanSummary {
    pub uuid: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub org: String,
    pub repo: String,
    pub path: String,
    pub pinned_workload_pool: Option<String>,
    pub requires_dedicated_cluster: bool,
    pub restrict_triggers: bool,
    pub restrict_automated_triggers: bool,
    pub associated_users: BTreeMap<String, Role>,
    #[serde(default)]
    pub workload_config_patch: WorkloadConfigPatch,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[derive(Enum)]
pub enum Role {
    Owner,
    CanTrigger,
}

/// A page of [KnownTestPlanSummary]s matching a set of query filters, along with the total number
/// matching those filters (ignoring pagination) so that callers can page through the full result
/// set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownTestPlanListResponse {
    pub test_plans: Vec<KnownTestPlanSummary>,
    pub total: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RegisterTestPlanRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub org: String,
    pub repo: String,
    pub path: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct UpdateKnownTestPlanRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit_null"
    )]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit_null"
    )]
    pub pinned_workload_pool: Option<Option<String>>,
    #[serde(default)]
    pub requires_dedicated_cluster: Option<bool>,
    #[serde(default)]
    pub restrict_triggers: Option<bool>,
    #[serde(default)]
    pub restrict_automated_triggers: Option<bool>,
    #[serde(default)]
    pub associated_users: Option<BTreeMap<String, Option<Role>>>,
    #[serde(default)]
    pub workload_config_patch: Option<WorkloadConfigPatch>,
}

impl UpdateKnownTestPlanRequest {
    pub fn is_empty_row_update(&self) -> bool {
        Self {
            associated_users: None,
            ..self.clone()
        } == Self::default()
    }
}

/// Distinguish explicit null values from being omitted from the payload entirely:
///
///  field missing -> None
///  explicit null -> Some(None)
///  actual value  -> Some(Some(value))
fn explicit_null<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

/// Query parameters accepted by `GET /test-plan`. Shared between the orchestrator's `axum` `Query`
/// extractor (deserializing an inbound request) and the UI's outbound request builder
/// (serializing these as the request's query string) so the two sides can't drift apart.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KnownTestPlanListParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u16>,
}

/// Query parameters accepted by `GET /test-plan/{uuid}/runs`. Shared between the orchestrator's
/// `axum` `Query` extractor and the UI's outbound request builder, as with
/// [KnownTestPlanListParams].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KnownTestPlanRunsParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initiated_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_after: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_before: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u16>,
}
