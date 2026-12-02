//! The core [FileProvider] trait and currently supported file provider implementations.
use crate::{
    checks::{self, Check},
    context::{PathKind, ResolutionContext},
    enum_impl_check, enum_impl_extract_relative_files,
    inlining::{self, Inline, InlineMode, InlinedProvider, ProviderCacheKey},
    providers,
    run::{ExtractRelativeFiles, try_read_relative_dir, try_read_relative_file},
    templating::{self, Field, Template, TemplateContext},
};
use rtf_derive::Template;
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt,
    future::Future,
    ops::{Deref, DerefMut},
    path::{Component, Path, PathBuf},
    pin::Pin,
    str::FromStr,
    sync::Arc,
};

pub mod apollo;
pub mod custom;
pub mod github;
pub mod manifest;
mod source;
pub mod utility;

pub use source::{CustomProviderSection, RawSource, SourceDir, StableSource};

/// Something that can obtain or synthesise utf-8 file content based on a user provided
/// specification.
///
/// This trait is deliberately pub(crate) rather than pub so that the validation and resolution
/// logic is only exposed through the public API as part of the methods on the config file structs.
pub(crate) trait AsUtf8FileContent:
    Check + Serialize + DeserializeOwned + fmt::Debug + Send + Sync
{
    /// Attempt to run this file provider and convert it into the required file content.
    fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> impl Future<Output = providers::Result<String>> + Send;

    /// Attempt to convert this file provider into an InlineFile
    fn try_into_inline_file(
        &self,
        ctx: &impl ResolutionContext,
    ) -> impl Future<Output = inlining::Result<InlineFile>> + Send {
        async move {
            let content = self.try_get_file_content(ctx).await?;

            Ok(InlineFile::new(content))
        }
    }
}

/// Helper macro for stamping out implementations of the AsUtf8FileContent trait on an enum where
/// each variant is a wrapper around a type that already implements the trait.
#[macro_export]
macro_rules! enum_impl_as_utf8_file_content {
    ($enum:ident => $($variant:ident),+) => {
        impl AsUtf8FileContent for $enum {
            async fn try_get_file_content(
                &self,
                ctx: &impl ResolutionContext,
            ) -> providers::Result<String> {
                match self {
                    $(Self::$variant(inner) => inner.try_get_file_content(ctx).await,)+
                }
            }
        }
    };
}

impl<T> ResolveFileContent for T
where
    T: AsUtf8FileContent + Sync,
{
    async fn try_get_all_file_contents<P>(
        &self,
        target: P,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<Vec<DirFile>>
    where
        P: AsRef<Path> + Send,
    {
        Ok(vec![DirFile::new(
            target.as_ref(),
            self.try_get_file_content(ctx).await?,
        )])
    }

    async fn try_into_inline_file_provider(
        &self,
        ctx: &impl ResolutionContext,
    ) -> inlining::Result<FileProvider> {
        Ok(FileProvider::Inline(self.try_into_inline_file(ctx).await?))
    }
}

/// Something that can obtain or synthesise the contents of multiple utf-8 files based on a user
/// provided specification.
pub(crate) trait ResolveFileContent:
    Check + Serialize + DeserializeOwned + fmt::Debug + Send + Sync
{
    fn try_get_all_file_contents<P>(
        &self,
        target: P,
        ctx: &impl ResolutionContext,
    ) -> impl Future<Output = providers::Result<Vec<DirFile>>> + Send
    where
        P: AsRef<Path> + Send;

    fn try_into_inline_file_provider(
        &self,
        ctx: &impl ResolutionContext,
    ) -> impl Future<Output = inlining::Result<FileProvider>> + Send {
        async move {
            Ok(FileProvider::InlineDir(
                self.try_into_inline_files(ctx).await?,
            ))
        }
    }

    /// Attempt to convert this file provider into an InlineDir
    fn try_into_inline_files(
        &self,
        ctx: &impl ResolutionContext,
    ) -> impl Future<Output = inlining::Result<InlineDir>> + Send {
        async move {
            let files = self.try_get_all_file_contents(PathBuf::new(), ctx).await?;

            Ok(InlineDir::new(files))
        }
    }
}

impl<T> ResolveAndWrite for T
where
    T: ResolveFileContent + Sync,
{
    async fn resolve_and_write<P>(
        &self,
        target: P,
        ctx: &mut impl ResolutionContext,
    ) -> providers::Result<()>
    where
        P: AsRef<Path> + Send,
    {
        let files = self.try_get_all_file_contents(target, ctx).await?;
        for file in files.into_iter() {
            if let Some(parent) = file.path.parent() {
                ctx.create_dir_all(parent)?;
            }
            ctx.write(file.path, file.content.as_bytes())?;
        }

        Ok(())
    }
}

/// Logic for running a file provider and writing its output to the target [Path].
///
/// Most [FileProvider] implementations can safely ignore providing a custom implementation for
/// this trait if all they need to do is write out a single file, and instead just implement
/// [AsUtf8FileContent] or [ResolveFileContent] which will give a default implementation of this
/// trait. If however you need to write out multiple files or run some additional logic after
/// writing out a file (such as making it executable) then you should implement this trait
/// directly.
pub(crate) trait ResolveAndWrite:
    Check + Serialize + DeserializeOwned + fmt::Debug + Send + Sync
{
    fn resolve_and_write<P>(
        &self,
        target: P,
        ctx: &mut impl ResolutionContext,
    ) -> impl Future<Output = providers::Result<()>> + Send
    where
        P: AsRef<Path> + Send;
}

/// Helper macro for stamping out implementations of the ResolveAndWrite trait on an enum where
/// each variant is a wrapper around a type that already implements the trait.
#[macro_export]
macro_rules! enum_impl_resolve_and_write {
    ($enum:ident => $($variant:ident),+) => {
        // `async fn` cannot be used here even though the trait requires `impl Future + Send`.
        // When a macro expands in the same module as the trait definition, the compiler cannot
        // verify that the hidden future type returned by `async fn` satisfies `Send` — it only
        // inspects hidden types from outside their defining scope. Using explicit
        // `fn -> impl Future + Send` sidesteps this by asserting `Send` directly in the return
        // type rather than requiring the compiler to infer it.
        #[allow(clippy::manual_async_fn)]
        impl ResolveAndWrite for $enum {
            fn resolve_and_write<P: AsRef<Path> + Send>(
                &self,
                target: P,
                ctx: &mut impl ResolutionContext,
            ) -> impl Future<Output = $crate::providers::Result<()>> + Send {
                async move {
                    match self {
                        $(Self::$variant(inner) => inner.resolve_and_write(target, ctx).await,)+
                    }
                }
            }
        }
    };
}

/// # Named File Provider
///
/// Shared metadata that wraps every file provider.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct NamedFileProvider {
    /// The name to use for the output produced by this provider
    ///
    /// This can be either a file or a directory depending on the file provider.
    pub name: String,
    /// The environment variable to place the absolute path to this providers output
    pub env_var: String,
    #[serde(flatten)]
    pub provider: FileProvider,
}

impl Deref for NamedFileProvider {
    type Target = FileProvider;

    fn deref(&self) -> &Self::Target {
        &self.provider
    }
}

impl DerefMut for NamedFileProvider {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.provider
    }
}

// Adding this custom implementation so that file providers and the environment variable
// used to identify the file provider are added to the path when templating a
// NamedFileProvider
impl Template for NamedFileProvider {
    fn required_variables(&self) -> Vec<String> {
        self.provider.required_variables()
    }

    fn validate_context(
        &self,
        path: &mut Vec<String>,
        allowed_variables: &HashSet<&String>,
        file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        let tail = self.env_var.clone();
        self.provider
            .validate_context_nested(path, &tail, allowed_variables, file_source, ctx)
    }

    fn try_template(
        &mut self,
        path: &mut Vec<String>,
        file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        let tail = self.env_var.clone();

        match &mut self.provider {
            FileProvider::Conditional(c) => {
                self.provider = c.try_collapse(path, ctx)?;
                self.provider
                    .try_template_nested(path, &tail, file_source, ctx)?
            }

            FileProvider::CustomProvider(cp) => {
                let from_command = cp.expand_and_template(path, file_source, ctx)?;
                self.provider = FileProvider::FromCommand(from_command);
            }

            _ => self
                .provider
                .try_template_nested(path, &tail, file_source, ctx)?,
        }

        Ok(())
    }
}

