//! A kubernetes environment that runs an nginx server.
use rtf_config::{
    formats::{
        EnvironmentConfig, EnvironmentPrepare, K8sResources, ManifestEnvironment, OutputCollection,
    },
    providers::file::{
        InlineFile,
        manifest::{ManifestFileProvider, NamedManifestFileProvider},
    },
};
use std::collections::HashMap;

const MANIFEST: &str = include_str!("default-resources/k8s-manifest.yaml");

pub(crate) fn default(name: &str) -> EnvironmentConfig<EnvironmentPrepare> {
    EnvironmentConfig {
        name: format!("{name}-environment"),
        description: "Starts an nginx server with kubernetes manifests".to_string(),
        variable_definitions: Vec::new(),
        custom_providers: Vec::new(),
        execution: EnvironmentPrepare::K8s(ManifestEnvironment {
            resources: K8sResources {
                resources: vec![NamedManifestFileProvider {
                    name: "manifest.yaml".to_string(),
                    provider: ManifestFileProvider::Inline(InlineFile::new(MANIFEST)),
                }],
            },
            file_providers: Vec::new(),
            env_vars: HashMap::new(),
            output_collection: OutputCollection::default(),
        }),
    }
}
