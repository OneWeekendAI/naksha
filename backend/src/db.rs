//! Postgres connection and migrations.
//!
//! Migrations are `include_str!`d rather than read from disk: the same binary runs as the
//! Cloud Run service and as the Cloud Run job, and neither should depend on files sitting
//! next to it. Adding a migration means adding a file and one line to MIGRATIONS.
//!
//! Idempotence comes from the `schema_migrations` ledger, not from inspecting the catalogue.
//! The SQLite version guarded ALTERs with `PRAGMA table_info` because `CREATE TABLE IF NOT
//! EXISTS` silently no-ops on an existing table and new columns never appeared — a ledger
//! removes the whole class of problem.

use anyhow::{Context, Result};
use sqlx::{PgPool, Row, postgres::PgPoolOptions};

const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_init", include_str!("../migrations/0001_init.sql")),
    ("0002_runs", include_str!("../migrations/0002_runs.sql")),
    ("0003_adoptions", include_str!("../migrations/0003_adoptions.sql")),
];

pub async fn connect() -> Result<PgPool> {
    let url = std::env::var("DATABASE_URL").context("DATABASE_URL not set")?;
    let pool = PgPoolOptions::new()
        .max_connections(std::env::var("DATABASE_MAX_CONNECTIONS").ok().and_then(|v| v.parse().ok()).unwrap_or(5))
        .connect(&url)
        .await
        .context("failed to connect to Postgres")?;
    migrate(&pool).await?;
    Ok(pool)
}

pub async fn migrate(db: &PgPool) -> Result<()> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           version    TEXT PRIMARY KEY,
           applied_at TEXT NOT NULL
         )",
    )
    .execute(db)
    .await
    .context("failed to create schema_migrations")?;

    let applied: Vec<String> = sqlx::query("SELECT version FROM schema_migrations")
        .fetch_all(db)
        .await?
        .iter()
        .map(|r| r.get::<String, _>("version"))
        .collect();

    for (version, sql) in MIGRATIONS {
        if applied.iter().any(|v| v == version) {
            continue;
        }
        // Each migration is one transaction: a half-applied migration would leave the
        // ledger lying about the schema.
        let mut tx = db.begin().await?;
        sqlx::raw_sql(sql).execute(&mut *tx).await.with_context(|| format!("migration {version} failed"))?;
        sqlx::query("INSERT INTO schema_migrations (version, applied_at) VALUES ($1, $2)")
            .bind(version)
            .bind(chrono::Utc::now().to_rfc3339())
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        println!("migrated: {version}");
    }
    Ok(())
}
