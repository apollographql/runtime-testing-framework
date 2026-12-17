use crate::{
    Prepare,
    checks::CheckArrayDuplicates,
    context::ResolutionContext,
    formats::{
        CustomProviderDeclaration, EnvironmentConfig, Error, Executions, Result, ScenarioConfig,
        TestPlan,
        test_plan::{LoadedTestPlan, Sources},
        unknown_keys::{
            from_str_with_unknown_keys, from_value_with_unknown_keys, unknown_override_keys,
        },
    },
    merge_yaml,
    providers::file::{RawSource, SourceDir, StableSource},
    templating::Scalar,
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use tracing::error;

/// The raw format for parsing scenario config. This allows the [ScenarioConfig]
/// and [EnvironmentConfig] to be retrieved from files or inline content before
/// being fully templated and checked.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[schemars(title = "Test Plan Config")]
#[schemars(description = "The top level config file for specifying an RTF test plan")]
pub struct RawTestPlanConfig {
    /// The name of this test plan
    pub name: String,
    /// A brief description of the purpose / behaviour of this test plan
    pub description: String,
    /// Templating variables to apply to fields within the rest of the test plan
    #[serde(default, alias = "values")]
    pub variables: HashMap<String, Scalar>,
    /// Sets of templating variables to apply to fields within the rest of the test plan as a matrix
    #[serde(default)]
    pub matrix: RawMatrix,
    /// Custom provider declarations to load for this test plan
    #[serde(default)]
    pub custom_providers: Vec<CustomProviderDeclaration>,
    /// The test scenario to execute
    pub scenario: ConfigSpec,
    /// The environment setup and teardown to run around the test scenario
    pub environment: ConfigSpec,
}

impl RawTestPlanConfig {
    pub(super) async fn try_into_test_plan<P: Prepare>(
        self,
        tp_source: SourceDir,
        ctx: &impl ResolutionContext,
    ) -> Result<LoadedTestPlan<P>> {
        let res = self
            .environment
            .try_into_config_with_source::<EnvironmentConfig<P::Environment>>(
                "environment",
                &tp_source,
                ctx,
            )
            .await;
        let environment = match res {
            Ok(data) => data,
            Err(err) => {
                error!("malformed environment config section");
                return Err(err);
            }
        };

        let res = self
            .scenario
            .try_into_config_with_source::<ScenarioConfig<P::Scenario>>("scenario", &tp_source, ctx)
            .await;
        let scenario = match res {
            Ok(data) => data,
            Err(err) => {
                error!("malformed scenario config section");
                return Err(err);
            }
        };

        let mut sources = Sources::new(tp_source, scenario.source, environment.source);
        sources
            .try_load_custom_providers(
                &self.custom_providers,
                &scenario.config.custom_providers,
                &environment.config.custom_providers,
                ctx,
            )
            .await?;

        Ok(LoadedTestPlan {
            test_plan: TestPlan {
                name: self.name,
                description: self.description,
                executions: self.matrix.into_executions(self.variables),
                custom_providers: self.custom_providers,
                scenario: scenario.config,
                environment: environment.config,
            },
            sources,
            unknown_keys: [environment.unknown_keys, scenario.unknown_keys].concat(),
        })
    }
}

/// A scenario or environment config resolved from a [ConfigSpec].
struct LoadedConfig<T> {
    config: T,
    /// Where `config` was read from, or `None` if it was inline in the test plan.
    source: Option<SourceDir>,
    /// Paths of ignored keys, starting with the name of the test plan section.
    unknown_keys: Vec<String>,
}

fn prefixed(prefix: &str, keys: Vec<String>) -> impl Iterator<Item = String> {
    keys.into_iter().map(move |k| format!("{prefix}.{k}"))
}

/// The config file path as the user wrote it in the test plan.
fn written_path(from: &RawSource) -> String {
    match from {
        RawSource::Local { relative_path } => relative_path.display().to_string(),
        RawSource::Github { path, .. } => path.display().to_string(),
    }
}

/// We support only providing dimensions at the top level if the user doesn't care about
/// customising matrix variant names or using more advanced features.
///
/// This enum is only used to upgrade raw dimensions into [Executions] when parsing test plans.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum RawMatrix {
    Full(RawCompatMatrix),
    Dimensions(HashMap<String, Vec<Scalar>>),
}

impl Default for RawMatrix {
    fn default() -> Self {
        Self::Full(RawCompatMatrix::default())
    }
}

impl RawMatrix {
    fn into_executions(self, variables: HashMap<String, Scalar>) -> Executions {
        match self {
            RawMatrix::Full(raw) => {
                let mut e = Executions {
                    name_template: raw.variant_names,
                    variables,
                    matrix_dimensions: raw.dimensions,
                    compound_dimensions: raw.compound,
                };
                if !raw.include.is_empty() {
                    e.compound_dimensions.insert("include".into(), raw.include);
                }

                e
            }

            RawMatrix::Dimensions(matrix_dimensions) => Executions {
                name_template: None,
                variables,
                matrix_dimensions,
                compound_dimensions: HashMap::new(),
            },
        }
    }
}

