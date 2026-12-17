//! A docker compose environment that runs an nginx server.
use super::{Environment, EnvironmentFile};
use rtf_config::{
    formats::{
        ComposeResources, EnvironmentConfig, EnvironmentPrepare, ManifestEnvironment,
        OutputCollection,
    },
    providers::file::{
        RelativeFile,
        manifest::{ManifestFileProvider, NamedManifestFileProvider},
    },
    templating::Field,
};
use std::collections::HashMap;

pub(crate) const COMPOSE_FILE: &str = "compose.yaml";
pub(crate) const COMPOSE_MANIFEST: &str = include_str!("default-resources/compose.yaml");

pub(super) fn environment(name: &str) -> Environment {
    let compose = EnvironmentFile {
        file_name: COMPOSE_FILE,
        content: COMPOSE_MANIFEST,
    };

    let config = EnvironmentConfig {
        name: format!("{name}-environment"),
        description: "Starts an nginx server with docker compose".to_string(),
        variable_definitions: Vec::new(),
        custom_providers: Vec::new(),
        execution: EnvironmentPrepare::DockerCompose(ManifestEnvironment {
            resources: ComposeResources {
                project_name: Some(name.to_string()),
                compose_files: vec![NamedManifestFileProvider {
                    name: compose.file_name.to_string(),
                    provider: ManifestFileProvider::RelativePath(RelativeFile {
                        path: Field::Resolved(compose.relative_path()),
                        src: None,
                    }),
                }],
            },
            file_providers: Vec::new(),
            env_vars: HashMap::new(),
            output_collection: OutputCollection::default(),
        }),
    };

    Environment {
        config,
        files: vec![compose],
    }
}
