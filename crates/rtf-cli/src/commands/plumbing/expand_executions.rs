use crate::commands::{get_context, load_and_resolve_test_plan_from_local};
use rtf_config::{PrepareOnly, context::ResolutionContext};
use rtf_core::variables::Variables;
use serde_json::json;
use tracing::info;

pub async fn expand_test_plan_executions(
    config_file_path: &str,
    compact: bool,
    output_key: &str,
    variables: Variables,
) -> anyhow::Result<()> {
    let ctx = get_context();

    expand_test_plan_executions_with_context(config_file_path, compact, output_key, variables, &ctx)
        .await
}

async fn expand_test_plan_executions_with_context(
    path: &str,
    compact: bool,
    output_key: &str,
    variables: Variables,
    ctx: &impl ResolutionContext,
) -> anyhow::Result<()> {
    info!("loading and resolving test plan");
    let (mut test_plan, _sources) =
        load_and_resolve_test_plan_from_local::<PrepareOnly>(path, ctx).await?;

    variables.merge(&mut test_plan, ctx)?;

    info!("expanding test plan executions");
    let expanded: Vec<_> = test_plan
        .executions
        .try_expand()?
        .iter()
        .map(|(name, variables)| json!({"name": name, "variables": variables}))
        .collect();

    let output = json!({ output_key: expanded });

    if compact {
        println!("{}", serde_json::to_string(&output)?);
    } else {
        println!("{}", serde_json::to_string_pretty(&output)?);
    }

    Ok(())
}
