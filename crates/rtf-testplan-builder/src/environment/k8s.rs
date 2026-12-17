//! A kubernetes environment that runs an nginx server.
use super::{Environment, EnvironmentFile};
use rtf_config::{
    formats::{
        EnvironmentConfig, EnvironmentPrepare, K8sResources, ManifestEnvironment, OutputCollection,
    },
    providers::file::{
        RelativeFile,
        manifest::{ManifestFileProvider, NamedManifestFileProvider},
    },
    templating::Field,
};
use std::collections::HashMap;

pub(crate) const MANIFEST_FILE: &str = "manifest.yaml";
pub(crate) const MANIFEST: &str = include_str!("default-resources/k8s-manifest.yaml");

pub(super) fn environment(name: &str) -> Environment {
    let manifest = EnvironmentFile {
        file_name: MANIFEST_FILE,
        content: MANIFEST,
    };

    let config = EnvironmentConfig {
        name: format!("{name}-environment"),
        description: "Starts an nginx server with kubernetes manifests".to_string(),
        variable_definitions: Vec::new(),
        custom_providers: Vec::new(),
        execution: EnvironmentPrepare::K8s(ManifestEnvironment {
            resources: K8sResources {
                resources: vec![NamedManifestFileProvider {
                    name: manifest.file_name.to_string(),
                    provider: ManifestFileProvider::RelativePath(RelativeFile {
                        path: Field::Resolved(manifest.relative_path()),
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
        files: vec![manifest],
    }
}
