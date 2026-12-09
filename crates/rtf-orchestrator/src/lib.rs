#![warn(clippy::undocumented_unsafe_blocks)]
use axum::{
    Extension, Router,
    extract::DefaultBodyLimit,
    middleware::{from_fn, from_fn_with_state},
    routing::{get, post, put},
    serve,
};
use tokio::net::TcpListener;
use tracing::info;
use tracing_subscriber::{EnvFilter, Registry, reload::Handle};

pub mod api;
pub mod api_version;
pub mod config;
pub mod context;
pub mod db;
pub mod endpoints;
pub mod error;
pub mod event_loop;
pub mod gcs;
pub mod graphql;
pub mod iap_identity;
pub mod k8s;
pub mod rate_limit;
pub mod reaper;
pub mod resolver;
pub mod state;

pub use error::{Error, Result};

use config::Config;
use db::pool::check_db_conn;
use event_loop::EventQueue;
use gcs::GCSClient;
use state::{ServerState, UserClassifier};

pub async fn run_server(reload_handle: Handle<EnvFilter, Registry>) -> error::Result<()> {
    info!("Loading config from file");
    let cfg = Config::get();

    info!("Checking database connection");
    check_db_conn().await?;

    let (mut event_queue, prov_handle, eq_state, rx) = EventQueue::new(&cfg.workload_clusters);
    let user_classifier = UserClassifier::default();

    info!("Initialising event queue state");
    event_queue
        .init_queue_state(cfg, conn!(), user_classifier.clone())
        .await?;

    let gcs_client = GCSClient::new_from_config(cfg).await?;
    let state = ServerState::new(eq_state.clone(), gcs_client, user_classifier);

    tokio::spawn(resolver::resolver_task(rx, prov_handle));
    tokio::spawn(event_loop::event_loop_task(event_queue));
    tokio::spawn(reaper::stale_namespace_reaper_task(eq_state, cfg));

    info!("starting axum server");
    let routes = build_routes(cfg, state, Some(reload_handle));
    let listener = TcpListener::bind(cfg.socket_addr()).await.unwrap();

    serve(listener, routes).await?;

    Ok(())
}

fn build_routes(
    cfg: &Config,
    state: ServerState,
    reload_handle: Option<Handle<EnvFilter, Registry>>,
) -> Router {
    use endpoints::{
        admin, cluster_summary, cors, event_queue_snapshot, execution_artifacts, execution_config,
        execution_status, generate_upload_urls, graphql, health, known_test_plans, list_runs,
        run_status, test_plan_details, trigger, whoami,
    };

    let mut router = Router::new()
        .route(
            "/admin/test-plan/register",
            post(admin::register_known_test_plan::handler),
        )
        .route(
            "/admin/purge-execution",
            post(admin::purge_queue::ex_handler),
        )
        .route("/admin/purge-run", post(admin::purge_queue::run_handler))
        .route(
            "/admin/test-plan/{uuid}",
            put(admin::update_known_test_plan::handler),
        )
        .route(
            "/admin/test-plan/{uuid}/variables/{name}",
            put(admin::known_test_plan_variables::put_handler)
                .delete(admin::known_test_plan_variables::delete_handler),
        )
        .route("/cluster-summary", get(cluster_summary::handler))
        .route("/event-queue-snapshot", get(event_queue_snapshot::handler))
        .route("/graphql", post(graphql::handler).layer(from_fn(cors)))
        .route(
            "/test-execution/{id}/generate-upload-urls",
            post(generate_upload_urls::handler),
        )
        .route(
            "/test-execution/{id}/log.txt",
            get(execution_artifacts::log_file_handler),
        )
        .route(
            "/test-execution/{id}/output.zip",
            get(execution_artifacts::output_zip_handler),
        )
        .route(
            "/test-execution/{id}/environment-config",
            get(execution_config::env_handler),
        )
        .route(
            "/test-execution/{id}/scenario-config",
            get(execution_config::scenario_handler),
        )
        .route(
            "/test-execution/{id}/output-config",
            get(execution_config::output_handler),
        )
        .route(
            "/test-execution/{id}/status",
            get(execution_status::get_handler).post(execution_status::post_handler),
        )
        .route("/test-plan", get(known_test_plans::list_handler))
        .route("/test-plan/{uuid}", get(known_test_plans::by_uuid_handler))
        .route("/test-plan/{uuid}/details", get(test_plan_details::handler))
        .route(
            "/test-plan/{uuid}/runs",
            get(list_runs::known_test_plan_handler),
        )
        .route("/test-run", get(list_runs::handler))
        .route("/test-run/{id}/status", get(run_status::handler))
        .route("/test-run/trigger", post(trigger::handler))
        .route("/whoami", get(whoami::handler));

    if let Some(reload_handle) = reload_handle {
        router = router.route(
            "/admin/logging-filter",
            get(admin::get_logging_filter_handler)
                .post(admin::set_logging_filter_handler)
                .layer(Extension(reload_handle)),
        );
    }

    router
        .route_layer(from_fn_with_state(
            api_version::MIN_SUPPORTED_API_VERSION,
            api_version::check,
        ))
        // Added after the version check so it doesn't apply: health probes don't send a version,
        // and the Sandbox page is loaded directly by a browser.
        .route("/health", get(health::handler))
        .route("/graphql", get(graphql::graphiql).layer(from_fn(cors)))
        .with_state(state)
        .layer(DefaultBodyLimit::max(
            cfg.server.body_limit_mb * 1024 * 1024,
        ))
}

