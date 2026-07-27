use anyhow::anyhow;
use chrono::Utc;
use serde_json::Value;
use sqlx::Row;
use uuid::Uuid;

/* ------------------------------------------------------------------ *
 * propose → react → lock, extracted.
 *
 * Every human checkpoint in Naksha has the same shape: an agent proposes
 * something, the user reacts (prose feedback, and sometimes rejecting
 * individual items), a new REVISION is written rather than overwriting the
 * last, and approving stamps locked_at so nothing underneath can shift.
 *
 * This module owns the storage mechanics of that rhythm. It deliberately
 * does NOT own regeneration — what to send the model differs per stage, and
 * forcing that through one interface would obscure more than it shares.
 *
 * Table and column names come from 'static descriptors defined in code, so
 * interpolating them into SQL carries no injection risk. Values are always
 * bound.
 * ------------------------------------------------------------------ */

pub struct GateTable {
    pub table: &'static str,
    /// Column holding the proposal JSON ("plan", "brief", "content").
    pub content_col: &'static str,
    /// Whether the table has a `dismissed` column (rejected individual items).
    pub has_dismissed: bool,
    /// Optional discriminator so several gates can share one table,
    /// e.g. ("phase", "foundation").
    pub scope: Option<(&'static str, &'static str)>,
    /// Used in error messages: "plan is locked", "research is approved and locked".
    pub noun: &'static str,
}

pub const PLAN: GateTable = GateTable {
    table: "plans",
    content_col: "plan",
    has_dismissed: false,
    scope: None,
    noun: "plan",
};

pub const RESEARCH: GateTable = GateTable {
    table: "research_briefs",
    content_col: "brief",
    has_dismissed: true,
    scope: None,
    noun: "research",
};

pub const FOUNDATION: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "foundation")),
    noun: "foundation",
};

pub const MARKET: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "market")),
    noun: "market",
};

pub const PRODUCT: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "product")),
    noun: "product",
};

pub const BUILD: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "build")),
    noun: "build",
};

pub const GO_TO_MARKET: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "go_to_market")),
    noun: "go-to-market",
};

pub const VERDICT: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "verdict")),
    noun: "verdict",
};

pub const HANDOFF: GateTable = GateTable {
    table: "phase_gates",
    content_col: "content",
    has_dismissed: true,
    scope: Some(("phase", "handoff")),
    noun: "handoff",
};

/// One stored revision of a proposal.
pub struct Revision {
    pub revision: i64,
    pub content: Value,
    pub feedback: Option<String>,
    pub dismissed: Vec<String>,
    pub created_at: String,
    pub locked_at: Option<String>,
}

impl GateTable {
    /// `WHERE project_id = $n` plus the scope discriminator when present. Postgres
    /// placeholders are positional by number rather than by order of appearance, so
    /// every caller that composes this fragment has to say which number it starts at.
    /// The scope value is a compile-time const from the GateTable descriptor, not user
    /// input, which is why it is interpolated rather than bound.
    fn where_clause(&self, n: usize) -> String {
        match self.scope {
            Some((col, val)) => format!("project_id = ${n} AND {col} = '{val}'"),
            None => format!("project_id = ${n}"),
        }
    }

    fn dismissed_col(&self) -> &str {
        if self.has_dismissed { ", dismissed" } else { "" }
    }

