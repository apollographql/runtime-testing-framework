// Unit tests for the parsing and validation of the providers in this file
// are part of the suite of tests in the mod.rs file
use crate::{
    StableSource,
    checks::{self, Check},
    context::ResolutionContext,
    inlining::{self, Inline, InlineMode, InlinedProvider, ProviderCacheKey},
    providers::{
        self,
        file::{AsUtf8FileContent, DirFile, ResolveFileContent, utility::TextFileProvider},
    },
    run::{ExtractRelativeFiles, try_read_relative_file},
    templating::Field,
};
use indoc::indoc;
use itertools::Itertools;
use jiff::{Span, Timestamp, tz::TimeZone};
use reqwest::StatusCode;
use rtf_derive::Template;
use rtf_integrations::{
    HttpClient,
    graphos::supergraph::{
        Subgraph, SupergraphDetails,
        operations::{
            canned_operations::{CannedOperation, canned_ops_for_ids, top_studio_canned_ops},
            fetch_offline_license,
        },
    },
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path, pin::Pin, sync::Arc};
use tracing::warn;

/// Template variables can't be null, so an empty launch ID is how a test plan asks for the latest
/// launch while still exposing `launch_id` as a variable.
fn resolved_launch_id(field: &Option<Field<String>>) -> Option<String> {
    field
        .as_ref()
        .map(|f| f.as_resolved().to_string())
        .filter(|id| !id.is_empty())
}

/// # GraphOS supergraph SDL
///
/// The supergraph SDL for a graph ref, fetched from the GraphOS API.
///
/// The supergraph SDL version may pinned by using the launch ID. The launch ID for a specific
/// supergraph schema version can be found by viewing the [launch in Studio](https://www.apollographql.com/docs/graphos/platform/schema-management/delivery/launch).
/// It will be the last item in the launch page's URL.
///
/// The subgraph and connector URLs within the supergraph can optionally be rewritten so that
/// requests are routed to mock servers running as part of your test.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: "supergraph.graphql"
///   env_var: SUPERGRAPH
///   kind: graphos_supergraph
///   graph_ref: graph@variant
///   with_subgraph_overrides: docker
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct GraphosSupergraph {
    /// The graph ref (`graph_id@variant`) to fetch the supergraph SDL for.
    pub graph_ref: Field<String>,
    /// The launch ID to fetch the supergraph SDL for.
    ///
    /// If unset or empty, the latest supergraph SDL will be fetched.
    pub launch_id: Option<Field<String>>,
    /// Replace the subgraph URLs within the supergraph using the given URL format.
    ///
    /// If unset, the subgraph URLs are left unchanged.
    #[serde(default)]
    #[template(skip)]
    pub with_subgraph_overrides: Option<UrlFormat>,
    /// Replace the connector URLs within the supergraph using the given URL format.
    ///
    /// If unset, the connector URLs are left unchanged.
    #[serde(default)]
    #[template(skip)]
    pub with_connector_overrides: Option<UrlFormat>,
    /// Rewrite the supergraph so a Router 3 build accepts it. A graph composed before
    /// the September 2025 GraphQL spec is otherwise rejected at startup.
    ///
    /// Defaults to false if unset.
    #[serde(default)]
    #[template(skip)]
    pub with_fed3_compat: bool,
}

impl GraphosSupergraph {
    fn content_from_details(&self, mut sg: Arc<SupergraphDetails>) -> providers::Result<String> {
        // Nothing to rewrite means the details can stay shared, which is worth an early return:
        // make_mut would otherwise clone every subgraph's SDL along with the supergraph's.
        if self.with_subgraph_overrides.is_none()
            && self.with_connector_overrides.is_none()
            && !self.with_fed3_compat
        {
            return Ok(sg.supergraph_sdl.clone());
        }

        let sg = Arc::make_mut(&mut sg);

        if let Some(url_format) = &self.with_subgraph_overrides {
            let subgraph_urls = url_format.urls_for_subgraphs(&sg.subgraphs);
            sg.rewrite_subgraph_urls(&subgraph_urls)
                .map_err(|e| providers::Error::SupergraphRewriteFailed { err: e.to_string() })?;
        }

        if let Some(connector_format) = &self.with_connector_overrides {
            let connector_url = connector_format.connector_base_url();
            sg.rewrite_connector_urls(&connector_url)
                .map_err(|e| providers::Error::SupergraphRewriteFailed { err: e.to_string() })?;
        }

        if self.with_fed3_compat {
            sg.apply_fed3_compat()
                .map_err(|e| providers::Error::SupergraphRewriteFailed { err: e.to_string() })?;
        }

        Ok(sg.supergraph_sdl.clone())
    }
}

impl AsUtf8FileContent for GraphosSupergraph {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let (graph_id, variant) = self
            .graph_ref
            .as_resolved()
            .split_once('@')
            .expect("validated graph_ref");

        let launch_id = resolved_launch_id(&self.launch_id);

        let sg = ctx
            .with_supergraph_details(graph_id, variant, launch_id, |details| Ok(details.clone()))
            .await?;

        self.content_from_details(sg)
    }
}

impl Check for GraphosSupergraph {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        validate_graph_ref_and_client(self.graph_ref.as_resolved(), path, ctx)
    }
}

impl ExtractRelativeFiles for GraphosSupergraph {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # GraphOS subgraph SDL
///
/// A directory containing the SDL of each subgraph in a graph ref, fetched from the GraphOS API.
/// The environment variable will be set to the path of the directory itself, which will contain
/// one `{subgraph_name}.graphql` file for each subgraph.
///
/// The subgraph SDL files' version may pinned by using the launch ID. The launch ID for a specific
/// supergraph can be found by viewing the [launch in Studio](https://www.apollographql.com/docs/graphos/platform/schema-management/delivery/launch).
/// It will be the last item in the launch page's URL.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: "subgraphs"
///   env_var: SUBGRAPHS
///   kind: graphos_subgraphs
///   graph_ref: graph@variant
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct GraphosSubgraphs {
    /// The graph ref (`graph_id@variant`) to fetch the subgraph SDL files for.
    pub graph_ref: Field<String>,
    /// The launch ID to fetch the subgraph SDL files for.
    ///
    /// If unset or empty, the latest subgraph SDL files will be fetched.
    pub launch_id: Option<Field<String>>,
}

impl GraphosSubgraphs {
    fn content_from_details(&self, sg: Arc<SupergraphDetails>, dir: &Path) -> Vec<DirFile> {
        let contents: Vec<_> = sg
            .subgraphs
            .clone()
            .into_iter()
            .map(|sg| DirFile::new(dir.join(sg.name).with_extension("graphql"), sg.sdl))
            .collect();

        contents
    }
}

impl ResolveFileContent for GraphosSubgraphs {
    async fn try_get_all_file_contents<P>(
        &self,
        target: P,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<Vec<DirFile>>
    where
        P: AsRef<Path> + Send,
    {
        let (graph_id, variant) = self
            .graph_ref
            .as_resolved()
            .split_once('@')
            .expect("validated graph_ref");

        let launch_id = resolved_launch_id(&self.launch_id);

        let sg = ctx
            .with_supergraph_details(graph_id, variant, launch_id, |details| Ok(details.clone()))
            .await?;

        Ok(self.content_from_details(sg, target.as_ref()))
    }
}

impl Check for GraphosSubgraphs {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        validate_graph_ref_and_client(self.graph_ref.as_resolved(), path, ctx)
    }
}

impl ExtractRelativeFiles for GraphosSubgraphs {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # GraphOS subgraph names
///
/// The names of each subgraph in a graph ref, fetched from the GraphOS API. The environment
/// variable will be set to the path of a file containing one subgraph name per line.
///
/// The subgraph names' version may pinned by using the launch ID. The launch ID for a specific
/// supergraph can be found by viewing the [launch in Studio](https://www.apollographql.com/docs/graphos/platform/schema-management/delivery/launch).
/// It will be the last item in the launch page's URL.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: "subgraph_names"
///   env_var: SUBGRAPH_NAMES
///   kind: graphos_subgraph_names
///   graph_ref: graph@variant
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct GraphosSubgraphNames {
    /// The graph ref (`graph_id@variant`) to fetch the subgraph names for.
    pub graph_ref: Field<String>,
    /// The launch ID to fetch the subgraph names for.
    ///
    /// If unset or empty, the latest subgraph names will be fetched.
    pub launch_id: Option<Field<String>>,
}

impl AsUtf8FileContent for GraphosSubgraphNames {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let (graph_id, variant) = self
            .graph_ref
            .as_resolved()
            .split_once('@')
            .expect("validated graph_ref");

