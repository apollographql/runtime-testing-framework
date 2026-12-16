//! A docker compose environment that runs an nginx server.
use rtf_config::{
    formats::{
        ComposeResources, EnvironmentConfig, EnvironmentPrepare, ManifestEnvironment,
        OutputCollection,
    },
    providers::file::{
        InlineFile,
        manifest::{ManifestFileProvider, NamedManifestFileProvider},
    },
};
use std::collections::HashMap;

const COMPOSE_MANIFEST: &str = r#"services:
  hello-world:
    image: nginx:alpine
"#;

pub(crate) fn docker_compose(name: &str) -> EnvironmentConfig<EnvironmentPrepare> {
    EnvironmentConfig {
        name: format!("{name}-environment"),
        description: "Starts an nginx server with docker compose".to_string(),
        variable_definitions: Vec::new(),
        custom_providers: Vec::new(),
        execution: EnvironmentPrepare::DockerCompose(ManifestEnvironment {
            resources: ComposeResources {
                project_name: Some(name.to_string()),
                compose_files: vec![NamedManifestFileProvider {
                    name: "compose.yaml".to_string(),
                    provider: ManifestFileProvider::Inline(InlineFile::new(COMPOSE_MANIFEST)),
                }],
            },
            file_providers: Vec::new(),
            env_vars: HashMap::new(),
            output_collection: OutputCollection::default(),
        }),
    }
}
