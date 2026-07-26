mod collector;
mod cost;
mod embedder;
mod gate;
mod llm;
mod research;
mod sections;

use anyhow::Context;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Row, sqlite::SqlitePoolOptions};
use std::sync::Arc;
use uuid::Uuid;

struct AppState {
    db: sqlx::SqlitePool,
    llm: llm::DeepSeek,
}

// Anyhow errors → 500 with the message in the body, so failures are debuggable from the UI.
struct AppError(anyhow::Error);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        eprintln!("error: {:#}", self.0);
        (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": self.0.to_string() }))).into_response()
    }
}

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}

type Result<T> = std::result::Result<T, AppError>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let _ = dotenvy::from_path(format!("{root}/.env"));
    let api_key = std::env::var("DEEPSEEK_API_KEY").context("DEEPSEEK_API_KEY not set")?;

    let db = SqlitePoolOptions::new()
        .connect(&format!("sqlite:{root}/backend/data/naksha.db?mode=rwc"))
        .await?;
    sqlx::raw_sql(include_str!("schema.sql")).execute(&db).await?;
    migrate(&db).await?;

    let state = Arc::new(AppState { db, llm: llm::DeepSeek::new(api_key) });

    let app = Router::new()
        .route("/projects", post(create_project).get(list_projects))
        .route("/projects/{id}", get(get_project))
        .route("/projects/{id}/feedback", post(add_feedback))
        .route("/projects/{id}/approve", post(approve))
        .route("/projects/{id}/collect", post(collect_pages))
        .route("/projects/{id}/pages", get(list_pages))
        .route("/projects/{id}/vectorize", post(vectorize))
        .route("/projects/{id}/research", post(run_research).get(get_research))
        .route("/projects/{id}/research/feedback", post(research_feedback))
        .route("/projects/{id}/research/approve", post(approve_research))
        .route("/pages/{page_id}", get(get_page))
        .route("/projects/{id}/sections", get(get_sections).post(run_sections))
        .route("/projects/{id}/sections/{key}", post(run_one_section))
        .route("/phases", get(list_phases))
        .route("/projects/{id}/phases/{phase}", get(get_phase))
        .route("/projects/{id}/phases/{phase}/feedback", post(phase_feedback))
        .route("/projects/{id}/phases/{phase}/approve", post(approve_phase))
        .route("/projects/{id}/cost", get(project_cost))
        .route("/chunks/{chunk_id}", get(get_chunk))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:1421").await?;
    println!("naksha step-1 on http://127.0.0.1:1421");
    axum::serve(listener, app).await?;
    Ok(())
}

/// Idempotent column backfill for DBs created before a column existed.
/// SQLite can't ADD COLUMN conditionally, so check PRAGMA first.
async fn migrate(db: &sqlx::SqlitePool) -> anyhow::Result<()> {
    let existing: Vec<String> = sqlx::query("PRAGMA table_info(research_briefs)")
        .fetch_all(db)
        .await?
        .iter()
        .map(|r| r.get::<String, _>("name"))
        .collect();

    for (name, decl) in [
        ("revision", "INTEGER NOT NULL DEFAULT 1"),
        ("feedback", "TEXT"),
        ("dismissed", "TEXT"),
        ("locked_at", "TEXT"),
    ] {
        if !existing.iter().any(|c| c == name) {
            sqlx::query(&format!("ALTER TABLE research_briefs ADD COLUMN {name} {decl}"))
                .execute(db)
                .await?;
            println!("migrated: research_briefs.{name} added");
        }
    }

    sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS idx_research_briefs_rev ON research_briefs(project_id, revision)")
        .execute(db)
        .await?;
    Ok(())
}

#[derive(Deserialize)]
struct FormInput {
    form: Value,
}

async fn create_project(State(state): State<Arc<AppState>>, Json(input): Json<FormInput>) -> Result<Json<Value>> {
    let (plan, usage) = state.llm.draft_plan(&input.form, &[]).await?;

    let project_id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO projects (id, created_at, form) VALUES (?, ?, ?)")
        .bind(&project_id)
        .bind(&now)
        .bind(input.form.to_string())
        .execute(&state.db)
        .await?;
    gate::PLAN.insert(&state.db, &project_id, 1, &plan, &[]).await?;
    record_call(&state.db, &project_id, "draft", &usage).await?;

    Ok(Json(json!({ "project_id": project_id, "revision": 1, "plan": plan, "usage": usage_json(&usage) })))
}

#[derive(Deserialize)]
struct FeedbackInput {
    feedback: String,
}

