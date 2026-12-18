<!-- diataxis-type: howto -->

# How to add an Orchestrator GraphQL operation

Add a GraphQL query or mutation to the Orchestrator, and call it from any client that uses
`OrchestratorHttp`, such as the Orchestrator UI or the `rtf` CLI.

Client operations are checked against the Orchestrator's schema when they're compiled. If an
operation doesn't match the schema, the build fails.

## Add the field to the Orchestrator

1. Add a resolver to `QueryRoot` in `crates/rtf-orchestrator/src/graphql/query_root.rs`, or to
   `MutationRoot` in `crates/rtf-orchestrator/src/graphql/mutation_root.rs`.
2. If only Admins can use the field, add `#[graphql(guard = "AdminGuard")]` to it. Other callers get
   an error with the `FORBIDDEN` code.
3. Regenerate the checked-in schema:

   ```bash
   cargo run -p rtf-orchestrator --example export-schema
   ```

   The `checked_in_schema_is_up_to_date` test fails until you do.

## Write the client operation

1. Add the operation to `crates/rtf-orchestrator-shared/resources/queries/`, in a file named after
   it in snake case. For example, `current_trigger_acceptance.graphql` contains:

   ```graphql
   query CurrentTriggerAcceptance {
     triggerAcceptance {
       accepting
       reason
       changedBy
       changedAt
     }
   }
   ```

2. Derive the operation's types in `crates/rtf-orchestrator-shared/src/graphql.rs`. The struct's
   name must match the operation's name:

   ```rust
   #[derive(GraphQLQuery)]
   #[graphql(
       schema_path = "../rtf-orchestrator/resources/schema.graphql",
       query_path = "resources/queries/current_trigger_acceptance.graphql",
       response_derives = "Debug, Clone, PartialEq, Eq"
   )]
   pub struct CurrentTriggerAcceptance;
   ```

   This generates a `current_trigger_acceptance` module with the operation's `Variables` and
   `ResponseData` types. Custom scalars need a type of the same name in scope: `DateTime` is already
   defined as `jiff::Timestamp`.

3. Add a unit test that parses a sample response into `ResponseData`, so custom scalars and field
   names are checked.

## Call the operation

Call `OrchestratorHttp::graphql` with the operation's variables:

```rust
let data = http
    .graphql::<CurrentTriggerAcceptance>(current_trigger_acceptance::Variables)
    .await?;
```

Any GraphQL error in the response fails the call with `GraphQlError::Errors`, even if the response
also has data.
