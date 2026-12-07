//! The configured workload clusters along with their recent execution counts.
use async_graphql::{Object, SimpleObject};
use rtf_orchestrator_shared::cluster_summary::{
    self as shared, HourlyCount, NodeMeta, PerUserExecutionSummary,
};

pub struct ClusterSummary(pub shared::ClusterSummaryResponse);

#[Object]
impl ClusterSummary {
    async fn max_queued_executions(&self) -> usize {
        self.0.max_queued_executions
    }

    async fn pools(&self) -> Vec<WorkloadPoolSummary> {
        self.0
            .pools
            .iter()
            .cloned()
            .map(WorkloadPoolSummary)
            .collect()
    }
}

pub struct WorkloadPoolSummary(shared::WorkloadPoolSummary);

#[Object]
impl WorkloadPoolSummary {
    async fn name(&self) -> &str {
        &self.0.name
    }

    async fn supports_dedicated(&self) -> bool {
        self.0.supports_dedicated
    }

    async fn per_user(&self) -> &PerUserExecutionSummary {
        &self.0.per_user
    }

    async fn clusters(&self) -> Vec<WorkloadClusterSummary> {
        self.0
            .clusters
            .iter()
            .cloned()
            .map(WorkloadClusterSummary)
            .collect()
    }
}

pub struct WorkloadClusterSummary(shared::WorkloadClusterSummary);

#[Object]
impl WorkloadClusterSummary {
    async fn name(&self) -> &str {
        &self.0.name
    }

    async fn execution(&self) -> ClusterExecutionSummary {
        ClusterExecutionSummary(self.0.execution.clone())
    }

    async fn hourly_executions(&self) -> &[HourlyCount] {
        &self.0.hourly_executions
    }

    /// Null when this cluster's node data could not be fetched (e.g. it is unreachable).
    async fn nodes(&self) -> Option<NodesSummary> {
        self.0.nodes.clone().map(NodesSummary)
    }
}

pub struct NodesSummary(shared::NodesSummary);

#[Object]
impl NodesSummary {
    async fn by_instance_type(&self) -> Vec<InstanceTypeCountEntry> {
        self.0
            .by_instance_type
            .iter()
            .map(|(key, count)| InstanceTypeCountEntry {
                instance_type: key.clone(),
                count: *count,
            })
            .collect()
    }

    async fn nodes(&self) -> &[NodeMeta] {
        &self.0.nodes
    }
}

pub struct ClusterExecutionSummary(shared::ClusterExecutionSummary);

#[Object]
impl ClusterExecutionSummary {
    async fn max_concurrent(&self) -> usize {
        self.0.max_concurrent
    }

    async fn failed_execution_ttl_secs(&self) -> u64 {
        self.0.failed_execution_ttl_secs
    }

    async fn retry_window_secs(&self) -> u64 {
        self.0.retry_window_secs
    }

    async fn poll_interval_secs(&self) -> u64 {
        self.0.poll_interval_secs
    }

    async fn exclusive_nodes(&self) -> bool {
        self.0.exclusive_nodes
    }

    async fn scenario_node_selector(&self) -> Vec<NodeSelectorEntry> {
        self.0
            .scenario_node_selector
            .iter()
            .map(|(key, value)| NodeSelectorEntry {
                node_label: key.clone(),
                value: value.clone(),
            })
            .collect()
    }

    async fn namespace_cleanup_timeout_secs(&self) -> u64 {
        self.0.namespace_cleanup_timeout_secs
    }
}

#[derive(SimpleObject)]
pub struct InstanceTypeCountEntry {
    instance_type: String,
    count: usize,
}

#[derive(SimpleObject)]
pub struct NodeSelectorEntry {
    node_label: String,
    value: String,
}