async fn add_feedback(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(input): Json<FeedbackInput>,
) -> Result<Json<Value>> {
    let form: Value = {
        let row = sqlx::query("SELECT form FROM projects WHERE id = ?")
            .bind(&id)
            .fetch_optional(&state.db)
            .await?
            .context("project not found")?;
        serde_json::from_str(&row.get::<String, _>("form"))?
    };

    let revisions = gate::PLAN.history(&state.db, &id).await?;
    let latest = revisions.last().context("project has no plan")?;
    if latest.locked_at.is_some() {
        return Err(anyhow::anyhow!("plan is locked; approved plans cannot be revised").into());
    }
    let next_revision = latest.revision + 1;

    // (plan, feedback-that-produced-the-next-revision) pairs; the new feedback attaches to the latest plan.
    let mut history: Vec<(Value, String)> = revisions
        .iter()
        .map(|r| (r.content.clone(), r.feedback.clone().unwrap_or_default()))
        .collect();
    history.last_mut().unwrap().1 = input.feedback.clone();

    let (plan, usage) = state.llm.draft_plan(&form, &history).await?;

    gate::PLAN.attach_reaction(&state.db, &id, next_revision - 1, &input.feedback, &[]).await?;
    gate::PLAN.insert(&state.db, &id, next_revision, &plan, &[]).await?;
    record_call(&state.db, &id, "revise", &usage).await?;

    Ok(Json(json!({ "project_id": id, "revision": next_revision, "plan": plan, "usage": usage_json(&usage) })))
}

async fn approve(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let now = gate::PLAN.lock(&state.db, &id).await?;
    Ok(Json(json!({ "project_id": id, "locked_at": now })))
}

async fn get_project(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let row = sqlx::query("SELECT created_at, form FROM projects WHERE id = ?")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .context("project not found")?;
    let form: Value = serde_json::from_str(&row.get::<String, _>("form"))?;
    let created_at: String = row.get("created_at");

    let rows = sqlx::query("SELECT revision, plan, feedback, created_at, locked_at FROM plans WHERE project_id = ? ORDER BY revision")
        .bind(&id)
        .fetch_all(&state.db)
        .await?;
    let mut revisions = Vec::new();
    for r in rows {
        revisions.push(json!({
            "revision": r.get::<i64, _>("revision"),
            "plan": serde_json::from_str::<Value>(&r.get::<String, _>("plan"))?,
            "feedback": r.get::<Option<String>, _>("feedback"),
            "created_at": r.get::<String, _>("created_at"),
            "locked_at": r.get::<Option<String>, _>("locked_at"),
        }));
    }

    let totals = sqlx::query(
        "SELECT COUNT(*) AS calls, COALESCE(SUM(total_tokens),0) AS tokens, COALESCE(SUM(cost_usd),0.0) AS cost
         FROM llm_calls WHERE project_id = ?",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(json!({
        "id": id, "created_at": created_at, "form": form, "revisions": revisions,
        "usage_totals": {
            "calls": totals.get::<i64, _>("calls"),
            "total_tokens": totals.get::<i64, _>("tokens"),
            "cost_usd": totals.get::<f64, _>("cost"),
        }
    })))
}

/// What generating this blueprint has cost so far, broken down by pipeline stage.
async fn project_cost(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(cost::measured(&state.db, &id).await?))
}

async fn collect_pages(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    research::ensure_unlocked(&state.db, &id, "collecting more pages").await?;
    let summary = collector::run_collection(&state.db, &state.llm, &id).await?;
    Ok(Json(json!({
        "run_id": summary.run_id,
        "queries": summary.queries,
        "stats": summary.stats,
    })))
}

async fn list_pages(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let rows = sqlx::query(
        "SELECT id, url, title, query, word_count, fetched_at FROM pages WHERE project_id = ? ORDER BY fetched_at",
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let pages: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "url": r.get::<String, _>("url"),
                "title": r.get::<Option<String>, _>("title"),
                "query": r.get::<String, _>("query"),
                "word_count": r.get::<i64, _>("word_count"),
                "fetched_at": r.get::<String, _>("fetched_at"),
            })
        })
        .collect();
    Ok(Json(json!({ "count": pages.len(), "pages": pages })))
}

