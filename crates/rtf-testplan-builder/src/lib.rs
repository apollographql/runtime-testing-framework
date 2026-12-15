//! Programmatic construction of test plans for the Apollo Runtime Testing Framework.
use rtf_config::context::{PathKind, ResolutionContext};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};

/// Errors that can occur while writing out a test plan.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A different file has already been added at this path.
    #[error("{} has already been added with different content", .0.display())]
    FileConflict(PathBuf),

    /// An IO error occurred while writing the test plan.
    #[error(transparent)]
    Io(#[from] io::Error),

    /// The target directory already exists and contains files.
    #[error("cannot create test plan directory {}: it already exists and is not empty", .0.display())]
    TargetDirectoryNotEmpty(PathBuf),

    /// The target path already exists and is a file.
    #[error("cannot create test plan directory {}: a file with that name already exists", .0.display())]
    TargetPathIsFile(PathBuf),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Builds a test plan from typed config structs and writes it out to a new directory on disk.
///
/// Describe the test plan with the builder, then call [`TestPlanBuilder::write`] to create the
/// test plan directory and the config files inside it. This is what powers `rtf new`.
#[derive(Debug, Clone)]
pub struct TestPlanBuilder {
    name: String,
    /// File content keyed by path relative to the root of the test plan directory.
    files: HashMap<PathBuf, String>,
}

impl TestPlanBuilder {
    /// Start building a test plan with the given name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            files: HashMap::new(),
        }
    }

    /// The name of the test plan being built.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The paths, relative to the test plan directory, of the files that will be written.
    pub fn file_paths(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }

    /// Add a file to be written at `path`, relative to the test plan directory.
    ///
    /// Adding the same content at the same path twice is a no-op. Adding different content at a
    /// path that is already taken is an error.
    pub fn add_file(&mut self, path: impl Into<PathBuf>, content: impl Into<String>) -> Result<()> {
        let path = path.into();
        let content = content.into();

        if let Some(existing) = self.files.get(&path) {
            return if *existing == content {
                Ok(())
            } else {
                Err(Error::FileConflict(path))
            };
        }

        self.files.insert(path, content);

        Ok(())
    }

    /// Creates a directory, `dir`, and write all test plan files to it.
    ///
    /// The target directory must either not exist or be an empty directory.
    pub fn write(&self, dir: impl AsRef<Path>, ctx: &impl ResolutionContext) -> Result<()> {
        let dir = dir.as_ref();

        match ctx.path_kind(dir) {
            PathKind::File => Err(Error::TargetPathIsFile(dir.to_path_buf())),
            PathKind::OccupiedDir => Err(Error::TargetDirectoryNotEmpty(dir.to_path_buf())),
            PathKind::Missing | PathKind::EmptyDir => {
                ctx.create_dir_all(dir)?;

                for (relative_path, content) in &self.files {
                    let path = dir.join(relative_path);

                    if let Some(parent) = path.parent() {
                        ctx.create_dir_all(parent)?;
                    }

                    ctx.write(&path, content)?;
                }

                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use assert_fs::{TempDir, prelude::*};
    use rtf_config::context::Context;

    #[test]
    fn write_accepts_empty_directory() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.create_dir_all().unwrap();

        TestPlanBuilder::new("my-test-plan")
            .write(target.path(), &Context::new())
            .unwrap();
    }

    #[test]
    fn write_writes_files_and_creates_nested_directories() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");

        let mut builder = TestPlanBuilder::new("my-test-plan");
        builder
            .add_file("test-plan.yaml", "name: my-test-plan\n")
            .unwrap();
        builder
            .add_file("nested/dir/file.txt", "more-content")
            .unwrap();
        builder.write(target.path(), &Context::new()).unwrap();

        target
            .child("test-plan.yaml")
            .assert("name: my-test-plan\n");
        target.child("nested/dir/file.txt").assert("more-content");
    }

    #[test]
    fn write_errors_when_target_is_a_file() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.write_str("not a directory").unwrap();

        let err = TestPlanBuilder::new("my-test-plan")
            .write(target.path(), &Context::new())
            .unwrap_err();

        assert!(
            matches!(err, Error::TargetPathIsFile(_)),
            "Expected Error::TargetPathIsFile, got: {err:?}"
        );
    }

    #[test]
    fn write_errors_without_modifying_a_non_empty_directory() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        target.child("existing.txt").write_str("keep me!").unwrap();

        let mut builder = TestPlanBuilder::new("my-test-plan");
        builder.add_file("test-plan.yaml", "new").unwrap();
        let err = builder.write(target.path(), &Context::new()).unwrap_err();

        assert!(
            matches!(err, Error::TargetDirectoryNotEmpty(_)),
            "Expected rror::TargetDirectoryNotEmpty, got: {err:?}"
        );
        target.child("existing.txt").assert("keep me!");
        target
            .child("test-plan.yaml")
            .assert(predicates::path::missing());
    }

    #[test]
    fn add_file_with_identical_content_is_ok() {
        let mut builder = TestPlanBuilder::new("my-test-plan");
        builder.add_file("scenario.yaml", "same").unwrap();

        assert!(builder.add_file("scenario.yaml", "same").is_ok());
    }

    #[test]
    fn add_file_with_different_content_errors_and_keeps_original() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.child("my-test-plan");
        let mut builder = TestPlanBuilder::new("my-test-plan");
        builder.add_file("scenario.yaml", "original").unwrap();

        let err = builder.add_file("scenario.yaml", "different").unwrap_err();
        builder.write(target.path(), &Context::new()).unwrap();

        assert!(
            matches!(err, Error::FileConflict(_)),
            "Expected Error::FileConflict, got: {err:?}"
        );
        target.child("scenario.yaml").assert("original");
    }
}
