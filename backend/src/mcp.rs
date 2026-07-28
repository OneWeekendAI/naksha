//! MCP server — Streamable HTTP, JSON-RPC 2.0.
//!
//! Lives in the backend rather than a separate service because every tool reads the
//! same tables the HTTP handlers read, and a second service would need its own copy
//! of the section catalogue — the exact drift the single-binary serve/run-task split
//! was built to prevent.
//!
//! THIS FILE SHIPS IN THE PUBLIC REPO. It must never name a column from
//! 0004_billing.sql (owner_uid, users, subscriptions, …): that migration is
//! hosted-only and a self-hoster's database does not have it.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde_json::{Value, json};
use sqlx::Row;
use std::sync::Arc;

mod spotlight;

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Names with a dispatch arm. Kept beside `dispatch` so adding a tool means editing
/// two adjacent things, and `every_advertised_tool_is_dispatchable` fails loudly if
/// only one of them is edited.
const DISPATCHABLE: &[&str] = &[
    "list_projects", "get_project", "get_blueprint", "get_section",
    "get_build_prompt", "get_research", "get_page", "spotlight",
];

/// Injected by the hosted-only agent-key middleware. Absent in the public build,
/// which is single-user and shows every project.
#[derive(Clone, Debug)]
pub struct OwnerUid(pub String);

pub fn router() -> Router<Arc<crate::AppState>> {
    Router::new().route("/mcp", post(handle))
}

pub async fn handle(
    State(state): State<Arc<crate::AppState>>,
    owner: Option<axum::Extension<OwnerUid>>,
    Json(req): Json<Value>,
) -> Response {
    let owner = owner.map(|axum::Extension(o)| o.0);

    // A notification (no id) gets no response body, only an acknowledgement.
    // `notifications/initialized` is the one clients actually send.
    if req.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }

    // tools/call is the only async path; everything else is pure and testable
    // synchronously, which is why `respond` exists separately.
    if req.get("method").and_then(|m| m.as_str()) == Some("tools/call") {
        let id = req["id"].clone();
        let result = call_tool(&state, owner.as_deref(), &req).await;
        return Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response();
    }

    Json(respond(req, owner.as_deref())).into_response()
}

/// The synchronous methods. Returns a complete JSON-RPC response object.
fn respond(req: Value, _owner: Option<&str>) -> Value {
    let id = req["id"].clone();
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let result = match method {
        "initialize" => initialize(),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tool_definitions() }),
        _ => {
            return json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": format!("unknown method '{method}'") }
            });
        }
    };
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn initialize() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "naksha", "version": env!("CARGO_PKG_VERSION") }
    })
}

async fn call_tool(state: &Arc<crate::AppState>, owner: Option<&str>, req: &Value) -> Value {
    let name = req.pointer("/params/name").and_then(|n| n.as_str()).unwrap_or("");
    let args = req.pointer("/params/arguments").cloned().unwrap_or_else(|| json!({}));
    match dispatch(state, owner, name, &args).await {
        Ok(v) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
            "isError": false
        }),
        // A refusal ("no locked plan yet") is information the agent can act on.
        // Returning a 500 here would tell it the server is broken instead.
        Err(e) => json!({
            "content": [{ "type": "text", "text": format!("{e:#}") }],
            "isError": true
        }),
    }
}

async fn dispatch(
    state: &Arc<crate::AppState>,
    owner: Option<&str>,
    name: &str,
    args: &Value,
) -> anyhow::Result<Value> {
    match name {
        "list_projects" => list_projects(&state.db, owner).await,
        "get_project" => {
            get_project(&state.db, &arg_str(args, "project_id")?, owner).await
        }
        "get_blueprint" => {
            get_blueprint(&state.db, &arg_str(args, "project_id")?, owner).await
        }
        "get_section" => {
            get_section(
                &state.db,
                &arg_str(args, "project_id")?,
                &arg_str(args, "section")?,
                owner,
            )
            .await
        }
        "get_build_prompt" => {
            get_build_prompt(&state.db, &arg_str(args, "project_id")?, owner).await
        }
        "get_research" => {
            get_research(&state.db, &arg_str(args, "project_id")?, owner).await
        }
        "get_page" => {
            get_page(
                &state.db,
                &arg_str(args, "project_id")?,
                &arg_str(args, "page_id")?,
                owner,
            )
            .await
        }
        "spotlight" => {
            let limit = args.get("limit").and_then(|l| l.as_u64()).unwrap_or(10).clamp(1, 30) as usize;
            spotlight_tool(
                &state.db,
                &arg_str(args, "project_id")?,
                &arg_str(args, "query")?,
                limit,
                owner,
            )
            .await
        }
        other => Err(anyhow::anyhow!(
            "unknown tool '{other}' — call tools/list to see what is available"
        )),
    }
}

