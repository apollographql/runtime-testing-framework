//! The environments a test plan can run against.
use super::DATA_DIR;
use rtf_config::formats::{EnvironmentConfig, EnvironmentPrepare};

pub(crate) mod docker_compose;
pub(crate) mod k8s;

/// An environment config together with the files it refers to by relative path.
#[derive(Debug, Clone)]
pub(crate) struct Environment {
    config: EnvironmentConfig<EnvironmentPrepare>,
    files: Vec<EnvironmentFile>,
}

/// A file written to [`DATA_DIR`] and referenced from `environment.yaml` by relative path.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EnvironmentFile {
    pub(crate) file_name: &'static str,
    pub(crate) content: &'static str,
}

impl EnvironmentFile {
    /// The path of the file relative to the test plan directory.
    pub(crate) fn relative_path(&self) -> String {
        format!("{DATA_DIR}/{}", self.file_name)
    }
}

impl Environment {
    pub(crate) fn new_docker_compose(name: &str) -> Self {
        docker_compose::environment(name)
    }

    pub(crate) fn new_k8s(name: &str) -> Self {
        k8s::environment(name)
    }

    pub(crate) fn config(&self) -> &EnvironmentConfig<EnvironmentPrepare> {
        &self.config
    }

    pub(crate) fn files(&self) -> &[EnvironmentFile] {
        &self.files
    }
}
