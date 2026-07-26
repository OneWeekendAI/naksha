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
    /// `WHERE project_id = ?` plus the scope discriminator when present.
    fn where_clause(&self) -> String {
        match self.scope {
            Some((col, val)) => format!("project_id = ? AND {col} = '{val}'"),
            None => "project_id = ?".to_string(),
        }
    }

    fn dismissed_col(&self) -> &str {
        if self.has_dismissed { ", dismissed" } else { "" }
    }

    pub async fn history(&self, db: &sqlx::SqlitePool, project_id: &str) -> anyhow::Result<Vec<Revision>> {
        let sql = format!(
            "SELECT revision, {content}, feedback, created_at, locked_at{dis} FROM {table}
             WHERE {where_} ORDER BY revision",
            content = self.content_col,
            dis = self.dismissed_col(),
            table = self.table,
            where_ = self.where_clause(),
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

    pub async fn is_locked(&self, db: &sqlx::SqlitePool, project_id: &str) -> anyhow::Result<bool> {
        let sql = format!(
            "SELECT 1 FROM {table} WHERE {where_} AND locked_at IS NOT NULL LIMIT 1",
            table = self.table,
            where_ = self.where_clause(),
        );
        Ok(sqlx::query(&sql).bind(project_id).fetch_optional(db).await?.is_some())
    }

    /// Refuse a mutation that would move ground already approved. `action` completes
    /// the sentence "…; {action} would change …".
    pub async fn ensure_unlocked(
        &self,
        db: &sqlx::SqlitePool,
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

    pub async fn next_revision(&self, db: &sqlx::SqlitePool, project_id: &str) -> anyhow::Result<i64> {
        let sql = format!(
            "SELECT COALESCE(MAX(revision), 0) AS r FROM {table} WHERE {where_}",
            table = self.table,
            where_ = self.where_clause(),
        );
        let row = sqlx::query(&sql).bind(project_id).fetch_one(db).await?;
        Ok(row.get::<i64, _>("r") + 1)
    }

    /// Insert a new revision. `dismissed` is ignored for tables without the column.
    pub async fn insert(
        &self,
        db: &sqlx::SqlitePool,
        project_id: &str,
        revision: i64,
        content: &Value,
        dismissed: &[String],
    ) -> anyhow::Result<()> {
        let (scope_col, scope_ph, scope_val) = match self.scope {
            Some((col, val)) => (format!(", {col}"), ", ?".to_string(), Some(val)),
            None => (String::new(), String::new(), None),
        };
        let (dis_col, dis_ph) = if self.has_dismissed { (", dismissed", ", ?") } else { ("", "") };

        let sql = format!(
            "INSERT INTO {table} (id, project_id, revision, {content_col}, created_at{dis_col}{scope_col})
             VALUES (?, ?, ?, ?, ?{dis_ph}{scope_ph})",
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
        db: &sqlx::SqlitePool,
        project_id: &str,
        revision: i64,
        feedback: &str,
        dismissed: &[String],
    ) -> anyhow::Result<()> {
        let set = if self.has_dismissed { "feedback = ?, dismissed = ?" } else { "feedback = ?" };
        let sql = format!(
            "UPDATE {table} SET {set} WHERE {where_} AND revision = ?",
            table = self.table,
            where_ = self.where_clause(),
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
    pub async fn lock(&self, db: &sqlx::SqlitePool, project_id: &str) -> anyhow::Result<String> {
        let now = Utc::now().to_rfc3339();
        let sql = format!(
            "UPDATE {table} SET locked_at = ? WHERE {where_} AND locked_at IS NULL
             AND revision = (SELECT MAX(revision) FROM {table} WHERE {where_})",
            table = self.table,
            where_ = self.where_clause(),
        );
        let res = sqlx::query(&sql)
            .bind(&now)
            .bind(project_id)
            .bind(project_id)
            .execute(db)
            .await?;
        if res.rows_affected() == 0 {
            return Err(anyhow!(
                "nothing to approve: no {noun} found, or it is already locked",
                noun = self.noun
            ));
        }
        Ok(now)
    }
}
