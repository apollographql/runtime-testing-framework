<!-- diataxis-type: reference -->

# Test Plans

The Test Plan is the top-level entry point for RTF. It defines the executions to run, and references
to Scenario and Environment configurations.

> An example of a valid `test-plan.yaml` is provided in the [Full example](#full-example) section
> below.

## Top level keys

- `name`: The name for this Test Plan.
  - Uniqueness is not enforced by the `rtf` CLI but test plans should have unique names that can be
    used to distinguish them.
- `description`: A brief, human readable description of the behaviour of the Test Plan.
  - If there are any pre-requisites to running this Test Plan it is best to call them out here
    rather than in comments or other files (such as a README).
- `executions`: The variables used to template the Test Plan, and the dimensions that expand it into
  several executions.
  - For full details see [Defining executions](#defining-executions) below.
- `custom_providers`: Declarations for loading Custom Provider Definitions.
  - For full details on the structure of Custom Provider Declarations and Definitions see the
    [Custom Providers][5] page of the Framework documentation.
- `scenario`: A [Config Spec](#config-specs) for the scenario to be run.
  - For full details on the structure of a Scenario see the [Scenario][0] page of the Framework
    documentation.
- `environment`: A [Config Spec](#config-specs) for the test environment to provision.
  - For full details on the structure of an Environment see the [Environment][1] page of the
    Framework documentation.

## Config Specs

Both the `scenario` and `environment` keys map to a structure known as a _Config Spec_, which tells
RTF how to find the appropriate configuration for that aspect of the Test Plan. Config Specs support
three source types:

1. `inline`: Embed configuration directly in the Test Plan
2. `local`: Reference a local file by relative path
3. `github`: Fetch from a GitHub repository

The `local` and `github` types support optional `overrides` that merge on top of the base
configuration before the Test Plan is templated and checked.

### Inline configuration

To provide configuration inline, add an `inline` key under the relevant top level `scenario` or
`environment` key and provide the config file contents underneath.

```yaml
scenario:
  inline:
    # your scenario.yaml configuration goes here
```

```yaml
environment:
  inline:
    # your environment.yaml configuration goes here
```

### From a local file

To use a local file as a base, add a `from` key under the relevant top level `scenario` or
`environment` key, specifying the `kind` as `local` and the relative path _from the test-plan.yaml
file_ under the `relative_path` key.

To define _overrides_, add the `overrides` key at the same indentation level as `from` and then add
your override configuration under that key. The structure here is _not_ required to parse as a full
config file so you are free to only specify the keys that you need.

> For details on how overrides are applied, see [Applying Overrides](#applying-overrides) below.

```yaml
scenario:
  from:
    kind: local
    relative_path: ../my-scenario.yaml
  overrides:
    # overrides go here
```

```yaml
environment:
  from:
    kind: local
    relative_path: ../my-environment.yaml
  overrides:
    # overrides go here
```

### From a remote file in GitHub

To fetch from a GitHub repository, add a `from` key under the relevant top level `scenario` or
`environment` key, specifying the `kind` as `github` along with details for the `org`, `repo` and
`path` to the file relative to the root of the repository. It is also possible to optionally provide
a `git_ref` to pull the file from. If this is not specified then RTF will default to pulling from
the mainline branch.

> You _must_ have a valid GitHub access token with permissions to interact with your chosen
> repository exported as `GITHUB_TOKEN` in your shell environment for this method to work. See
> [here][2] for GitHub's documentation on how to create and manage access tokens.

As with using a [local file](#from-a-local-file), _overrides_ can be defined by adding the
`overrides` key at the same indentation level as `from` and then adding your override configuration
under that key. The structure here is _not_ required to parse as a full config file so you are free
to only specify the keys that you need.

> For details on how overrides are applied, see [Applying Overrides](#applying-overrides) below.

```yaml
scenario:
  from:
    kind: github
    org: my-org
    repo: my-repo
    # git_ref: testing-branch
    path: test-plans/example/my-scenario.yaml
  overrides:
    # overrides go here
```

```yaml
environment:
  from:
    kind: github
    org: my-org
    repo: my-repo
    # git_ref: testing-branch
    path: test-plans/example/my-environment.yaml
  overrides:
    # overrides go here
```

## Applying overrides

The `overrides` section of a _Config Spec_ is merged with the configuration file provided under the
`from` key as raw YAML before the configuration is parsed by RTF.

The merging strategy used is as follows:

- For maps, keys from overrides merge on top of matching keys in the base. If a key exists in both,
  RTF recursively merges the values; otherwise, RTF inserts the override key directly.
- For arrays, override values are appended to base values.
- For differing types or scalars, RTF replaces the base value with the override.

Once the overrides have been applied and the resulting config file is successfully parsed, all
arrays are then sorted and deduplicated based on an appropriate key in order to support replacing
array elements:

- For [File providers][3] the key used is `env_var`.
- For variable declarations the key used is `name`.

## A note on relative paths

There are several places within RTF config files that you be required to specify relative paths to
other files on disk. In order to help with reasoning about how to provide these paths, RTF has
strict semantics about how such relative paths are resolved.

Namely, they are _always_ resolved relative to the file the path is written in. At first glance this
may sound obvious but the important aspect to remember is around writing `overrides` in your
`test-plan.yaml`.

When a base config file is loaded by RTF, all pre-existing relative paths will be resolved relative
to the path that the config file was loaded from (this is also true when pulling remote files from
GitHub). When `overrides` are then applied from the Test Plan, any new relative paths found there
are resolved relative to the location of the `test-plan.yaml` file, _not_ the location of the base
config file.

## Defining executions

An _execution_ is one run of the Test Plan's Scenario against its Environment, with one set of
variable values (a _variable set_). Each execution writes its output to its own subdirectory.

The `executions` key defines the variable sets. All of its keys are optional, and a Test Plan
without `executions` has one execution:

- `name_template`: A template for each execution's name, which also names its output directory.
  Defaults to `execution_<n>`. See [Naming executions](#naming-executions).
- `variables`: Variables that have the same value in every execution.
- `matrix_dimensions`: Variables with a list of values. Each combination of one value from every
  dimension is a separate execution.
- `compound_dimensions`: Named groups of entries, where each entry sets several variables together.
  See [Combining related variables](#combining-related-variables).

Values must be scalars: a number, string or boolean.

Variables given on the command line with `--var` or `--vars` override those defined here. Overriding
a variable with a list of values makes it a matrix dimension, and overriding a matrix dimension with
a single value makes it a variable.

To preview the executions a Test Plan expands to without running it, use
`rtf expand-executions test-plan.yaml`.

### Matrix dimensions

`matrix_dimensions` expands to one execution for each combination in the [cartesian product][4] of
its dimensions.

For example, the following:

```yaml
executions:
  variables:
    duration: 15m
  matrix_dimensions:
    a: ["foo", "bar"]
    b: [1, 2, 3]
```

Expands to six executions covering each of the possible combinations of values for `a` and `b`, each
with `duration` set to `15m`.

The order of executions is deterministic: dimensions are ordered alphanumerically and the cartesian
product is formed from the user provided ordering of values for each dimension (as shown below).

- `a=foo b=1` (`execution_1`)
- `a=foo b=2` (`execution_2`)
- `a=foo b=3` (`execution_3`)
- `a=bar b=1` (`execution_4`)
- `a=bar b=2` (`execution_5`)
- `a=bar b=3` (`execution_6`)

Each dimension must have at least one value, and all of its values must have the same type.

### Naming executions

To customize execution names, specify `executions.name_template` with a template string:

```yaml
executions:
  name_template: "${a}_${b}"
  matrix_dimensions:
    a: ["foo", "bar"]
    b: [1, 2, 3]
```

The ordering of executions remains the same but their names are generated using the template:

- `a=foo b=1` (`foo_1`)
- `a=foo b=2` (`foo_2`)
- `a=foo b=3` (`foo_3`)
- `a=bar b=1` (`bar_1`)
- `a=bar b=2` (`bar_2`)
- `a=bar b=3` (`bar_3`)

The template places variable names inside of `${}` along with static string content, and the
resulting string is slugified to remove whitespace and slashes. Any variable defined in `executions`
can be used. The template doesn't use RTF's `{{ }}` templating syntax, and a `name_template`
containing `{{` is an error.

It is also an error for the template to reference a variable that isn't defined, or to produce the
same name for two executions.

### Combining related variables

The following matrix dimensions expand out to four executions covering different crate revisions for
inclusion in a Rust build as shown below:

```yaml
executions:
  matrix_dimensions:
    federation_rev: [ "v2.6.2", "v2.7.0" ]
    compiler_rev: [ "apollo-compiler@1.28.0", "apollo-compiler@1.30.0" ]

# Produces the following executions:
# - compiler_rev: apollo-compiler@1.28.0
#   federation_rev: v2.6.2
# 
# - compiler_rev: apollo-compiler@1.28.0
#   federation_rev: v2.7.0
#
# - compiler_rev: apollo-compiler@1.30.0
#   federation_rev: v2.6.2
#
# - compiler_rev: apollo-compiler@1.30.0
#   federation_rev: v2.7.0
```

If each value of `federation_rev` only has a single matching `compiler_rev`, two of the resulting
four executions are invalid. Adding further matrix dimensions makes the problem worse, by adding
more undesirable executions.

To fix this, use `compound_dimensions` to define a named _compound dimension_ that groups several
variables together. Each entry in the compound dimension must set the same variables with the same
types, and only those explicit groups of values are used to construct the resulting executions:

```yaml
executions:
  compound_dimensions:
    crate_revisions:
      - federation_rev: v2.6.2
        compiler_rev: apollo-compiler@1.28.0

      - federation_rev: v2.7.0
        compiler_rev: apollo-compiler@1.30.0

# Produces the following executions:
# - federation_rev: v2.6.2
#   compiler_rev: apollo-compiler@1.28.0
# 
# - federation_rev: v2.7.0
#   compiler_rev: apollo-compiler@1.30.0
```

Now only the valid revision pairs are produced. The group name (`crate_revisions` here) exists only
to identify the group within `compound_dimensions` and allow for runtime overriding of the
dimension; it is not templated into the test plan itself. You can add matrix dimensions as normal
while preserving the correct compound combinations:

```yaml
executions:
  matrix_dimensions:
    graph_ref: [ "graph_1@prod", "graph_2@dev" ]

  compound_dimensions:
    crate_revisions:
      - federation_rev: v2.6.2
        compiler_rev: apollo-compiler@1.28.0

      - federation_rev: v2.7.0
        compiler_rev: apollo-compiler@1.30.0

# Produces the following executions:
# - graph_ref: "graph_1@prod"
#   federation_rev: v2.6.2
#   compiler_rev: apollo-compiler@1.28.0
# 
# - graph_ref: "graph_1@prod"
#   federation_rev: v2.7.0
#   compiler_rev: apollo-compiler@1.30.0
#
# - graph_ref: "graph_2@dev"
#   federation_rev: v2.6.2
#   compiler_rev: apollo-compiler@1.28.0
# 
# - graph_ref: "graph_2@dev"
#   federation_rev: v2.7.0
#   compiler_rev: apollo-compiler@1.30.0
```

Matrix dimensions are expanded before compound dimensions, so the matrix values change slowest.

A variable may only be defined once across `variables`, `matrix_dimensions` and the entries of
`compound_dimensions`.

### Combining multiple compound dimensions

Each compound dimension contributes blocks of values to the expanded set of executions rather than
individual ones (as with a matrix dimension). If in the above example we found that we needed to
work with the graph name and graph variant as individual variables, we could express that using a
second compound dimension like so:

```yaml
executions:
  compound_dimensions:
    graph_ref:
      - graph_name: graph_1
        graph_variant: prod

      - graph_name: graph_2
        graph_variant: dev

    crate_revisions:
      - federation_rev: v2.6.2
        compiler_rev: apollo-compiler@1.28.0

      - federation_rev: v2.7.0
        compiler_rev: apollo-compiler@1.30.0

# Produces the following executions:
# - federation_rev: v2.6.2
#   compiler_rev: apollo-compiler@1.28.0
#   graph_name: "graph_1"
#   graph_variant: "prod"
# 
# - federation_rev: v2.6.2
#   compiler_rev: apollo-compiler@1.28.0
#   graph_name: "graph_2"
#   graph_variant: "dev"
#
# - federation_rev: v2.7.0
#   compiler_rev: apollo-compiler@1.30.0
#   graph_name: "graph_1"
#   graph_variant: "prod"
# 
# - federation_rev: v2.7.0
#   compiler_rev: apollo-compiler@1.30.0
#   graph_name: "graph_2"
#   graph_variant: "dev"
```

This produces the same number of executions as before, but now with the ability to reference graph
name and graph variant directly. Compound dimensions are ordered alphanumerically by name, so here
`crate_revisions` changes slowest.

## Unknown keys

RTF warns about any key it doesn't recognise in a Test Plan, Scenario or Environment, naming the key
and its path, rather than ignoring it. A misspelt key is otherwise easy to miss.

## Full example

The following is a minimal "kitchen sink" example of the structure of a valid `test-plan.yaml`.

```yaml
name: example
description: An example description

executions:
  name_template: "${bar}_${baz}_${a}_${b}"

  variables:
    foo: "A value for foo"

  matrix_dimensions:
    bar: [1, 2, 3]
    baz: [true, false]

  compound_dimensions:
    extra:
      - a: 4
        b: 5
      - a: 6
        b: 7

custom_providers:
  - kind: local
    relative_path: ./providers
    using:
      my_provider: my_provider.yaml

scenario:
  inline:
    name: An inline scenario
    description: A description for the inline scenario

    variable_definitions:
      - name: foo
        description: "A description for foo"

    command:
      name: my-test.sh
      kind: relative_path
      path: scripts/my-test.sh

    env_vars:
      FOO: "{{ foo }}"

environment:
  from:
    kind: local
    relative_path: environment.yaml

  overrides:
    file_providers:
      - name: my-additional-file.txt
        env_var: ADDITIONAL_FILE
        kind: inline
        content: |
          An additional file that wasn't present in the original environment.yaml
```

[0]: ./scenarios.md
[1]: ./environments.md
[2]: https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens
[3]: ./file-providers.md
[4]: https://en.wikipedia.org/wiki/Cartesian_product
[5]: ./custom-providers.md
