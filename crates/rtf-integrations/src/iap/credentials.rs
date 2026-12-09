//! Credentials for passing the Google Cloud IAP proxy in front of the RTF Orchestrator.
use crate::iap::{
    Error, GCP_PROJECT, IAP_OAUTH_CLIENT_ID_SECRET_NAME, IAP_OAUTH_CLIENT_SECRET_SECRET_NAME,
    Result,
    auth::{AdcCredentials, id_token},
};
use google_cloud_gax::error::rpc::Code;
use google_cloud_secretmanager_v1::client::SecretManagerService;

/// Mints ID tokens that IAP accepts for the Orchestrator.
#[derive(Debug)]
pub struct Credentials {
    adc: AdcCredentials,
    client_id: String,
    client_secret: String,
}

impl Credentials {
    /// Load Application Default Credentials from disk and fetch the IAP OAuth client
    /// credentials from Secret Manager.
    pub async fn load() -> Result<Self> {
        let adc = AdcCredentials::load()?;
        let (client_id, client_secret) = fetch_secrets().await?;

        Ok(Self {
            adc,
            client_id,
            client_secret,
        })
    }

    /// An ID token to send as a bearer token. May open a browser for user consent.
    pub async fn id_token(&self) -> Result<String> {
        id_token(&self.adc, &self.client_id, &self.client_secret).await
    }
}

async fn fetch_secrets() -> Result<(String, String)> {
    let client = SecretManagerService::builder().build().await?;

    let client_id = fetch_secret(&client, IAP_OAUTH_CLIENT_ID_SECRET_NAME).await?;
    let client_secret = fetch_secret(&client, IAP_OAUTH_CLIENT_SECRET_SECRET_NAME).await?;

    Ok((client_id, client_secret))
}

async fn fetch_secret(client: &SecretManagerService, secret_name: &str) -> Result<String> {
    let response = client
        .access_secret_version()
        .set_name(format!(
            "projects/{GCP_PROJECT}/secrets/{secret_name}/versions/latest"
        ))
        .send()
        .await
        .map_err(|e| {
            if e.status().is_some_and(|s| s.code == Code::PermissionDenied) {
                Error::SecretManagerPermissionDenied {
                    secret_name: secret_name.to_owned(),
                    project: GCP_PROJECT,
                }
            } else {
                Error::GoogleSecretManager(e)
            }
        })?;

    let payload = response
        .payload
        .ok_or_else(|| Error::InvalidSecret("response missing payload".to_owned()))?;

    String::from_utf8(payload.data.to_vec()).map_err(|e| Error::InvalidSecret(e.to_string()))
}