impl Check for NamedFileProvider {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let mut errs = checks::ErrorBuilder::new();
        let mut err_path = path.clone();
        err_path.push(self.env_var.clone());

        let name_relative_path = match PathBuf::from_str(&self.name) {
            Ok(p) => p,
            Err(_) => {
                errs.push(
                    checks::ErrorKind::InvalidRelativePath,
                    "file provider name is not a valid path",
                    &err_path,
                );
                PathBuf::new()
            }
        };
        errs.append(check_relative_path_specifiers(
            &name_relative_path,
            &mut err_path,
        ));

        let tail = self.env_var.clone();
        errs.append(self.provider.try_check_nested(path, tail, ctx));

        errs.into_result(())
    }
}

/// Helper function for checking for invalid relative path specifiers
pub(crate) fn check_relative_path_specifiers(
    relative_path: &Path,
    path: &mut [String],
) -> checks::Result<()> {
    if !relative_path
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(checks::Errors::new(
            checks::ErrorKind::InvalidPathSpecifiers,
            "relative paths are not allowed to use \".\" or \"..\" notation or start with a leading \"/\"",
            path,
        ));
    }

    Ok(())
}

/// # File Provider
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
#[serde(rename_all = "snake_case", tag = "kind")]
// If you are adding a FileProvider please make sure to also add a parse test to
// the all_fields_templated test in this file
pub enum FileProvider {
    BuildRouterFromSource(apollo::BuildRouterFromSource),
    Conditional(utility::Conditional),
    CustomProvider(custom::CustomProvider),
    FromCommand(utility::FromCommand),
    GithubDir(github::GithubDir),
    GithubFile(github::GithubFile),
    GraphosCannedOps(apollo::GraphosCannedOps),
    GraphosCannedOpsById(apollo::GraphosCannedOpsById),
    GraphosSubgraphRouterUrlOverrides(apollo::GraphosSubgraphRouterUrlOverrides),
    GraphosSubgraphs(apollo::GraphosSubgraphs),
    GraphosSubgraphNames(apollo::GraphosSubgraphNames),
    GraphosSupergraph(apollo::GraphosSupergraph),
    Inline(InlineFile),
    InlineDir(InlineDir),
    MergeYaml(utility::MergeYaml),
    OfflineGraphosLicense(apollo::OfflineGraphosLicense),
    RelativeDir(RelativeDir),
    RelativePath(RelativeFile),
    Required(RequiredFile),
    RouterDownloadScript(apollo::RouterDownloadScript),
    Templated(utility::TemplatedFile),
}

impl FileProvider {
    pub fn json_schema() -> serde_json::Value {
        let mut settings = SchemaSettings::default();
        settings.inline_subschemas = true;
        let generator = settings.into_generator();
        let schema = generator.into_root_schema_for::<Self>();

        schema.to_value()
    }
}

impl Inline for FileProvider {
    /// Recursively inline file providers into their inline form
    fn try_inline<'a>(
        &'a mut self,
        mode: InlineMode,
        ctx: &'a impl ResolutionContext,
        cache: &'a mut HashMap<ProviderCacheKey, InlinedProvider>,
    ) -> Pin<Box<dyn Future<Output = inlining::Result<()>> + Send + 'a>> {
        Box::pin(async move {
            if matches!(self, Self::Inline(_) | Self::InlineDir(_)) {
                return Ok(());
            }

            let key = ProviderCacheKey::new(&*self);

            if let Some(cached) = cache.get(&key) {
                match cached.clone() {
                    InlinedProvider::File(f) => *self = Self::Inline(f),
                    InlinedProvider::Dir(d) => *self = Self::InlineDir(d),
                }

                return Ok(());
            }

            macro_rules! inline_if_all {
                ($fp:expr) => {
                    if mode == InlineMode::All {
                        *self = $fp.try_into_inline_file_provider(ctx).await?;
                    } else {
                        return Ok(());
                    }
                };
            }

            macro_rules! inline_inner {
                ($fp:expr) => {
                    match mode {
                        InlineMode::RelativeFiles => $fp.try_inline(mode, ctx, cache).await?,
                        InlineMode::All => {
                            *self = FileProvider::Inline($fp.try_into_inline_file(ctx).await?)
                        }
                    }
                };
            }

            match &mut *self {
                // already in inline form and checked above
                Self::Inline(_) | Self::InlineDir(_) => unreachable!("checked above"),

                // custom providers must be expanded before inlining
                Self::CustomProvider(_) => panic!("should have been expanded before getting here"),

                // relative providers always inline regardless of mode
                Self::RelativeDir(fp) => *self = fp.try_into_inline_file_provider(ctx).await?,
                Self::RelativePath(fp) => *self = fp.try_into_inline_file_provider(ctx).await?,

                // FromCommand inlines the providers inside of it but doesn't execute the script
                Self::FromCommand(fp) => fp.inner.try_inline(mode, ctx, cache).await?,

                // providers that only inline when mode == All
                Self::BuildRouterFromSource(fp) => inline_if_all!(fp),
                Self::Conditional(fp) => inline_if_all!(fp),
                Self::GithubDir(fp) => inline_if_all!(fp),
                Self::GithubFile(fp) => inline_if_all!(fp),
                Self::GraphosCannedOps(fp) => inline_if_all!(fp),
                Self::GraphosSubgraphRouterUrlOverrides(fp) => inline_if_all!(fp),
                Self::GraphosSubgraphs(fp) => inline_if_all!(fp),
                Self::GraphosSubgraphNames(fp) => inline_if_all!(fp),
                Self::GraphosSupergraph(fp) => inline_if_all!(fp),
                Self::OfflineGraphosLicense(fp) => inline_if_all!(fp),
                Self::Required(fp) => inline_if_all!(fp),
                Self::RouterDownloadScript(fp) => inline_if_all!(fp),
                Self::Templated(fp) => inline_if_all!(fp),

                // providers that inline inner relative files where possible
                Self::GraphosCannedOpsById(fp) => inline_inner!(fp),
                Self::MergeYaml(fp) => inline_inner!(fp),
            }

            match self {
                Self::Inline(f) => cache.insert(key, InlinedProvider::File(f.clone())),
                Self::InlineDir(d) => cache.insert(key, InlinedProvider::Dir(d.clone())),
                _ => return Ok(()),
            };

            Ok(())
        })
    }
}

// Each time we add a new variant to the FileProvider enum above we need to remember to add it to
// the macro invocation below in order to update the trait implementations for the enum. (You can't
// really forget to do this as the compiler will complain about missing match arms if you do!)
macro_rules! enum_impl_file_provider {
    ($($variant:ident,)+) => {
        enum_impl_check!(FileProvider => $($variant),+);
        enum_impl_resolve_and_write!(FileProvider => $($variant),+);
        enum_impl_extract_relative_files!(FileProvider => $($variant),+);
    };
}

enum_impl_file_provider!(
    BuildRouterFromSource,
    Conditional,
    CustomProvider,
    FromCommand,
    GithubDir,
    GithubFile,
    GraphosCannedOps,
    GraphosCannedOpsById,
    GraphosSubgraphRouterUrlOverrides,
    GraphosSubgraphs,
    GraphosSubgraphNames,
    GraphosSupergraph,
    Inline,
    InlineDir,
    MergeYaml,
    OfflineGraphosLicense,
    RelativeDir,
    RelativePath,
    Required,
    RouterDownloadScript,
    Templated,
);

/// # Inline file
///
/// The simplest form of file provider: the user specifies the contents of the file inline within
/// their config file.
///
/// ```yaml
/// - name: "my-file.txt"
///   env_var: MY_FILE
///   kind: inline
///   content: |
///     my raw file content.
///     specified inline within an RTF config file.
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, Template)]
pub struct InlineFile {
    /// The text to write out as the contents of the generated file.
    #[template(skip)]
    pub content: Arc<str>,
}

impl InlineFile {
    pub fn new(content: impl Into<Arc<str>>) -> Self {
        Self {
            content: content.into(),
        }
    }
}

impl AsUtf8FileContent for InlineFile {
    async fn try_get_file_content(
        &self,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        Ok(self.content.to_string())
    }
}

impl Check for InlineFile {
    fn try_check(
        &self,
        _path: &mut Vec<String>,
        _ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        Ok(())
    }
}

