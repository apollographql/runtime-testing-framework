//! The current state of the orchestrator event queue.
use async_graphql::{Enum, ID, Object, SimpleObject};
use rtf_orchestrator_shared::event_queue::{self as shared, SnapshotSummary};
use uuid::Uuid;

fn ids<'a>(uuids: impl IntoIterator<Item = &'a Uuid>) -> Vec<ID> {
    uuids.into_iter().map(|&uuid| uuid.into()).collect()
}

pub struct EventQueueSnapshot(pub shared::EventQueueSnapshot);

#[Object]
impl EventQueueSnapshot {
    async fn summary(&self) -> &SnapshotSummary {
        &self.0.summary
    }

    async fn pools(&self) -> Vec<PoolQueueEntry> {
        self.0
            .pools
            .iter()
            .map(|(key, state)| PoolQueueEntry {
                pool: key.clone(),
                pending_provisions: state
                    .pending_provisions
                    .iter()
                    .cloned()
                    .map(PendingProvisionSummary)
                    .collect(),
            })
            .collect()
    }

    async fn clusters(&self) -> Vec<ClusterQueueEntry> {
        self.0
            .clusters
            .iter()
            .map(|(key, state)| ClusterQueueEntry {
                cluster: key.clone(),
                state: ClusterQueueState(state.clone()),
            })
            .collect()
    }

    async fn cached_run_payload_ids(&self) -> Vec<ID> {
        ids(&self.0.cached_run_payloads)
    }

    async fn active_run_executions(&self) -> Vec<ActiveRunExecutionsEntry> {
        self.0
            .active_run_executions
            .iter()
            .map(|(run_id, execution_ids)| ActiveRunExecutionsEntry {
                test_run_id: (*run_id).into(),
                execution_ids: ids(execution_ids),
            })
            .collect()
    }

    async fn resolved_execution_cache_ids(&self) -> Vec<ID> {
        ids(&self.0.resolved_execution_cache)
    }
}

pub struct PendingProvisionSummary(shared::PendingProvisionSummary);

#[Object]
impl PendingProvisionSummary {
    async fn execution_id(&self) -> ID {
        self.0.execution_id.into()
    }

    async fn run_id(&self) -> ID {
        self.0.run_id.into()
    }

    async fn requires_dedicated(&self) -> bool {
        self.0.requires_dedicated
    }
}

pub struct ClusterQueueState(shared::ClusterQueueState);

#[Object]
impl ClusterQueueState {
    async fn running_execution_ids(&self) -> Vec<ID> {
        ids(&self.0.running_executions)
    }

    async fn pending_non_provisions(&self) -> Vec<EventSummary> {
        self.0
            .pending_non_provisions
            .iter()
            .cloned()
            .map(EventSummary)
            .collect()
    }

    async fn claim(&self) -> Option<ClusterClaim> {
        self.0.claim.clone().map(ClusterClaim)
    }
}

pub struct EventSummary(shared::EventSummary);

#[Object]
impl EventSummary {
    async fn execution_id(&self) -> ID {
        self.0.execution_id.into()
    }

    async fn event(&self) -> &str {
        &self.0.event
    }
}

#[derive(Enum, Copy, Clone, PartialEq, Eq)]
pub enum ClusterClaimKind {
    Reserved,
    Acquiring,
    Owned,
}

pub struct ClusterClaim(shared::ClusterClaimSummary);

#[Object]
impl ClusterClaim {
    async fn kind(&self) -> ClusterClaimKind {
        match self.0 {
            shared::ClusterClaimSummary::Reserved { .. } => ClusterClaimKind::Reserved,
            shared::ClusterClaimSummary::Acquiring { .. } => ClusterClaimKind::Acquiring,
            shared::ClusterClaimSummary::Owned { .. } => ClusterClaimKind::Owned,
        }
    }

    async fn run_id(&self) -> ID {
        match &self.0 {
            shared::ClusterClaimSummary::Reserved { run_id, .. }
            | shared::ClusterClaimSummary::Acquiring { run_id, .. }
            | shared::ClusterClaimSummary::Owned { run_id, .. } => (*run_id).into(),
        }
    }

    async fn initiated_by(&self) -> Option<&str> {
        match &self.0 {
            shared::ClusterClaimSummary::Reserved { initiated_by, .. }
            | shared::ClusterClaimSummary::Acquiring { initiated_by, .. }
            | shared::ClusterClaimSummary::Owned { initiated_by, .. } => initiated_by.as_deref(),
        }
    }

    async fn executions_to_wait_for(&self) -> Option<usize> {
        match &self.0 {
            shared::ClusterClaimSummary::Reserved {
                executions_to_wait_for,
                ..
            } => Some(*executions_to_wait_for),
            shared::ClusterClaimSummary::Acquiring { .. }
            | shared::ClusterClaimSummary::Owned { .. } => None,
        }
    }
}

#[derive(SimpleObject)]
pub struct PoolQueueEntry {
    pool: String,
    pending_provisions: Vec<PendingProvisionSummary>,
}

#[derive(SimpleObject)]
pub struct ClusterQueueEntry {
    cluster: String,
    #[graphql(flatten)]
    state: ClusterQueueState,
}

#[derive(SimpleObject)]
pub struct ActiveRunExecutionsEntry {
    test_run_id: ID,
    execution_ids: Vec<ID>,
}
