use crate::{
    cli::RunTarget,
    commands::{
        bail_on_template_and_check_errors, get_context_and_check_outdir,
        load_and_resolve_test_plan_from_github, load_and_resolve_test_plan_from_local,
    },
};
use rtf_config::{
    StableSource,
    context::ResolutionContext,
    formats::{Sources, TestPlanConfig},
    templating::{Template, TemplateContext},
};
use rtf_core::variables::Variables;
use std::{collections::HashMap, mem::take, path::Path};
use tracing::{info, warn};

const VARIABLES_PATH: &str = "test-plan-variables.json";
const RESOLVED_TP_PATH: &str = "resolved-test-plan.yaml";

pub async fn check_and_run_test_plan(
    test_plan_path: &str,
    github: bool,
    git_ref: Option<String>,
    variables: Variables,
    run_target: RunTarget,
    out_dir: &str,
    force: bool,
) -> anyhow::Result<()> {
    let (ctx, out_dir) = get_context_and_check_outdir(out_dir, force)?;

    info!("loading and resolving test plan");
    let (test_plan, sources) = if github {
        load_and_resolve_test_plan_from_github(test_plan_path, git_ref, &ctx).await?
    } else {
        load_and_resolve_test_plan_from_local(test_plan_path, &ctx).await?
    };
    check_and_run_test_plan_with_context(test_plan, sources, variables, &out_dir, run_target, ctx)
        .await
}

async fn check_and_run_test_plan_with_context(
    mut test_plan: TestPlanConfig,
    sources: Sources,
    variables: Variables,
    out_dir: &Path,
    run_target: RunTarget,
    mut ctx: impl ResolutionContext,
) -> anyhow::Result<()> {
    let (variable_sources, vars_file_src) = variables.merge(&mut test_plan, &ctx)?;
    ctx.set_sources(sources.with_variables_file(vars_file_src));

    info!("checking if templating will work");
    test_plan.check_templating_will_work(&variable_sources, &ctx)?;

    info!("creating output directory");
    ctx.create_dir_all(out_dir)?;
    let out_dir = ctx.canonicalize_path(out_dir)?;
    ctx.set_output_path(&out_dir);

    if test_plan.environment.output_collection_defined() {
        warn!(
            "environment has output_collection defined - this will only execute when using the orchestrator"
        )
    }

    if test_plan.scenario.output_collection_defined() {
        warn!(
            "scenario has output_collection defined - this will only execute when using the orchestrator"
        )
    }

    info!("templating and checking all test plan executions");
    bail_on_template_and_check_errors(test_plan.try_template_and_check_executions(
        &variable_sources,
        true,
        &ctx,
    )?)?;

    if !test_plan.executions.has_dimensions() {
        info!("executing test plan");
        return run_one(
            test_plan,
            &out_dir,
            &variable_sources,
            &run_target,
            &mut ctx,
        )
        .await;
    }

    let n = test_plan.executions.n_executions();

    for (mut i, (name, tp)) in test_plan.try_iter_executions()?.enumerate() {
        i += 1;
        let sub_dir = out_dir.join(name);
        info!("creating output directory for execution {i}/{n}");
        ctx.create_dir_all(&sub_dir)?;

        info!("executing test plan {i}/{n}");
        run_one(tp, &sub_dir, &variable_sources, &run_target, &mut ctx).await?;
    }

    Ok(())
}

async fn run_one(
    mut test_plan: TestPlanConfig,
    out_dir: &Path,
    variable_sources: &HashMap<String, StableSource>,
    run_target: &RunTarget,
    ctx: &mut impl ResolutionContext,
) -> anyhow::Result<()> {
    let variables = take(&mut test_plan.executions.variables);
    let template_ctx = TemplateContext::new(
        variables,
        variable_sources.clone(),
        ctx.custom_provider_definitions(),
    );

    info!("templating test plan");
    test_plan.try_template(&mut Vec::new(), &StableSource::TestPlan, &template_ctx)?;

    // checks are already run for all executions in check_and_run_test_plan_with_context
    // so we don't need to run them again here.

    let (run_setup, run_scenario, run_teardown) = run_target.as_flags();

    if run_setup {
        info!("executing environment setup");
        test_plan.run_environment_setup(out_dir, ctx).await?;
    }

    if run_scenario {
        info!("executing scenario");
        test_plan.run_scenario(out_dir, ctx).await?;
    }

    if run_teardown {
        info!("executing environment teardown");
        test_plan.run_environment_teardown(out_dir, ctx).await?;
    }

    info!("writing out resolved test plan and variables");
    ctx.write(
        out_dir.join(VARIABLES_PATH),
        serde_json::to_string_pretty(template_ctx.variables())?,
    )?;
    ctx.write(
        out_dir.join(RESOLVED_TP_PATH),
        yaml_serde::to_string(&test_plan)?,
    )?;

    info!("done");

    Ok(())
}