impl ExtractRelativeFiles for InlineFile {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # Inline directory
///
/// An inline representation of a directory of files. The environment variable will be set to the path
/// of the directory itself. All files within that directory will need to be referenced using a combination
/// of this environment variable and its `path`.
///
/// This file provider primarily exists so that other file providers that produce a directory of files
/// can be converted into their inline representations.
///
/// If, as a user of RTF, you need to specify multiple inline files, we *strongly* advise you use an
/// `inline` file provider for each file and that you DO NOT use this file provider.
///
/// ```yaml
/// - name: "my-directory"
///   env_var: MY_DIRECTORY
///   kind: inline_dir
///   files:
///     - path: file1.txt
///       content: |
///         content for file1
///     - path: nested/file2.txt
///       content: |
///         content for file2
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, Template)]
pub struct InlineDir {
    /// A list of inline files stored in the directory
    #[template(skip)]
    pub files: Vec<DirFile>,
}

impl InlineDir {
    pub fn new(files: impl IntoIterator<Item = DirFile>) -> Self {
        Self {
            files: files.into_iter().collect(),
        }
    }
}

impl ResolveAndWrite for InlineDir {
    async fn resolve_and_write<P>(
        &self,
        target: P,
        ctx: &mut impl ResolutionContext,
    ) -> providers::Result<()>
    where
        P: AsRef<Path> + Send,
    {
        for file in self.files.iter() {
            let abs_path = target.as_ref().join(&file.path);
            if let Some(parent) = abs_path.parent() {
                // Using create_dir_all here ensures that no matter how deeply
                // nested the path is within the directory, it gets created.
                // If it already exists then this is a no op
                ctx.create_dir_all(parent)?;
                ctx.write(&abs_path, file.content.as_bytes())?;
            }
        }

        Ok(())
    }
}

impl Check for InlineDir {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        _ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let mut errs = checks::ErrorBuilder::new();

        for file in self.files.iter() {
            errs.append(check_relative_path_specifiers(&file.path, path));
        }

        errs.into_result(())
    }
}

impl ExtractRelativeFiles for InlineDir {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct DirFile {
    /// The relative path to the generated file within the directory
    pub path: PathBuf,

    /// The text to write out as the contents of the generated file.
    pub content: Arc<str>,
}

impl DirFile {
    pub fn new(path: impl Into<PathBuf>, content: impl Into<Arc<str>>) -> Self {
        Self {
            path: path.into(),
            content: content.into(),
        }
    }
}

/// # Relative path
///
/// A file referenced by its path relative to the containing config file.
///
/// This works both for local config files and for config files pulled from a GitHub repository,
/// in which case the file is pulled from the same repository.
///
/// ```yaml
/// - name: "my-file.txt"
///   env_var: MY_FILE
///   kind: relative_path
///   path: "../../resources/test-data/my-file.txt"
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct RelativeFile {
    /// The path to the file, relative to the containing config file.
    pub path: Field<String>,

    /// Set during TestPlan parsing as part of overrides and templating.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    #[doc(hidden)]
    pub src: Option<StableSource>,
}

impl Template for RelativeFile {
    fn required_variables(&self) -> Vec<String> {
        self.path.required_variables()
    }

    fn validate_context(
        &self,
        path: &mut Vec<String>,
        allowed_variables: &HashSet<&String>,
        file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        self.path
            .validate_context_nested(path, "path", allowed_variables, file_source, ctx)
    }

    fn try_template(
        &mut self,
        path: &mut Vec<String>,
        file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        try_template_path_and_source(&mut self.path, &mut self.src, path, file_source, ctx)
    }
}

impl AsUtf8FileContent for RelativeFile {
    async fn try_get_file_content(&self, ctx: &impl ResolutionContext) -> providers::Result<String>
    where
        Self: Sized,
    {
        let src = self
            .src
            .as_ref()
            .expect("attempt to resolve a RelativeFile without a source");
        ctx.read_file_content(src, self.path.as_resolved()).await
    }
}

/// Returns the unique file names in `files`, in sorted order.
pub(crate) fn unique_sorted_files(files: &[String]) -> BTreeSet<&str> {
    files.iter().map(String::as_str).collect()
}

impl Check for RelativeFile {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let file_path = self.path.as_resolved();
        let stable_src = self
            .src
            .as_ref()
            .expect("attempt to check a RelativeFile without a source");

        match ctx.check_path_kind(stable_src, file_path, path)? {
            None => Ok(()), // github source
            Some(PathKind::File) => Ok(()),
            Some(PathKind::EmptyDir | PathKind::OccupiedDir) => Err(checks::Errors::new(
                checks::ErrorKind::IsADirectory,
                format_error_message(ctx.source_dir_for(stable_src), file_path),
                path,
            )),
            Some(PathKind::Missing) => Err(checks::Errors::new(
                checks::ErrorKind::FileNotFound,
                format_error_message(ctx.source_dir_for(stable_src), file_path),
                path,
            )),
        }
    }
}

impl ExtractRelativeFiles for RelativeFile {
    async fn try_extract_relative_files(
        &self,
        files: &mut HashMap<(StableSource, String), String>,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        try_read_relative_file(self, files, ctx).await
    }
}

#[inline(always)]
fn format_error_message(src: &SourceDir, path: impl AsRef<Path>) -> String {
    format!("provided path was {}", src.to_uri_for(path))
}

/// Shared logic for templating RelativeFile and RelativeDir
fn try_template_path_and_source(
    path_field: &mut Field<String>,
    src: &mut Option<StableSource>,
    path: &mut Vec<String>,
    file_source: &StableSource,
    ctx: &TemplateContext,
) -> templating::Result<()> {
    use templating::{ErrorKind, Errors, ValidField};

    path.push("path".into());

    match path_field {
        // If we're pending then we template and store the source of the variable we used
        Field::Pending(variable) => match ctx.get_with_source(variable) {
            Some((source, raw)) => match String::try_from_scalar(raw.clone()) {
                Ok(path) => {
                    *path_field = Field::Resolved(path);
                    *src = Some(source.clone());
                }
                Err(reason) => {
                    return Err(Errors::new(ErrorKind::InvalidData, reason, path));
                }
            },
            None => {
                return Err(Errors::new(
                    ErrorKind::UnknownVariable,
                    variable.clone(),
                    path,
                ));
            }
        },

        // If we aren't already pinned to a source, we store the source of the file we are in
        Field::Resolved(_) if src.is_none() => *src = Some(file_source.clone()),

        // Otherwise we are resolved and already have a source set
        Field::Resolved(_) => (),
    }

    assert!(
        src.is_some(),
        "should always have a source once we've templated"
    );

    Ok(())
}

/// # Relative dir
///
/// A directory of files referenced by its path relative to the containing config file. The
/// environment variable will be set to the path of the directory itself. All files within that
/// directory will need to be referenced using a combination of this environment variable and
/// their path relative to `path`.
///
/// Only the files listed under `files` are included and there is no way to wildcard multiple
/// files.
///
/// This works both for local config files and for config files pulled from a GitHub repository,
/// in which case the files are pulled from the same repository.
///
/// ```yaml
/// - name: "my-data"
///   env_var: MY_DATA
///   kind: relative_dir
///   path: "../../resources/test-data"
///   files:
///     - "my-file.txt"
///     - "nested/my-nested-file.json"
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct RelativeDir {
    /// The path to the directory, relative to the containing config file.
    pub path: Field<String>,

    /// The paths of the files to include, relative to `path`.
    pub files: Vec<String>,

    /// Set during TestPlan parsing as part of overrides and templating.
    #[serde(default)]
    #[schemars(skip)]
    #[doc(hidden)]
    pub src: Option<StableSource>,
}

impl RelativeDir {
    pub fn as_relative_files(&self) -> Vec<RelativeFile> {
        let src = self
            .src
            .clone()
            .expect("attempt to resolve a RelativeDir without a source");
        let dir_path = self.path.as_resolved();

        // Dedup to ensure that we don't pull in files multiple times
        let files = unique_sorted_files(&self.files);

        files
            .into_iter()
            .map(|fname| RelativeFile {
                path: Field::Resolved(format!("{dir_path}/{fname}")),
                src: Some(src.clone()),
            })
            .collect()
    }
}

impl Template for RelativeDir {
    fn required_variables(&self) -> Vec<String> {
        self.path.required_variables()
    }

    fn validate_context(
        &self,
        path: &mut Vec<String>,
        allowed_variables: &HashSet<&String>,
        file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        self.path
            .validate_context_nested(path, "path", allowed_variables, file_source, ctx)
    }

