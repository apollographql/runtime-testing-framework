<!-- diataxis-type: reference -->

# Parsing config files

The [rtf-config][0] crate provides parsers for the [three config files][1] used by RTF, along with
parsers for the [various][2] [provider][3] fragments that are used to expose the rest of the
framework to users through those config files.

The parsers for `TestPlanConfig`, `EnvironmentConfig` and `ScenarioConfig` live in the [formats][4]
module. Each exposes a similar API for how they are parsed from YAML data files, templated,
validated and executed. The shared behaviour used to do this is defined in a [set of traits][5] that
provide tree-walk based methods for traversing the nested data structures obtained from parsing user
written config files.

## Config resolution & execution

The full resolution and execution of a test plan has the following flow:

1. Load and parse the user specified `TestPlan` file with `RawTestPlanConfig::try_load`, converting
   the deprecated `variables` and `matrix` keys to `executions`. The resulting `LoadedTestPlan`
   carries warnings for the deprecated keys and for any unknown keys in the three config files.
2. Locate and load any required `Scenario` and `Environment` files defined in `from` directives as
   raw YAML. If the test plan defines overrides for either section then deep merge before parsing
   into concrete structs.
3. Check that the test plan contains all of the required variables for templating to be possible. If
   it doesn't then early exit reporting the missing variables.
4. Expand `executions` into one variable set per execution, then template and run static analysis
   checks for every execution. If any checks fail then early exit.
5. For each execution, in its own output directory:
   1. Template the test plan with the execution's variable set.
   2. Run the environment setup.
   3. Run the test scenario.
   4. Run the environment teardown.

> For each of these stages we check for any errors or inconsistencies and report all known errors to
> the user as a batch operation. Each of the config file structs provides an API for running partial
> checks and templating so that end users are able to efficiently debug and iterate on their config
> files.

[0]: https://github.com/apollographql/runtime-testing-framework/tree/main/crates/rtf-config
[1]: ./data-structures/config-files.md
[2]: ./data-structures/file-providers.md
[3]: ./data-structures/command-providers.md
[4]: https://github.com/apollographql/runtime-testing-framework/tree/main/crates/rtf-config/src/formats
[5]: ./config-traits.md
