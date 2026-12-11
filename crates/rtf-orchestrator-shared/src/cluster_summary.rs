//! Types describing the workload clusters available to the orchestrator
use crate::timestamp::GqlTimestamp;
use async_graphql::{ComplexObject, SimpleObject};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterSummaryResponse {
    pub max_queued_executions: usize,
    pub pools: Vec<WorkloadPoolSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadPoolSummary {
    pub name: String,
    pub supports_dedicated: bool,
    pub per_user: PerUserExecutionSummary,
    pub clusters: Vec<WorkloadClusterSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkloadClusterSummary {
    pub name: String,
    pub execution: ClusterExecutionSummary,
    pub hourly_executions: Vec<HourlyCount>,
    /// `None` when this cluster's node data could not be fetched (e.g. it is unreachable).
    pub nodes: Option<NodesSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodesSummary {
    pub by_instance_type: BTreeMap<String, usize>,
    pub nodes: Vec<NodeMeta>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct NodeMeta {
    pub name: String,
    pub instance_type: String,
    pub region: String,
    pub zone: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterExecutionSummary {
    pub max_concurrent: usize,
    pub failed_execution_ttl_secs: u64,
    pub retry_window_secs: u64,
    pub poll_interval_secs: u64,
    pub exclusive_nodes: bool,
    pub scenario_node_selector: BTreeMap<String, String>,
    pub namespace_cleanup_timeout_secs: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
pub struct PerUserExecutionSummary {
    pub max_concurrent_runs: usize,
    pub max_queued_runs: usize,
    pub max_queued_executions: usize,
    pub max_runs_per_hour: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, SimpleObject)]
#[graphql(complex)]
pub struct HourlyCount {
    #[graphql(skip)]
    pub hour: Timestamp,
    pub count: u64,
}

#[ComplexObject]
impl HourlyCount {
    #[graphql(name = "hour")]
    async fn gql_hour(&self) -> GqlTimestamp {
        self.hour.into()
    }
}