    fn try_template(
        &mut self,
        path: &mut Vec<String>,
        file_source: &StableSource,
        ctx: &TemplateContext,
    ) -> templating::Result<()> {
        try_template_path_and_source(&mut self.path, &mut self.src, path, file_source, ctx)
    }
}

impl ResolveFileContent for RelativeDir {
    async fn try_get_all_file_contents<P: AsRef<Path> + Send>(
        &self,
        target: P,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<Vec<DirFile>> {
        let mut contents = Vec::with_capacity(self.files.len());
        let dir_prefix = format!("{}/", self.path.as_resolved());

        for rel_file in self.as_relative_files() {
            let source_path = rel_file.path.as_resolved();
            let dest_fname = source_path.strip_prefix(&dir_prefix).unwrap_or(source_path);
            let path = target.as_ref().join(dest_fname);
            contents.push(DirFile::new(
                path,
                rel_file.try_get_file_content(ctx).await?,
            ));
        }

        Ok(contents)
    }
}

/// Checks the `files` list of a directory-style file provider.
///
/// Problems with the list itself are pushed to `errs`:
/// - An empty list is a hard error, as the provider would do nothing at all.
/// - Each entry must be a plain relative path, with no `.`, `..` or leading `/`, so it cannot
///   escape the provider's directory.
///
/// Duplicate entries are deliberately not an error, because resolving only pulls each file in
/// once.
///
/// Returns the entries that passed so callers can run provider specific checks.
pub(crate) fn check_dir_files<'a>(
    files: &'a [String],
    path: &mut [String],
    errs: &mut checks::ErrorBuilder,
) -> Vec<&'a str> {
    if files.is_empty() {
        errs.push(checks::ErrorKind::EmptyArray, "files", path);
    }

    let mut valid = Vec::with_capacity(files.len());
    for (i, fname) in files.iter().enumerate() {
        let mut fpath = path.to_vec();
        fpath.push(i.to_string());

        match check_relative_path_specifiers(Path::new(fname), path) {
            Ok(()) => valid.push(fname.as_str()),
            Err(e) => errs.append(Err(e)),
        }
    }

    valid
}

impl Check for RelativeDir {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let dir_path = self.path.as_resolved();
        let stable_src = self
            .src
            .as_ref()
            .expect("attempt to check a RelativeDir without a source");

        // Early return on errors here because without the top level path we can't check anything
        // else.
        match ctx.check_path_kind(stable_src, dir_path, path)? {
            None => return Ok(()), // github source

            // Allow missing files to be handled below
            Some(PathKind::EmptyDir | PathKind::OccupiedDir) => (),

            Some(PathKind::File) => {
                return Err(checks::Errors::new(
                    checks::ErrorKind::NotADirectory,
                    format_error_message(ctx.source_dir_for(stable_src), dir_path),
                    path,
                ));
            }

            Some(PathKind::Missing) => {
                return Err(checks::Errors::new(
                    checks::ErrorKind::FileNotFound,
                    format_error_message(ctx.source_dir_for(stable_src), dir_path),
                    path,
                ));
            }
        }

        // Gather all errors from missing file paths within the directory if we got this far
        let mut errs = checks::ErrorBuilder::new();

        for fname in check_dir_files(&self.files, path, &mut errs) {
            let full_path = format!("{dir_path}/{fname}");

            match ctx.check_path_kind(stable_src, &full_path, path)? {
                None | Some(PathKind::File) => (),
                Some(PathKind::EmptyDir | PathKind::OccupiedDir) => errs.push(
                    checks::ErrorKind::IsADirectory,
                    format_error_message(ctx.source_dir_for(stable_src), full_path),
                    path,
                ),
                Some(PathKind::Missing) => errs.push(
                    checks::ErrorKind::FileNotFound,
                    format_error_message(ctx.source_dir_for(stable_src), full_path),
                    path,
                ),
            }
        }

        errs.into_result(())
    }
}

impl ExtractRelativeFiles for RelativeDir {
    async fn try_extract_relative_files(
        &self,
        files: &mut HashMap<(StableSource, String), String>,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        try_read_relative_dir(self, files, ctx).await
    }
}

/// # Required file
///
/// A placeholder for a file that must be provided by whoever uses your config file, such as a
/// test plan using your scenario or environment. If the placeholder has not been overridden with
/// another file provider by the time RTF checks your config, RTF will report an error containing
/// the `message` you provide.
///
/// ```yaml
/// - name: "router-config.yaml"
///   env_var: ROUTER_CONFIG
///   kind: required
///   message: "you must specify a router config file to use"
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema, Template)]
pub struct RequiredFile {
    /// The error message to report if this file has not been provided.
    #[template(skip)]
    pub message: String,
}

impl AsUtf8FileContent for RequiredFile {
    async fn try_get_file_content(
        &self,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        panic!(
            "Should not be able to get here. Required file should result in an error when checked."
        )
    }
}

impl Check for RequiredFile {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        _ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        Err(checks::Errors::new(
            checks::ErrorKind::RequiredFileMissing,
            &self.message,
            path,
        ))
    }
}