        let launch_id = resolved_launch_id(&self.launch_id);

        let subgraphs = ctx
            .with_supergraph_details(graph_id, variant, launch_id, |details| {
                Ok(details.subgraphs.clone())
            })
            .await?;

        let contents = subgraphs.into_iter().map(|sg| sg.name).join("\n");

        Ok(contents)
    }
}

impl Check for GraphosSubgraphNames {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        validate_graph_ref_and_client(self.graph_ref.as_resolved(), path, ctx)
    }
}

impl ExtractRelativeFiles for GraphosSubgraphNames {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # GraphOS supergraph Router URL overrides
///
/// A Router config snippet that overrides the URL of each subgraph in a graph ref, using the
/// subgraphs fetched from the GraphOS API. The environment variable will be set to the path of
/// a YAML file containing an `override_subgraph_url` section that you can merge into your Router
/// config file (for example, using a `merge_yaml` file provider).
///
/// The subgraph urls' version may pinned by using the launch ID. The launch ID for a specific
/// supergraph can be found by viewing the [launch in Studio](https://www.apollographql.com/docs/graphos/platform/schema-management/delivery/launch).
/// It will be the last item in the launch page's URL.
///
/// Use this file provider when you want subgraph requests to be sent to mock servers rather than
/// the real subgraphs defined in the supergraph, which is typically what you want when testing
/// against real graphs.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: subgraph-url-overrides.yaml
///   env_var: SUBGRAPH_URL_OVERRIDES
///   kind: graphos_subgraph_router_url_overrides
///   graph_ref: graph@variant
///   url_format: localhost
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct GraphosSubgraphRouterUrlOverrides {
    /// The graph ref (`graph_id@variant`) to fetch the subgraphs for.
    pub graph_ref: Field<String>,
    /// The launch ID to fetch the subgraphs from.
    ///
    /// If unset or empty, the subgraphs from the latest launch will be used.
    pub launch_id: Option<Field<String>>,
    /// The format to use for the overridden subgraph URLs.
    ///
    /// Defaults to `localhost` if unset.
    #[serde(default = "default_url_format")]
    pub url_format: UrlFormat,
}

fn default_url_format() -> UrlFormat {
    UrlFormat::Localhost
}

/// The supported formats for overridden subgraph and connector URLs.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
#[serde(rename_all = "snake_case")]
pub enum UrlFormat {
    /// Subgraph URLs are set to `http://localhost:{port}`, where the port is `4001` for the first
    /// subgraph and increases by one for each subsequent subgraph.
    ///
    /// Connector URLs are set to `http://localhost:3000`.
    Localhost,
    /// Subgraph URLs are set to `http://loadbalancer:8080`.
    ///
    /// Connector URLs are set to `http://connector:3000`.
    Docker,
    /// Subgraph and connector URLs are built from a custom URL format.
    Custom(CustomUrlFormat),
}

impl UrlFormat {
    fn urls_for_subgraphs(&self, subgraphs: &[Subgraph]) -> HashMap<String, String> {
        let mut subgraph_urls: HashMap<String, String> = HashMap::new();

        match self {
            UrlFormat::Localhost => {
                let base_port = 4001;
                for (offset, sg) in subgraphs.iter().enumerate() {
                    let port = base_port + offset;

                    let url = Self::format(&sg.name, "http://localhost", port, false);
                    subgraph_urls.insert(sg.name.clone(), url);
                }
            }
            // The docker compose generated by rtf puts all subgraph containers behind a loadbalancer
            UrlFormat::Docker => {
                let url = docker_base_url().as_resolved().to_owned();
                let port = *docker_port().as_resolved();

                for sg in subgraphs {
                    subgraph_urls
                        .insert(sg.name.clone(), Self::format(&sg.name, &url, port, false));
                }
            }
            UrlFormat::Custom(config) => {
                let base_url = config.base_url.as_resolved();
                let base_port = *config.base_port.as_resolved();
                let add_subgraph_route = *config.add_subgraph_route.as_resolved();
                let custom_subgraph_urls: HashMap<String, String> = config
                    .custom_subgraph_urls
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.as_resolved().to_owned()))
                    .collect();

                if *config.increment_port.as_resolved() {
                    for (offset, sg) in subgraphs.iter().enumerate() {
                        let url =
                            custom_subgraph_urls
                                .get(&sg.name)
                                .cloned()
                                .unwrap_or_else(|| {
                                    Self::validate_and_format(
                                        &custom_subgraph_urls,
                                        &sg.name,
                                        base_url,
                                        base_port + offset,
                                        add_subgraph_route,
                                    )
                                });

                        subgraph_urls.insert(sg.name.clone(), url);
                    }
                } else {
                    for sg in subgraphs {
                        let url =
                            custom_subgraph_urls
                                .get(&sg.name)
                                .cloned()
                                .unwrap_or_else(|| {
                                    Self::validate_and_format(
                                        &custom_subgraph_urls,
                                        &sg.name,
                                        base_url,
                                        base_port,
                                        add_subgraph_route,
                                    )
                                });

                        subgraph_urls.insert(sg.name.clone(), url);
                    }
                };
            }
        };

        subgraph_urls
    }

    fn validate_and_format(
        custom_subgraph_urls: &HashMap<String, String>,
        name: &str,
        base_url: &str,
        port: usize,
        add_subgraph_route: bool,
    ) -> String {
        let generated = Self::format(name, base_url, port, add_subgraph_route);
        if let Some((ovr_name, _url)) = custom_subgraph_urls
            .iter()
            .find(|(_ovr_name, url)| **url == generated)
        {
            warn!(
                "Generated subgraph URL ({generated}) for {name} collides with the custom override for {ovr_name}. Traffic for both subgraphs will be routed to the same URL."
            );
        }
        generated
    }

    fn format(name: &str, base_url: &str, port: usize, add_subgraph_route: bool) -> String {
        if add_subgraph_route {
            format!("{base_url}:{port}/{name}")
        } else {
            format!("{base_url}:{port}")
        }
    }

    /// Generate the base URL for connector mock services.
    ///
    /// Unlike subgraphs which may have different URLs per subgraph, connectors
    /// all point to the same connector-mock service.
    fn connector_base_url(&self) -> String {
        match self {
            UrlFormat::Localhost => "http://localhost:3000".to_string(),
            UrlFormat::Docker => "http://connector:3000".to_string(),
            UrlFormat::Custom(config) => {
                let base_url = config.base_url.as_resolved();
                let base_port = *config.base_port.as_resolved();
                format!("{base_url}:{base_port}")
            }
        }
    }
}

