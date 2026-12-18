<!-- diataxis-type: howto -->

# Pausing new test runs

Pause new test runs during maintenance or an incident, then resume them afterwards. While new runs
are paused:

- Triggers from anyone other than an Admin fail with a `503 Service Unavailable` error that includes
  your reason.
- Admins can still trigger runs, for example to smoke test the Orchestrator during maintenance.
- Runs that are already queued or in progress carry on as normal.
- Every page of the [Orchestrator UI][0] shows a banner with your reason.

The pause holds until you resume, even if the Orchestrator restarts.

> **Prerequisites**
>
> - The Admin identity on the Orchestrator (see [Limits, permissions, and concepts][1])

## Pause new test runs

1. Open the [GraphQL Sandbox][2]. It's also linked from the header of the Orchestrator UI.
2. Run this mutation, with a reason that tells users why runs are paused:

   ```graphql
   mutation PauseTestRuns {
     setTriggerAcceptance(accepting: false, reason: "<reason>") {
       accepting
       reason
       changedBy
       changedAt
     }
   }
   ```

3. Check that the response has `"accepting": false`.

Runs that were queued before the pause still start. To wait for them to finish before maintenance,
watch **Current Queue State** on the Orchestrator UI's home page until nothing is queued or running.

## Check whether new test runs are paused

Anyone can run this query in the Sandbox:

```graphql
query TriggerAcceptance {
  triggerAcceptance {
    accepting
    reason
    changedBy
    changedAt
  }
}
```

`changedBy` and `changedAt` are `null` if new test runs have never been paused.

## Resume new test runs

Run the mutation with `accepting: true`:

```graphql
mutation ResumeTestRuns {
  setTriggerAcceptance(accepting: true) {
    accepting
  }
}
```

The banner disappears from the Orchestrator UI the next time each page loads.

[0]: https://api.rtf.apollographql.com/ui
[1]: ../../reference/orchestrator/limits-permissions-and-concepts.md#identities
[2]: https://api.rtf.apollographql.com/graphql