#[cfg(test)]
mod test_helpers {
    use super::*;
    use crate::{event_loop::ProvisioningHandle, resolver::ResolverInput};
    use axum_test::TestServer;
    use rtf_config::{
        formats::{
            ComposeResources, DockerCommand, DockerComposeEnvironment, DockerScenario,
            EnvironmentConfig, OutputCollection, ScenarioConfig,
        },
        templating::Field,
    };
    use rtf_orchestrator_shared::{
        payload::{PreparedPayload, SourceKeyedArrayMap},
        test_plan::{OrchestratorEnvironment, OrchestratorTestPlan},
    };
    use tokio::sync::mpsc::UnboundedReceiver;

    /// A wrapper around the top level state needed for writing tests of the overall server
    /// behaviour using [axum_test](https://docs.rs/axum-test/latest/axum_test/).
    pub struct TestServerState {
        pub test_server: TestServer,
        pub prov_handle: ProvisioningHandle,
        pub state: ServerState,
        pub resolver_rx: UnboundedReceiver<ResolverInput>,
    }

    impl TestServerState {
        pub fn new() -> Self {
            Self::new_with_params(
                Config::get(),
                GCSClient::new_mock("internal_url", "public_url", "bucket", None),
                None,
            )
        }

        pub fn new_with_gcs_client(gcs_client: GCSClient) -> Self {
            Self::new_with_params(Config::get(), gcs_client, None)
        }

        pub fn new_with_config(cfg: &Config) -> Self {
            Self::new_with_params(
                cfg,
                GCSClient::new_mock("internal_url", "public_url", "bucket", None),
                None,
            )
        }

        pub fn new_with_admins(admins: &[&str]) -> Self {
            Self::new_with_params(
                Config::get(),
                GCSClient::new_mock("internal_url", "public_url", "bucket", None),
                Some(admins),
            )
        }

        pub fn new_with_config_and_admins(cfg: &Config, admins: &[&str]) -> Self {
            Self::new_with_params_and_clusters(
                cfg,
                GCSClient::new_mock("internal_url", "public_url", "bucket", None),
                Some(admins),
            )
        }

        pub fn new_with_params(
            cfg: &Config,
            gcs_client: GCSClient,
            admins: Option<&[&str]>,
        ) -> Self {
            Self::new_with_params_and_clusters(cfg, gcs_client, admins)
        }

        pub fn new_with_params_and_clusters(
            cfg: &Config,
            gcs_client: GCSClient,
            admins: Option<&[&str]>,
        ) -> Self {
            let (_, prov_handle, eq_state, resolver_rx) = EventQueue::new(&cfg.workload_clusters);

            let mut state = ServerState::new(eq_state, gcs_client, UserClassifier::default());
            if let Some(admins) = admins {
                state.user_classifier.test_admins =
                    Some(admins.iter().map(|s| s.to_string()).collect());
            }

            let test_server = TestServer::new(build_routes(cfg, state.clone(), None));

            Self {
                test_server,
                prov_handle,
                state,
                resolver_rx,
            }
        }

        pub fn minimal_trigger_payload(&self) -> serde_json::Value {
            serde_json::from_str(include_str!("../resources/trigger-payloads/minimal.json"))
                .unwrap()
        }

        pub fn minimal_invalid_compose_trigger_payload(&self) -> serde_json::Value {
            serde_json::from_str(include_str!(
                "../resources/trigger-payloads/invalid-compose.json"
            ))
            .unwrap()
        }
    }

    pub fn stub_payload() -> PreparedPayload {
        PreparedPayload {
            variables: None,
            variable_sources: Default::default(),
            test_plan: OrchestratorTestPlan {
                name: String::new(),
                description: String::new(),
                variables: Default::default(),
                matrix: Default::default(),
                custom_providers: vec![],
                scenario: ScenarioConfig {
                    name: String::new(),
                    description: String::new(),
                    variable_definitions: vec![],
                    custom_providers: vec![],
                    execution: DockerScenario {
                        docker: DockerCommand {
                            image: Field::Resolved("nginx".into()),
                            tag: None,
                            command: Field::Resolved("echo test".into()),
                        },
                        env_vars: Default::default(),
                        file_providers: vec![],
                        output_collection: OutputCollection { prometheus: vec![] },
                    },
                },
                environment: EnvironmentConfig {
                    name: String::new(),
                    description: String::new(),
                    variable_definitions: vec![],
                    custom_providers: vec![],
                    execution: OrchestratorEnvironment::DockerCompose(DockerComposeEnvironment {
                        resources: ComposeResources {
                            project_name: None,
                            compose_files: vec![],
                        },
                        file_providers: vec![],
                        env_vars: Default::default(),
                        output_collection: OutputCollection { prometheus: vec![] },
                    }),
                },
            },
            relative_files: SourceKeyedArrayMap::empty(),
            custom_providers: SourceKeyedArrayMap::empty(),
        }
    }
}