    pub async fn history(&self, db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<Vec<Revision>> {
        let sql = format!(
            "SELECT revision, {content}, feedback, created_at, locked_at{dis} FROM {table}
             WHERE {where_} ORDER BY revision",
            content = self.content_col,
            dis = self.dismissed_col(),
            table = self.table,
            where_ = self.where_clause(1),
        );
        let rows = sqlx::query(&sql).bind(project_id).fetch_all(db).await?;

        let mut out = Vec::new();
        for r in &rows {
            let dismissed: Vec<String> = if self.has_dismissed {
                r.get::<Option<String>, _>("dismissed")
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            out.push(Revision {
                revision: r.get("revision"),
                content: serde_json::from_str(&r.get::<String, _>(self.content_col))?,
                feedback: r.get("feedback"),
                dismissed,
                created_at: r.get("created_at"),
                locked_at: r.get("locked_at"),
            });
        }
        Ok(out)
    }

    pub async fn is_locked(&self, db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<bool> {
        let sql = format!(
            "SELECT 1 FROM {table} WHERE {where_} AND locked_at IS NOT NULL LIMIT 1",
            table = self.table,
            where_ = self.where_clause(1),
        );
        Ok(sqlx::query(&sql).bind(project_id).fetch_optional(db).await?.is_some())
    }

    /// Refuse a mutation that would move ground already approved. `action` completes
    /// the sentence "…; {action} would change …".
    pub async fn ensure_unlocked(
        &self,
        db: &sqlx::PgPool,
        project_id: &str,
        action: &str,
    ) -> anyhow::Result<()> {
        if self.is_locked(db, project_id).await? {
            return Err(anyhow!(
                "{noun} is approved and locked; {action} would change the evidence base the blueprint is built on",
                noun = self.noun,
            ));
        }
        Ok(())
    }

    pub async fn next_revision(&self, db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<i64> {
        let sql = format!(
            "SELECT COALESCE(MAX(revision), 0) AS r FROM {table} WHERE {where_}",
            table = self.table,
            where_ = self.where_clause(1),
        );
        let row = sqlx::query(&sql).bind(project_id).fetch_one(db).await?;
        Ok(row.get::<i64, _>("r") + 1)
    }

    /// Insert a new revision. `dismissed` is ignored for tables without the column.
    pub async fn insert(
        &self,
        db: &sqlx::PgPool,
        project_id: &str,
        revision: i64,
        content: &Value,
        dismissed: &[String],
    ) -> anyhow::Result<()> {
        // Five fixed columns, then the two optional ones take the next numbers in bind order.
        let mut n = 5;
        let (dis_col, dis_ph) = if self.has_dismissed {
            n += 1;
            (", dismissed".to_string(), format!(", ${n}"))
        } else {
            (String::new(), String::new())
        };
        let (scope_col, scope_ph, scope_val) = match self.scope {
            Some((col, val)) => {
                n += 1;
                (format!(", {col}"), format!(", ${n}"), Some(val))
            }
            None => (String::new(), String::new(), None),
        };

        let sql = format!(
            "INSERT INTO {table} (id, project_id, revision, {content_col}, created_at{dis_col}{scope_col})
             VALUES ($1, $2, $3, $4, $5{dis_ph}{scope_ph})",
            table = self.table,
            content_col = self.content_col,
        );
        let mut q = sqlx::query(&sql)
            .bind(Uuid::new_v4().to_string())
            .bind(project_id)
            .bind(revision)
            .bind(content.to_string())
            .bind(Utc::now().to_rfc3339());
        if self.has_dismissed {
            q = q.bind(serde_json::to_string(dismissed)?);
        }
        if let Some(val) = scope_val {
            q = q.bind(val);
        }
        q.execute(db).await?;
        Ok(())
    }

    /// Stamp the user's reaction onto the revision it corrected — not onto the new
    /// one — so each revision records what was wrong with it. `plans` has always
    /// recorded feedback this way; tables with a `dismissed` column also get the
    /// list of items that were rejected.
    pub async fn attach_reaction(
        &self,
        db: &sqlx::PgPool,
        project_id: &str,
        revision: i64,
        feedback: &str,
        dismissed: &[String],
    ) -> anyhow::Result<()> {
        // Bind order is feedback, [dismissed], project_id, revision — so the WHERE clause
        // starts after however many SET placeholders there are.
        let (set, n) =
            if self.has_dismissed { ("feedback = $1, dismissed = $2", 2) } else { ("feedback = $1", 1) };
        let sql = format!(
            "UPDATE {table} SET {set} WHERE {where_} AND revision = ${rev}",
            table = self.table,
            where_ = self.where_clause(n + 1),
            rev = n + 2,
        );
        let mut q = sqlx::query(&sql).bind(feedback);
        if self.has_dismissed {
            q = q.bind(serde_json::to_string(dismissed)?);
        }
        q.bind(project_id).bind(revision).execute(db).await?;
        Ok(())
    }

    /// Lock the latest revision. Errors if there is nothing to lock or it is already
    /// locked, so a double-approve is refused rather than silently succeeding.
    pub async fn lock(&self, db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<String> {
        let now = Utc::now().to_rfc3339();
        let sql = format!(
            "UPDATE {table} SET locked_at = $1 WHERE {where_} AND locked_at IS NULL
             AND revision = (SELECT MAX(revision) FROM {table} WHERE {where_})",
            table = self.table,
            // Postgres lets one placeholder appear twice, so project_id is bound once
            // even though the fragment is interpolated into both the outer WHERE and
            // the subquery. SQLite needed two binds for the same value.
            where_ = self.where_clause(2),
        );
        let res = sqlx::query(&sql).bind(&now).bind(project_id).execute(db).await?;
        if res.rows_affected() == 0 {
            return Err(anyhow!(
                "nothing to approve: no {noun} found, or it is already locked",
                noun = self.noun
            ));
        }
        Ok(now)
    }
}

/// Postgres placeholder numbering for the composed SQL above is computed, not literal:
/// the WHERE fragment's `$n` depends on how many SET/VALUES placeholders precede it, and
/// that count varies with `has_dismissed` and `scope`. A wrong number is not a compile
/// error — sqlx builds these strings at runtime — so each descriptor shape is exercised
/// against a real database here.
///
/// Requires DATABASE_URL; skips (rather than fails) without one, so `cargo test` on a
/// machine with no Postgres stays green.
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn pool() -> Option<sqlx::PgPool> {
        let url = std::env::var("DATABASE_URL").ok()?;
        sqlx::postgres::PgPoolOptions::new().max_connections(2).connect(&url).await.ok()
    }

    /// Every gate shape: PLAN (neither), RESEARCH (dismissed only),
    /// FOUNDATION (dismissed + scope, sharing phase_gates with five other gates).
    async fn round_trip(db: &sqlx::PgPool, gate: &GateTable, project_id: &str) {
        let noun = gate.noun;
        assert_eq!(gate.next_revision(db, project_id).await.unwrap(), 1, "{noun}: first revision");

        gate.insert(db, project_id, 1, &json!({"v": 1}), &["rejected item".into()]).await.unwrap();
        assert_eq!(gate.next_revision(db, project_id).await.unwrap(), 2, "{noun}: after insert");
        assert!(!gate.is_locked(db, project_id).await.unwrap(), "{noun}: not locked yet");

        // The reaction lands on the revision it corrected, not on the new one.
        gate.attach_reaction(db, project_id, 1, "wrong currency", &["rejected item".into()]).await.unwrap();
        gate.insert(db, project_id, 2, &json!({"v": 2}), &[]).await.unwrap();

        let hist = gate.history(db, project_id).await.unwrap();
        assert_eq!(hist.len(), 2, "{noun}: two revisions");
        assert_eq!(hist[0].feedback.as_deref(), Some("wrong currency"), "{noun}: feedback on rev 1");
        assert_eq!(hist[1].feedback, None, "{noun}: rev 2 unreacted");
        assert_eq!(hist[1].content, json!({"v": 2}), "{noun}: content round-trips");
        if gate.has_dismissed {
            assert_eq!(hist[0].dismissed, vec!["rejected item".to_string()], "{noun}: dismissed stored");
        }

        // lock() reuses one placeholder in both the WHERE and the MAX() subquery.
        gate.lock(db, project_id).await.unwrap();
        assert!(gate.is_locked(db, project_id).await.unwrap(), "{noun}: locked");
        assert!(gate.lock(db, project_id).await.is_err(), "{noun}: double-approve refused");
        assert!(gate.ensure_unlocked(db, project_id, "editing").await.is_err(), "{noun}: guard fires");
    }

    #[tokio::test]
    async fn gate_shapes_round_trip_on_postgres() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let project_id = format!("test-{}", Uuid::new_v4());
        sqlx::query("INSERT INTO projects (id, created_at, form) VALUES ($1, $2, '{}')")
            .bind(&project_id)
            .bind(Utc::now().to_rfc3339())
            .execute(&db)
            .await
            .unwrap();

        round_trip(&db, &PLAN, &project_id).await;
        round_trip(&db, &RESEARCH, &project_id).await;
        round_trip(&db, &FOUNDATION, &project_id).await;

        // Scoped gates share one table: locking foundation must leave market alone.
        assert!(!MARKET.is_locked(&db, &project_id).await.unwrap(), "scope discriminator leaked");
        round_trip(&db, &MARKET, &project_id).await;

        for t in ["phase_gates", "research_briefs", "plans", "projects"] {
            let col = if t == "projects" { "id" } else { "project_id" };
            sqlx::query(&format!("DELETE FROM {t} WHERE {col} = $1")).bind(&project_id).execute(&db).await.unwrap();
        }
    }
}