async fn list_projects(State(state): State<Arc<AppState>>) -> Result<Json<Value>> {
    let rows = sqlx::query(
        "SELECT p.id, p.created_at,
                latest.plan AS latest_plan, latest.revision AS latest_revision, latest.locked_at,
                (SELECT COUNT(*) FROM pages WHERE project_id = p.id) AS page_count
         FROM projects p
         JOIN plans latest ON latest.project_id = p.id
           AND latest.revision = (SELECT MAX(revision) FROM plans WHERE project_id = p.id)
         ORDER BY p.created_at DESC",
    )
    .fetch_all(&state.db)
    .await?;

    let projects: Vec<Value> = rows
        .iter()
        .map(|r| {
            let plan: Value = serde_json::from_str(&r.get::<String, _>("latest_plan")).unwrap_or(json!({}));
            json!({
                "id": r.get::<String, _>("id"),
                "created_at": r.get::<String, _>("created_at"),
                "one_liner": plan.get("one_liner").and_then(|v| v.as_str()).unwrap_or(""),
                "revision": r.get::<i64, _>("latest_revision"),
                "locked": r.get::<Option<String>, _>("locked_at").is_some(),
                "page_count": r.get::<i64, _>("page_count"),
            })
        })
        .collect();
    Ok(Json(json!({ "projects": projects })))
}

async fn get_page(State(state): State<Arc<AppState>>, Path(page_id): Path<String>) -> Result<Json<Value>> {
    let row = sqlx::query(
        "SELECT id, project_id, url, title, query, content, word_count, fetched_at FROM pages WHERE id = ?",
    )
    .bind(&page_id)
    .fetch_optional(&state.db)
    .await?
    .context("page not found")?;
    Ok(Json(json!({
        "id": row.get::<String, _>("id"),
        "project_id": row.get::<String, _>("project_id"),
        "url": row.get::<String, _>("url"),
        "title": row.get::<Option<String>, _>("title"),
        "query": row.get::<String, _>("query"),
        "content": row.get::<String, _>("content"),
        "word_count": row.get::<i64, _>("word_count"),
        "fetched_at": row.get::<String, _>("fetched_at"),
    })))
}

async fn vectorize(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let stats = research::run_vectorize(&state.db, &id).await?;
    Ok(Json(stats))
}

