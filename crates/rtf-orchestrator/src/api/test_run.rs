//! Cancelling in-flight runs and executions, purging any queued state.
//!
//! Admins can cancel anything, other users can only cancel runs (and their executions) that they
//! initiated or that belong to a known test plan they own. See [TestRun::check_cancel_permitted].
use crate::{
    Error, Result,
    db::{TestExecution, TestRun},
    event_loop::EventQueueState,
    state::KnownUser,
};
use sqlx::PgConnection;
use tracing::warn;
use uuid::Uuid;

pub async fn cancel_run(
    user: &KnownUser,
    run_id: Uuid,
    eq_state: &EventQueueState,
    conn: &mut PgConnection,
) -> Result<TestRun> {
    let tr = TestRun::get_by_uuid(&run_id, conn)
        .await?
        .ok_or(Error::UnknownTestRun { id: run_id })?;

    tr.check_cancel_permitted(user, conn).await?;

    warn!(%run_id, email = user.email(), "marking run as cancelled and purging queue state");
    eq_state.purge_run(tr.clone(), user.email(), conn).await?;

    Ok(tr)
}

pub async fn cancel_execution(
    user: &KnownUser,
    ex_id: Uuid,
    eq_state: &EventQueueState,
    conn: &mut PgConnection,
) -> Result<TestExecution> {
    let ex = TestExecution::get_by_uuid(&ex_id, conn)
        .await?
        .ok_or(Error::UnknownTestExecution { id: ex_id })?;

    ex.test_run(conn)
        .await?
        .check_cancel_permitted(user, conn)
        .await?;

    warn!(%ex_id, email = user.email(), "marking execution as cancelled and purging queue state");
    eq_state
        .purge_execution(ex.clone(), user.email(), conn)
        .await?;

    Ok(ex)
}