/// A custom format for the URLs that subgraph requests are sent to.
///
/// By default, every subgraph is given the URL `{base_url}:{base_port}`.
///
/// If you are running a separate mock server for each subgraph, set `increment_port` to true so
/// that each subgraph is given its own port, starting from `base_port` and increasing by one for
/// each subsequent subgraph.
///
/// If you are running a single mock server that handles every subgraph, set `add_subgraph_route`
/// to true so that each subgraph is given the URL `{base_url}:{base_port}/{subgraph_name}`.
///
/// Any subgraphs listed under `custom_subgraph_urls` use the URL you provide instead.
///
/// When used for connector URLs, only `base_url` and `base_port` are used.
///
/// ```yaml
/// - name: subgraph-url-overrides.yaml
///   env_var: SUBGRAPH_URL_OVERRIDES
///   kind: graphos_subgraph_router_url_overrides
///   graph_ref: graph@variant
///   url_format:
///     base_url: "http://loadbalancer"
///     base_port: "8080"
///     increment_port: false
///     add_subgraph_route: false
///     custom_subgraph_urls:
///       my_subgraph: "http://my-subgraph-instance:8081"
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct CustomUrlFormat {
    /// The base URL (without a port) to send subgraph requests to.
    ///
    /// Defaults to `http://loadbalancer` if unset.
    #[serde(default = "docker_base_url")]
    pub base_url: Field<String>,
    /// The port to send subgraph requests to.
    ///
    /// Defaults to `8080` if unset.
    #[serde(default = "docker_port")]
    pub base_port: Field<usize>,
    /// Whether to give each subgraph its own port, starting from `base_port`.
    ///
    /// Defaults to false if unset.
    #[serde(default)]
    pub increment_port: Field<bool>,
    /// Whether to append a `/{subgraph_name}` route to the URL for each subgraph.
    ///
    /// Defaults to false if unset.
    #[serde(default)]
    pub add_subgraph_route: Field<bool>,
    /// A map of subgraph names to the URL to use for that subgraph, for any subgraphs that do
    /// not fit the format described by the other fields.
    #[serde(default)]
    pub custom_subgraph_urls: HashMap<String, Field<String>>,
}

fn docker_base_url() -> Field<String> {
    Field::Resolved("http://loadbalancer".to_owned())
}

fn docker_port() -> Field<usize> {
    Field::Resolved(8080)
}

impl GraphosSubgraphRouterUrlOverrides {
    fn content_from_details(&self, sg: Arc<SupergraphDetails>) -> providers::Result<String> {
        let subgraph_urls = self.url_format.urls_for_subgraphs(&sg.subgraphs.clone());
        let overrides_yaml =
            yaml_serde::to_string(&serde_json::json!({"override_subgraph_url": subgraph_urls}))?;

        Ok(overrides_yaml)
    }
}

impl AsUtf8FileContent for GraphosSubgraphRouterUrlOverrides {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let (graph_id, variant) = self
            .graph_ref
            .as_resolved()
            .split_once('@')
            .expect("validated graph_ref");

        let launch_id = resolved_launch_id(&self.launch_id);

        let sg = ctx
            .with_supergraph_details(graph_id, variant, launch_id, |details| Ok(details.clone()))
            .await?;

        self.content_from_details(sg)
    }
}

impl Check for GraphosSubgraphRouterUrlOverrides {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        validate_graph_ref_and_client(self.graph_ref.as_resolved(), path, ctx)
    }
}

impl ExtractRelativeFiles for GraphosSubgraphRouterUrlOverrides {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # GraphOS canned operations
///
/// A set of canned GraphQL requests built from the most frequently used operations for a graph
/// ref, as reported by the GraphOS API. The environment variable will be set to the path of a
/// file containing one JSON request body (with `query` and `variables` keys) per line.
///
/// The operations this provider selects can change between runs, because they are the top N
/// operations reported by Studio. For fully reproducible output, use the
/// `graphos_canned_ops_by_id` provider with a fixed `seed` and `launch_id`.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: canned_ops.json
///   env_var: CANNED_OPS_FILE
///   kind: graphos_canned_ops
///   graph_ref: graph@variant
///   top_n: 10
///   skip_mutations: true
///   time_range: 7d
///   seed: 42
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct GraphosCannedOps {
    /// The graph ref (`graph_id@variant`) to fetch operations for.
    pub graph_ref: Field<String>,
    /// The launch ID to fetch the supergraph SDL for.
    ///
    /// If unset or empty, the latest supergraph SDL will be fetched and its launch ID logged at
    /// info level.
    ///
    /// Operation data is generated and validated against this schema. Set this so that a fixed
    /// `seed` produces the same output across runs.
    pub launch_id: Option<Field<String>>,
    /// The maximum number of operations to fetch.
    ///
    /// Defaults to 20 if unset.
    #[serde(default = "default_top_n")]
    pub top_n: Field<usize>,
    /// Whether to exclude mutations from the fetched operations.
    ///
    /// Defaults to false if unset.
    #[serde(default)]
    pub skip_mutations: Field<bool>,
    /// How far back to look for operations.
    ///
    /// Accepts duration strings such as `"30d"`, `"12h"` or `"1mo"`. Months and years are measured
    /// back from the current date, so their length varies.
    ///
    /// Defaults to `"30d"` if unset.
    #[serde(default = "default_time_range")]
    pub time_range: Field<String>,
    /// The seed for the random number generator used to generate data for each operation.
    ///
    /// This covers both the variable values and any input object fields filled in within the
    /// operation itself. The same seed, operations and supergraph schema (set `launch_id` to fix
    /// the schema) always produce the same output.
    ///
    /// If unset, a random seed is chosen.
    #[serde(default)]
    pub seed: Option<Field<u64>>,
}

fn default_top_n() -> Field<usize> {
    Field::Resolved(20)
}

fn default_time_range() -> Field<String> {
    Field::Resolved("30d".to_string())
}

impl AsUtf8FileContent for GraphosCannedOps {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let (graph_id, variant) = self
            .graph_ref
            .as_resolved()
            .split_once('@')
            .expect("validated graph_ref");
        let launch_id = resolved_launch_id(&self.launch_id);

        let details: Arc<SupergraphDetails> = ctx
            .with_supergraph_details(graph_id, variant, launch_id, |details| Ok(details.clone()))
            .await?;

        let client = ctx.platform_client().expect("to have a platform client");
        let from_seconds = -time_range_seconds(self.time_range.as_resolved(), Timestamp::now())
            .expect("validated time_range");
        let seed = self.seed.as_ref().map(|f| *f.as_resolved());
        let canned_ops = top_studio_canned_ops(
            &details,
            *self.top_n.as_resolved(),
            *self.skip_mutations.as_resolved(),
            from_seconds,
            seed,
            client,
        )
        .await?;

        canned_ops_json_lines(canned_ops)
    }
}

impl Check for GraphosCannedOps {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let mut errs = checks::ErrorBuilder::new();
        errs.append(validate_graph_ref_and_client(
            self.graph_ref.as_resolved(),
            path,
            ctx,
        ));

        if let Err(e) = time_range_seconds(self.time_range.as_resolved(), Timestamp::now()) {
            errs.push(checks::ErrorKind::InvalidDuration, e, path);
        }

        errs.into_result(())
    }
}

/// The number of seconds `time_range` covers when measured back from `now`.
///
/// Calendar units are applied in UTC, so a month or year varies in length with `now`.
fn time_range_seconds(time_range: &str, now: Timestamp) -> Result<i64, String> {
    let span: Span = time_range
        .parse()
        .map_err(|e| format!("invalid time range {time_range:?}: {e}"))?;
    if span.is_negative() {
        return Err(format!("time range {time_range:?} must not be negative"));
    }

    let now = now.to_zoned_datetime(TimeZone::UTC);
    let start = now
        .checked_sub(span)
        .map_err(|e| format!("time range {time_range:?} is too large: {e}"))?;

    Ok(now.duration_since(&start).as_secs())
}

