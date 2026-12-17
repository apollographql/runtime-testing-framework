<!-- diataxis-type: howto -->

# Troubleshooting

This page covers common issues encountered when using RTF and how to resolve them.

## Output directory already exists

**Symptom:**

```text
ERROR /path/to/output already exists and is non-empty.
Re-run with the '--force' flag to force removal of the existing directory
```

**Cause:** RTF refuses to overwrite existing output directories to prevent accidental data loss.

**Solution:** Remove the existing directory, let RTF remove it with `--force`, or specify a
different output directory:

```bash
rm -rf output
rtf run test-plan.yaml
```

Or:

```bash
rtf run test-plan.yaml --force
```

Or:

```bash
rtf run test-plan.yaml --outdir=new_output
```

## Missing template variable

**Symptom:**

```text
ERROR Templating failed
(scenario.env_vars.MY_VAR) Missing template variables definition. Make sure the variable is defined in the scenario or environment config variable definitions
  - my_variable: "Description of the variable"
```

**Cause:** A config file references a variable that isn't defined in the [Test Plan's][0]
`executions` and has no default value.

**Solution:** Either define the variable in the Test Plan:

```yaml
executions:
  variables:
    my_variable: "some value"
```

Or add a default value in the scenario/environment's `variable_definitions`:

```yaml
variable_definitions:
  - name: my_variable
    description: "Description of the variable"
    default: "default value"
```

## Static analysis check failed - required file

**Symptom:**

```text
ERROR Static analysis checks failed
(MY_FILE) A required file has not been defined
You must provide a file for MY_FILE
```

**Cause:** A `required` [File Provider][1] exists that must be replaced with an actual provider in
the Test Plan's overrides.

**Solution:** Add an override in the Test Plan that replaces the required provider:

```yaml
environment:
  from:
    kind: local
    relative_path: ./environment.yaml
  overrides:
    file_providers:
      - name: my-file
        env_var: MY_FILE
        kind: inline
        content: "actual content"
```

## Static analysis check failed - file not found

**Symptom:**

```text
ERROR Static analysis checks failed
(scenario.command.command_provider) The requested file did not exist
provided path was file:///path/to/missing-script.sh
```

**Cause:** A `relative_path` [Command Provider][2] or File Provider references a file that doesn't
exist.

**Solution:**

1. Verify the file exists at the specified path
2. Remember that paths are relative to the config file containing them, not the Test Plan
3. If using overrides, paths in the override are relative to the Test Plan file

## Command execution failed

**Symptom:**

```text
ERROR Unable to execute the my-script.sh command: "/path/to/my-script.sh" failed to terminate successfully
```

**Cause:** The command exited with a non-zero status code.

**Solution:** Check the command output above the error for clues. Common causes include:

1. **Script logic errors** - The script encountered an error during execution
2. **Missing dependencies** - A command used within the script isn't available

## Interpreter not found

**Symptom:**

```text
ERROR Unable to execute the my-script.sh command: No such file or directory (os error 2)
```

**Cause:** The script's shebang references an interpreter that doesn't exist.

**Solution:** Use a portable shebang:

```bash
#!/usr/bin/env bash
```

Avoid hardcoded paths like `#!/bin/bash` which may not exist on all systems.

## GitHub authentication failed

**Symptom:**

```text
ERROR malformed scenario config section
ERROR Unable to load and resolve test plan: HTTP status client error (401 Unauthorized) for url (https://api.github.com/repos/org/repo/contents/path/to/file.yaml)
```

**Cause:** The `GITHUB_TOKEN` environment variable is not set or the token lacks required
permissions.

**Solution:** Export a valid GitHub personal access token:

```bash
export GITHUB_TOKEN="ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
```

The token needs read access to the repositories referenced in the Test Plan.

## GraphOS authentication failed

**Symptom:**

```text
ERROR errors returned when running graphql operation
ERROR Unable to resolve and write SUPERGRAPH file: unable to fetch details for graph@variant: graphql errors returned when running operation: ["HTTP fetch failed from 'kotlin': 406: Not Acceptable", "Invalid credentials provided"]
```

**Cause:** The `APOLLO_KEY` environment variable is not set or is invalid.

**Solution:** Export a valid Apollo API key:

```bash
export APOLLO_KEY="service:my-graph:xxxxxxxxxxxxxxxxxxxx"
```

