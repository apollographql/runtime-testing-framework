use crate::orchestrator::OrchestratorClient;
use reqwest::Method;
use std::io::{Write, stdout};

pub async fn execute_remote_request(
    path: &str,
    method: Method,
    data: Option<&str>,
    plain_text: bool,
) -> anyhow::Result<()> {
    let client = OrchestratorClient::new_from_env().await?;
    let mut req = client.request_raw_path(method.clone(), path).await?;

    match (data, method) {
        (Some(body), Method::POST | Method::PUT) if !plain_text => {
            let json = serde_json::from_str::<serde_json::Value>(body)?;
            req = req.map(|b| b.json(&json))
        }
        (Some(body), _) => req = req.map(|b| b.body(body.to_string())),
        _ => (),
    }

    let resp = req.send().await?;

    if resp.status().is_success() {
        let body = resp.bytes().await?;
        stdout().write_all(&body)?;

        Ok(())
    } else {
        let status = resp.status();
        let body = resp.text().await?;

        anyhow::bail!("orchestrator returned HTTP {status}: {body}")
    }
}
