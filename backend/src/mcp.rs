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

pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Names with a dispatch arm. Kept beside `dispatch` so adding a tool means editing
/// two adjacent things, and `every_advertised_tool_is_dispatchable` fails loudly if
/// only one of them is edited.
const DISPATCHABLE: &[&str] = &["list_projects"];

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
    let _ = args;
    match name {
        "list_projects" => list_projects(&state.db, owner).await,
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
#[allow(dead_code)]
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
    })]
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
    fn arg_str_reports_the_missing_key_by_name() {
        let e = arg_str(&json!({}), "project_id").unwrap_err().to_string();
        assert!(e.contains("project_id"), "error must name the argument: {e}");
    }
}