async fn run_research(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let out = research::run_research(&state.db, &state.llm, &id).await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct SectionsReq {
    #[serde(default)]
    keys: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct ResearchFeedbackInput {
    feedback: String,
    #[serde(default)]
    dismissed: Vec<String>,
}

async fn research_feedback(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(input): Json<ResearchFeedbackInput>,
) -> Result<Json<Value>> {
    if input.feedback.trim().is_empty() && input.dismissed.is_empty() {
        return Err(anyhow::anyhow!("nothing to apply: give feedback or dismiss at least one finding").into());
    }
    let out = research::revise_brief(&state.db, &state.llm, &id, &input.feedback, &input.dismissed).await?;
    Ok(Json(out))
}

async fn approve_research(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let now = Utc::now().to_rfc3339();
    let result = sqlx::query(
        "UPDATE research_briefs SET locked_at = ? WHERE project_id = ? AND locked_at IS NULL
         AND revision = (SELECT MAX(revision) FROM research_briefs WHERE project_id = ?)",
    )
    .bind(&now)
    .bind(&id)
    .bind(&id)
    .execute(&state.db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(anyhow::anyhow!("nothing to approve: no research brief, or it is already locked").into());
    }
    Ok(Json(json!({ "project_id": id, "locked_at": now })))
}

/// Stored research state: chunk stats + Q&A answers + latest brief. Everything the frontend renders.
async fn get_research(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let chunk_stats = sqlx::query(
        "SELECT COUNT(*) AS chunks, COUNT(DISTINCT page_id) AS pages, CAST(COALESCE(AVG(word_count),0) AS REAL) AS avg_words
         FROM chunks WHERE project_id = ?",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;

    let answer_rows = sqlx::query(
        "SELECT seq, question, category, answer, created_at FROM research_answers WHERE project_id = ? ORDER BY seq",
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let mut answers = Vec::new();
    for r in answer_rows {
        answers.push(json!({
            "seq": r.get::<i64, _>("seq"),
            "question": r.get::<String, _>("question"),
            "category": r.get::<String, _>("category"),
            "answer": serde_json::from_str::<Value>(&r.get::<String, _>("answer"))?,
            "created_at": r.get::<String, _>("created_at"),
        }));
    }

    let brief_rows = sqlx::query(
        "SELECT revision, brief, feedback, dismissed, created_at, locked_at
         FROM research_briefs WHERE project_id = ? ORDER BY revision",
    )
    .bind(&id)
    .fetch_all(&state.db)
    .await?;
    let mut brief_revisions = Vec::new();
    for r in &brief_rows {
        brief_revisions.push(json!({
            "revision": r.get::<i64, _>("revision"),
            "brief": serde_json::from_str::<Value>(&r.get::<String, _>("brief"))?,
            "feedback": r.get::<Option<String>, _>("feedback"),
            "dismissed": r.get::<Option<String>, _>("dismissed")
                .and_then(|d| serde_json::from_str::<Value>(&d).ok())
                .unwrap_or(json!([])),
            "created_at": r.get::<String, _>("created_at"),
            "locked_at": r.get::<Option<String>, _>("locked_at"),
        }));
    }
    let locked = brief_rows.iter().any(|r| r.get::<Option<String>, _>("locked_at").is_some());

    Ok(Json(json!({
        "chunk_stats": {
            "chunks": chunk_stats.get::<i64, _>("chunks"),
            "pages": chunk_stats.get::<i64, _>("pages"),
            "avg_words": chunk_stats.get::<f64, _>("avg_words") as i64,
        },
        "answers": answers,
        "brief_revisions": brief_revisions,
        "locked": locked,
    })))
}

async fn get_sections(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(sections::get_sections(&state.db, &id).await?))
}

/// Write a group of sections. Body may name keys; with none given it writes every
/// section that exists in code, in seq order.
async fn run_sections(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Option<Json<SectionsReq>>,
) -> Result<Json<Value>> {
    let keys: Vec<String> = match body {
        Some(Json(SectionsReq { keys: Some(k) })) if !k.is_empty() => k,
        _ => llm::SECTIONS.iter().map(|s| s.key.to_string()).collect(),
    };
    let refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
    Ok(Json(sections::run_group(&state.db, &state.llm, &id, &refs).await?))
}

async fn run_one_section(
    State(state): State<Arc<AppState>>,
    Path((id, key)): Path<(String, String)>,
) -> Result<Json<Value>> {
    Ok(Json(sections::run_section(&state.db, &state.llm, &id, &key).await?))
}

async fn get_phase(
    State(state): State<Arc<AppState>>,
    Path((id, phase)): Path<(String, String)>,
) -> Result<Json<Value>> {
    Ok(Json(sections::get_phase(&state.db, &id, &phase).await?))
}

async fn phase_feedback(
    State(state): State<Arc<AppState>>,
    Path((id, phase)): Path<(String, String)>,
    Json(input): Json<ResearchFeedbackInput>,
) -> Result<Json<Value>> {
    Ok(Json(
        sections::revise_phase(&state.db, &state.llm, &id, &phase, &input.feedback, &input.dismissed).await?,
    ))
}

async fn approve_phase(
    State(state): State<Arc<AppState>>,
    Path((id, phase)): Path<(String, String)>,
) -> Result<Json<Value>> {
    Ok(Json(sections::approve_phase(&state.db, &id, &phase).await?))
}

/// The phase catalogue as defined in code, so the UI need not hardcode which
/// sections belong to which gate.
async fn list_phases() -> Json<Value> {
    Json(json!({
        "phases": llm::PHASES.iter().map(|p| json!({
            "phase": p.name,
            "title": p.title,
            "keys": p.keys,
            "requires": p.requires,
        })).collect::<Vec<_>>()
    }))
}

async fn get_chunk(State(state): State<Arc<AppState>>, Path(chunk_id): Path<String>) -> Result<Json<Value>> {
    let row = sqlx::query(
        "SELECT c.id, c.page_id, c.seq, c.content, c.word_count, p.url, p.title
         FROM chunks c JOIN pages p ON p.id = c.page_id WHERE c.id = ?",
    )
    .bind(&chunk_id)
    .fetch_optional(&state.db)
    .await?
    .context("chunk not found")?;
    Ok(Json(json!({
        "id": row.get::<String, _>("id"),
        "page_id": row.get::<String, _>("page_id"),
        "seq": row.get::<i64, _>("seq"),
        "content": row.get::<String, _>("content"),
        "word_count": row.get::<i64, _>("word_count"),
        "url": row.get::<String, _>("url"),
        "title": row.get::<Option<String>, _>("title"),
    })))
}

fn usage_json(u: &llm::Usage) -> Value {
    json!({
        "prompt_tokens": u.prompt_tokens,
        "completion_tokens": u.completion_tokens,
        "total_tokens": u.total_tokens,
        "cache_hit_tokens": u.cache_hit_tokens,
        "cost_usd": u.cost_usd(),
    })
}

async fn record_call(db: &sqlx::SqlitePool, project_id: &str, purpose: &str, u: &llm::Usage) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm_calls (id, project_id, purpose, model, prompt_tokens, completion_tokens, total_tokens, cache_hit_tokens, cost_usd, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(project_id)
    .bind(purpose)
    .bind(llm::MODEL)
    .bind(u.prompt_tokens)
    .bind(u.completion_tokens)
    .bind(u.total_tokens)
    .bind(u.cache_hit_tokens)
    .bind(u.cost_usd())
    .bind(Utc::now().to_rfc3339())
    .execute(db)
    .await?;
    Ok(())
}

