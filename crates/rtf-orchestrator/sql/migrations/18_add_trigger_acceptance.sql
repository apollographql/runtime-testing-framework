-- Append-only log of admins pausing and resuming new trigger requests. The
-- latest row is the current state, and an empty table means triggers are
-- accepted.
CREATE TABLE IF NOT EXISTS trigger_acceptance_change (
    id SERIAL PRIMARY KEY,
    accepting BOOLEAN NOT NULL,
    reason TEXT,
    changed_by TEXT NOT NULL,
    changed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
