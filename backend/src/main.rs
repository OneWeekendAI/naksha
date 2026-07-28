mod adoptions;
mod collector;
mod cost;
mod db;
mod embedder;
mod gate;
mod llm;
mod mcp;
mod research;
mod runs;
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
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

struct AppState {
    db: sqlx::PgPool,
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
    // Local dev reads ../.env; in Cloud Run every one of these arrives as an env var
    // from Secret Manager, and from_path failing is the normal case there.
    let _ = dotenvy::from_path(concat!(env!("CARGO_MANIFEST_DIR"), "/../.env"));

    // Runs during `docker build` to pull the embedding model into the image. Needs neither
    // a database nor an API key, so it is handled before either is required.
    if std::env::args().nth(1).as_deref() == Some("warm-cache") {
        embedder::embed(vec!["warm the model cache".into()]).await?;
        println!("model cache warmed");
        return Ok(());
    }

    let api_key = std::env::var("DEEPSEEK_API_KEY").context("DEEPSEEK_API_KEY not set")?;

    let db = db::connect().await?;
    let llm = llm::DeepSeek::new(api_key);

    // Same binary, two entrypoints. `serve` is the Cloud Run service; `run-task` is the
    // Cloud Run job, which does one unit of pipeline work and exits. They share an image
    // so the prompts, SECTION_RULES and the phase catalogue cannot drift apart.
    if std::env::args().nth(1).as_deref() == Some("run-task") {
        return run_task(db, llm).await;
    }

    let state = Arc::new(AppState { db, llm });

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
        .route("/projects/{id}/adoptions", get(list_adoptions).post(set_adoptions))
        .route("/projects/{id}/cost", get(project_cost))
        .route("/projects/{id}/runs", get(list_runs))
        .route("/chunks/{chunk_id}", get(get_chunk))
        .layer(axum::middleware::from_fn(require_token))
        .route("/health", get(|| async { "ok" }))
        // Merged outside the token gate deliberately: an MCP client presents its own
        // credential in the same Bearer slot, and /mcp carries its project id in the
        // JSON-RPC body rather than in the URL path.
        .merge(mcp::router())
        .with_state(state);

    // 0.0.0.0 and $PORT because Cloud Run routes to the container's port and health-checks
    // it from outside; 127.0.0.1 would be unreachable. PORT defaults to the old local port
    // so `cargo run` behaves exactly as it always has.
    let port = std::env::var("PORT").unwrap_or_else(|_| "1421".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    println!("naksha on http://0.0.0.0:{port}");
    axum::serve(listener, app).await?;
    Ok(())
}

/// Shared-secret gate for weekend 1, before Supabase Auth exists.
///
/// The Cloudflare Worker holds NAKSHA_TOKEN and injects it; the browser never sees it, and
/// Cloudflare Access separately gates who can reach the Worker at all. Unset — i.e. on a
/// laptop — the gate is open, so local development is unchanged. `/health` sits outside the
/// layer because Cloud Run's probe cannot present a token.
///
/// This whole function is deleted, not migrated, when real auth lands.
async fn require_token(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let Ok(expected) = std::env::var("NAKSHA_TOKEN") else {
        return next.run(req).await;
    };
    let presented = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");

    // Constant-time compare: the token is a long-lived static secret, so leaking its prefix
    // through response timing is worth the two lines to avoid.
    let (a, b) = (presented.as_bytes(), expected.as_bytes());
    let equal = a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0;
    if equal {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, Json(json!({ "error": "missing or invalid token" }))).into_response()
    }
}