impl ExtractRelativeFiles for RequiredFile {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        context::Context,
        formats::Sources,
        mock_context::MockContext,
        providers::{
            command::{CommandProvider, CommandSection, CommandSpec},
            test_helpers::{assert_file_content, create_temp_dir_with_file},
        },
        templating::{ErrorKind, Scalar},
    };
    use assert_fs::{
        TempDir,
        assert::PathAssert,
        fixture::{ChildPath, PathChild},
        prelude::FileWriteStr,
    };
    use indoc::indoc;
    use predicates::path;
    use simple_test_case::test_case;
    use std::path::PathBuf;

    macro_rules! template_context {
        ($slice:expr) => {{
            let mut m = ::std::collections::HashMap::new();
            for k in $slice {
                m.insert(k.to_string(), Scalar::from(k.to_string()));
            }

            TemplateContext::new_stubbed(m)
        }};
    }

    /// Create a RelativeFile for testing
    fn relative_file(path: &str, source: StableSource) -> RelativeFile {
        RelativeFile {
            path: Field::Resolved(path.to_string()),
            src: Some(source),
        }
    }

    /// Assert check errors
    pub(crate) fn assert_check_errors(
        c: impl Check,
        ctx: &impl ResolutionContext,
        expected_err_kinds: &[checks::ErrorKind],
    ) {
        let res = c.try_check(&mut Vec::new(), ctx);
        assert!(res.is_err(), "expected check to fail, got {res:?}");

        let err = res.unwrap_err();
        let err_kinds: Vec<checks::ErrorKind> = err.iter().map(|e| e.kind).collect();
        assert_eq!(
            err_kinds, expected_err_kinds,
            "check the error kind is correct"
        );
    }

    /// Assert resolve and write success
    pub(crate) async fn assert_resolve_and_write_success(
        provider: FileProvider,
        target: &ChildPath,
        ctx: &mut impl ResolutionContext,
        expected_content: &str,
    ) {
        let res = provider.resolve_and_write(target, ctx).await;
        assert!(
            res.is_ok(),
            "expected file to resolve and write, got {res:?}"
        );

        assert_file_content(target, expected_content);
    }

    /// Assert resolve and write error
    pub(crate) async fn assert_resolve_and_write_error(
        provider: FileProvider,
        target: &ChildPath,
        ctx: &mut impl ResolutionContext,
        expected_err_str: &str,
    ) {
        let res = provider.resolve_and_write(target, ctx).await;
        assert!(
            res.is_err(),
            "expected file to fail to resolve and write, got {res:?}"
        );

        target.assert(path::missing());
        let err = res.unwrap_err();
        assert_eq!(err.to_string(), expected_err_str)
    }

    // Yaml snippets for all file providers
    const BUILD_ROUTER_FROM_SOURCE: &str = indoc!(
        r#"
        kind: build_router_from_source
        git_ref: "{{ git_ref }}"
        rust_version: "{{ rust_version }}"
        profile: "{{ profile }}"
        features: "{{ features }}"
    "#
    );
    const CONDITIONAL: &str = indoc!(
        r#"
        kind: conditional
        cases:
          - where: { var: test_type, eq: load }
            kind: relative_path
            path: "{{ case_1 }}"
          - where: { var: test_type, ne: ramp }
            kind: relative_path
            path: "{{ case_2 }}"
    "#
    );
    const CUSTOM_PROVIDER_YAML: &str = indoc!(
        r#"
        kind: custom_provider
        type: "my-custom-provider"
        key1: "{{ value1 }}"
        key2: "value2"
        key3: "value3"
        "#
    );
    const GITHUB_DIR: &str = indoc!(
        r#"
        kind: github_dir
        org: "{{ org }}"
        repo: "{{ repo }}"
        path: "{{ path }}"
        git_ref: "{{ git_ref }}"
        files:
          - "foo"
          - "bar"
    "#
    );
    const GITHUB_FILE: &str = indoc!(
        r#"
        kind: github_file
        org: "{{ org }}"
        repo: "{{ repo }}"
        path: "{{ path }}"
        git_ref: "{{ git_ref }}"
    "#
    );
    const GRAPHOS_CANNED_OPS: &str = indoc!(
        r#"
        kind: graphos_canned_ops
        graph_ref: "{{ graph_ref }}"
        launch_id: "{{ launch_id }}"
        top_n: "{{ top_n }}"
        skip_mutations: "{{ skip_mutations }}"
        time_range: "{{ time_range }}"
        seed: "{{ seed }}"
    "#
    );
    const GRAPHOS_CANNED_OPS_BY_ID: &str = indoc!(
        r#"
        kind: graphos_canned_ops_by_id
        graph_ref: "{{ graph_ref }}"
        launch_id: "{{ launch_id }}"
        operations:
          kind: relative_path
          path: "{{ ops }}"
        seed: "{{ seed }}"
    "#
    );
    const GRAPHOS_SUBGRAPH_ROUTER_URL_OVERRIDES: &str = indoc!(
        r#"
        kind: graphos_subgraph_router_url_overrides
        graph_ref: "{{ graph_ref }}"
        launch_id: "{{ launch_id }}"
    "#
    );
    const GRAPHOS_SUBGRAPHS: &str = indoc!(
        r#"
        kind: graphos_subgraphs
        graph_ref: "{{ graph_ref }}"
        launch_id: "{{ launch_id }}"
    "#
    );
    const GRAPHOS_SUBGRAPH_NAMES: &str = indoc!(
        r#"
        kind: graphos_subgraph_names
        graph_ref: "{{ graph_ref }}"
        launch_id: "{{ launch_id }}"
    "#
    );
    const GRAPHOS_SUPERGRAPH: &str = indoc!(
        r#"
        kind: graphos_supergraph
        graph_ref: "{{ graph_ref }}"
        launch_id: "{{ launch_id }}"
    "#
    );
    const FROM_COMMAND: &str = indoc!(
        r#"
        kind: from_command
        command:
          name: test.sh
          kind: relative_path
          path: "{{ test_script }}"
          args:
            - "{{ test_arg }}"
        env_vars:
          TEST_VAR: "{{ test_var }}"
        file_providers:
          - name: test-file.txt
            env_var: TEST_FILE
            kind: relative_path
            path: "{{ test_path }}"
    "#
    );
    const INLINE: &str = indoc!(
        r#"
        kind: inline
        content: |
            some content
    "#
    );
    const INLINE_DIR: &str = indoc!(
        r#"
        kind: inline_dir
        files:
          - path: file1
            content: |
              some content for file1
          - path: nested/file2
            content: |
              some content for file2
    "#
    );
    const OFFLINE_GRAPHOS_LICENSE: &str = indoc!(
        r#"
        kind: offline_graphos_license
        graph_id: "{{ graph_id }}"
    "#
    );
    const RELATIVE_DIR: &str = indoc!(
        r#"
        kind: relative_dir
        path: "{{ path }}"
        files:
          - "foo"
          - "bar"
    "#
    );
    const RELATIVE_PATH: &str = indoc!(
        r#"
        kind: relative_path
        path: "{{ path }}"
    "#
    );
    const REQUIRED_FILE: &str = indoc!(
        r#"
        kind: required
        message: this file is required
    "#
    );
    const ROUTER_DOWNLOAD_SCRIPT: &str = indoc!(
        r#"
        kind: router_download_script
        version: "{{ version }}"
    "#
    );
    const MERGE_YAML: &str = indoc!(
        r#"
        kind: merge_yaml
        base:
          kind: inline
          content: |
            key: value
        overrides:
          kind: inline
          content: |
            new_key: new_value
    "#
    );
    const MERGE_YAML_ARRAY: &str = indoc!(
        r#"
        kind: merge_yaml
        base:
          kind: inline
          content: |
            key: value
        overrides:
          - kind: inline
            content: |
              new_key: new_value
          - kind: inline
            content: |
              another_new_key: another_new_value
    "#
    );
    const TEMPLATED: &str = indoc!(
        r#"
        kind: templated
        content: |
          { "endpoint": "${router_url}", "key": "${api_key}" }
    "#
    );

    #[test_case(BUILD_ROUTER_FROM_SOURCE, &["git_ref", "rust_version", "profile", "features"]; "build_router_from_source")]
    #[test_case(CONDITIONAL, &["case_1", "case_2", "test_type"]; "conditional")]
    #[test_case(CUSTOM_PROVIDER_YAML, &["value1"]; "custom_provider")]
    #[test_case(GITHUB_FILE, &["org", "repo", "path", "git_ref"]; "github_file")]
    #[test_case(GITHUB_DIR, &["org", "repo", "git_ref", "path"]; "github_dir")]
    #[test_case(GRAPHOS_CANNED_OPS, &["graph_ref", "launch_id", "top_n", "skip_mutations", "time_range", "seed"]; "graphos_canned_ops")]
    #[test_case(GRAPHOS_CANNED_OPS_BY_ID, &["graph_ref", "launch_id", "ops", "seed"]; "graphos_canned_ops_by_id")]
    #[test_case(GRAPHOS_SUBGRAPH_ROUTER_URL_OVERRIDES, &["graph_ref", "launch_id"]; "graphos_subgraph_router_url_overrides")]
    #[test_case(GRAPHOS_SUBGRAPHS, &["graph_ref", "launch_id"]; "graphos_subgraphs")]
    #[test_case(GRAPHOS_SUBGRAPH_NAMES, &["graph_ref", "launch_id"]; "graphos_subgraph_names")]
    #[test_case(GRAPHOS_SUPERGRAPH, &["graph_ref", "launch_id"]; "graphos_supergraph")]
    #[test_case(FROM_COMMAND, &["test_script", "test_arg", "test_var", "test_path"]; "from_command")]
    #[test_case(INLINE, &[]; "inline")]
    #[test_case(INLINE_DIR, &[]; "inline_dir")]
    #[test_case(OFFLINE_GRAPHOS_LICENSE, &["graph_id"]; "offline_graphos_license")]
    #[test_case(RELATIVE_DIR, &["path"]; "relative_dir")]
    #[test_case(RELATIVE_PATH, &["path"]; "relative_path")]
    #[test_case(REQUIRED_FILE, &[]; "required")]
    #[test_case(ROUTER_DOWNLOAD_SCRIPT, &["version"]; "router_download_script")]
    #[test_case(MERGE_YAML, &[]; "merge_yaml")]
    #[test_case(MERGE_YAML_ARRAY, &[]; "merge_yaml_array")]
    #[test_case(TEMPLATED, &["router_url", "api_key"]; "templated")]
    #[test]
    fn all_fields_templated(content: &str, expected_variables: &[&str]) {
        let config: FileProvider = yaml_serde::from_str(content).unwrap();

        let res = config.required_variables();
        assert_eq!(res, expected_variables, "expected variables to match")
    }

    #[test_case(Field::Pending("foo".to_string()), &["foo"]; "field is required")]
    #[test_case(Field::Resolved("foo".to_string()), &[]; "no fields required")]
    #[test]
    fn named_file_provider_required_variables(f: Field<String>, expected: &[&str]) {
        let nfp = NamedFileProvider {
            name: "inline.txt".to_string(),
            env_var: "INLINE".to_string(),
            provider: FileProvider::RelativePath(RelativeFile { path: f, src: None }),
        };

        let res = nfp.required_variables();
        assert_eq!(
            res, expected,
            "tests that required_variables has expected value"
        )
    }

    #[test]
    fn named_file_provider_try_template_succeeds() {
        let mut nfp = NamedFileProvider {
            name: "inline.txt".to_string(),
            env_var: "INLINE".to_string(),
            provider: FileProvider::RelativePath(RelativeFile {
                path: Field::Pending("path".to_string()),
                src: None,
            }),
        };
        let ctx = template_context!(&["path"]);

        let res = nfp.try_template(&mut Vec::new(), &StableSource::TestPlan, &ctx);
        assert!(
            res.is_ok(),
            "expected to template successfully, got {res:?}"
        )
    }

    #[test]
    fn named_file_provider_try_template_unknown_variable_error() {
        let mut nfp = NamedFileProvider {
            name: "relative.txt".to_string(),
            env_var: "RELATIVE".to_string(),
            provider: FileProvider::RelativePath(RelativeFile {
                path: Field::Pending("path".to_string()),
                src: None,
            }),
        };
        let ctx = template_context!(&["unused"]);

        let res = nfp.try_template(&mut vec!["path".to_string()], &StableSource::TestPlan, &ctx);
        assert!(res.is_err(), "expected templating to error, got {res:?}");

        let errors = res.unwrap_err();
        let error = errors.unwrap_single();
        let error_kind = error.kind;
        let error_path = error.path;
        assert_eq!(
            error_kind,
            ErrorKind::UnknownVariable,
            "expected ErrorKind to match"
        );
        assert_eq!(error_path, "path.RELATIVE.path", "expected path to match")
    }

    #[test]
    fn named_file_provider_check_error_path_correct() {
        let nfp = NamedFileProvider {
            name: "relative.txt".to_string(),
            env_var: "RELATIVE".to_string(),
            provider: FileProvider::RelativePath(RelativeFile {
                path: Field::Resolved("does/not/exist/relative.txt".to_string()),
                src: Some(StableSource::TestPlan),
            }),
        };

        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::local("/foo"));
        let res = nfp.try_check(&mut vec!["path".to_string()], &ctx);
        assert!(res.is_err(), "expected to check to error, got {res:?}");
        let err = res.unwrap_err().unwrap_single();
        assert_eq!(err.path, "path.RELATIVE")
    }

    #[test]
    fn named_file_provider_check_error_name_path_invalid() {
        let nfp = NamedFileProvider {
            name: "../inline.txt".to_string(),
            env_var: "INLINE".to_string(),
            provider: FileProvider::Inline(InlineFile::new("content")),
        };

        let res = nfp.try_check(&mut vec!["path".to_string()], &Context::new());
        assert!(res.is_err(), "expected to check to error, got {res:?}");
        let err = res.unwrap_err().unwrap_single();
        assert_eq!(err.path, "path.INLINE");
        assert_eq!(err.kind, checks::ErrorKind::InvalidPathSpecifiers)
    }

    #[test]
    fn inline_file_check_success() {
        let inline = InlineFile::new("some content");

        let ctx = Context::new();

        let res = inline.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}")
    }

    #[test]
    fn inline_dir_check_success() {
        let inline = InlineDir::new([DirFile::new("path/to/file.txt", "file content")]);

        let ctx = Context::new();

        let res = inline.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}")
    }

    #[test]
    fn inline_dir_check_invalid_relative_path_errors() {
        let inline = InlineDir::new([
            DirFile::new("./file.txt", "file content"),
            DirFile::new("../file.txt", "file content"),
            DirFile::new("/file.txt", "file content"),
        ]);
        let ctx = Context::new();

        assert_check_errors(
            inline,
            &ctx,
            &[
                checks::ErrorKind::InvalidPathSpecifiers,
                checks::ErrorKind::InvalidPathSpecifiers,
                checks::ErrorKind::InvalidPathSpecifiers,
            ],
        );
    }

    #[test]
    fn relative_file_check_local_success() {
        let file_name = "file.txt";
        let (temp, _) = create_temp_dir_with_file(file_name, "some content");

        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::local(temp.path()));
        let relative_file = relative_file(file_name, StableSource::TestPlan);

        let res = relative_file.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}")
    }

    #[test]
    fn relative_file_check_github_success() {
        // This test works because all that's needed for success in the GitHub case is
        // a GitHub token to be defined in the context
        let ctx = MockContext::with_github_client(&[]).with_source(SourceDir::github(
            "org",
            "repo",
            "path",
            Some("ref"),
        ));
        let relative_file = relative_file("file.txt", StableSource::TestPlan);

        let res = relative_file.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}")
    }

    #[test]
    fn relative_file_check_does_not_exist() {
        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::local("/foo"));
        let relative_file = relative_file("does-not-exist.txt", StableSource::TestPlan);

        assert_check_errors(relative_file, &ctx, &[checks::ErrorKind::FileNotFound]);
    }

    #[test]
    fn relative_file_check_is_directory() {
        let (temp, _file) = create_temp_dir_with_file("dir/file.txt", "some content");

        let ctx = MockContext::with_http_client(&[])
            .with_source(SourceDir::local(temp.path().canonicalize().unwrap()));
        let relative_file = relative_file("dir", StableSource::TestPlan);

        assert_check_errors(relative_file, &ctx, &[checks::ErrorKind::IsADirectory]);
    }

    #[test]
    fn relative_file_check_missing_github_api_token() {
        // There is no github client in this context so this fails
        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::github(
            "org",
            "repo",
            "path",
            Some("ref"),
        ));
        let relative_file = relative_file("file.txt", StableSource::TestPlan);

        assert_check_errors(
            relative_file,
            &ctx,
            &[checks::ErrorKind::MissingGithubApiKey],
        );
    }

    fn relative_dir(path: &str, files: &[&str], source: StableSource) -> RelativeDir {
        RelativeDir {
            path: Field::Resolved(path.to_string()),
            files: files.iter().map(|s| s.to_string()).collect(),
            src: Some(source),
        }
    }

    #[test]
    fn relative_dir_check_local_success() {
        let file_name = "my-dir/file.txt";
        let (temp, _) = create_temp_dir_with_file(file_name, "some content");

        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::local(temp.path()));
        let relative_dir = relative_dir("my-dir", &["file.txt"], StableSource::TestPlan);
        let res = relative_dir.try_check(&mut Vec::new(), &ctx);

        assert!(res.is_ok(), "expected check to succeed, got {res:?}")
    }

    #[test]
    fn relative_dir_check_github_success() {
        // This test works because all that's needed for success in the GitHub case is
        // a GitHub token to be defined in the context
        let ctx = MockContext::with_github_client(&[]).with_source(SourceDir::github(
            "org",
            "repo",
            "path",
            Some("ref"),
        ));
        let relative_dir = relative_dir("my-dir", &["file.txt"], StableSource::TestPlan);

        let res = relative_dir.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}")
    }

    #[test]
    fn relative_dir_check_does_not_exist() {
        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::local("/foo"));
        let relative_dir = relative_dir("nope", &["not-here.txt"], StableSource::TestPlan);

        assert_check_errors(relative_dir, &ctx, &[checks::ErrorKind::FileNotFound]);
    }

    #[test]
    fn relative_dir_check_is_file() {
        let (temp, _file) = create_temp_dir_with_file("dir/file.txt", "some content");

        let ctx = MockContext::with_http_client(&[])
            .with_source(SourceDir::local(temp.path().canonicalize().unwrap()));
        let relative_dir = relative_dir("dir/file.txt", &["oh-no"], StableSource::TestPlan);

        assert_check_errors(relative_dir, &ctx, &[checks::ErrorKind::NotADirectory]);
    }

    #[test]
    fn relative_dir_check_empty_files_array() {
        let (temp, _) = create_temp_dir_with_file("my-dir/foo.txt", "some content");

        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::local(temp.path()));
        let relative_dir = relative_dir("my-dir", &[], StableSource::TestPlan);

        assert_check_errors(relative_dir, &ctx, &[checks::ErrorKind::EmptyArray]);
    }

    #[test]
    fn relative_dir_check_missing_github_api_token() {
        // There is no github client in this context so this fails
        let ctx = MockContext::with_http_client(&[]).with_source(SourceDir::github(
            "org",
            "repo",
            "path",
            Some("ref"),
        ));
        let relative_dir = relative_dir("my-dir", &["file.txt"], StableSource::TestPlan);

        assert_check_errors(
            relative_dir,
            &ctx,
            &[checks::ErrorKind::MissingGithubApiKey],
        );
    }

    #[test]
    fn required_file_check_is_missing() {
        let required_file = RequiredFile {
            message: "need to override".to_string(),
        };

        let ctx = Context::new();

        // Not reusing assert_check_error so the message can also be checked
        let res = required_file.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_err(), "expected check to fail, got {res:?}");

        let err = res.unwrap_err().unwrap_single();
        assert_eq!(
            err.kind,
            checks::ErrorKind::RequiredFileMissing,
            "check the error kind is correct"
        );
        assert_eq!(
            required_file.message, err.message,
            "check the error message matches the provider message"
        );
    }

    #[tokio::test]
    async fn inline_file_resolve_and_write_success() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("inline.txt");

        let mut ctx = Context::new();
        let expected_content = "some content";
        let inline = FileProvider::Inline(InlineFile::new(expected_content));

        assert_resolve_and_write_success(inline, &target, &mut ctx, expected_content).await;
    }

    #[tokio::test]
    async fn inline_dir_resolve_and_write_success() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("directory");

        let file1_path = "file1.txt";
        let file1_content = "file1 content";
        let file2_path = "nested/file2.txt";
        let file2_content = "file2 content";
        let file3_path = "some/very/deeply/nested/file3.txt";
        let file3_content = "file3 content";

        let mut ctx = Context::new();
        let inline_dir = FileProvider::InlineDir(InlineDir::new([
            DirFile::new(file1_path, file1_content),
            DirFile::new(file2_path, file2_content),
            DirFile::new(file3_path, file3_content),
        ]));

        let res = inline_dir.resolve_and_write(&target, &mut ctx).await;
        assert!(
            res.is_ok(),
            "expected file to resolve and write, got {res:?}"
        );

        target.assert(path::exists());
        assert_file_content(&target.child(file1_path), file1_content);
        assert_file_content(&target.child(file2_path), file2_content);
        assert_file_content(&target.child(file3_path), file3_content);
    }

    #[tokio::test]
    async fn relative_file_resolve_and_write_local_success() {
        let expected_content = "example file content";
        let (temp, _file_to_read) = create_temp_dir_with_file("file.txt", expected_content);
        let target = temp.child("output/relative.txt");

        let src = SourceDir::local(temp.path().canonicalize().unwrap());
        let mut ctx = MockContext::with_http_client(&[]).with_source(src);
        let relative =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));

        assert_resolve_and_write_success(relative, &target, &mut ctx, expected_content).await
    }

    #[tokio::test]
    async fn relative_file_resolve_and_write_github_success() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("output/relative.txt");

        let content = "some content";

        let mut ctx = MockContext::with_github_client(&[("org/repo/my-tests/file.txt", content)])
            .with_source(SourceDir::Github {
                org: "org".to_string(),
                repo: "repo".to_string(),
                path: "my-tests".into(),
                git_ref: None,
            });

        // The file does not exist but this does not matter since we mock a GitHub response
        let relative =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));

        assert_resolve_and_write_success(relative, &target, &mut ctx, content).await
    }

    #[tokio::test]
    async fn relative_file_resolve_and_write_local_does_not_exist() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("output/relative.txt");

        let src = SourceDir::local(temp.path().canonicalize().unwrap());
        let mut ctx = MockContext::with_http_client(&[]).with_source(src);

        let expected_err = "No such file or directory (os error 2)";

        // The file.txt file has not been created in temp
        let relative =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));

        assert_resolve_and_write_error(relative, &target, &mut ctx, expected_err).await
    }

    #[tokio::test]
    async fn relative_file_resolve_and_write_local_is_not_text() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("file.txt");

        let crate_root_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let src = SourceDir::local(crate_root_path.join("resources").canonicalize().unwrap());
        let mut ctx = MockContext::with_http_client(&[]).with_source(src);

        let expected_err = "stream did not contain valid UTF-8";

        // The frog-no.gif cannot be read since the file to read is not utf-8
        let relative =
            FileProvider::RelativePath(relative_file("frog-no.gif", StableSource::TestPlan));

        assert_resolve_and_write_error(relative, &target, &mut ctx, expected_err).await
    }

    #[tokio::test]
    async fn relative_file_resolve_and_write_github_no_github_client() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("output/relative.txt");

        let mut ctx = MockContext::with_http_client(&[]).with_source(SourceDir::Github {
            org: "org".to_string(),
            repo: "repo".to_string(),
            path: "path".into(),
            git_ref: None,
        });

        let expected_err = "no GitHub client available";

        let relative =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));

        assert_resolve_and_write_error(relative, &target, &mut ctx, expected_err).await
    }

    fn create_temp_dir_with_files(files: &[(&str, &str)]) -> TempDir {
        let temp = TempDir::new().unwrap();

        for (file_path, file_content) in files.iter() {
            let file = temp.child(file_path);
            file.write_str(file_content).unwrap();
        }

        temp
    }

    #[tokio::test]
    async fn relative_dir_resolve_and_write_local_success() {
        let files = &[
            ("relative/one.txt", "foo"),
            ("relative/nested/two.txt", "bar"),
        ];

        let temp = create_temp_dir_with_files(files);
        let output = temp.child("output");

        let src = SourceDir::local(temp.path().canonicalize().unwrap());
        let mut ctx = MockContext::with_http_client(&[]).with_source(src);
        let relative = FileProvider::RelativeDir(relative_dir(
            "relative",
            &["one.txt", "nested/two.txt"],
            StableSource::TestPlan,
        ));

        let res = relative.resolve_and_write(&output, &mut ctx).await;
        assert!(res.is_ok(), "expected Ok, got {res:?}");

        assert_file_content(&output.child("one.txt"), "foo");
        assert_file_content(&output.child("nested/two.txt"), "bar");
    }

    #[tokio::test]
    async fn relative_dir_resolve_and_write_github_success() {
        let temp = TempDir::new().unwrap();
        let output = temp.child("output");

        let mut ctx = MockContext::with_github_client(&[
            ("org/repo/data/one.txt", "foo"),
            ("org/repo/data/two.txt", "bar"),
        ])
        .with_source(SourceDir::Github {
            org: "org".to_string(),
            repo: "repo".to_string(),
            path: "".into(),
            git_ref: None,
        });

        let relative = FileProvider::RelativeDir(relative_dir(
            "data",
            &["one.txt", "two.txt"],
            StableSource::TestPlan,
        ));

        let res = relative.resolve_and_write(&output, &mut ctx).await;
        assert!(res.is_ok(), "expected Ok, got {res:?}");

        assert_file_content(&output.child("one.txt"), "foo");
        assert_file_content(&output.child("two.txt"), "bar");
    }

    #[tokio::test]
    async fn relative_dir_resolve_and_write_local_does_not_exist() {
        let temp = create_temp_dir_with_files(&[]);
        let output = temp.child("output");

        let src = SourceDir::local(temp.path().canonicalize().unwrap());
        let mut ctx = MockContext::with_http_client(&[]).with_source(src);
        let relative = FileProvider::RelativeDir(relative_dir(
            "relative",
            &["one.txt", "two.txt"],
            StableSource::TestPlan,
        ));

        let expected_err = "No such file or directory (os error 2)";
        assert_resolve_and_write_error(relative, &output, &mut ctx, expected_err).await
    }

    #[tokio::test]
    async fn relative_dir_resolve_and_write_local_is_not_text() {
        let temp = TempDir::new().unwrap();
        let output = temp.child("output");

        let crate_root_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let src = SourceDir::local(crate_root_path.canonicalize().unwrap());
        let mut ctx = MockContext::with_http_client(&[]).with_source(src);

        // The frog-no.gif cannot be read since the file to read is not utf-8
        let relative = FileProvider::RelativeDir(relative_dir(
            "resources",
            &["frog-no.gif"],
            StableSource::TestPlan,
        ));

        let expected_err = "stream did not contain valid UTF-8";
        assert_resolve_and_write_error(relative, &output, &mut ctx, expected_err).await
    }

    #[tokio::test]
    async fn relative_dir_resolve_and_write_github_no_github_client() {
        let temp = TempDir::new().unwrap();

        let mut ctx = Context::new();
        let src = SourceDir::Github {
            org: "org".to_string(),
            repo: "repo".to_string(),
            path: "".into(),
            git_ref: None,
        };
        ctx.set_sources(Sources::with_custom_providers(
            src.clone(),
            None,
            None,
            Default::default(),
            Default::default(),
        ));

        let relative =
            FileProvider::RelativeDir(relative_dir("my-dir", &["one.txt"], StableSource::TestPlan));

        let expected_err = "no GitHub client available";
        assert_resolve_and_write_error(relative, &temp.child("my-dir"), &mut ctx, expected_err)
            .await
    }

    #[tokio::test]
    #[should_panic(
        expected = "Should not be able to get here. Required file should result in an error when checked."
    )]
    async fn required_file_inline_all_files_panics() {
        let ctx = Context::new();
        let mut required = FileProvider::Required(RequiredFile {
            message: "required file must be defined".to_string(),
        });

        let _res = required
            .try_inline(InlineMode::All, &ctx, &mut HashMap::new())
            .await;
    }

    #[tokio::test]
    #[should_panic(
        expected = "Should not be able to get here. Required file should result in an error when checked."
    )]
    async fn required_file_resolve_and_write_panics() {
        let mut ctx = Context::new();
        let required = FileProvider::Required(RequiredFile {
            message: "required file must be defined".to_string(),
        });

        let _res = required
            .resolve_and_write(Path::new("required.txt"), &mut ctx)
            .await;
    }

    #[tokio::test]
    async fn relative_path_inline_succeeds() {
        let file_content = "example file content";
        let (temp, _file_to_read) = create_temp_dir_with_file("file.txt", file_content);

        let mut ctx = Context::new();
        let src = SourceDir::local(ctx.canonicalize_path(temp.path()).unwrap());
        ctx.set_sources(Sources::with_custom_providers(
            src.clone(),
            None,
            None,
            Default::default(),
            Default::default(),
        ));

        let mut file_provider =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));
        let result = file_provider
            .try_inline(InlineMode::All, &ctx, &mut HashMap::new())
            .await;

        assert!(result.is_ok(), "Expected inline to succeed, got {result:?}");
        assert_eq!(
            file_provider,
            FileProvider::Inline(InlineFile::new(file_content)),
            "Expected file provider to be inlined"
        );
    }

    #[tokio::test]
    async fn inline_cache_hits_share_content() {
        let (temp, _file_to_read) = create_temp_dir_with_file("file.txt", "content");

        let mut ctx = Context::new();
        let src = SourceDir::local(ctx.canonicalize_path(temp.path()).unwrap());
        ctx.set_sources(Sources::with_custom_providers(
            src.clone(),
            None,
            None,
            Default::default(),
            Default::default(),
        ));

        let mut cache = HashMap::new();
        let mut first =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));
        let mut second = first.clone();

        first
            .try_inline(InlineMode::All, &ctx, &mut cache)
            .await
            .unwrap();
        second
            .try_inline(InlineMode::All, &ctx, &mut cache)
            .await
            .unwrap();

        match (first, second) {
            (FileProvider::Inline(a), FileProvider::Inline(b)) => {
                assert!(
                    Arc::ptr_eq(&a.content, &b.content),
                    "content should be shared"
                );
            }
            other => panic!("expected both providers to be inlined, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn file_provider_inline_all_relative_paths_succeeds_for_relative_path() {
        let mut ctx = Context::new();
        let file_content = "example file content";
        let (temp, _file_to_read) = create_temp_dir_with_file("file.txt", file_content);
        let src = SourceDir::local(ctx.canonicalize_path(temp.path()).unwrap());
        ctx.set_sources(Sources::with_custom_providers(
            src.clone(),
            None,
            None,
            Default::default(),
            Default::default(),
        ));

        let mut file_provider =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));
        let result = file_provider
            .try_inline(InlineMode::RelativeFiles, &ctx, &mut HashMap::new())
            .await;

        assert!(
            result.is_ok(),
            "Expected inline_relative_path_provider to succeed, got {result:?}"
        );
        // Assert that the result is an inline file provider with the same contents as the original relative path provider
        let expected_inline_file_provider = FileProvider::Inline(InlineFile::new(file_content));
        assert_eq!(
            expected_inline_file_provider, file_provider,
            "Expected inline_relative_path_provider to update the file provider to an inline file provider with the same contents as the original relative path provider"
        );
    }

    #[tokio::test]
    async fn file_provider_inline_all_relative_paths_succeeds_for_inline_file() {
        let ctx = Context::new();
        let file_content = "example file content";
        let mut file_provider = FileProvider::Inline(InlineFile::new(file_content));
        let expected_file_provider = file_provider.clone();

        let result = file_provider
            .try_inline(InlineMode::RelativeFiles, &ctx, &mut HashMap::new())
            .await;
        assert!(
            result.is_ok(),
            "Expected inline_relative_path_provider to succeed, got {result:?}"
        );
        assert_eq!(
            expected_file_provider, file_provider,
            "Expected the inline file provider to remain unchanged"
        );
    }

    #[tokio::test]
    async fn file_provider_extract_relative_path() {
        let expected_content = "file content";
        let (temp, _) = create_temp_dir_with_file("file.txt", expected_content);
        let ctx = MockContext::with_http_client(&[])
            .with_source(SourceDir::local(temp.path().canonicalize().unwrap()));

        let provider =
            FileProvider::RelativePath(relative_file("file.txt", StableSource::TestPlan));
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert_eq!(
            files.get(&(StableSource::TestPlan, "file.txt".to_string())),
            Some(&expected_content.to_string())
        );
    }

    #[tokio::test]
    async fn file_provider_extract_relative_dir() {
        let (temp, _) = create_temp_dir_with_file("dir/a.txt", "content");
        let ctx = MockContext::with_http_client(&[])
            .with_source(SourceDir::local(temp.path().canonicalize().unwrap()));

        let provider =
            FileProvider::RelativeDir(relative_dir("dir", &["a.txt"], StableSource::TestPlan));
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert_eq!(
            files.get(&(StableSource::TestPlan, "dir/a.txt".to_string())),
            Some(&"content".to_string())
        );
    }

    #[tokio::test]
    async fn file_provider_extract_graphos_canned_ops_by_id_relative_path() {
        let expected_content = "OPERATION_ID_1\nOPERATION_ID_2";
        let (temp, _) = create_temp_dir_with_file("ops.txt", expected_content);
        let ctx = MockContext::with_http_client(&[])
            .with_source(SourceDir::local(temp.path().canonicalize().unwrap()));

        let provider = FileProvider::GraphosCannedOpsById(apollo::GraphosCannedOpsById {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            operations: utility::TextFileProvider::RelativePath(relative_file(
                "ops.txt",
                StableSource::TestPlan,
            )),
            seed: Some(Field::Resolved(42)),
        });
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert_eq!(
            files.get(&(StableSource::TestPlan, "ops.txt".to_string())),
            Some(&expected_content.to_string())
        );
    }

    #[tokio::test]
    async fn file_provider_extract_graphos_canned_ops_by_id_inline_unchanged() {
        let ctx = MockContext::with_http_client(&[]);

        let provider = FileProvider::GraphosCannedOpsById(apollo::GraphosCannedOpsById {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            operations: utility::TextFileProvider::Inline(InlineFile::new("OPERATION_ID_1")),
            seed: Some(Field::Resolved(42)),
        });
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert!(files.is_empty());
    }

    #[tokio::test]
    async fn file_provider_extract_from_command_relative_path() {
        let file_content = "cmd content";
        let (temp, _) = create_temp_dir_with_file("script.sh", file_content);
        let mut ctx = Context::new();
        let src = SourceDir::local(ctx.canonicalize_path(temp.path()).unwrap());
        ctx.set_sources(Sources::with_custom_providers(
            src,
            None,
            None,
            Default::default(),
            Default::default(),
        ));

        let inner = CommandSection {
            command: CommandSpec {
                name: "script.sh".to_string(),
                command_provider: CommandProvider::RelativePath(RelativeFile {
                    path: Field::Resolved("script.sh".to_string()),
                    src: Some(StableSource::TestPlan),
                }),
                args: vec![],
            },
            env_vars: HashMap::new(),
            file_providers: vec![],
        };
        let provider = FileProvider::FromCommand(utility::FromCommand::new(inner));
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert_eq!(
            files.get(&(StableSource::TestPlan, "script.sh".to_string())),
            Some(&file_content.to_string())
        );
    }

    #[tokio::test]
    async fn file_provider_extract_from_command_inline_unchanged() {
        let inner = CommandSection {
            command: CommandSpec {
                name: "script.sh".to_string(),
                command_provider: CommandProvider::Inline(InlineFile::new("echo hi")),
                args: vec![],
            },
            env_vars: HashMap::new(),
            file_providers: vec![],
        };
        let ctx = MockContext::with_http_client(&[]);
        let provider = FileProvider::FromCommand(utility::FromCommand::new(inner));
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert!(files.is_empty());
    }

    #[tokio::test]
    async fn file_provider_extract_non_extractable_unchanged() {
        let ctx = MockContext::with_http_client(&[]);
        let provider = FileProvider::Inline(InlineFile::new("inline content"));
        let mut files = HashMap::new();

        let res = provider.try_extract_relative_files(&mut files, &ctx).await;

        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert!(files.is_empty());
    }
}