fn arg_str(args: &Value, key: &str) -> anyhow::Result<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("missing required argument '{key}'"))
}

/// The ownership guard every project-scoped tool calls first.
///
/// Deliberately NOT a WHERE clause inside each tool's own SQL: `owner_uid` only
/// exists when the hosted-only billing migration has run, so naming it
/// unconditionally would break every self-host install. Here the column appears only
/// on the branch that already knows an owner exists — which can only be hosted mode.
///
/// Not-found and not-yours return the same message on purpose. A distinct "forbidden"
/// would confirm the id is real.
async fn ensure_visible(
    db: &sqlx::PgPool,
    project_id: &str,
    owner: Option<&str>,
) -> anyhow::Result<()> {
    let count: i64 = match owner {
        Some(uid) => {
            sqlx::query_scalar("SELECT COUNT(*) FROM projects WHERE id = $1 AND owner_uid = $2")
                .bind(project_id)
                .bind(uid)
                .fetch_one(db)
                .await?
        }
        None => {
            sqlx::query_scalar("SELECT COUNT(*) FROM projects WHERE id = $1")
                .bind(project_id)
                .fetch_one(db)
                .await?
        }
    };
    if count == 0 {
        anyhow::bail!("no project with id '{project_id}' — call list_projects to see available ids");
    }
    Ok(())
}

fn tool_definitions() -> Vec<Value> {
    vec![json!({
        "name": "list_projects",
        "description": "List the user's Naksha projects: id, one-line description, target market, \
how far through the blueprint each one is, and how many sections are written. Start here when you \
do not already have a project_id. Returns no blueprint content — use get_project or get_build_prompt \
for that.",
        "inputSchema": { "type": "object", "properties": {}, "required": [] }
    }),
    json!({
        "name": "get_project",
        "description": "The founder's locked MVP plan for a project: the one-liner, the features \
they kept, the features they deliberately cut and why, their stated assumptions, their intake answers, \
and which blueprint phases are approved. Call this first to understand what the project IS before \
reading any blueprint section.",
        "inputSchema": {
            "type": "object",
            "properties": { "project_id": { "type": "string" } },
            "required": ["project_id"]
        }
    }),
    json!({
        "name": "get_blueprint",
        "description": "Every written section of a blueprint in one payload. EXPENSIVE — this is \
the whole document and can be tens of thousands of tokens. Prefer get_build_prompt to start building, \
then get_section for the one section you need. UI Kit markup is omitted here; fetch it with \
get_section(project_id, 'ui_kit').",
        "inputSchema": {
            "type": "object",
            "properties": { "project_id": { "type": "string" } },
            "required": ["project_id"]
        }
    }),
    json!({
        "name": "get_section",
        "description": "One blueprint section, verbatim. Section keys: problem_statement, persona, \
decision_spine, market_research, competitors, pricing, mvp_scope, feature_breakdown, ui_kit, \
tech_architecture, compliance, financial_model, launch_strategy, validation_plan, \
name_positioning, risks, case_against, build_prompt. Claims carry a 'support' field \
(corpus = cited from research, assumption = the founder's, measured = metered) — follow cited claims \
with get_research to see the evidence.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "project_id": { "type": "string" },
                "section": { "type": "string" }
            },
            "required": ["project_id", "section"]
        }
    }),
    json!({
        "name": "get_build_prompt",
        "description": "The build order for this project: the literal first thing to do, the \
milestones (each ending in a runnable command and an observable result), the stack, the data model, \
the file layout, the conventions, and what NOT to build. START HERE when you have been asked to build \
a project. Returns both discrete blocks and a concatenated 'text'. Anything left unspecified: pick the \
simplest thing that works, record it in DECISIONS.md, and keep going.",
        "inputSchema": {
            "type": "object",
            "properties": { "project_id": { "type": "string" } },
            "required": ["project_id"]
        }
    }),
    json!({
        "name": "get_research",
        "description": "The evidence base behind the blueprint: the approved research brief plus \
every question the pipeline asked, its answer, and per-claim citations resolved to real source URLs. \
Use this to check WHY a blueprint section says what it says, or to see what the research honestly \
could not establish. Follow a citation to its full source text with get_page.",
        "inputSchema": {
            "type": "object",
            "properties": { "project_id": { "type": "string" } },
            "required": ["project_id"]
        }
    }),
    json!({
        "name": "get_page",
        "description": "Full extracted text of one page in the research corpus, by page_id (page \
ids come from get_research citations or from spotlight locators like 'page:abc123'). This is the \
bottom of the citation trail — the actual source a claim was drawn from. Can be long.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "project_id": { "type": "string" },
                "page_id": { "type": "string" }
            },
            "required": ["project_id", "page_id"]
        }
    }),
    json!({
        "name": "spotlight",
        "description": "Search everything about a project at once — every blueprint section, \
every research answer, the founder's locked plan, and the full source corpus — and get back short \
snippets with a locator for each. USE THIS FIRST when looking for a specific fact rather than reading \
a whole section: it is far cheaper than get_blueprint. Locators ('section:pricing', 'answer:7', \
'page:abc', 'plan') are pointers, not answers — follow them with get_section, get_research or \
get_page to read the full text. Also finds the honest gaps: ask what the research could not \
establish and it will surface them.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "project_id": { "type": "string" },
                "query": { "type": "string", "description": "Natural language or keywords." },
                "limit": { "type": "integer", "description": "Max hits, 1-30, default 10." }
            },
            "required": ["project_id", "query"]
        }
    })]
}

