<!-- diataxis-type: howto -->

# Working with common RTF patterns

This page is a collection of short configuration snippets and strategies for working with RTF Test
Plans to achieve specific goals. For an introductory overview of how to work with RTF please refer
to the [getting started guide][0]. For a technical reference on RTF as a whole please refer to the
[framework section of the docs][1].

## Only running a stage from a Test Plan

**Problem**: You only want to run a single stage of a Test Plan rather than the entire thing.

**Solution**: RTF's `run` command supports limiting execution to one of the three stages:

- Environment setup
- Scenario
- Environment teardown

To do so, simply add the appropriate flag to your use of `rtf run`:

```bash
# Only the environment setup
rtf run --environment-up <test-plan>

# Only the scenario
rtf run --scenario <test-plan>

# Only the environment teardown
rtf run --environment-down <test-plan>
```

**Discussion**: All other `rtf run` flags behave normally in combination with these flags, but it is
an error to specify multiple at the same time. If your Test Plan has several executions this will
still run the stage once per execution. To limit it to a single execution you should make use of the
`--var` flag to pin variables to a single value (see below).

## Running a single execution of a Test Plan

**Problem**: Your Test Plan has matrix dimensions but you would like to run a single execution.

**Solution**: You can use the command line `--var` flag to replace individual matrix dimensions with
scalar variables:

```bash
rtf run --var 'router_version=v2.5.0' --var 'graph_ref=foo@prod' test-plan.yaml
```

Alternatively, if you are happy to edit the Test Plan itself, you can always comment out the matrix
dimensions and replace them with variables like so:

```yaml
executions:
  variables:
    router_cpu_limit: "4"
    # New variables to replace the matrix dimensions
    router_version: "v2.5.0"
    graph_ref: "foo@prod"

  # Commented out matrix dimensions
  #
  # matrix_dimensions:
  #   router_version:
  #     - "v2.5.0"
  #     - "v2.6.1"
  #
  #   graph_ref:
  #     - "foo@prod"
  #     - "bar@production"
```

**Discussion**: The use of command line arguments is recommended over editing the test plan file
directly as it prevents the common issue of accidentally committing a modified test plan that now no
longer runs the originally intended set of dimensions.

## Running multiple iterations of a Test Plan

**Problem**: You have a test plan that you would like to run multiple times in order to collect
results that can be analyzed statistically.

**Solution**: A placeholder [matrix dimension][2] can be used to produce `n` executions of a given
test plan (or of each execution of a test plan that already has dimensions) by providing a series of
unique values for the dimension:

```yaml
executions:
  name_template: "iteration_${n}"
  matrix_dimensions:
    n: [0, 1, 2, 3, 4]
```

This also works if you have existing matrix dimensions:

```yaml
executions:
  name_template: "${my_dimension}_${n}"
  matrix_dimensions:
    n: [0, 1, 2, 3, 4]
    my_dimension: ["foo", "bar"]
```

**Discussion**: If you set a `name_template`, you _must_ include your iteration variable in it in
order to produce unique execution names, as each execution you are wanting to repeat will have the
same values other than this.

Using this approach is encouraged over simply running the Test Plan multiple times manually as it
allows RTF to cache provider data internally as it runs in order to reduce network calls and work
required to generate the output of each provider.

## Determining how many executions a Test Plan will run

**Problem**: You have written a Test Plan with non-trivial dimensions and you want to work out
something like the expected running time or other properties related to the number of executions
being run.

**Solution**: The `rtf expand-executions` subcommand can be used to output the fully expanded
variables for each execution in the order they will be run by `rtf run`:

```yaml
# Example executions setup
executions:
  name_template: "${color}_${fruit}_${name}_${count}"
  matrix_dimensions:
    name: ["foo", "bar"]
    count: [1, 2, 3]
  compound_dimensions:
    fruits:
      - fruit: apple
        color: red
      - fruit: pear
        color: green
```

```bash
rtf expand-executions test-plan.yaml
```

Output:

```json
{
  "executions": [
    {
      "name": "red_apple_foo_1",
      "variables": {
        "color": "red",
        "count": 1,
        "fruit": "apple",
        "name": "foo"
      }
    },
    ...
  ]
}
```

[jq][3] can be used to count the executions like so:

```bash
rtf expand-executions test-plan.yaml | jq '.executions | length'
```

Output:

```text
12
```

**Discussion**: This will work even for Test Plans without any dimensions by returning the single
execution with the Test Plan's variables.

The executions returned by `rtf expand-executions` are computed using the Test Plan as it is
written. Overriding variables with `--var` or `--vars` can alter the number of executions, so pass
the same flags to `rtf expand-executions` as you would to `rtf run`.

