//! Summary of the configured workload clusters along with their recent execution counts.
use crate::{Result, api::cluster::cluster_summary, config::Config};
use axum::Json;
use rtf_orchestrator_shared::cluster_summary::ClusterSummaryResponse;

pub async fn handler() -> Result<Json<ClusterSummaryResponse>> {
    Ok(Json(
        cluster_summary(&Config::get().workload_clusters).await?,
    ))
}