/// A matrix of user provided variable dimensions that is expanded out into multiple variable sets for
/// templating the test plan containing the matrix.
#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RawCompatMatrix {
    /// Optional template string for customising the names of each variants output subdirectory.
    #[serde(default)]
    pub variant_names: Option<String>,
    /// The actual dimensions and their allowed variables that will be used to produce the matrix
    #[serde(default)]
    pub dimensions: HashMap<String, Vec<Scalar>>,
    /// Additional _groups_ of variables that will be combined with known dimensions to produce the
    /// full set of variables for each dimension.
    ///
    /// Used for tying subsets of variables together and reducing the number of variants we expand to.
    /// Each entry within this array is required to define the same keys and scalar variable types.
    #[serde(default)]
    pub compound: HashMap<String, Vec<HashMap<String, Scalar>>>,
    /// Deprecated mechanism for providing compound dimensions.
    /// Use "compound" instead.
    #[serde(default)]
    pub include: Vec<HashMap<String, Scalar>>,
}

/// # Config Spec
///
/// This struct allows the config files to be resolved either from
/// inline yaml in the test plan or from a [crate::providers::file::FileProvider].
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(
    untagged,
    expecting = "expected valid inline config section or from with overrides"
)]
pub enum ConfigSpec {
    Inline {
        /// Inline YAML configuration
        #[schemars(schema_with = "arbitrary_map")]
        inline: yaml_serde::Value,
    },
    From {
        /// A source file to read to obtain the required configuration
        from: RawSource,
        /// Optional overrides to merge on top of the base configuration
        #[serde(default)]
        #[schemars(schema_with = "arbitrary_map")]
        overrides: yaml_serde::Value,
    },
}

fn arbitrary_map(_gen: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "object" })
}

impl ConfigSpec {
    /// Try to convert the [ConfigSpec] into a config yaml. This can read the content
    /// directly from inline content or a [crate::providers::file::FileProvider]
    async fn try_into_config_with_source<T>(
        self,
        section: &str,
        tp_source: &SourceDir,
        ctx: &impl ResolutionContext,
    ) -> Result<LoadedConfig<T>>
    where
        T: CheckArrayDuplicates + DeserializeOwned + Serialize,
    {
        match self {
            Self::Inline { inline } => {
                // Must run before `sort_arrays`: key paths are matched to the original by index.
                let (mut t, keys): (T, _) = from_value_with_unknown_keys(inline)?;
                t.ensure_no_duplicate_keys()?;
                t.sort_arrays();

                Ok(LoadedConfig {
                    config: t,
                    source: None,
                    unknown_keys: prefixed(&format!("{section}.inline"), keys).collect(),
                })
            }
            Self::From {
                from,
                mut overrides,
            } => {
                // When applying overrides we need to make sure that the base config file is valid
                // before we start and then re-validate following the merge.
                // Keys in the file are reported as `section[path].key`, because `section.from.key`
                // already names a key under `from` in the test plan itself.
                let file_prefix = format!("{section}[{}]", written_path(&from));
                let (src, file_name) = from.try_into_source_and_filename(tp_source, ctx)?;
                let file_content = src.try_get_file_content(file_name, ctx).await?;
                let (mut t, keys): (T, _) = from_str_with_unknown_keys(&file_content)?;
                t.ensure_no_duplicate_keys()?;

                let mut override_keys = Vec::new();
                if overrides != yaml_serde::Value::Null {
                    if let Some(m) = overrides.as_mapping()
                        && m.contains_key("custom_providers")
                    {
                        return Err(Error::InvalidCustomProviderOverride);
                    }

                    let mut base: yaml_serde::Value = yaml_serde::from_str(&file_content)?;
                    let yaml_src = yaml_serde::to_value(&StableSource::TestPlan)?;
                    set_source_for_relative_paths(&mut overrides, &yaml_src);
                    let (unmerged_overrides, unmerged_base) = (overrides.clone(), base.clone());
                    merge_yaml(overrides, &mut base);

                    // Now that we've merged we need to handle deduplication of arrays in order to
                    // retain any data from the overrides in favour of what was in the base config
                    // file. try_dedup_and_sort can error at this stage if there were duplicates
                    // within the overrides themselves.
                    let mut merged: T = yaml_serde::from_value(base)?;
                    // Must run before `try_dedup_and_sort`: key paths are matched by index.
                    override_keys =
                        unknown_override_keys(&unmerged_overrides, &unmerged_base, &merged)?;
                    merged.try_dedup_and_sort()?;
                    t = merged;
                }

                Ok(LoadedConfig {
                    config: t,
                    source: Some(src),
                    unknown_keys: prefixed(&file_prefix, keys)
                        .chain(prefixed(&format!("{section}.overrides"), override_keys))
                        .collect(),
                })
            }
        }
    }
}

/// Relative files and Custom Providers defined as part of overrides need to be resolved relative
/// to the test plan source location rather than the source location of the file they are being
/// merged into.
///
/// To support this we tag any RelativeFile or CustomProvider file providers we can find with the
/// source of the test plan before we merge _at the YAML level_. We do it this way to avoid having
/// to define Rust types for the overrides where every field is optional, but this does mean that
/// we have zero type safety around this.
///
/// !! If something strange is happening around relative paths defined in test plan overrides then
///    this is likely the best place to start looking!
fn set_source_for_relative_paths(val: &mut yaml_serde::Value, src: &yaml_serde::Value) {
    use yaml_serde::Value;

    match val {
        Value::Mapping(map) => {
            let kind = map.get("kind").and_then(|v| v.as_str());
            if matches!(
                kind,
                Some("relative_path" | "relative_dir" | "custom_provider")
            ) {
                map.insert(Value::String("src".into()), src.clone());
                return;
            }

            for v in map.values_mut() {
                set_source_for_relative_paths(v, src);
            }
        }

        Value::Sequence(seq) => {
            for v in seq {
                set_source_for_relative_paths(v, src);
            }
        }

        _ => (),
    }
}