## Previewing execution names

**Problem**: You are specifying a custom execution name template using `executions.name_template`
and you want to check that it will produce the expected directory names.

**Solution**: The `rtf expand-executions` command can be used alongside [jq][3] to output a list of
execution names as a shell one-liner:

```yaml
# Example executions setup
executions:
  name_template: "${color}_${fruit}_${name}_${count}"
  matrix_dimensions:
    name: ["foo", "bar"]
    count: [1, 2, 3]
  compound_dimensions:
    fruits:
      - fruit: apple
        color: red
      - fruit: pear
        color: green
```

```bash
rtf expand-executions test-plan.yaml |
    jq -r '.executions | map(.name) | join("\n")'
```

Output:

```text
red_apple_foo_1
green_pear_foo_1
red_apple_bar_1
green_pear_bar_1
red_apple_foo_2
green_pear_foo_2
red_apple_bar_2
green_pear_bar_2
red_apple_foo_3
green_pear_foo_3
red_apple_bar_3
green_pear_bar_3
```

**Discussion**: Overriding variables with `--var` or `--vars` can alter the number of executions,
which in turn may result in a previously valid `name_template` becoming invalid if it now produces
non-unique names. Pass the same flags to `rtf expand-executions` to check.

## Layering YAML config

**Problem**: You want to optionally alter the contents of a YAML configuration file (e.g. for the
Router) while making use of a shared base configuration.

**Solution**: While one option is to simply write a full configuration file for each setup, this can
quite easily drift as changes to what should be the shared base configuration are made over time.

Instead, we can make use of the `merge_yaml` provider and an empty base file to allow for optionally
merging additional config on top of a base configuration.

First, create a base YAML file that contains an empty object like so:

```yaml
# empty.yaml
{}
```

Then in your Test Plan, use that empty object file as a placeholder inside of your `merge_yaml`
provider when no overrides are needed:

```yaml
executions:
  compound_dimensions:
    router_config:
      - config_name: "base only"
        layer_1: empty.yaml
        layer_2: empty.yaml

      - config_name: "with layer 1 overrides"
        layer_1: layer_1.yaml
        layer_2: empty.yaml

      - config_name: "with multiple overrides"
        layer_1: layer_1.yaml
        layer_2: layer_2.yaml


file_providers:
  - name: router-config.yaml
    env_var: ROUTER_CONFIG
    kind: merge_yaml
    base:
      kind: relative_path
      path: base.yaml
    overrides:
      - kind: relative_path
        path: "{{ layer_1 }}"

      # we can still make use of other file providers in the merge_yaml as well
      - kind: graphos_subgraph_router_url_overrides
        graph_ref: "{{ graph_ref }}"
        url_format: "docker"

      - kind: relative_path
        path: "{{ layer_2 }}"
```

**Discussion**: This approach allows you to conditionally apply overrides by using a placeholder to
no-op the override file when none is required. If you need to conditionally support inline config in
addition to merging overrides, see the recipe below.

## Conditional inline YAML config

**Problem**: You want to support providing the contents of a YAML config file as variable as well as
reading from a relative file.

**Solution**: First, if your workflow supports simply committing a new config file to the repo
containing the Test Plan in question, you should consider doing that as an easy alternative to this
more complicated setup. If that is _not_ a viable option, we can build on the recipe above for
layering YAML config to also support config specified as a string variable.

First, create a base YAML file that contains an empty object like before:

```yaml
# empty.yaml
{}
```

Then, add the following variables to your Test Plan and use them inside of a `merge_yaml` to switch
between the two sources for the config file:

```yaml
executions:
  variables:
    file_base_config: "empty.yaml"
    inline_base_config: "{}"

file_providers:
  - name: config.yaml
    env_var: CONFIG
    kind: merge_yaml
    base:
      kind: inline
      content: "{}"
    overrides:
      - kind: relative_path
        path: "{{ file_base_config }}"

      - kind: templated
        content: "${inline_base_config}"

      # Overrides can then be added here using the approach shown above in the
      # "Layering YAML config" recipe.
```

As before, everything defaults to empty YAML objects so we don't contribute any keys for sources we
aren't using. Then we use `inline` as the base to give us an empty starting point, before merging in
the base config sources (one of which should remain empty), followed by any overrides we want to
layer in.

Note that this time we are using `executions.variables` rather than a compound dimension in order to
allow us to switch between inline config or reading from a file via trigger variables.

The resulting test plan can then be run with config sourced from a file or provided inline as
needed:

