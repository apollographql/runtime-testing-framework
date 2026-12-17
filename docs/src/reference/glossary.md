<!-- diataxis-type: reference -->

# Glossary

## Automation User

The identity used by a CI workflow that triggers Known Test Plans on the RTF Orchestrator Service
using the Orchestrator GitHub Action. Test Runs triggered by an Automation User are attributed to,
and rate limited per, the GitHub repository that triggered them.

## Compound Dimension

A named group of entries in a Test Plan's `executions.compound_dimensions`, where each entry sets
several Variables together. Each entry is combined with every other dimension to form the Test
Plan's Variable Sets.

## Custom Provider Declaration

A YAML snippet within an RTF configuration file (Test Plan, Environment or Scenario) that specifies
where to load Custom Provider Definitions from. This maps Custom Provider Definitions to the name
used to reference them in a Custom Provider. An RTF configuration file can only use Custom Providers
defined in its Custom Provider Declaration.

## Custom Provider Definition

An RTF YAML file for specifying a reusable Custom Provider. A Custom Provider Definition specifies
the Variables, File Providers and Command required to produce one or more files from the arguments
supplied to a Custom Provider. Custom Provider Definitions support Templating using arguments from
the invoking Custom Provider.

## Dedicated Cluster

A Kubernetes cluster claimed by a single Test Run of a Known Test Plan for its whole duration, so
that no other Test Runs share its nodes. Dedicated Clusters are only available in Workload Pools
that support them.

## Environment

An RTF configuration file for specifying how to set up and tear down the services and infrastructure
under test using Command and File providers. Like all RTF configuration files, Environment
configurations support Templating using Variables from the Test Plan.

## Execution

One run of a Test Plan's Scenario against its Environment, with one Variable Set. Each Execution
writes its output to its own directory, named by the Test Plan's Name Template. On the RTF
Orchestrator Service an Execution is recorded as a Test Execution.

## Known Test Plan

A Test Plan in GitHub that's registered with the RTF Orchestrator Service. A Known Test Plan has a
UUID and a unique name, and stores settings for who can trigger it and where it runs. Known Test
Plans are read from GitHub each time they're triggered.

## Matrix Dimension

A Variable in a Test Plan's `executions.matrix_dimensions` with a list of values. Each combination
of one value from every Matrix Dimension is a separate Variable Set.

## Name Template

The template in a Test Plan's `executions.name_template` that names each Execution and its output
directory, using `${variable}` substitution. Executions are named `execution_<n>` when it isn't set.

## Provider

A self contained piece of functionality within RTF that can provide file content for use in
executing commands found in a Scenario or Environment configuration. Providers are declared as part
of RTF configuration files by specifying their kind and the parameters needed to run them.

### Command Provider

A Provider that defines an executable command along with environment variables and a set of attached
File Providers whose content will be made available to the command when it is run. The purpose of
each of the Scenario and Environment configuration files is to parameterise, resolve and run one or
more Command Providers.

### Custom Provider

A Provider that uses a Custom Provider Definition to execute a Command to produce one or more files.
Custom Providers generate file(s) using the arguments provided.

### File Provider

A Provider that will write out one or more files into a Test Plan's output directory when resolved.
File Providers range from being completely general purpose (e.g. pulling an arbitrary file from
GitHub) to generating data specific to the Test Plan being resolved (e.g. generating valid GraphQL
operations to run against the supergraph under test).

## Registered Variables

A named set of Trigger Variables stored against a Known Test Plan on the RTF Orchestrator Service.
Registered Variables can be used as the starting point for a Test Run, from the Orchestrator UI or
with `--registered-vars`, so that common variable configurations don't need to be recreated by hand.

## RTF

May refer to either the Runtime Testing Framework as a whole or the `rtf` CLI which is used to
resolve and run Test Plans.

## RTF Orchestrator Service

A server-side system that receives Test Plans over HTTP, manages their execution in a provisioned
Kubernetes cluster asynchronously, and reports results back to callers via status endpoints. The RTF
Orchestrator Service is complementary to the RTF CLI rather than a replacement for it: the CLI runs
Test Plans locally, while the Orchestrator runs them remotely and at scale. Often shortened to "the
Orchestrator" after first use.

## Scenario

An RTF configuration file for specifying how to run a test against services spun up by an
Environment configuration using Command and File providers. Like all RTF configuration files,
Scenario configurations support Templating using Variables from the Test Plan.

## Templating

The use of template strings within RTF configuration files for declaring how users of that
configuration file may specify how to set Provider parameters and Command Provider environment
variables. Template strings are denoted with opening and closing double braces surrounding the name
of the Variable to inject with a single space at either side: `"{{ my_variable }}"`

## Test Execution

The RTF Orchestrator Service's record of an Execution, run as part of a Test Run. A Test Run
comprises one Test Execution per Variable Set of its Test Plan, each provisioned and run
independently. A Test Execution progresses through the same lifecycle statuses as its parent Test
Run.

## Test Plan

The main RTF configuration file that defines a runnable test by combining a Scenario configuration
with the Environment configuration it should be executed against. Its `executions` key defines the
Variables used to template them and the Executions to run, and Variables can also be given
dynamically through command line arguments to the RTF CLI.

## Test Run

The RTF Orchestrator Service's record of a single submission of a Test Plan for remote execution,
created from a Trigger Payload. A Test Run comprises one or more Test Executions — one per Variable
Set of the Test Plan — and progresses through a lifecycle of statuses: `INITIALISING`, `RESOLVING`,
`PROVISIONING`, `ENVIRONMENT_READY`, `RUNNING`, and a terminal status of `SUCCESSFUL`, `FAILED`,
`UNRUNNABLE`, or `CANCELLED`.

## Test Run Summary

The JSON object returned by the RTF Orchestrator Service's trigger and status endpoints, describing
the current status of a Test Run and each of its Test Executions.

## Trigger Payload

A JSON representation of a fully resolved Test Plan, produced by `rtf remote prepare`. It bundles
the inline Test Plan (as generated by `rtf template`) together with the contents of any local files
referenced by its File Providers, so the RTF Orchestrator Service — which has no filesystem access
to the machine the Test Plan was prepared on — has everything it needs to run it. Submitted to the
Orchestrator via `POST /test-run/trigger`.

## Trigger Variables

The Variables of a Test Plan that can be overridden when triggering a Test Run on the RTF
Orchestrator Service, for example from the Orchestrator UI or with `--var`.

## Variable Set

One combination of values from a Test Plan's `executions`: all of its `variables`, one value from
each Matrix Dimension and one entry from each Compound Dimension. Each Variable Set is one
Execution.

## Variables

Templating Variables are declared within the Scenario and Environment configuration files and have
their values defined within the `executions` key of the Test Plan referencing those configuration
files, or with `--var` and `--vars`.

## Workload Pool

A named group of Kubernetes clusters that the RTF Orchestrator Service runs Test Executions on. Each
Workload Pool has its own capacity, rate limits, and workload settings. Test Runs use the default
pool unless their Known Test Plan is pinned to another one.