impl ExtractRelativeFiles for GraphosCannedOps {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # GraphOS canned operations by ID
///
/// A set of canned GraphQL requests built from specific operations for a graph ref, fetched from
/// the GraphOS API by operation ID. The environment variable will be set to the path of a file
/// containing one JSON request body (with `query` and `variables` keys) per line.
///
/// For fully reproducible output across runs, set both `seed` and `launch_id`.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: canned_ops.json
///   env_var: CANNED_OPS_FILE
///   kind: graphos_canned_ops_by_id
///   graph_ref: graph@variant
///   operations:
///     kind: inline
///     content: |
///       5b1f8a2a1bd4be697559013a23fcbcb9186afe77
///       3f56aa92aad650bbfc7ba481cbe029aba2f6c5f4
///       50b77d7351052abd84dcd2c2ccb63eff2fa2f94c
///   seed: 42
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct GraphosCannedOpsById {
    /// The graph ref (`graph_id@variant`) to fetch operations for.
    pub graph_ref: Field<String>,
    /// The launch ID to fetch the supergraph SDL for.
    ///
    /// If unset or empty, the latest supergraph SDL will be fetched and its launch ID logged at
    /// info level.
    ///
    /// Operation data is generated and validated against this schema. Set this so that a fixed
    /// `seed` produces the same output across runs.
    pub launch_id: Option<Field<String>>,
    /// A text file provider for a file containing the GraphOS operation IDs of the operations
    /// you want to fetch, one per line.
    pub operations: TextFileProvider,
    /// The seed for the random number generator used to generate data for each operation.
    ///
    /// This covers both the variable values and any input object fields filled in within the
    /// operation itself. The same seed, operations and supergraph schema (set `launch_id` to fix
    /// the schema) always produce the same output.
    ///
    /// If unset, a random seed is chosen.
    #[serde(default)]
    pub seed: Option<Field<u64>>,
}

impl AsUtf8FileContent for GraphosCannedOpsById {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let (graph_id, variant) = self
            .graph_ref
            .as_resolved()
            .split_once('@')
            .expect("validated graph_ref");
        let launch_id = resolved_launch_id(&self.launch_id);

        let details: Arc<SupergraphDetails> = ctx
            .with_supergraph_details(graph_id, variant, launch_id, |details| Ok(details.clone()))
            .await?;

        let client = ctx.platform_client().expect("to have a platform client");
        let ids: Vec<String> = self
            .operations
            .try_get_file_content(ctx)
            .await?
            .lines()
            .map(|s| s.trim().to_string())
            .collect();
        let seed = self.seed.as_ref().map(|f| *f.as_resolved());

        let canned_ops = canned_ops_for_ids(&details, ids, seed, client).await?;

        canned_ops_json_lines(canned_ops)
    }
}

impl Check for GraphosCannedOpsById {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        let mut errs = checks::ErrorBuilder::new();

        errs.append(validate_graph_ref_and_client(
            self.graph_ref.as_resolved(),
            path,
            ctx,
        ));
        errs.append(self.operations.try_check(path, ctx));

        errs.into_result(())
    }
}

impl Inline for GraphosCannedOpsById {
    fn try_inline<'a>(
        &'a mut self,
        mode: InlineMode,
        ctx: &'a impl ResolutionContext,
        cache: &'a mut HashMap<ProviderCacheKey, InlinedProvider>,
    ) -> Pin<Box<dyn Future<Output = inlining::Result<()>> + Send + 'a>> {
        self.operations.try_inline(mode, ctx, cache)
    }
}

impl ExtractRelativeFiles for GraphosCannedOpsById {
    async fn try_extract_relative_files(
        &self,
        files: &mut HashMap<(StableSource, String), String>,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        if let TextFileProvider::RelativePath(p) = &self.operations {
            try_read_relative_file(p, files, ctx).await?;
        }

        Ok(())
    }
}

fn canned_ops_json_lines(canned_ops: Vec<CannedOperation>) -> providers::Result<String> {
    // Create a json line file for each of the canned operations
    let mut json_file = canned_ops
        .iter()
        .map(|v| v.to_json_string())
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");

    // This appends a new line to the json file
    // Without this, when shell scripts iterate over the operations they count the lines to iterate over as N-1
    json_file.push('\n');

    Ok(json_file)
}

/// # GraphOS offline license
///
/// An offline license for a graph, fetched from the GraphOS API.
///
/// Using this file provider requires the `APOLLO_KEY` environment variable to be set.
///
/// ```yaml
/// - name: license.jwt
///   env_var: LICENSE
///   kind: offline_graphos_license
///   graph_id: graph
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct OfflineGraphosLicense {
    /// The ID of the graph to fetch an offline license for.
    pub graph_id: Field<String>,
}

impl AsUtf8FileContent for OfflineGraphosLicense {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let client = ctx.platform_client().expect("to have a platform client");
        let license = fetch_offline_license(self.graph_id.as_resolved(), client).await?;

        Ok(license)
    }
}

impl Check for OfflineGraphosLicense {
    fn try_check(
        &self,
        path: &mut Vec<String>,
        ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        validate_client(path, ctx)
    }
}

impl ExtractRelativeFiles for OfflineGraphosLicense {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

fn validate_graph_ref_and_client(
    graph_ref: &str,
    path: &[String],
    ctx: &impl ResolutionContext,
) -> checks::Result<()> {
    let mut errs = checks::ErrorBuilder::new();
    if !graph_ref.contains('@') {
        errs.push(
            checks::ErrorKind::InvalidGraphRef,
            format!("expected a string of the form 'graph_id@variant', got {graph_ref}"),
            path,
        );
    }
    errs.append(validate_client(path, ctx));

    errs.into_result(())
}

fn validate_client(path: &[String], ctx: &impl ResolutionContext) -> checks::Result<()> {
    if ctx.platform_client().is_none() {
        return Err(checks::Errors::new(
            checks::ErrorKind::MissingGraphOsApiKey,
            "expected os env key APOLLO_KEY",
            path,
        ));
    }

    Ok(())
}

/// # Router download script
///
/// A POSIX shell script that downloads a specific version of the Apollo Router when run.
///
/// ```yaml
/// - name: "router-download.sh"
///   env_var: ROUTER_DOWNLOAD
///   kind: router_download_script
///   version: "v2.6.0"
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct RouterDownloadScript {
    /// The version of the Apollo Router to download, such as `"v2.6.0"`.
    pub version: Field<String>,
}

impl AsUtf8FileContent for RouterDownloadScript {
    async fn try_get_file_content(
        &self,
        ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let version = self.version.as_resolved();
        let url = format!("https://router.apollo.dev/download/nix/{version}");
        let response = ctx.http_client().get(&url).await?;
        if response.status == StatusCode::NOT_FOUND {
            return Err(providers::Error::UnknownRouterVersion(version.to_string()));
        }
        let script = std::str::from_utf8(&response.body)
            .map_err(|_| providers::Error::Utf8DecodingError)?
            .to_string();

        Ok(script)
    }
}

impl Check for RouterDownloadScript {
    fn try_check(
        &self,
        _path: &mut Vec<String>,
        _ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        Ok(())
    }
}

impl ExtractRelativeFiles for RouterDownloadScript {
    async fn try_extract_relative_files(
        &self,
        _files: &mut HashMap<(StableSource, String), String>,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<()> {
        Ok(())
    }
}

/// # Build Router from source
///
/// A shell script that builds the Apollo Router from source at a specific git reference when run.
///
/// The script clones the Router repository, builds it using the requested Rust version, profile
/// and features, and then copies the resulting `router` binary into `~/.cargo/bin`. Running the
/// script requires `git` and `rustup` to be installed and the `CARGO_TARGET_DIR` environment
/// variable to be set.
///
/// ```yaml
/// - name: "router-build.sh"
///   env_var: ROUTER_BUILD_SCRIPT
///   kind: build_router_from_source
///   git_ref: "some-ref"
///   rust_version: "1.89.0"
///   profile: "release"
///   features: "default"
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, JsonSchema, Template)]
pub struct BuildRouterFromSource {
    /// The git reference of the Router repository to build: a full or partial commit hash, a
    /// branch name or a tag.
    pub git_ref: Field<String>,

