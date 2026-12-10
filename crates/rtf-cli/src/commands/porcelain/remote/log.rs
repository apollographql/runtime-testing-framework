use crate::orchestrator::OrchestratorClient;
use uuid::Uuid;

pub async fn execution_log(id: Uuid) -> anyhow::Result<()> {
    eprintln!("Fetching scenario log for execution {id}...");
    let client = OrchestratorClient::new_from_env().await?;
    let log = client
        .get_text(&["test-execution", &id.to_string(), "log.txt"])
        .await?;

    println!("{log}");

    Ok(())
}
