//! The various user facing commands exposed through the CLI.
//!
//! We follow the [git CLI design][0] of splitting user facing commands into low level "plumbing"
//! and high level "porcelain" categories.
//!
//! [0]: https://git-scm.com/docs
use anyhow::{Context as _, anyhow, bail};
use rtf_config::{
    Prepare, SourceDir, checks,
    context::{Context, PathKind, ResolutionContext},
    formats::{self, LoadedTestPlan, Sources, TestPlan},
    templating,
};
use serde::Deserialize;
use std::{
    env::{self, current_dir},
    path::PathBuf,
};
use tracing::warn;

pub mod plumbing;
pub mod porcelain;

pub(crate) fn get_context() -> Context {
    Context::new_from_env_vars(&env::vars().collect())
}

pub fn get_context_and_check_outdir(
    out_dir: &str,
    force: bool,
) -> anyhow::Result<(Context, PathBuf)> {
    let ctx = get_context();
    let out_dir = current_dir()?.join(out_dir);

    match ctx.path_kind(&out_dir) {
        PathKind::File => bail!("{} exists and is a file", out_dir.display()),

        PathKind::OccupiedDir if force => {
            ctx.remove_dir_all(&out_dir)?;

            Ok((ctx, out_dir))
        }

        PathKind::OccupiedDir => {
            bail!(
                "{} already exists and is non-empty.\nRe-run with the '--force' flag to force removal of the existing directory",
                out_dir.display()
            )
        }

        _ => Ok((ctx, out_dir)),
    }
}

/// Load a config file from a path.
pub(crate) async fn load_config<T>(
    path: &str,
    type_name: &str,
    ctx: &impl ResolutionContext,
) -> anyhow::Result<(SourceDir, T)>
where
    T: for<'de> Deserialize<'de>,
{
    let abs_path = ctx
        .canonicalize_path(path)
        .with_context(|| format!("Unable to resolve path: {path}"))?;
    let content = ctx
        .read_path_to_string(&abs_path)
        .with_context(|| format!("Unable to read {type_name} from {path}"))?;
    let source = SourceDir::local(
        abs_path
            .parent()
            .expect("we just read the file so it has a parent"),
    );

    let config: T = yaml_serde::from_str(&content)
        .with_context(|| format!("Unable to parse {type_name} yaml"))?;

    Ok((source, config))
}

/// Handles loading a local test plan and displaying user facing errors
pub async fn load_and_resolve_test_plan_from_local<E: Prepare>(
    path: &str,
    ctx: &impl ResolutionContext,
) -> anyhow::Result<(TestPlan<E>, Sources)> {
    match TestPlan::<E>::try_load_and_resolve_from_path(path, ctx).await {
        Ok(LoadedTestPlan {
            test_plan,
            sources,
            unknown_keys,
            warnings,
        }) => {
            log_unknown_keys(path, &unknown_keys);
            log_warnings(path, &warnings);

            Ok((test_plan, sources))
        }
        Err(e) => match e {
            formats::Error::Io(e) => bail!("Unable to load test plan from {path}: {e}"),
            formats::Error::Yaml(e) => bail!("Unable to parse test plan yaml: {e}"),
            _ => bail!("Unable to load and resolve test plan: {e}"),
        },
    }
}

/// Handles loading a test plan from github and displaying user facing errors
pub async fn load_and_resolve_test_plan_from_github<E: Prepare>(
    test_plan_path: &str,
    git_ref: Option<String>,
    ctx: &impl ResolutionContext,
) -> anyhow::Result<(TestPlan<E>, Sources)> {
    let (org, repo_and_path) = test_plan_path.split_once('/').ok_or(anyhow!(
        "invalid GitHub uri: \"{test_plan_path}\" - GitHub uri must be in format ORG/REPO/PATH"
    ))?;
    let (repo, path) = repo_and_path.split_once('/').ok_or(anyhow!(
        "invalid GitHub uri: \"{test_plan_path}\" - GitHub uri must be in format ORG/REPO/PATH"
    ))?;

    match TestPlan::<E>::try_load_and_resolve_from_github(org, repo, path, git_ref, ctx).await {
        Ok(LoadedTestPlan {
            test_plan,
            sources,
            unknown_keys,
            warnings,
        }) => {
            log_unknown_keys(test_plan_path, &unknown_keys);
            log_warnings(test_plan_path, &warnings);

            Ok((test_plan, sources))
        }
        Err(e) => bail!("Unable to load and resolve test plan from GitHub: {e}"),
    }
}

fn log_unknown_keys(test_plan_path: &str, unknown_keys: &[String]) {
    for key in unknown_keys {
        warn!("Unknown or deprecated key \"{key}\" found in test plan {test_plan_path}");
    }
}

fn log_warnings(test_plan_path: &str, warnings: &[String]) {
    for warning in warnings {
        warn!("Test plan {test_plan_path}: {warning}");
    }
}

/// Fail with the full set of templating and check errors if either is non-empty.
pub(crate) fn bail_on_template_and_check_errors(
    errs: (templating::Result<()>, checks::Result<()>),
) -> anyhow::Result<()> {
    let (templated, checked) = errs;
    let msgs: Vec<String> = [
        templated.err().map(|e| e.to_string()),
        checked.err().map(|e| e.to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();

    if msgs.is_empty() {
        return Ok(());
    }

    bail!("{}", msgs.join("\n\n"))
}
