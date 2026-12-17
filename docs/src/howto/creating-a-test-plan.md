<!-- diataxis-type: howto -->

# Creating a test plan with `rtf new`

The `rtf new` command writes a small working [Test Plan][0] to a new directory. Use it as a starting
point instead of writing the config files from scratch.

> **Prerequisites**
>
> - RTF CLI installed and available in your terminal
> - Docker and Docker Compose available in your terminal to run the generated Test Plan

## Create a test plan

Run `rtf new` with the name of your Test Plan:

```bash
rtf new my-test-plan
```

This creates a `my-test-plan` directory in the current directory that contains the following:

- `test-plan.yaml`: The [Test Plan][0]. It references the other two files by relative path.
- `environment.yaml`: A docker compose [Environment][1] that starts an `nginx` server. It references
  `data/compose.yaml` by relative path.
- `data/compose.yaml`: The docker compose file that defines the `nginx` service.
- `scenario.yaml`: A docker [Scenario][2] that requests the `nginx` welcome page from an `alpine`
  container and fails if the request fails.

## Choose where the test plan is created

By default, the directory is named after the Test Plan. Use `--outdir` to create the files in a
different directory:

```bash
rtf new my-test-plan --outdir path/to/directory
```

The name only sets the `name` of the Test Plan. The target directory must not exist or must be
empty. If it contains files, `rtf new` fails and leaves them untouched. Choose another directory or
remove the existing one.

## Check and run the test plan

Check that the generated Test Plan templates correctly:

```bash
rtf template my-test-plan/test-plan.yaml --check
```

Then run it:

```bash
rtf run my-test-plan/test-plan.yaml
```

## Create a Kubernetes test plan

Add `--k8s` to generate a Test Plan with a [Kubernetes Environment][3] in place of the docker
compose one:

```bash
rtf new my-test-plan --k8s
```

The Environment applies a `Deployment` and a `Service` for the same `nginx` server.

You can template and check a Kubernetes Test Plan with `rtf template`, but you can't run it with
`rtf run`. See the [Environments reference][4] for where each kind of Environment can be run.

## Next steps

- Follow the [Writing test plans][5] tutorials to learn more.
- See the [`rtf new` CLI reference][6] for all of the command's options.

[0]: ../reference/glossary.md#test-plan
[1]: ../reference/glossary.md#environment
[2]: ../reference/glossary.md#scenario
[3]: ../reference/framework/environments.md#kubernetes-environment
[4]: ../reference/framework/environments.md#environments
[5]: ../tutorials/test-plans/index.md
[6]: ../reference/cli-help.md#rtf-new
