//! Serves every page template with canned data, no orchestrator required.
//!
//! Run with: `cargo run --example preview`
use askama::Template;
use axum::{
    Router,
    extract::Path,
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use rtf_orchestrator_ui::preview::{self, OWNER_EMAIL, TRIGGER_USER_EMAIL, user};
use rust_embed::RustEmbed;
use tokio::net::TcpListener;

#[derive(RustEmbed)]
#[folder = "static/"]
struct Assets;

const PAGES: &[(&str, &str)] = &[
    ("/ui", "Index — run search + recent runs"),
    (
        "/ui/run/running",
        "Run — in progress, polling, with trigger variables",
    ),
    ("/ui/run/terminal", "Run — completed"),
    ("/ui/run/not-found", "Run — not found"),
    (
        "/ui/execution/with-parent",
        "Execution — linked to a parent run",
    ),
    ("/ui/execution/not-found", "Execution — not found"),
    (
        "/ui/test-plans",
        "Known test plans — list, viewed as an owner/trigger user of some plans",
    ),
    (
        "/ui/test-plan/detail",
        "Known test plan — detail + trigger form (docker-compose environment), viewed as an admin",
    ),
    (
        "/ui/test-plan/detail/owner",
        "Known test plan — detail, restricted triggers, viewed as an owner",
    ),
    (
        "/ui/test-plan/detail/trigger-user",
        "Known test plan — detail, restricted triggers, viewed as a trigger user",
    ),
    (
        "/ui/test-plan/detail/restricted",
        "Known test plan — detail, restricted triggers, viewed by an unassociated user",
    ),
    (
        "/ui/test-plan/detail-k8s",
        "Known test plan — detail + trigger form (k8s environment)",
    ),
    (
        "/ui/test-plan/detail/trigger-error",
        "Known test plan — detail, resubmitted trigger with invalid JSON",
    ),
    (
        "/ui/test-plan/detail/rerun",
        "Known test plan — detail, trigger form pre-filled from a Re-run link",
    ),
    (
        "/ui/test-plan/detail/edit-error",
        "Known test plan — detail, rejected edit and failed workload pool listing, viewed as an admin",
    ),
    (
        "/ui/test-plan/detail/unknown-keys",
        "Known test plan — detail, with unknown or deprecated keys",
    ),
    ("/ui/test-plan/not-found", "Known test plan — not found"),
    ("/ui/trigger", "Trigger a run from GitHub — empty form"),
    (
        "/ui/trigger/error",
        "Trigger a run from GitHub — resubmitted with an error",
    ),
    ("/ui/error", "Generic error page"),
];

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let app = Router::new()
        .route("/", get(nav))
        .route("/ui", get(|| async { render(preview::index()) }))
        .route(
            "/ui/run/running",
            get(|| async { render(preview::run_running()) }),
        )
        .route(
            "/ui/run/terminal",
            get(|| async { render(preview::run_terminal()) }),
        )
        .route(
            "/ui/run/not-found",
            get(|| async { render(preview::run_not_found()) }),
        )
        .route(
            "/ui/execution/with-parent",
            get(|| async { render(preview::execution_with_parent()) }),
        )
        .route(
            "/ui/execution/not-found",
            get(|| async { render(preview::execution_not_found()) }),
        )
        .route(
            "/ui/test-plans",
            get(|| async { render(preview::test_plans()) }),
        )
        .route(
            "/ui/test-plan/detail",
            get(|| async { render(preview::test_plan_detail()) }),
        )
        .route(
            "/ui/test-plan/detail/owner",
            get(|| async { render(preview::test_plan_detail_for_user(user(OWNER_EMAIL))) }),
        )
        .route(
            "/ui/test-plan/detail/trigger-user",
            get(|| async { render(preview::test_plan_detail_for_user(user(TRIGGER_USER_EMAIL))) }),
        )
        .route(
            "/ui/test-plan/detail/restricted",
            get(|| async { render(preview::test_plan_detail_for_user(user("foo@bar.com"))) }),
        )
        .route(
            "/ui/test-plan/detail-k8s",
            get(|| async { render(preview::test_plan_detail_k8s()) }),
        )
        .route(
            "/ui/test-plan/detail/trigger-error",
            get(|| async { render(preview::test_plan_detail_trigger_error()) }),
        )
        .route(
            "/ui/test-plan/detail/rerun",
            get(|| async { render(preview::test_plan_detail_rerun()) }),
        )
        .route(
            "/ui/test-plan/detail/edit-error",
            get(|| async { render(preview::test_plan_detail_edit_error()) }),
        )
        .route(
            "/ui/test-plan/detail/unknown-keys",
            get(|| async { render(preview::test_plan_detail_unknown_keys()) }),
        )
        .route(
            "/ui/test-plan/not-found",
            get(|| async { render(preview::test_plan_not_found()) }),
        )
        .route(
            "/ui/trigger",
            get(|| async { render(preview::trigger_empty()) }),
        )
        .route(
            "/ui/trigger/error",
            get(|| async { render(preview::trigger_error()) }),
        )
        .route("/ui/error", get(|| async { render(preview::error_page()) }))
        .route(
            "/ui/viewer-badge",
            get(|| async { render(preview::viewer_badge_admin()) }),
        )
        .route(
            "/ui/trigger-pause-banner",
            get(|| async { render(preview::trigger_pause_banner()) }),
        )
        .route("/ui/static/{*path}", get(serve_asset));

    let addr = "127.0.0.1:8080";
    let listener = TcpListener::bind(addr).await?;
    println!("preview server listening on http://{addr}/");

    axum::serve(listener, app).await?;

    Ok(())
}

fn render<T: Template>(template: T) -> Html<String> {
    Html(
        template
            .render()
            .expect("preview fixtures should always render"),
    )
}

async fn serve_asset(Path(path): Path<String>) -> Response {
    match Assets::get(&path) {
        Some(file) => (
            [(header::CONTENT_TYPE, file.metadata.mimetype())],
            file.data,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn nav() -> Html<String> {
    let links: String = PAGES
        .iter()
        .map(|(path, label)| format!(r#"<li><a href="{path}">{label}</a></li>"#))
        .collect();

    Html(format!(
        "<html><body><h1>rtf-orchestrator-ui preview</h1><ul>{links}</ul></body></html>"
    ))
}