/// The Cloud Run job. Its whole input is three env vars set as execution overrides.
///
/// Exiting non-zero on failure is the point: Cloud Run marks the execution failed, and the
/// message is already stored on the run row for the UI. Missing or unrecognised env means
/// stop loudly — a job that silently does nothing and succeeds is worse than one that dies.
async fn run_task(db: sqlx::PgPool, llm: llm::DeepSeek) -> anyhow::Result<()> {
    let task = std::env::var("NAKSHA_TASK").context("NAKSHA_TASK not set")?;
    let project_id = std::env::var("NAKSHA_PROJECT").context("NAKSHA_PROJECT not set")?;
    let run_id = std::env::var("NAKSHA_RUN").context("NAKSHA_RUN not set")?;

    println!("run-task: {task} project={project_id} run={run_id}");
    let parsed = runs::Task::decode(&task)?;
    runs::execute(&db, &llm, &run_id, &project_id, parsed).await?;
    println!("run-task: {task} finished");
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
    sqlx::query("INSERT INTO projects (id, created_at, form) VALUES ($1, $2, $3)")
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
        let row = sqlx::query("SELECT form FROM projects WHERE id = $1")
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
    let row = sqlx::query("SELECT created_at, form FROM projects WHERE id = $1")
        .bind(&id)
        .fetch_optional(&state.db)
        .await?
        .context("project not found")?;
    let form: Value = serde_json::from_str(&row.get::<String, _>("form"))?;
    let created_at: String = row.get("created_at");

    let rows = sqlx::query("SELECT revision, plan, feedback, created_at, locked_at FROM plans WHERE project_id = $1 ORDER BY revision")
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
        "SELECT COUNT(*) AS calls, COALESCE(SUM(total_tokens),0)::BIGINT AS tokens, COALESCE(SUM(cost_usd),0.0) AS cost
         FROM llm_calls WHERE project_id = $1",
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

/* --- pipeline starters -------------------------------------------------------- *
 * These five used to do the work inside the request. They now write a `runs` row,
 * launch a job, and return 202 with a run id to poll. See runs.rs.
 * ------------------------------------------------------------------------------ */

async fn collect_pages(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Accepted> {
    start(&state, &id, runs::Task::Collect).await
}

/// 202, not 200: the work has been accepted, not done.
type Accepted = (StatusCode, Json<Value>);

async fn start(state: &Arc<AppState>, project_id: &str, task: runs::Task) -> Result<Accepted> {
    let v = runs::enqueue(&state.db, project_id, task).await?;
    Ok((StatusCode::ACCEPTED, Json(v)))
}

async fn list_runs(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(runs::list(&state.db, &id).await?))
}

async fn list_pages(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    let rows = sqlx::query(
        "SELECT id, url, title, query, word_count, fetched_at FROM pages WHERE project_id = $1 ORDER BY fetched_at",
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
        "SELECT id, project_id, url, title, query, content, word_count, fetched_at FROM pages WHERE id = $1",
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

async fn vectorize(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Accepted> {
    start(&state, &id, runs::Task::Vectorize).await
}

async fn run_research(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Accepted> {
    start(&state, &id, runs::Task::Research).await
}

#[derive(Deserialize)]
struct SectionsReq {
    #[serde(default)]
    keys: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct AdoptReq {
    /// The full set to keep, matched against what MVP Scope proposed.
    #[serde(default)]
    texts: Vec<String>,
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
        "UPDATE research_briefs SET locked_at = $1 WHERE project_id = $2 AND locked_at IS NULL
         AND revision = (SELECT MAX(revision) FROM research_briefs WHERE project_id = $3)",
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
        "SELECT COUNT(*) AS chunks, COUNT(DISTINCT page_id) AS pages, CAST(COALESCE(AVG(word_count),0) AS DOUBLE PRECISION) AS avg_words
         FROM chunks WHERE project_id = $1",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;

    let answer_rows = sqlx::query(
        "SELECT seq, question, category, answer, created_at FROM research_answers WHERE project_id = $1 ORDER BY seq",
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
         FROM research_briefs WHERE project_id = $1 ORDER BY revision",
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

async fn list_adoptions(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Json<Value>> {
    Ok(Json(adoptions::list(&state.db, &id).await?))
}

/// Accept a set of the MVP Scope's recommendations. The body names the whole set,
/// so dropping one is a POST without it rather than a delete.
async fn set_adoptions(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(body): Json<AdoptReq>,
) -> Result<Json<Value>> {
    Ok(Json(adoptions::set(&state.db, &id, &body.texts).await?))
}

/// Write a group of sections. Body may name keys; with none given it writes every
/// section that exists in code, in seq order.
async fn run_sections(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    body: Option<Json<SectionsReq>>,
) -> Result<Accepted> {
    // An empty key list means "all of them", resolved job-side so the stored task string
    // stays short and the section list keeps one definition.
    let keys = match body {
        Some(Json(SectionsReq { keys: Some(k) })) if !k.is_empty() => k,
        _ => vec![],
    };
    start(&state, &id, runs::Task::Sections(keys)).await
}

async fn run_one_section(
    State(state): State<Arc<AppState>>,
    Path((id, key)): Path<(String, String)>,
) -> Result<Accepted> {
    start(&state, &id, runs::Task::Section(key)).await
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
         FROM chunks c JOIN pages p ON p.id = c.page_id WHERE c.id = $1",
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

async fn record_call(db: &sqlx::PgPool, project_id: &str, purpose: &str, u: &llm::Usage) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm_calls (id, project_id, purpose, model, prompt_tokens, completion_tokens, total_tokens, cache_hit_tokens, cost_usd, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(project_id)
    .bind(purpose)
    .bind(u.model)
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