    /// The Rust toolchain to build the Router with, such as `"1.78.0"`, `"beta"` or `"nightly"`.
    ///
    /// Defaults to `"stable"` if unset.
    #[serde(default = "default_rust_version")]
    pub rust_version: Field<String>,

    /// The cargo profile to build the Router with.
    ///
    /// Defaults to `"release"` if unset.
    #[serde(default = "default_profile")]
    pub profile: Field<String>,

    /// A comma separated list of cargo features to build the Router with.
    ///
    /// Defaults to `"default"` if unset.
    #[serde(default = "default_features")]
    pub features: Field<String>,
}

fn default_rust_version() -> Field<String> {
    Field::Resolved("stable".to_string())
}

fn default_profile() -> Field<String> {
    Field::Resolved("release".to_string())
}

fn default_features() -> Field<String> {
    Field::Resolved("default".to_string())
}

impl AsUtf8FileContent for BuildRouterFromSource {
    async fn try_get_file_content(
        &self,
        _ctx: &impl ResolutionContext,
    ) -> providers::Result<String> {
        let commit_ref = self.git_ref.as_resolved();
        let rust_version = self.rust_version.as_resolved();
        let profile = self.profile.as_resolved();
        let features = self.features.as_resolved();

        let install_script = format!(
            indoc!(
                r#"mkdir router-source && \
                cd router-source && \
                git clone https://github.com/apollographql/router.git && \
                cd router && \
                git checkout {} && \
                rustup toolchain install {} && \
                rustup run {} cargo build --profile {} --features {} && \
                cp ${{CARGO_TARGET_DIR}}/{}/router ~/.cargo/bin/"#
            ),
            commit_ref, rust_version, rust_version, profile, features, profile
        );

        Ok(install_script)
    }
}

impl Check for BuildRouterFromSource {
    fn try_check(
        &self,
        _path: &mut Vec<String>,
        _ctx: &impl ResolutionContext,
    ) -> checks::Result<()> {
        Ok(())
    }
}

