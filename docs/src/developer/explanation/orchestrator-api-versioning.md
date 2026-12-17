<!-- diataxis-type: explanation -->

# Orchestrator API versioning

The `rtf` CLI, the Orchestrator UI and the toolbox are all released separately from the
[RTF Orchestrator Service][0], and CLI users only upgrade when they reinstall. The Orchestrator
therefore can't assume its clients understand its current API. API versioning gives it a way to turn
away clients that are too old to work with it, and to warn clients that are falling behind.

## How it works

Every client request carries an `x-rtf-api-version` header with the client's `API_VERSION`, from
`rtf-orchestrator-shared`. Clients built before versioning send no header, and the Orchestrator
treats them as version 0. That's why `API_VERSION` starts at 1.

The Orchestrator compares the version with `MIN_SUPPORTED_API_VERSION`:

| Client version                             | Response                                                           |
| ------------------------------------------ | ------------------------------------------------------------------ |
| Not a number                               | `400`                                                              |
| Below `MIN_SUPPORTED_API_VERSION`          | `426 Upgrade Required`, with a message telling the user to upgrade |
| Below the Orchestrator's own `API_VERSION` | Handled as normal, with an `x-rtf-api-deprecated` header           |
| Otherwise                                  | Handled as normal                                                  |

`GET /health` and the Sandbox page at `GET /graphql` aren't checked, because neither is called by an
RTF client.

Clients show the message from a `426` response, so the Orchestrator can change its upgrade guidance
without a client release. A client that sees `x-rtf-api-deprecated` logs its own warning once, so
that commands which poll the Orchestrator don't repeat it on every response.

A client's warning is easy to miss, for example in CI logs, so the Orchestrator also records a
warning on any Test Run triggered by a deprecated client. It shows wherever the run's status does,
including the Orchestrator UI.

## Making a breaking change

Bump `API_VERSION` only for changes that break existing clients. Prefer additive changes, and use
`@deprecated` for GraphQL fields, so that bumps stay rare.

When you do make a breaking change:

1. Bump `API_VERSION`. Clients still on the old version keep working but now get the deprecation
   warning, which gives users time to upgrade. For this to hold, the Orchestrator must keep
   accepting what those clients send until the next step, for example by converting old payload
   shapes when they are deserialised.
2. Once users have had time to upgrade, raise `MIN_SUPPORTED_API_VERSION` in `rtf-orchestrator`.
   Clients below it are then rejected with a `426`, and the conversions for them can be removed.

## Version history

| Version | Change                                                                                |
| ------- | ------------------------------------------------------------------------------------- |
| 0       | Clients from before versioning, which send no header                                  |
| 1       | Adds the `x-rtf-api-version` header                                                   |
| 2       | Test plans in prepared payloads use `executions` in place of `variables` and `matrix` |

[0]: ../../reference/glossary.md#rtf-orchestrator-service