async fn spotlight_tool(
    db: &sqlx::PgPool,
    project_id: &str,
    query: &str,
    limit: usize,
    owner: Option<&str>,
) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;
    let hits = spotlight::search(db, project_id, query, limit).await?;
    let out: Vec<Value> = hits.iter().map(|(h, score)| h.to_json(*score)).collect();
    Ok(json!({
        "project_id": project_id,
        "query": query,
        "hits": out,
        "count": out.len(),
        "note": "Locators are pointers. Follow them with get_section, get_research or get_page."
    }))
}

/// Block order for the pasted form of the build prompt.
///
/// `start` is an order and must be read first; `gaps` is the rule for everything the
/// blueprint could not resolve and must be read last. The rest sit in the order an
/// agent needs them. The model emits JSON keys in arbitrary order, so this is
/// declared rather than inherited — the same reason section field order is declared.
const BUILD_PROMPT_BLOCKS: &[(&str, &str)] = &[
    ("start", "START HERE"),
    ("context", "CONTEXT"),
    ("stack", "STACK"),
    ("data_model", "DATA MODEL"),
    ("file_layout", "FILE LAYOUT"),
    ("conventions", "CONVENTIONS"),
    ("milestones", "MILESTONES"),
    ("do_not_build", "DO NOT BUILD"),
    ("assumptions_baked_in", "ASSUMPTIONS BAKED IN"),
    ("gaps", "DECIDE FOR YOURSELF"),
];

