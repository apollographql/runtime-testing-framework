use crate::orchestrator::OrchestratorClient;
use reqwest::Method;
use rtf_orchestrator_shared::summary::{TestExecutionSummary, TestRunSummary};
use uuid::Uuid;

pub async fn execution_status(id: Uuid) -> anyhow::Result<()> {
    eprintln!("Fetching current execution status for {id}...");
    let client = OrchestratorClient::new_from_env().await?;
    let summary: TestExecutionSummary = client
        .get_json(&["test-execution", &id.to_string(), "status"])
        .await?;

    println!("{}", serde_json::to_string_pretty(&summary)?);

    Ok(())
}

pub async fn run_status(id: Uuid, with_executions: bool) -> anyhow::Result<()> {
    eprintln!("Fetching current run status for {id}...");
    let client = OrchestratorClient::new_from_env().await?;
    let req = client
        .request(Method::GET, &["test-run", &id.to_string(), "status"])
        .await?
        .map(|b| b.query(&[("with_executions", with_executions)]));
    let summary: TestRunSummary = client.send_json(req).await?;

    println!("{}", serde_json::to_string_pretty(&summary)?);

    Ok(())
}