impl ExtractRelativeFiles for BuildRouterFromSource {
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
        checks::ErrorKind,
        context::Context,
        inlining::{Inline, InlineMode},
        mock_context::MockContext,
        providers::file::{
            FileProvider, InlineFile,
            tests::{
                assert_check_errors, assert_resolve_and_write_error,
                assert_resolve_and_write_success,
            },
        },
    };
    use assert_fs::{TempDir, fixture::PathChild};
    use predicates::{Predicate, str::contains};
    use simple_test_case::test_case;

    #[test_case(None, None; "unset")]
    #[test_case(Some(""), None; "empty")]
    #[test_case(Some("abc123"), Some("abc123"); "set")]
    #[test]
    fn resolved_launch_id_treats_empty_as_unset(input: Option<&str>, expected: Option<&str>) {
        let field = input.map(|id| Field::Resolved(id.to_string()));

        assert_eq!(resolved_launch_id(&field).as_deref(), expected);
    }

    /// Create a GraphOS Supergraph
    fn supergraph_fp(graph_ref: &str) -> FileProvider {
        FileProvider::GraphosSupergraph(supergraph(graph_ref))
    }
    fn supergraph(graph_ref: &str) -> GraphosSupergraph {
        GraphosSupergraph {
            graph_ref: Field::Resolved(graph_ref.to_string()),
            launch_id: None,
            with_subgraph_overrides: None,
            with_connector_overrides: None,
            with_fed3_compat: false,
        }
    }

    /// Create a GraphOS Subgraphs
    fn subgraphs_fp(graph_ref: &str) -> FileProvider {
        FileProvider::GraphosSubgraphs(subgraphs(graph_ref))
    }
    fn subgraphs(graph_ref: &str) -> GraphosSubgraphs {
        GraphosSubgraphs {
            graph_ref: Field::Resolved(graph_ref.to_string()),
            launch_id: None,
        }
    }

    /// Create a GraphOS Subgraph Names
    fn subgraph_names_fp(graph_ref: &str) -> FileProvider {
        FileProvider::GraphosSubgraphNames(subgraph_names(graph_ref))
    }
    fn subgraph_names(graph_ref: &str) -> GraphosSubgraphNames {
        GraphosSubgraphNames {
            graph_ref: Field::Resolved(graph_ref.to_string()),
            launch_id: None,
        }
    }

    /// Create a GraphOS Subgraphs URL Overrides
    fn subgraphs_overrides_fp(graph_ref: &str) -> FileProvider {
        FileProvider::GraphosSubgraphRouterUrlOverrides(subgraphs_overrides(graph_ref))
    }
    fn subgraphs_overrides(graph_ref: &str) -> GraphosSubgraphRouterUrlOverrides {
        GraphosSubgraphRouterUrlOverrides {
            graph_ref: Field::Resolved(graph_ref.to_string()),
            launch_id: None,
            url_format: UrlFormat::Docker,
        }
    }

    /// Create a GraphOS Canned Ops
    fn canned_ops(graph_ref: &str) -> FileProvider {
        FileProvider::GraphosCannedOps(GraphosCannedOps {
            graph_ref: Field::Resolved(graph_ref.to_string()),
            launch_id: None,
            top_n: Field::Resolved(20),
            skip_mutations: Field::Resolved(true),
            time_range: Field::Resolved("30d".to_string()),
            seed: Some(Field::Resolved(42)),
        })
    }

    /// Create a GraphOS Canned Ops with a specific time_range
    fn canned_ops_with_time_range(time_range: &str) -> GraphosCannedOps {
        GraphosCannedOps {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            top_n: Field::Resolved(20),
            skip_mutations: Field::Resolved(true),
            time_range: Field::Resolved(time_range.to_string()),
            seed: Some(Field::Resolved(42)),
        }
    }

    /// Create a GraphOS Canned Ops by ID
    fn canned_ops_by_id(graph_ref: &str) -> FileProvider {
        FileProvider::GraphosCannedOpsById(GraphosCannedOpsById {
            graph_ref: Field::Resolved(graph_ref.to_string()),
            launch_id: None,
            operations: TextFileProvider::Inline(InlineFile::new("")),
            seed: Some(Field::Resolved(42)),
        })
    }

    /// Helper function for supergraph sdl
    fn supergraph_sdl() -> &'static str {
        indoc!(
            r#"
            schema
                @link(url: "https://specs.apollo.dev/link/v1.0")
                @link(url: "https://specs.apollo.dev/join/v0.5", for: EXECUTION)
            {
                query: Query
            }

            directive @join__directive(graphs: [join__Graph!], name: String!, args: join__DirectiveArguments) repeatable on SCHEMA | OBJECT | INTERFACE | FIELD_DEFINITION

            directive @join__enumValue(graph: join__Graph!) repeatable on ENUM_VALUE

            directive @join__field(graph: join__Graph, requires: join__FieldSet, provides: join__FieldSet, type: String, external: Boolean, override: String, usedOverridden: Boolean, overrideLabel: String, contextArguments: [join__ContextArgument!]) repeatable on FIELD_DEFINITION | INPUT_FIELD_DEFINITION

            directive @join__graph(name: String!, url: String!) on ENUM_VALUE

            directive @join__implements(graph: join__Graph!, interface: String!) repeatable on OBJECT | INTERFACE

            directive @join__type(graph: join__Graph!, key: join__FieldSet, extension: Boolean! = false, resolvable: Boolean! = true, isInterfaceObject: Boolean! = false) repeatable on OBJECT | INTERFACE | UNION | ENUM | INPUT_OBJECT | SCALAR

            directive @join__unionMember(graph: join__Graph!, member: String!) repeatable on UNION

            directive @link(url: String, as: String, for: link__Purpose, import: [link__Import]) repeatable on SCHEMA

            type Bar
            @join__type(graph: BAR)
            {
            id: ID!
            }

            type Foo
            @join__type(graph: FOO)
            {
                id: ID!
            }

            input join__ContextArgument {
                name: String!
                type: String!
                context: String!
                selection: join__FieldValue!
            }

            scalar join__DirectiveArguments

            scalar join__FieldSet

            scalar join__FieldValue

            enum join__Graph {
                BAR @join__graph(name: "bar", url: "https://bar.com")
                FOO @join__graph(name: "foo", url: "https://foo.com")
            }

            scalar link__Import

            enum link__Purpose {
            """
            `SECURITY` features provide metadata necessary to securely resolve fields.
            """
            SECURITY

            """
            `EXECUTION` features provide metadata necessary for operation execution.
            """
            EXECUTION
            }

            type Query
                @join__type(graph: BAR)
                @join__type(graph: FOO)
            {
                bar: Bar @join__field(graph: BAR)
                foo: Foo @join__field(graph: FOO)
            }
        "#
        )
    }

    /// Helper function for subgraph foo schema
    fn subgraph_foo() -> &'static str {
        indoc!(
            r#"
            extend type Query {
                foo: Foo
            }

            type Foo  {
                id: ID! 
            }

            extend schema
            @link(url: "https://specs.apollo.dev/federation/v2.10",
                    import: ["@key"])
        "#
        )
    }

    /// Helper function for subgraph bar schema
    fn subgraph_bar() -> &'static str {
        indoc!(
            r#"
            extend type Query {
                foo: Bar
            }

            type Bar  {
                id: ID! 
            }

            extend schema
            @link(url: "https://specs.apollo.dev/federation/v2.10",
                    import: ["@key"])
        "#
        )
    }

    /// Helper function for supergraph details
    fn supergraph_details() -> Arc<SupergraphDetails> {
        Arc::new(SupergraphDetails {
            graph_id: "graph".to_string(),
            variant: "variant".to_string(),
            launch_id: "launch".to_string(),
            supergraph_sdl: supergraph_sdl().to_string(),
            subgraphs: vec![
                Subgraph {
                    name: "foo".to_string(),
                    sdl: subgraph_foo().to_string(),
                },
                Subgraph {
                    name: "bar".to_string(),
                    sdl: subgraph_bar().to_string(),
                },
            ],
        })
    }

    #[test_case(supergraph_fp("graph@variant"), true, &[]; "supergraph success")]
    #[test_case(supergraph_fp("not a valid ref"), true, &[ErrorKind::InvalidGraphRef]; "supergraph invalid ref")]
    #[test_case(supergraph_fp("graph@variant"), false, &[ErrorKind::MissingGraphOsApiKey]; "supergraph missing key")]
    #[test_case(supergraph_fp("not a valid ref"), false, &[ErrorKind::InvalidGraphRef, ErrorKind::MissingGraphOsApiKey]; "supergraph invalid ref and missing key")]
    #[test_case(subgraphs_fp("graph@variant"), true, &[]; "subgraphs success")]
    #[test_case(subgraphs_fp("not a valid ref"), true, &[ErrorKind::InvalidGraphRef]; "subgraphs invalid ref")]
    #[test_case(subgraphs_fp("graph@variant"), false, &[ErrorKind::MissingGraphOsApiKey]; "subgraphs missing key")]
    #[test_case(subgraphs_fp("not a valid ref"), false, &[ErrorKind::InvalidGraphRef, ErrorKind::MissingGraphOsApiKey]; "subgraphs invalid ref and missing key")]
    #[test_case(subgraphs_overrides_fp("graph@variant"), true, &[]; "subgraphs overrides success")]
    #[test_case(subgraphs_overrides_fp("not a valid ref"), true, &[ErrorKind::InvalidGraphRef]; "subgraphs overrides invalid ref")]
    #[test_case(subgraphs_overrides_fp("graph@variant"), false, &[ErrorKind::MissingGraphOsApiKey]; "subgraphs overrides missing key")]
    #[test_case(subgraphs_overrides_fp("not a valid ref"), false, &[ErrorKind::InvalidGraphRef, ErrorKind::MissingGraphOsApiKey]; "subgraphs overrides invalid ref and missing key")]
    #[test_case(subgraph_names_fp("graph@variant"), true, &[]; "subgraph names success")]
    #[test_case(subgraph_names_fp("not a valid ref"), true, &[ErrorKind::InvalidGraphRef]; "subgraph names invalid ref")]
    #[test_case(subgraph_names_fp("graph@variant"), false, &[ErrorKind::MissingGraphOsApiKey]; "subgraph names missing key")]
    #[test_case(subgraph_names_fp("not a valid ref"), false, &[ErrorKind::InvalidGraphRef, ErrorKind::MissingGraphOsApiKey]; "subgraph names invalid ref and missing key")]
    #[test_case(canned_ops("graph@variant"), true, &[]; "canned ops success")]
    #[test_case(canned_ops("not a valid ref"), true, &[ErrorKind::InvalidGraphRef]; "canned ops invalid ref")]
    #[test_case(canned_ops("graph@variant"), false, &[ErrorKind::MissingGraphOsApiKey]; "canned ops missing key")]
    #[test_case(canned_ops("not a valid ref"), false, &[ErrorKind::InvalidGraphRef, ErrorKind::MissingGraphOsApiKey]; "canned ops invalid ref and missing key")]
    #[test_case(canned_ops_by_id("graph@variant"), true, &[]; "canned ops by id success")]
    #[test_case(canned_ops_by_id("not a valid ref"), true, &[ErrorKind::InvalidGraphRef]; "canned ops by id invalid ref")]
    #[test_case(canned_ops_by_id("graph@variant"), false, &[ErrorKind::MissingGraphOsApiKey]; "canned ops by id missing key")]
    #[test_case(canned_ops_by_id("not a valid ref"), false, &[ErrorKind::InvalidGraphRef, ErrorKind::MissingGraphOsApiKey]; "canned ops by id invalid ref and missing key")]
    #[test]
    fn graphos_providers_check_graph_ref(
        fp: FileProvider,
        with_platform_config: bool,
        expected_err_kinds: &[ErrorKind],
    ) {
        let mut ctx = Context::new();
        if with_platform_config {
            ctx.with_platform_config("dummy_key", false, false);
        }

        if !expected_err_kinds.is_empty() {
            assert_check_errors(fp, &ctx, expected_err_kinds);
        } else {
            let res = fp.try_check(&mut Vec::new(), &ctx);
            assert!(res.is_ok(), "expected check to succeed, got {res:?}");
        }
    }

    #[test_case("30d"; "days")]
    #[test_case("7d"; "week")]
    #[test_case("12h"; "hours")]
    #[test_case("30m"; "minutes")]
    #[test_case("1d 12h"; "compound")]
    #[test_case("2w"; "weeks")]
    #[test_case("1mo"; "months")]
    #[test_case("1y"; "years")]
    #[test]
    fn canned_ops_check_valid_time_range(time_range: &str) {
        let canned_ops = canned_ops_with_time_range(time_range);

        let mut ctx = Context::new();
        ctx.with_platform_config("dummy_key", false, false);

        let res = canned_ops.try_check(&mut Vec::new(), &ctx);
        assert!(
            res.is_ok(),
            "expected check to succeed for '{time_range}', got {res:?}"
        );
    }

    #[test_case("not a duration"; "invalid string")]
    #[test_case("30"; "missing unit")]
    #[test_case("-7d"; "negative duration")]
    #[test]
    fn canned_ops_check_invalid_time_range(time_range: &str) {
        let canned_ops = canned_ops_with_time_range(time_range);

        let mut ctx = Context::new();
        ctx.with_platform_config("dummy_key", false, false);

        assert_check_errors(canned_ops, &ctx, &[ErrorKind::InvalidDuration]);
    }

    #[test_case("12h", "2024-03-31T00:00:00Z", 12 * 3600; "hours")]
    #[test_case("30d", "2024-03-31T00:00:00Z", 30 * 86400; "days are 24 hours")]
    #[test_case("1mo", "2024-03-31T00:00:00Z", 31 * 86400; "month back from end of march")]
    #[test_case("1mo", "2024-03-01T00:00:00Z", 29 * 86400; "month back over leap february")]
    #[test_case("1y", "2024-03-01T00:00:00Z", 366 * 86400; "year back over leap day")]
    #[test]
    fn time_range_seconds_measures_back_from_now(time_range: &str, now: &str, expected: i64) {
        let now: jiff::Timestamp = now.parse().unwrap();

        assert_eq!(time_range_seconds(time_range, now), Ok(expected));
    }

    #[test]
    fn canned_ops_time_range_defaults_to_30d() {
        let yaml = indoc!(
            r#"
            kind: graphos_canned_ops
            graph_ref: graph@variant
            "#
        );

        let provider: FileProvider = yaml_serde::from_str(yaml).expect("valid yaml");
        let FileProvider::GraphosCannedOps(canned_ops) = provider else {
            panic!("expected GraphosCannedOps variant");
        };

        assert_eq!(canned_ops.time_range.as_resolved(), "30d");
    }

    #[test]
    fn offline_license_check_success() {
        let offline = OfflineGraphosLicense {
            graph_id: Field::Resolved("graph".to_string()),
        };

        let mut ctx = Context::new();
        ctx.with_platform_config("dummy_key", false, false);

        let res = offline.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}");
    }

    #[test]
    fn offline_license_check_missing_api_key() {
        let offline = OfflineGraphosLicense {
            graph_id: Field::Resolved("graph".to_string()),
        };

        let ctx = Context::new();

        assert_check_errors(offline, &ctx, &[ErrorKind::MissingGraphOsApiKey]);
    }

    #[test]
    fn router_download_script_check_success() {
        let router_download = RouterDownloadScript {
            version: Field::Resolved("v2.0.0".to_string()),
        };

        let ctx = Context::new();

        let res = router_download.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}");
    }

    #[test]
    fn build_router_from_source_check_success() {
        let build_from_source = BuildRouterFromSource {
            git_ref: Field::Resolved("ref".to_string()),
            rust_version: Field::Resolved("1.90.0".to_string()),
            profile: Field::Resolved("release".to_string()),
            features: Field::Resolved("default".to_string()),
        };

        let ctx = Context::new();

        let res = build_from_source.try_check(&mut Vec::new(), &ctx);
        assert!(res.is_ok(), "expected check to succeed, got {res:?}");
    }

    #[tokio::test]
    async fn supergraph_resolve_success() {
        let details = supergraph_details();
        let supergraph = supergraph("graph@variant");

        let expected_content = supergraph_sdl();
        let res = supergraph.content_from_details(details);
        assert!(res.is_ok(), "expected String, got {res:?}");
        assert_eq!(res.unwrap(), expected_content)
    }

    #[tokio::test]
    async fn supergraph_resolve_with_docker_overrides_success() {
        let details = supergraph_details();
        let supergraph = GraphosSupergraph {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            with_subgraph_overrides: Some(UrlFormat::Docker),
            with_connector_overrides: None,
            with_fed3_compat: false,
        };

        // The supergraph file indentation is transformed so that assert_eq is not possible
        // Instead, we check that the foo and bar url references are as expected
        let expected_foo_url = r#"FOO @join__graph(name: "foo", url: "http://loadbalancer:8080")"#;
        let expected_bar_url = r#"BAR @join__graph(name: "bar", url: "http://loadbalancer:8080")"#;

        let res = supergraph.content_from_details(details);
        assert!(res.is_ok(), "expected String, got {res:?}");

        let url = res.unwrap();
        assert!(
            contains(expected_foo_url).eval(&url),
            "expected file to contain: {expected_foo_url:?}"
        );
        assert!(
            contains(expected_bar_url).eval(&url),
            "expected file to contain: {expected_bar_url:?}"
        );
    }

    #[tokio::test]
    async fn supergraph_resolve_with_custom_overrides_success() {
        let details = supergraph_details();
        let supergraph = GraphosSupergraph {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            with_subgraph_overrides: Some(UrlFormat::Custom(CustomUrlFormat {
                base_url: Field::Resolved("http://my-subgraph".to_string()),
                base_port: Field::Resolved(8000),
                increment_port: Field::Resolved(false),
                add_subgraph_route: Field::Resolved(false),
                custom_subgraph_urls: vec![(
                    "bar".to_string(),
                    Field::Resolved("http://my-other-subgraph:8081".to_string()),
                )]
                .into_iter()
                .collect(),
            })),
            with_connector_overrides: None,
            with_fed3_compat: false,
        };

        // The supergraph file indentation is transformed so that assert_eq is not possible
        // Instead, we check that the foo and bar url references are as expected
        let expected_foo_url = r#"FOO @join__graph(name: "foo", url: "http://my-subgraph:8000")"#;
        let expected_bar_url =
            r#"BAR @join__graph(name: "bar", url: "http://my-other-subgraph:8081")"#;

        let res = supergraph.content_from_details(details);
        assert!(res.is_ok(), "expected String, got {res:?}");

        let url = res.unwrap();
        assert!(
            contains(expected_foo_url).eval(&url),
            "expected file to contain: {expected_foo_url:?}"
        );
        assert!(
            contains(expected_bar_url).eval(&url),
            "expected file to contain: {expected_bar_url:?}"
        );
    }

    #[tokio::test]
    async fn supergraph_resolve_with_custom_override_collision_success() {
        let details = supergraph_details();
        let supergraph = GraphosSupergraph {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            with_subgraph_overrides: Some(UrlFormat::Custom(CustomUrlFormat {
                base_url: Field::Resolved("http://my-subgraph".to_string()),
                base_port: Field::Resolved(8000),
                increment_port: Field::Resolved(false),
                add_subgraph_route: Field::Resolved(false),
                custom_subgraph_urls: vec![(
                    "bar".to_string(),
                    Field::Resolved("http://my-subgraph:8000".to_string()),
                )]
                .into_iter()
                .collect(),
            })),
            with_connector_overrides: None,
            with_fed3_compat: false,
        };

        // The supergraph file indentation is transformed so that assert_eq is not possible
        // Instead, we check that the foo and bar url references are as expected
        let expected_foo_url = r#"FOO @join__graph(name: "foo", url: "http://my-subgraph:8000")"#;
        let expected_bar_url = r#"BAR @join__graph(name: "bar", url: "http://my-subgraph:8000")"#;

        let res = supergraph.content_from_details(details);
        assert!(res.is_ok(), "expected String, got {res:?}");

        let file = res.unwrap();
        assert!(
            contains(expected_foo_url).eval(&file),
            "expected file to contain: {expected_foo_url:?}"
        );
        assert!(
            contains(expected_bar_url).eval(&file),
            "expected file to contain: {expected_bar_url:?}"
        );
    }

    #[tokio::test]
    async fn supergraph_resolve_with_localhost_overrides_success() {
        let details = supergraph_details();
        let supergraph = GraphosSupergraph {
            graph_ref: Field::Resolved("graph@variant".to_string()),
            launch_id: None,
            with_subgraph_overrides: Some(UrlFormat::Localhost),
            with_connector_overrides: None,
            with_fed3_compat: false,
        };

        // The supergraph file indentation is transformed so that assert_eq is not possible
        // Instead, we check that the foo and bar url references are as expected
        let expected_foo_url = r#"FOO @join__graph(name: "foo", url: "http://localhost:4001")"#;
        let expected_bar_url = r#"BAR @join__graph(name: "bar", url: "http://localhost:4002")"#;

        let res = supergraph.content_from_details(details);
        assert!(res.is_ok(), "expected String, got {res:?}");

        let url = res.unwrap();
        assert!(
            contains(expected_foo_url).eval(&url),
            "expected file to contain: {expected_foo_url:?}"
        );
        assert!(
            contains(expected_bar_url).eval(&url),
            "expected file to contain: {expected_bar_url:?}"
        );
    }

    #[tokio::test]
    async fn subgraphs_resolve_success() {
        let details = supergraph_details();
        let subgraphs = subgraphs("graph@variant");

        let base_path = Path::new("subgraphs");

        let expected_content: Vec<DirFile> = vec![
            DirFile::new(base_path.join("foo.graphql"), subgraph_foo()),
            DirFile::new(base_path.join("bar.graphql"), subgraph_bar()),
        ];

        let res = subgraphs.content_from_details(details, base_path);
        assert_eq!(res, expected_content)
    }

    #[tokio::test]
    async fn subgraph_url_overrides_resolve_success() {
        let details = supergraph_details();
        let subgraphs_overrides = subgraphs_overrides("graph@variant");

        let expected_content = "override_subgraph_url:\n  bar: http://loadbalancer:8080\n  foo: http://loadbalancer:8080\n";

        let res = subgraphs_overrides.content_from_details(details);
        assert!(res.is_ok(), "expected String, got {res:?}");
        assert_eq!(res.unwrap(), expected_content);
    }

    #[test]
    fn canned_ops_format_json_correctly() {
        let canned_ops: Vec<CannedOperation> = vec![
            CannedOperation {
                id: "1".to_string(),
                query: "query_1".to_string(),
                pretty_query: "pretty_query_1".to_string(),
                vars: HashMap::new(),
            },
            CannedOperation {
                id: "2".to_string(),
                query: "query_2".to_string(),
                pretty_query: "pretty_query_2".to_string(),
                vars: HashMap::new(),
            },
        ];

        let expected_content = indoc!(
            r#"
            {"query":"query_1","variables":{}}
            {"query":"query_2","variables":{}}
            "#
        );

        let res = canned_ops_json_lines(canned_ops);
        assert!(res.is_ok(), "expected String, got {res:?}");
        assert_eq!(res.unwrap(), expected_content);
    }

    #[tokio::test]
    async fn router_download_resolve_and_write_success() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("router-download.sh");

        let version = "v2.6.0";
        let url = format!("https://router.apollo.dev/download/nix/{version}");
        let expected_content = "router download script";

        let responses = &[(url.as_str(), "200", expected_content)];

        let mut ctx = MockContext::with_http_client(responses);
        let router_download = FileProvider::RouterDownloadScript(RouterDownloadScript {
            version: Field::Resolved(version.to_string()),
        });

        assert_resolve_and_write_success(router_download, &target, &mut ctx, expected_content)
            .await;
    }

    #[tokio::test]
    async fn router_download_resolve_and_write_not_found_error() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("router-download.sh");

        let version = "v22.12.6";
        let url = format!("https://router.apollo.dev/download/nix/{version}");
        let expected_err = format!("Unknown router version: {version}");

        let responses = &[(url.as_str(), "404", "Not found")];

        let mut ctx = MockContext::with_http_client(responses);

        let router_download = FileProvider::RouterDownloadScript(RouterDownloadScript {
            version: Field::Resolved(version.to_string()),
        });

        assert_resolve_and_write_error(router_download, &target, &mut ctx, &expected_err).await
    }

    #[tokio::test]
    async fn router_from_source_resolve_and_write_success() {
        let temp = TempDir::new().unwrap();
        let target = temp.child("build-from-source.sh");

        let mut ctx = Context::new();

        let expected_content = indoc!(
            r#"
            mkdir router-source && \
            cd router-source && \
            git clone https://github.com/apollographql/router.git && \
            cd router && \
            git checkout git_ref && \
            rustup toolchain install 1.90.0 && \
            rustup run 1.90.0 cargo build --profile release --features default && \
            cp ${CARGO_TARGET_DIR}/release/router ~/.cargo/bin/"#
        );
        let router_from_source = FileProvider::BuildRouterFromSource(BuildRouterFromSource {
            git_ref: Field::Resolved("git_ref".to_string()),
            rust_version: Field::Resolved("1.90.0".to_string()),
            profile: Field::Resolved("release".to_string()),
            features: Field::Resolved("default".to_string()),
        });

        assert_resolve_and_write_success(router_from_source, &target, &mut ctx, expected_content)
            .await;
    }

    #[test]
    fn connector_base_url_localhost() {
        let url_format = UrlFormat::Localhost;
        assert_eq!(url_format.connector_base_url(), "http://localhost:3000");
    }

    #[test]
    fn connector_base_url_docker() {
        let url_format = UrlFormat::Docker;
        assert_eq!(url_format.connector_base_url(), "http://connector:3000");
    }

    #[test]
    fn connector_base_url_custom() {
        let url_format = UrlFormat::Custom(CustomUrlFormat {
            base_url: Field::Resolved("http://my-connector".to_string()),
            base_port: Field::Resolved(4000),
            increment_port: Field::Resolved(false),
            add_subgraph_route: Field::Resolved(false),
            custom_subgraph_urls: HashMap::new(),
        });
        assert_eq!(url_format.connector_base_url(), "http://my-connector:4000");
    }

    #[tokio::test]
    async fn router_download_script_inline_all_files_success() {
        let version = "v2.6.0";
        let url = format!("https://router.apollo.dev/download/nix/{version}");
        let expected_content = "router download script content";

        let responses = &[(url.as_str(), "200", expected_content)];
        let ctx = MockContext::with_http_client(responses);

        let mut provider = FileProvider::RouterDownloadScript(RouterDownloadScript {
            version: Field::Resolved(version.to_string()),
        });

        let res = provider
            .try_inline(InlineMode::All, &ctx, &mut HashMap::new())
            .await;
        assert!(res.is_ok(), "expected provider to inline, got {res:?}");

        let expected_inline_provider = FileProvider::Inline(InlineFile::new(expected_content));
        assert_eq!(
            provider, expected_inline_provider,
            "expected inline file provider with router download script content"
        );
    }

    #[tokio::test]
    async fn build_router_from_source_inline_all_files_success() {
        let ctx = Context::new();

        let expected_content = indoc!(
            r#"
            mkdir router-source && \
            cd router-source && \
            git clone https://github.com/apollographql/router.git && \
            cd router && \
            git checkout git_ref && \
            rustup toolchain install 1.90.0 && \
            rustup run 1.90.0 cargo build --profile release --features default && \
            cp ${CARGO_TARGET_DIR}/release/router ~/.cargo/bin/"#
        );

        let mut provider = FileProvider::BuildRouterFromSource(BuildRouterFromSource {
            git_ref: Field::Resolved("git_ref".to_string()),
            rust_version: Field::Resolved("1.90.0".to_string()),
            profile: Field::Resolved("release".to_string()),
            features: Field::Resolved("default".to_string()),
        });

        let res = provider
            .try_inline(InlineMode::All, &ctx, &mut HashMap::new())
            .await;
        assert!(res.is_ok(), "expected provider to inline, got {res:?}");

        let expected_inline_provider = FileProvider::Inline(InlineFile::new(expected_content));
        assert_eq!(
            provider, expected_inline_provider,
            "expected inline file provider with build script content"
        );
    }
}