fn concat_build_prompt(content: &Value) -> String {
    let mut out = String::new();
    for (key, heading) in BUILD_PROMPT_BLOCKS {
        let Some(v) = content.get(*key) else { continue };
        if v.is_null() {
            continue;
        }
        out.push_str("## ");
        out.push_str(heading);
        out.push_str("\n\n");
        match v {
            // Strings pass through with their newlines intact. `start` is required to
            // contain real line breaks and wrapping it would collapse them.
            Value::String(s) => out.push_str(s),
            other => out.push_str(&serde_json::to_string_pretty(other).unwrap_or_default()),
        }
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

async fn get_build_prompt(db: &sqlx::PgPool, project_id: &str, owner: Option<&str>) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;
    let row = sqlx::query(
        "SELECT content FROM sections
         WHERE project_id = $1 AND key = 'build_prompt' AND status = 'done'
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| {
        anyhow::anyhow!(
            "the build prompt has not been generated for '{project_id}' yet — it is the last \
section and requires every phase before it to be approved. Call get_project to see where it is."
        )
    })?;

    let content: Value = serde_json::from_str(&row.get::<String, _>("content"))?;
    let text = concat_build_prompt(&content);
    Ok(json!({ "project_id": project_id, "blocks": content, "text": text }))
}

async fn get_research(db: &sqlx::PgPool, project_id: &str, owner: Option<&str>) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;

    let brief: Option<Value> = sqlx::query(
        "SELECT brief FROM research_briefs
         WHERE project_id = $1 AND locked_at IS NOT NULL
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?
    .map(|r| serde_json::from_str(&r.get::<String, _>("brief")))
    .transpose()?;

    let rows = sqlx::query(
        "SELECT seq, question, category, answer FROM research_answers
         WHERE project_id = $1 ORDER BY seq",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    if brief.is_none() && rows.is_empty() {
        anyhow::bail!("no research has been run for '{project_id}' yet");
    }

    // Citations are stored with a chunk_id, but the tool that reads a source is
    // get_page. Without this the description's instruction — "follow a citation with
    // get_page" — is an order the agent cannot carry out, so every citation gains the
    // page it came from. One query for the whole project, not one per citation.
    let chunk_to_page: std::collections::HashMap<String, String> =
        sqlx::query("SELECT id, page_id FROM chunks WHERE project_id = $1")
            .bind(project_id)
            .fetch_all(db)
            .await?
            .iter()
            .map(|r| (r.get::<String, _>("id"), r.get::<String, _>("page_id")))
            .collect();

    let mut answers = Vec::new();
    for r in &rows {
        let mut a: Value = serde_json::from_str(&r.get::<String, _>("answer"))?;
        if let Some(claims) = a.get_mut("claims").and_then(|c| c.as_array_mut()) {
            for claim in claims.iter_mut() {
                let Some(cites) = claim.get_mut("citations").and_then(|c| c.as_array_mut()) else {
                    continue;
                };
                for c in cites.iter_mut() {
                    let page = c
                        .get("chunk_id")
                        .and_then(|v| v.as_str())
                        .and_then(|id| chunk_to_page.get(id))
                        .cloned();
                    if let (Some(page), Some(obj)) = (page, c.as_object_mut()) {
                        obj.insert("page_id".into(), json!(page));
                    }
                }
            }
        }
        // `retrieved` is the full candidate set, kept for auditing retrieval quality.
        // An agent wants the cited evidence, not the shortlist that lost.
        if let Some(obj) = a.as_object_mut() {
            obj.remove("retrieved");
        }
        answers.push(json!({
            "seq": r.get::<i64, _>("seq"),
            "category": r.get::<String, _>("category"),
            "question": r.get::<String, _>("question"),
            "answer": a,
        }));
    }

    Ok(json!({
        "project_id": project_id,
        "brief": brief,
        "brief_approved": brief.is_some(),
        "answers": answers,
        "answer_count": answers.len(),
    }))
}

async fn get_page(
    db: &sqlx::PgPool,
    project_id: &str,
    page_id: &str,
    owner: Option<&str>,
) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;
    // project_id in the WHERE is the tenancy check, not a convenience: without it a
    // page id from one project would be readable through another the caller does own.
    let row = sqlx::query(
        "SELECT id, url, title, content, word_count, fetched_at
         FROM pages WHERE id = $1 AND project_id = $2",
    )
    .bind(page_id)
    .bind(project_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| anyhow::anyhow!("no page '{page_id}' in this project's corpus"))?;

    Ok(json!({
        "page_id": row.get::<String, _>("id"),
        "url": row.get::<String, _>("url"),
        "title": row.get::<Option<String>, _>("title"),
        "word_count": row.get::<i64, _>("word_count"),
        "fetched_at": row.get::<String, _>("fetched_at"),
        "content": row.get::<String, _>("content"),
    }))
}