```bash
# with a relative file
rtf run test-plan.yaml --var "file_base_config=my-config.yaml"

# with an explicit string
rtf remote run test-plan.yaml --var "inline_base_config=$(cat ../../my-out-of-repo-config.yaml)"
```

**Discussion**: We need to make use of a `templated` file provider for the case where config is
specified via a variable, as the `inline` file provider only accepts literal strings for its content
(so variable templating doesn't work).

There is nothing preventing you specifying both of the base variables with this setup, so you will
need to make sure you only provide _one_ of the "base" variables in order to avoid unintentionally
merging two configurations together. If that is a concern, you should consider simply committing the
required config file into your git repo and just using a single variable for the config file path
instead.

## Overriding a variable that belongs to a compound dimension

**Problem**: You want to change a variable that your Test Plan defines inside a
[compound dimension][4], but RTF rejects the override with an error like this:

```text
cannot override members of compound dimensions ("duration" is a member of "attack_profile"):
override the whole group or remove it by setting it to an empty array
```

**Solution**: Before changing anything, check how the Test Plan uses each variable in the compound
dimension (see the discussion below). Then either override the whole group or remove it.

For example, given these executions:

```yaml
executions:
  compound_dimensions:
    attack_profile:
      - profile_name: smoke
        warmup_duration: 1m
        duration: 2m

      - profile_name: full
        warmup_duration: 5m
        duration: 1h
```

To override the `attack_profile` compound dimension, copy it into a `--vars` file and change the
values you need in each entry:

```json
{
  "attack_profile": [
    // increasing the duration of the "full" profile only, but we will still
    // need to replicate the "smoke" profile as we are overriding the entire
    // compound dimension.
    { "profile_name": "smoke", "warmup_duration": "1m", "duration": "2m" },
    { "profile_name": "full",  "warmup_duration": "5m", "duration": "2h" }
    // We can also add further entries to the compound dimension if we wish
    // by extending this array.
  ]
}
```

To be able to pin variables to individual values instead of setting them via the compound dimension,
you will need to _remove_ the compound dimension by setting it to an empty array. You can then
provide a value for each of its variables individually like so:

```json
{
  "attack_profile": [],
  "profile_name": "smoke",
  "warmup_duration": "1m",
  "duration": "10m"
}
```

It is recommended that you then check the resulting executions before running the Test Plan:

```bash
rtf expand-executions --vars variables.json test-plan.yaml
```

**Discussion**: Unlike variables and matrix dimensions, compound dimensions are typically used by
Test Plan authors to ensure that certain sets of variables relate to one another in a known way.
While RTF allows for runtime overriding of this behaviour, it is far easier to end up with a
runnable, but nonsensical configuration when adding and removing variables from an existing compound
dimension. This is the primary reason why RTF doesn't support using `--var` to remove a variable
from a compound dimension.

## Migrating a Test Plan to the `executions` format

**Problem**: RTF warns that your Test Plan uses deprecated keys:

```text
WARN Test plan test-plan.yaml: `variables` and `matrix` are deprecated: move them under `executions` before support is removed
```

**Solution**: Move each deprecated key under `executions`:

| Deprecated key                   | Replacement                              |
| -------------------------------- | ---------------------------------------- |
| `variables` (or `values`)        | `executions.variables`                   |
| `matrix.dimensions`              | `executions.matrix_dimensions`           |
| `matrix: { <dimension>: [...] }` | `executions.matrix_dimensions`           |
| `matrix.compound`                | `executions.compound_dimensions`         |
| `matrix.include`                 | `executions.compound_dimensions.include` |
| `matrix.variant_names`           | `executions.name_template`               |

For example:

```yaml
# Before
variables:
  duration: 15m
matrix:
  variant_names: "${graph}_${name}"
  dimensions:
    graph: [small, large]
  compound:
    config:
      - name: base
        behaviour_layer: none.yaml

# After
executions:
  name_template: "${graph}_${name}"
  variables:
    duration: 15m
  matrix_dimensions:
    graph: [small, large]
  compound_dimensions:
    config:
      - name: base
        behaviour_layer: none.yaml
```

Move every deprecated key at once: a Test Plan that sets `executions` alongside any of them fails to
load.

To check that the Test Plan still produces the same executions, compare the output of
`rtf expand-executions` before and after the change.

**Discussion**: Scripts that call `rtf expand-matrix` should call `rtf expand-executions` instead,
which outputs an `executions` array where `expand-matrix` output `variants`.

[0]: ../tutorials/index.md
[1]: ../reference/framework/index.md
[2]: ../reference/framework/test-plans.md#matrix-dimensions
[3]: https://jqlang.org/
[4]: ../reference/framework/test-plans.md#combining-related-variables