## Deprecated Test Plan keys

**Symptom:**

```text
WARN Test plan test-plan.yaml: `variables` and `matrix` are deprecated: move them under `executions` before support is removed
```

**Cause:** The Test Plan uses the format from before `executions`. It still runs, but support for it
will be removed.

**Solution:** Move the keys under `executions`, as described in
[Migrating a Test Plan to the `executions` format][3].

## Deprecated keys mixed with `executions`

**Symptom:**

```text
ERROR Unable to load and resolve test plan: The test plan sets `executions` alongside the deprecated `variables`: move it under `executions`
```

**Cause:** The Test Plan sets `executions` and also one of the deprecated top-level keys,
`variables` or `matrix`.

**Solution:** Move the deprecated keys under `executions` (see
[Migrating a Test Plan to the `executions` format][3]).

## Unknown or deprecated key

**Symptom:**

```text
WARN Test plan test-plan.yaml: Unknown or deprecated key "executions.variable"
```

**Cause:** A Test Plan, Scenario or Environment contains a key RTF doesn't recognise, at the path
shown. RTF ignores the key, so a misspelt key has no effect. This can also be a key that RTF no
longer supports, such as `values` in a Scenario or Environment, or a key added by a newer version of
RTF.

**Solution:** Correct or remove the key. For `values` in a Scenario or Environment, use
`variable_definitions`. If the key is from a newer version of RTF, upgrade RTF.

## Execution names are not unique

**Symptom:**

```text
ERROR The `executions.name_template` produced duplicate names: ["a", "b"]
```

**Cause:** The `executions.name_template` produces the same name for more than one execution.

**Solution:** Ensure the template includes every dimension that varies:

```yaml
executions:
  name_template: "${dim1}_${dim2}"  # Include all varying dimensions
  matrix_dimensions:
    dim1: ["a", "b"]
    dim2: [1, 2]
```

Use `rtf expand-executions` to check how the executions will be named.

## Name template errors

**Symptom:**

```text
ERROR The `executions.name_template` references unknown variables: ["dim3"]
```

Or:

```text
ERROR The `executions.name_template` "{{ dim1 }}" contains `{{`: it uses `${variable}` substitution, not `{{ variable }}` templating
```

**Cause:** The `executions.name_template` refers to a variable that isn't defined in `executions`,
or uses the `{{ }}` syntax that config files use rather than `${}`.

**Solution:** Refer to variables defined in `executions` using `${variable}`.

## Invalid executions

**Symptom:**

```text
ERROR Templating failed
(test_plan) Variable defined more than once
a
```

**Cause:** One of these, depending on the message:

| Message                                 | Cause                                                                                               |
| --------------------------------------- | --------------------------------------------------------------------------------------------------- |
| Variable defined more than once         | The variable is set in more than one of `variables`, `matrix_dimensions` and `compound_dimensions`. |
| Empty array for matrix variable         | A matrix dimension has no values.                                                                   |
| Inconsistent types for matrix variable  | A matrix dimension's values aren't all the same type.                                               |
| Inconsistent compound dimension entries | A compound dimension's entries don't set the same variables with the same types.                    |

**Solution:** Correct the `executions` of the Test Plan as described in [Defining executions][4].

## Debugging tips

### Use verbose logging

Add `-v` flags to increase log verbosity:

```bash
rtf run test-plan.yaml -v      # INFO level
rtf run test-plan.yaml -vv     # DEBUG level
rtf run test-plan.yaml -vvv    # TRACE level
```

### Preview templated config

Use `rtf template` to see the fully resolved config before running:

```bash
rtf template test-plan.yaml
```

Add `--check` to also run static analysis:

```bash
rtf template test-plan.yaml --check
```

### Inspect executions

Use `rtf expand-executions` to see all executions that will be run:

```bash
rtf expand-executions test-plan.yaml
```

### Check File Provider resolution

The output directory contains a `providers/` subdirectory with all resolved File Provider outputs.
Inspect these files to verify providers produced the expected content.

[0]: ../reference/glossary.md#test-plan
[1]: ../reference/glossary.md#file-provider
[2]: ../reference/glossary.md#command-provider
[3]: ./cookbook.md#migrating-a-test-plan-to-the-executions-format
[4]: ../reference/framework/test-plans.md#defining-executions