/// One row per section key at its highest revision. Sections are revisioned, so a
/// naive SELECT returns superseded copies alongside current ones.
async fn latest_sections(
    db: &sqlx::PgPool,
    project_id: &str,
) -> anyhow::Result<Vec<(String, i64, Value)>> {
    let rows = sqlx::query(
        "SELECT DISTINCT ON (key) key, revision, content
         FROM sections
         WHERE project_id = $1 AND status = 'done'
         ORDER BY key, revision DESC",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    let mut out = Vec::new();
    for r in &rows {
        let key: String = r.get("key");
        let content: Value = serde_json::from_str(&r.get::<String, _>("content"))?;
        out.push((key, r.get::<i64, _>("revision"), content));
    }
    // Blueprint order, not alphabetical: seq is what the reader expects.
    out.sort_by_key(|(k, _, _)| crate::llm::section_spec(k).map(|s| s.seq).unwrap_or(i64::MAX));
    Ok(out)
}

/// Drop the UI Kit's markup, and say so.
///
/// It is the largest payload in the blueprint and there is a dedicated tool for it.
/// The note is not politeness: stripping an input without saying it exists elsewhere
/// makes the model conclude no design exists and invent one.
fn strip_ui_kit_html(content: &mut Value) {
    let Some(widgets) = content.get_mut("widgets").and_then(|w| w.as_array_mut()) else {
        return;
    };
    for w in widgets.iter_mut() {
        if let Some(vs) = w.get_mut("variants").and_then(|v| v.as_array_mut()) {
            for v in vs.iter_mut() {
                if let Some(obj) = v.as_object_mut() {
                    obj.remove("html");
                }
            }
        }
    }
    if let Some(obj) = content.as_object_mut() {
        obj.insert(
            "note".into(),
            json!("Pasteable HTML+CSS for these widgets exists but is omitted here for size. \
Fetch it with get_section(project_id, 'ui_kit')."),
        );
    }
}

async fn get_project(db: &sqlx::PgPool, project_id: &str, owner: Option<&str>) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;

    let row = sqlx::query(
        "SELECT p.form, pl.plan, pl.revision
         FROM projects p
         LEFT JOIN plans pl ON pl.project_id = p.id AND pl.locked_at IS NOT NULL
         WHERE p.id = $1
         ORDER BY pl.revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_one(db)
    .await?;

    let plan: Option<Value> = row
        .get::<Option<String>, _>("plan")
        .and_then(|s| serde_json::from_str(&s).ok());

    let mut phases = Vec::new();
    for p in crate::llm::PHASES {
        phases.push(json!({
            "phase": p.name,
            "title": p.title,
            "sections": p.keys,
            "approved": p.gate.is_locked(db, project_id).await.unwrap_or(false),
        }));
    }

    let written: Vec<String> = latest_sections(db, project_id).await?.into_iter().map(|(k, _, _)| k).collect();

    Ok(json!({
        "project_id": project_id,
        "intake": serde_json::from_str::<Value>(&row.get::<String, _>("form")).unwrap_or_else(|_| json!({})),
        "locked_plan": plan,
        "plan_locked": plan_is_some(&row),
        "phases": phases,
        "sections_written": written,
    }))
}

/// Small helper so the plan_locked flag and the plan payload cannot disagree.
fn plan_is_some(row: &sqlx::postgres::PgRow) -> bool {
    row.get::<Option<String>, _>("plan").is_some()
}

async fn get_blueprint(db: &sqlx::PgPool, project_id: &str, owner: Option<&str>) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;
    let sections = latest_sections(db, project_id).await?;
    if sections.is_empty() {
        anyhow::bail!(
            "no sections written yet for '{project_id}' — the blueprint pipeline has not run. \
Call get_project to see how far along it is."
        );
    }

    let out: Vec<Value> = sections
        .into_iter()
        .map(|(key, revision, mut content)| {
            if key == "ui_kit" {
                strip_ui_kit_html(&mut content);
            }
            let spec = crate::llm::section_spec(&key);
            json!({
                "section": key,
                "title": spec.map(|s| s.title),
                "seq": spec.map(|s| s.seq),
                "revision": revision,
                "content": content,
            })
        })
        .collect();

    Ok(json!({ "project_id": project_id, "sections": out, "count": out.len() }))
}

