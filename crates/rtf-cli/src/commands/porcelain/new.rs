use crate::commands::get_context;
use anyhow::{anyhow, bail};
use rtf_testplan_builder::{Error, TestPlanBuilder};
use std::{env::current_dir, path::Path};

pub fn new_test_plan(name: &str, outdir: Option<&Path>, k8s: bool) -> anyhow::Result<()> {
    if name.trim().is_empty() {
        bail!("the test plan name must not be empty");
    }

    // Without `--outdir` the directory is named after the test plan
    let dir = current_dir()?.join(outdir.unwrap_or(Path::new(name)));
    let mut builder = TestPlanBuilder::new(name);

    if k8s {
        builder = builder.k8s_environment();
    }

    builder.write(&dir, &get_context()).map_err(|e| match e {
        Error::TargetDirectoryNotEmpty(_) | Error::TargetPathIsFile(_) => {
            anyhow!("{e}\nUse --outdir to choose a different directory or remove the existing one")
        }
        _ => anyhow!("Unable to create test plan in {}: {e}", dir.display()),
    })?;

    println!("Created test plan {name} in {}", dir.display());

    Ok(())
}
