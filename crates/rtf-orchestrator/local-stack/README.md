# rtf-orchestrator local stack

Runs the orchestrator on a local `kind-rtf-mgmt` cluster via Tilt. PostgreSQL is deployed directly
into the cluster — no external database required.

## Prerequisites

Docker, plus `kind`, `kubectl`, `helm` and `tilt`. The latter are pinned in `.config/mise/mise.toml`
to the versions CI uses; install them with:

```bash
mise install
```

## Steps

### 1. Create clusters

From `crates/rtf-orchestrator/`:

```bash
make cluster-setup
```

Creates `kind-rtf-mgmt` and `kind-rtf-workload`. Safe to re-run — skips existing clusters.

### 2. Start the stack

```bash
make cluster-up
```

Tilt will:

1. Deploy PostgreSQL into the cluster
2. Build the orchestrator image (first run compiles all of Rust — this takes a few minutes)
3. Deploy the orchestrator via Helm, wired to the local postgres service
4. Forward ports `8035` (orchestrator) and `5432` (postgres) to localhost

Open the Tilt UI at `http://localhost:10350` to monitor resource health.

### 3. Wait for healthy

In the Tilt UI (or terminal output), wait until both `postgres` and `rtf-orchestrator` show green.
The orchestrator readiness probe hits `/health` every 5 seconds.

### 4. Verify

```bash
curl http://localhost:8035/health
```

This only confirms the service is up and connects to the database.

To run the full integration test suite against this stack (from `crates/rtf-orchestrator/`):

```bash
make integration-tests
```

To run the integration test and the db tests, run:

```bash
make test-all
```

### 5. Tear down

Stop Tilt with `Ctrl-C`, then:

```bash
make cluster-teardown
```

Deletes both kind clusters.