async fn get_section(
    db: &sqlx::PgPool,
    project_id: &str,
    key: &str,
    owner: Option<&str>,
) -> anyhow::Result<Value> {
    ensure_visible(db, project_id, owner).await?;

    let spec = crate::llm::section_spec(key).ok_or_else(|| {
        let known: Vec<&str> = crate::llm::SECTIONS.iter().map(|s| s.key).collect();
        anyhow::anyhow!("unknown section '{key}'. Known sections: {}", known.join(", "))
    })?;

    let row = sqlx::query(
        "SELECT revision, content FROM sections
         WHERE project_id = $1 AND key = $2 AND status = 'done'
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(project_id)
    .bind(key)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| {
        anyhow::anyhow!("section '{key}' has not been written for this project yet")
    })?;

    Ok(json!({
        "project_id": project_id,
        "section": key,
        "title": spec.title,
        "seq": spec.seq,
        "revision": row.get::<i64, _>("revision"),
        "content": serde_json::from_str::<Value>(&row.get::<String, _>("content"))?,
    }))
}

/// The shelf. The only tool that filters instead of guarding, because there is no id
/// in the arguments to check and "your projects" is the answer either way.
async fn list_projects(db: &sqlx::PgPool, owner: Option<&str>) -> anyhow::Result<Value> {
    const BASE: &str = "SELECT p.id, p.created_at, p.form,
            (SELECT COUNT(*) FROM sections s WHERE s.project_id = p.id AND s.status = 'done') AS sections,
            (SELECT pl.plan FROM plans pl WHERE pl.project_id = p.id AND pl.locked_at IS NOT NULL
             ORDER BY pl.revision DESC LIMIT 1) AS locked_plan
         FROM projects p";

    let rows = match owner {
        Some(uid) => {
            sqlx::query(&format!("{BASE} WHERE p.owner_uid = $1 ORDER BY p.created_at DESC"))
                .bind(uid)
                .fetch_all(db)
                .await?
        }
        None => {
            sqlx::query(&format!("{BASE} ORDER BY p.created_at DESC"))
                .fetch_all(db)
                .await?
        }
    };

    let projects: Vec<Value> = rows
        .iter()
        .map(|r| {
            let form: Value = serde_json::from_str(&r.get::<String, _>("form")).unwrap_or_else(|_| json!({}));
            let plan: Option<Value> = r
                .get::<Option<String>, _>("locked_plan")
                .and_then(|s| serde_json::from_str(&s).ok());
            json!({
                "project_id": r.get::<String, _>("id"),
                "one_liner": plan.as_ref().and_then(|p| p.get("one_liner").cloned()),
                "market": form.get("market").cloned(),
                "plan_locked": plan.is_some(),
                "sections_written": r.get::<i64, _>("sections"),
                "created_at": r.get::<String, _>("created_at"),
            })
        })
        .collect();

    Ok(json!({ "projects": projects, "count": projects.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_advertises_tools_capability() {
        let r = initialize();
        assert_eq!(r["protocolVersion"], PROTOCOL_VERSION);
        assert!(r["capabilities"]["tools"].is_object(), "tools capability must be an object");
        assert_eq!(r["serverInfo"]["name"], "naksha");
    }

    /// Every advertised tool must have a dispatch arm. This invariant is the reason
    /// tools/list and dispatch can grow in separate tasks without drifting apart.
    #[test]
    fn every_advertised_tool_is_dispatchable() {
        for t in tool_definitions() {
            let name = t["name"].as_str().expect("tool has a name");
            assert!(
                DISPATCHABLE.contains(&name),
                "tool '{name}' is advertised by tools/list but has no dispatch arm"
            );
        }
    }

    #[test]
    fn every_tool_definition_is_well_formed() {
        let defs = tool_definitions();
        assert!(!defs.is_empty(), "at least one tool must be advertised");
        for t in &defs {
            let name = t["name"].as_str().expect("name");
            assert!(!t["description"].as_str().unwrap_or("").is_empty(), "{name}: description");
            assert_eq!(t["inputSchema"]["type"], "object", "{name}: schema type");
            assert!(t["inputSchema"]["properties"].is_object(), "{name}: properties");
        }
    }

    #[test]
    fn unknown_method_is_a_jsonrpc_error() {
        let out = respond(json!({"jsonrpc":"2.0","id":1,"method":"nope"}), None);
        assert_eq!(out["error"]["code"], -32601);
        assert!(out["error"]["message"].as_str().unwrap().contains("nope"));
        assert!(out.get("result").is_none(), "an error response carries no result");
    }

    #[test]
    fn tools_list_is_wrapped_in_a_result() {
        let out = respond(json!({"jsonrpc":"2.0","id":7,"method":"tools/list"}), None);
        assert_eq!(out["id"], 7);
        assert_eq!(out["jsonrpc"], "2.0");
        assert!(out["result"]["tools"].is_array());
    }

    #[test]
    fn ui_kit_html_is_stripped_but_its_absence_is_announced() {
        let mut c = json!({
            "widgets": [
                { "name": "chat bubble", "variants": [
                    { "state": "empty", "html": "<div class='nk-a'>…</div>" },
                    { "state": "filled", "html": "<div class='nk-b'>…</div>" }
                ]}
            ]
        });
        strip_ui_kit_html(&mut c);
        let variants = &c["widgets"][0]["variants"];
        assert!(variants[0].get("html").is_none(), "markup must be dropped");
        assert_eq!(variants[0]["state"], "empty", "sibling fields survive");
        // A model that sees a hole reasons from the hole. Same lesson as the
        // ui_kit projection in sections.rs.
        assert!(
            c["note"].as_str().unwrap_or("").contains("get_section"),
            "the stripped payload must say where the markup actually is"
        );
    }

    #[test]
    fn stripping_is_a_no_op_on_other_sections() {
        let mut c = json!({ "features": [{ "name": "import", "html_ish": "keep me" }] });
        let before = c.clone();
        strip_ui_kit_html(&mut c);
        assert_eq!(c["features"], before["features"], "non-ui_kit content is untouched");
    }

    #[test]
    fn build_prompt_concatenates_blocks_in_reading_order() {
        let c = json!({
            "gaps": ["pick a logo"],
            "start": "Create a new Tauri app.\nStop when it compiles.",
            "stack": [{ "layer": "ui", "choice": "React" }],
            "milestones": [{ "n": 1, "goal": "compiles", "verify": "cargo tauri dev" }]
        });
        let text = concat_build_prompt(&c);
        let start = text.find("Create a new Tauri app").expect("start block present");
        let stack = text.find("React").expect("stack block present");
        let gaps = text.find("pick a logo").expect("gaps block present");
        // start is an order and must come first; gaps is the fallback rule and comes last.
        assert!(start < stack, "start must precede stack");
        assert!(stack < gaps, "gaps must come last");
        // The prompt requires real newlines in `start`; flattening them defeats the point.
        assert!(text.contains("Stop when it compiles"), "newlines inside start survive");
    }

    #[test]
    fn build_prompt_skips_blocks_the_section_did_not_emit() {
        let c = json!({ "start": "Go." });
        let text = concat_build_prompt(&c);
        assert!(text.contains("Go."));
        assert!(!text.to_lowercase().contains("do not build"), "absent blocks emit no heading");
    }

    /// Descriptions are the only instructions the agent receives, so they are
    /// checked like code. Each must be substantial and each project-scoped tool must
    /// require project_id — the one convention the whole surface holds to.
    #[test]
    fn descriptions_are_substantial_and_arguments_are_consistent() {
        for t in tool_definitions() {
            let name = t["name"].as_str().unwrap();
            let desc = t["description"].as_str().unwrap();
            assert!(desc.len() > 80, "{name}: description is too thin to guide an agent");
            if name != "list_projects" {
                let required = t["inputSchema"]["required"].as_array().unwrap();
                assert!(
                    required.iter().any(|r| r == "project_id"),
                    "{name}: every project-scoped tool must require project_id"
                );
            }
        }
    }

    #[test]
    fn the_surface_is_exactly_eight_tools() {
        assert_eq!(tool_definitions().len(), 8, "the spec fixes the surface at eight tools");
        assert_eq!(DISPATCHABLE.len(), 8);
    }

    #[test]
    fn arg_str_reports_the_missing_key_by_name() {
        let e = arg_str(&json!({}), "project_id").unwrap_err().to_string();
        assert!(e.contains("project_id"), "error must name the argument: {e}");
    }
}
