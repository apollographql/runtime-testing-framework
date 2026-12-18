//! Whether the Orchestrator is accepting new trigger requests.
use crate::db::Result;
use jiff::Timestamp;
use sqlx::PgConnection;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerAcceptance {
    pub accepting: bool,
    pub reason: Option<String>,
    /// `None` until the state has been set for the first time.
    pub changed_by: Option<String>,
    /// `None` until the state has been set for the first time.
    pub changed_at: Option<Timestamp>,
}

// No recorded change means triggers have never been paused.
impl Default for TriggerAcceptance {
    fn default() -> Self {
        Self {
            accepting: true,
            reason: None,
            changed_by: None,
            changed_at: None,
        }
    }
}

impl TriggerAcceptance {
    pub async fn current(conn: &mut PgConnection) -> Result<Self> {
        // Ordered by id rather than changed_at: rows written in one transaction share a now().
        let row: Option<Row> = sqlx::query_as(
            "SELECT accepting, reason, changed_by, changed_at
             FROM trigger_acceptance_change
             ORDER BY id DESC
             LIMIT 1;",
        )
        .fetch_optional(conn)
        .await?;

        Ok(row.map(Into::into).unwrap_or_default())
    }

    pub async fn set(
        accepting: bool,
        reason: Option<String>,
        changed_by: &str,
        conn: &mut PgConnection,
    ) -> Result<Self> {
        let row: Row = sqlx::query_as(
            "INSERT INTO trigger_acceptance_change (accepting, reason, changed_by)
             VALUES ($1, $2, $3)
             RETURNING accepting, reason, changed_by, changed_at;",
        )
        .bind(accepting)
        .bind(reason)
        .bind(changed_by)
        .fetch_one(conn)
        .await?;

        Ok(row.into())
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    accepting: bool,
    reason: Option<String>,
    changed_by: String,
    changed_at: jiff_sqlx::Timestamp,
}

impl From<Row> for TriggerAcceptance {
    fn from(row: Row) -> Self {
        Self {
            accepting: row.accepting,
            reason: row.reason,
            changed_by: Some(row.changed_by),
            changed_at: Some(row.changed_at.to_jiff()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conn;
    use sqlx::{Connection, Postgres, Transaction};

    /// A transaction that is never committed, so these tests can't pause triggers for others.
    /// REPEATABLE READ hides rows that other tests commit meanwhile, which would otherwise become
    /// the latest change.
    async fn isolated_tx(conn: &mut PgConnection) -> Result<Transaction<'_, Postgres>> {
        let mut tx = conn.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ;")
            .execute(&mut *tx)
            .await?;

        Ok(tx)
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn current_defaults_to_accepting_when_empty() -> Result<()> {
        let c = conn!();
        let mut tx = isolated_tx(c).await?;
        sqlx::query("DELETE FROM trigger_acceptance_change;")
            .execute(&mut *tx)
            .await?;

        assert_eq!(
            TriggerAcceptance::current(&mut tx).await?,
            TriggerAcceptance::default()
        );

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn current_returns_what_set_stored() -> Result<()> {
        let c = conn!();
        let mut tx = isolated_tx(c).await?;

        let set = TriggerAcceptance::set(
            false,
            Some("maintenance".into()),
            "admin@example.com",
            &mut tx,
        )
        .await?;

        assert!(!set.accepting);
        assert_eq!(set.reason.as_deref(), Some("maintenance"));
        assert_eq!(set.changed_by.as_deref(), Some("admin@example.com"));
        assert!(set.changed_at.is_some());
        assert_eq!(TriggerAcceptance::current(&mut tx).await?, set);

        Ok(())
    }

    #[cfg_attr(not(feature = "db_tests"), ignore)]
    #[tokio::test]
    async fn current_returns_the_latest_change() -> Result<()> {
        let c = conn!();
        let mut tx = isolated_tx(c).await?;

        TriggerAcceptance::set(false, Some("incident".into()), "a@example.com", &mut tx).await?;
        let latest = TriggerAcceptance::set(true, None, "b@example.com", &mut tx).await?;

        assert_eq!(TriggerAcceptance::current(&mut tx).await?, latest);

        Ok(())
    }
}
