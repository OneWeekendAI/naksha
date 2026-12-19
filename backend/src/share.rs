//! Public blueprint URLs.
//!
//! COMMITTED to the public repo, like `mcp.rs` and unlike `quota.rs`/`auth.rs`.
//!
//! Which imposes one hard rule on every line below: **this file must never name
//! `owner_uid`, `users`, `subscriptions`, `blueprint_credits`, or any other column
//! introduced by `migrations/0004_billing.sql`.** That migration is local-only and
//! absent from a self-hoster's checkout, and a query naming a column that does not
//! exist fails to PLAN — it errors, it does not degrade. Every ownership or plan fact
//! reaches this module as a value passed in, or through the runtime hook below.
//!
//! Three rules, from the spec:
//!   1. Only a finished blueprint is shareable. Finished means the `handoff` phase
//!      gate is locked. Phases chain, so that one boolean means all seven phases are
//!      approved and all eighteen sections are written *and signed off*.
//!   2. Free accounts are public, always, and the control is inert.
//!   3. Paid accounts choose, in both directions, at any time.
//!
//! A lapsed plan reverts to rule 2. That needs no revert job and no scheduled task:
//! `visibility` is *stored* but the public read is `visibility = 'public' OR NOT
//! can_control(owner)`, so entitlement is evaluated at read time. A lapse takes effect
//! the moment it happens and a re-subscribe restores the user's stored choice exactly.
//! Storing the choice rather than overwriting it is what makes re-subscribing
//! non-destructive.

use anyhow::Context;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use rand::Rng;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use std::sync::{Arc, OnceLock};

/* ------------------------------------------------------------------ *
 * The entitlement hook.
 * ------------------------------------------------------------------ */

/// A future that can be returned from a boxed closure. Spelled out rather than pulled
/// from `futures` because this file's dependency list is the public build's.
type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// "May the owner of this project control its visibility?" — a question about
/// `users.plan`, which is a column this file may not name.
///
/// **`Result`, not `bool`, and that is load-bearing.** This one answer is consumed in
/// two places whose safe directions are opposite: on POST, "unknown" must DENY the
/// change; on the public read, `false` means *serve the private blueprint*, because
/// that is what a lapse means. Collapsing "no" and "could not tell" into one `false`
/// would turn a transient database error into a paid user's private blueprint being
/// handed to anyone holding the link. An error is not a lapse, so it travels as one.
pub type ControlCheck = Box<
    dyn for<'a> Fn(&'a PgPool, &'a str) -> BoxFuture<'a, anyhow::Result<bool>> + Send + Sync,
>;

static CONTROL: OnceLock<ControlCheck> = OnceLock::new();

/// Register who may set visibility. Called once at startup by hosted builds, which
/// resolve the project's owner and ask `quota::is_paid`. This is the same shape
/// `frontend/lib/api.ts` uses for `setTokenProvider`, for the same reason: the tracked
/// file has to stay valid standalone in the public repo, so hosted behaviour is
/// *registered into* it rather than imported by it.
pub fn set_control_check(f: ControlCheck) {
    let _ = CONTROL.set(f);
}

/// Unregistered — the self-host case — means everyone may.
///
/// **The default is permissive on purpose.** A restrictive default leaves a
/// self-hoster with a toggle that silently does nothing, which is a bug they cannot
/// diagnose, because the code that would explain it is not in their checkout.
pub async fn can_control(db: &PgPool, project_id: &str) -> anyhow::Result<bool> {
    resolve_control(CONTROL.get(), db, project_id).await
}

/// The decision itself, split from the global so the permissive default is testable
/// without depending on whether some other test in this binary registered a hook
/// first. `None => Ok(true)` is the load-bearing line in this module.
async fn resolve_control(
    hook: Option<&ControlCheck>,
    db: &PgPool,
    project_id: &str,
) -> anyhow::Result<bool> {
    match hook {
        Some(f) => f(db, project_id).await,
        None => Ok(true),
    }
}

/* ------------------------------------------------------------------ *
 * Refusals.
 * ------------------------------------------------------------------ */

/// A refusal is not a failure.
///
/// Carried inside the normal `anyhow` error and downcast in `AppError::into_response`
/// beside `QuotaExceeded`, because the app-wide anyhow→500 would otherwise turn every
/// refusal into a server error. One type rather than two so `main.rs` — which is
/// skip-worktree'd, and every line added to it is a line re-applied by hand after a
/// checkout — grows exactly one downcast arm.
#[derive(Debug)]
pub enum ShareForbidden {
    /// 403. This account may not control visibility.
    NotEntitled,
    /// 400. The body named a visibility that does not exist.
    BadVisibility(String),
}

impl ShareForbidden {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::NotEntitled => StatusCode::FORBIDDEN,
            Self::BadVisibility(_) => StatusCode::BAD_REQUEST,
        }
    }
}

impl std::fmt::Display for ShareForbidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotEntitled => write!(
                f,
                "free blueprints are public. Upgrade to make a blueprint private."
            ),
            Self::BadVisibility(v) => {
                write!(f, "unknown visibility '{v}': expected 'public' or 'private'")
            }
        }
    }
}

impl std::error::Error for ShareForbidden {}

/* ------------------------------------------------------------------ *
 * The token.
 * ------------------------------------------------------------------ */

pub const TOKEN_LEN: usize = 22;
const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// 22 characters of base62 from a CSPRNG. `rand::rng()` is ChaCha-seeded per thread;
/// `random_range` rejects rather than takes a modulus, so the alphabet stays uniform.
fn generate_token() -> String {
    let mut rng = rand::rng();
    (0..TOKEN_LEN).map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())] as char).collect()
}

/// The project's share token, minting one on first ask.
///
/// Deliberately NOT generated in `create_project`: that lives in skip-worktree'd
/// `main.rs`.
///
/// Race-safe by construction rather than by locking. Two concurrent calls both issue
/// the UPDATE; Postgres serialises them on the row, and under READ COMMITTED the
/// loser re-evaluates `share_token IS NULL` against the winner's committed row,
/// matches nothing, and writes nothing. Both then read the same surviving value.
/// Dropping `AND share_token IS NULL` makes the second write clobber the first, and
/// a link already pasted into a group chat starts 404ing.
pub async fn ensure_token(db: &PgPool, project_id: &str) -> anyhow::Result<String> {
    sqlx::query("UPDATE projects SET share_token = $2 WHERE id = $1 AND share_token IS NULL")
        .bind(project_id)
        .bind(generate_token())
        .execute(db)
        .await
        .context("minting a share token")?;

    sqlx::query_scalar::<_, Option<String>>("SELECT share_token FROM projects WHERE id = $1")
        .bind(project_id)
        .fetch_optional(db)
        .await
        .context("reading back the share token")?
        .flatten()
        .context("project not found")
}

/* ------------------------------------------------------------------ *
 * Completeness.
 * ------------------------------------------------------------------ */

/// Finished means the `handoff` gate is locked — not "eighteen rows exist".
///
/// `handoff` requires `verdict` requires `go_to_market` … so the one boolean carries
/// every phase behind it. A section that exists but sits mid-revision at a gate is not
/// finished and must not reach a stranger, which is exactly the case a section count
/// would wave through.
pub async fn is_complete(db: &PgPool, project_id: &str) -> anyhow::Result<bool> {
    crate::gate::HANDOFF.is_locked(db, project_id).await
}

/// What is standing between this blueprint and a shareable link, as prose the control
/// can print verbatim.
///
/// Phase titles, never phase names. A previous build shipped "Approve go_to_market" to
/// a user.
pub async fn blockers(db: &PgPool, project_id: &str) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();

    // `status = 'done'` is the literal the writer uses (sections.rs). Counting in code
    // rather than in SQL keeps the catalogue — which lives in llm::SECTIONS — the one
    // definition of how many sections a blueprint has.
    let written: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT key FROM sections WHERE project_id = $1 AND status = 'done'",
    )
    .bind(project_id)
    .fetch_all(db)
    .await
    .context("counting written sections")?;

    let missing = crate::llm::SECTIONS.iter().filter(|s| !written.iter().any(|k| k == s.key)).count();
    if missing > 0 {
        let noun = if missing == 1 { "section" } else { "sections" };
        out.push(format!("{missing} {noun} still to write"));
    }

    for phase in crate::llm::PHASES {
        if !phase.gate.is_locked(db, project_id).await? {
            out.push(format!("{} is not approved yet", phase.title));
        }
    }

    Ok(out)
}

/* ------------------------------------------------------------------ *
 * Owner-scoped state.
 * ------------------------------------------------------------------ */

const PUBLIC: &str = "public";
const PRIVATE: &str = "private";

async fn stored_visibility(db: &PgPool, project_id: &str) -> anyhow::Result<String> {
    sqlx::query_scalar::<_, String>("SELECT visibility FROM projects WHERE id = $1")
        .bind(project_id)
        .fetch_optional(db)
        .await
        .context("reading visibility")?
        .context("project not found")
}

/// Everything the share control needs to render honestly, computed server-side.
///
/// No fact here is left to the client to derive. The agent-keys build hardcoded a
/// limit in the page and the page lied the moment the server's limit moved.
///
/// `visibility` and `effective_visibility` are separate because they answer different
/// questions: what the user chose, and what a stranger actually gets right now. A
/// lapsed user's control has to show Private-as-chosen *and* public-as-actual, or the
/// disclosure copy has nothing to point at.
///
/// `can_control` is passed in rather than read here so the caller decides once and the
/// GET and POST paths cannot disagree within a request.
pub async fn state(db: &PgPool, project_id: &str, can_control: bool) -> anyhow::Result<Value> {
    let complete = is_complete(db, project_id).await?;
    let visibility = stored_visibility(db, project_id).await?;
    let effective = if can_control && visibility == PRIVATE { PRIVATE } else { PUBLIC };

    // A link that 404s is worse than no link, so the token appears only once the
    // blueprint is finished — and it is minted here, lazily, on the first ask.
    let token = if complete { Some(ensure_token(db, project_id).await?) } else { None };
    // A path, never a URL. The backend does not know the site's host and must not
    // guess it.
    let path = token.as_ref().map(|t| format!("/b/{t}"));
    let blockers = if complete { Vec::new() } else { blockers(db, project_id).await? };

    Ok(json!({
        "complete": complete,
        "blockers": blockers,
        "visibility": visibility,
        "effective_visibility": effective,
        "can_control": can_control,
        "token": token,
        "path": path,
    }))
}

/// Store the owner's choice. Refuses rather than fails when they may not make one.
pub async fn set_visibility(
    db: &PgPool,
    project_id: &str,
    can_control: bool,
    visibility: &str,
) -> anyhow::Result<Value> {
    if visibility != PUBLIC && visibility != PRIVATE {
        return Err(anyhow::Error::new(ShareForbidden::BadVisibility(visibility.to_string())));
    }
    if !can_control {
        return Err(anyhow::Error::new(ShareForbidden::NotEntitled));
    }

    sqlx::query("UPDATE projects SET visibility = $2 WHERE id = $1")
        .bind(project_id)
        .bind(visibility)
        .execute(db)
        .await
        .context("storing visibility")?;

    state(db, project_id, can_control).await
}

/* ------------------------------------------------------------------ *
 * The public payload.
 * ------------------------------------------------------------------ */

/// What a stranger with the link gets, or `None` for all three invisible cases:
/// unknown token, unfinished blueprint, effectively private. The caller turns every
/// one of them into the same 404 — a 403 would confirm that a blueprint exists behind
/// that token, which is the one bit an enumerator wants, and it is the same reasoning
/// `auth::owner_middleware` already uses on another user's project.
///
/// Deliberately excluded, and asserted on the serialized keys in the tests below:
/// any owner identity, cost (a business number, not a blueprint fact), the corpus
/// (`pages`, `chunks` — citations link to the original page, which is where a reader
/// should go anyway), research answers and the brief (the method is the founder's
/// working; a shared blueprint is the conclusion), run and revision history, gate
/// feedback, adoption state, and the share token itself.
pub async fn shared(db: &PgPool, token: &str) -> anyhow::Result<Option<Value>> {
    // Column list is explicit, not `*`: a `SELECT *` here would pick up whatever a
    // later migration adds to `projects` and hand it to a stranger.
    let row = sqlx::query(
        "SELECT p.id, p.created_at, p.form, p.visibility,
                (SELECT pl.plan FROM plans pl
                  WHERE pl.project_id = p.id AND pl.locked_at IS NOT NULL
                  ORDER BY pl.revision DESC LIMIT 1) AS locked_plan
         FROM projects p WHERE p.share_token = $1",
    )
    .bind(token)
    .fetch_optional(db)
    .await
    .context("resolving share token")?;

    let Some(row) = row else { return Ok(None) };
    let project_id: String = row.get("id");

    if !is_complete(db, &project_id).await? {
        return Ok(None);
    }

    // Read time, not write time. This single line is the whole lapse story: a plan
    // that lapsed a second ago already reads as unentitled here, and a re-subscribe
    // restores the stored choice with nothing to undo.
    //
    // The `?` is the other half of it. `false` here PUBLISHES a blueprint the user
    // chose to hide, which is right for a lapse and catastrophic for a database blip,
    // so a hook that could not answer propagates out as a 500 rather than being read
    // as "their plan ended". Never publish on an error.
    let visibility: String = row.get("visibility");
    if visibility == PRIVATE && can_control(db, &project_id).await? {
        return Ok(None);
    }

    let form: Value = serde_json::from_str(&row.get::<String, _>("form")).unwrap_or_else(|_| json!({}));
    let plan: Value = row
        .get::<Option<String>, _>("locked_plan")
        .and_then(|p| serde_json::from_str(&p).ok())
        .unwrap_or_else(|| json!({}));

    // The same two branches `llm::market_block` uses: a missing key and "not sure"
    // read the same to a person and both mean "the founder did not state one".
    let market = form
        .get("market")
        .and_then(|m| m.as_str())
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "not sure");

    let phases: Vec<Value> = crate::llm::PHASES
        .iter()
        .map(|p| json!({ "phase": p.name, "title": p.title, "keys": p.keys }))
        .collect();

    Ok(Some(json!({
        "idea": plan.get("one_liner").and_then(|v| v.as_str()).unwrap_or(""),
        "market": market,
        "created_at": row.get::<String, _>("created_at"),
        "phases": phases,
        "sections": public_sections(db, &project_id).await?,
    })))
}

/// Latest written revision of every catalogue section, in reading order. Four fields
/// each and no more — `support`/`confidence` and citation urls already ride inside
/// `content`, so the honesty meter computes client-side with nothing new added here.
async fn public_sections(db: &PgPool, project_id: &str) -> anyhow::Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT s.key, s.seq, s.content FROM sections s
         JOIN (SELECT key, MAX(revision) AS r FROM sections
                WHERE project_id = $1 AND status = 'done' GROUP BY key) m
           ON m.key = s.key AND m.r = s.revision
         WHERE s.project_id = $2 AND s.status = 'done'
         ORDER BY s.seq",
    )
    .bind(project_id)
    .bind(project_id)
    .fetch_all(db)
    .await
    .context("reading sections for the public payload")?;

    Ok(rows
        .iter()
        .filter_map(|r| {
            let key: String = r.get("key");
            // A row whose key is no longer in the catalogue is not rendered, so it is
            // not shipped either.
            let spec = crate::llm::section_spec(&key)?;
            Some(json!({
                "key": key,
                "title": spec.title,
                "seq": r.get::<i64, _>("seq"),
                "content": serde_json::from_str::<Value>(&r.get::<String, _>("content"))
                    .unwrap_or_else(|_| json!({})),
            }))
        })
        .collect())
}

/* ------------------------------------------------------------------ *
 * Routes.
 * ------------------------------------------------------------------ */

/// `GET /shared/{token}` — no credential.
///
/// Mounted **outside** the Firebase auth layers by `main.rs`, in the same position
/// `/health` and `/mcp` occupy. That placement is load-bearing and was learned the
/// hard way on the MCP build: mounted inside, `auth::middleware` 401s a request with
/// no `Authorization` header, which is every request this route will ever receive;
/// and `auth::owner_middleware` resolves a project from a `/projects/{id}/…` path
/// this route does not have.
pub fn public_router() -> Router<Arc<crate::AppState>> {
    Router::new().route("/shared/{token}", get(shared_handler))
}

/// The two owner-scoped routes. Mounted **inside** the auth layers, under
/// `/projects/{id}/…` so `auth::owner_middleware` covers them with no changes.
pub fn owner_router() -> Router<Arc<crate::AppState>> {
    Router::new().route("/projects/{id}/share", get(get_share).post(post_share))
}

async fn shared_handler(State(state): State<Arc<crate::AppState>>, Path(token): Path<String>) -> Response {
    match shared(&state.db, &token).await {
        Ok(Some(v)) => Json(v).into_response(),
        // Plain body. There is nothing useful to say that would not also say which of
        // the three reasons applied.
        Ok(None) => (StatusCode::NOT_FOUND, "not found").into_response(),
        Err(e) => {
            // A genuine failure is still a 500: it happens before we know whether the
            // token resolves, so it confirms nothing, and silently 404ing it would
            // hide the outage behind the feature's own normal answer.
            eprintln!("share: GET /shared/{token}: {e:#}");
            (StatusCode::INTERNAL_SERVER_ERROR, "error").into_response()
        }
    }
}

async fn get_share(
    State(app): State<Arc<crate::AppState>>,
    Path(id): Path<String>,
) -> crate::Result<Json<Value>> {
    // Propagates rather than defaulting: a control that renders "free blueprints are
    // public" during a database blip is a lie about the user's own plan, and they
    // would act on it.
    let allowed = can_control(&app.db, &id).await?;
    Ok(Json(state(&app.db, &id, allowed).await?))
}

#[derive(Deserialize)]
struct VisibilityReq {
    visibility: String,
}

async fn post_share(
    State(app): State<Arc<crate::AppState>>,
    Path(id): Path<String>,
    Json(body): Json<VisibilityReq>,
) -> crate::Result<Json<Value>> {
    let allowed = can_control(&app.db, &id).await?;
    Ok(Json(set_visibility(&app.db, &id, allowed, &body.visibility).await?))
}

/* ------------------------------------------------------------------ *
 * Tests.
 *
 * Requires DATABASE_URL; skips rather than fails without one, matching gate.rs and
 * quota.rs, so `cargo test` on a machine with no Postgres stays green.
 * ------------------------------------------------------------------ */
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// Migrations are run once per test binary rather than assumed, because 0006 is
    /// new: without this the first share test to touch `visibility` races whichever
    /// other test happens to apply it, and the suite is red exactly once on any
    /// database that has not seen this build yet.
    async fn pool() -> Option<PgPool> {
        static MIGRATED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
        let url = std::env::var("DATABASE_URL").ok()?;
        let db = sqlx::postgres::PgPoolOptions::new().max_connections(8).connect(&url).await.ok()?;
        MIGRATED.get_or_init(|| async { crate::db::migrate(&db).await.expect("migrations") }).await;
        Some(db)
    }

    /* --- the test entitlement hook -------------------------------------------- *
     * CONTROL is a process-global OnceLock, so the hook is registered exactly once
     * per test binary and answers from a set keyed by project id. Every test uses a
     * fresh uuid project, so tests that need different answers still run in parallel
     * without racing each other. The permissive-default case does NOT go through the
     * global — it exercises `resolve_control(None, …)` directly, which is the line
     * that would otherwise be untestable once any test registered a hook.
     * -------------------------------------------------------------------------- */

    fn unentitled() -> &'static Mutex<HashSet<String>> {
        static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(HashSet::new()))
    }

    /// Projects whose entitlement lookup "fails" — the database-blip case, which is a
    /// third answer and not a synonym for unentitled.
    fn unanswerable() -> &'static Mutex<HashSet<String>> {
        static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(HashSet::new()))
    }

    fn install_test_hook() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            set_control_check(Box::new(|_db, project_id| {
                let broken = unanswerable().lock().unwrap().contains(project_id);
                let unentitled = unentitled().lock().unwrap().contains(project_id);
                Box::pin(async move {
                    if broken {
                        anyhow::bail!("resolving the project owner's plan: connection reset");
                    }
                    Ok(!unentitled)
                })
            }));
        });
    }

    fn mark_unentitled(project_id: &str) {
        unentitled().lock().unwrap().insert(project_id.to_string());
    }

    fn mark_entitled(project_id: &str) {
        unentitled().lock().unwrap().remove(project_id);
    }

    fn mark_unanswerable(project_id: &str) {
        unanswerable().lock().unwrap().insert(project_id.to_string());
    }

    /// Restores `FIREBASE_PROJECT_ID` (or its absence) on drop. The variable is
    /// process-global and this binary's auth middleware reads it, so a test that
    /// leaves it set is a landmine armed for whoever writes the next one.
    struct EnvGuard {
        key: &'static str,
        prev: Option<String>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let prev = std::env::var(key).ok();
            unsafe { std::env::set_var(key, value) };
            Self { key, prev }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.prev.take() {
                Some(v) => unsafe { std::env::set_var(self.key, v) },
                None => unsafe { std::env::remove_var(self.key) },
            }
        }
    }

    /* --- seeding -------------------------------------------------------------- */

    /// A project with no owner_uid — this file's whole point is that it never needs
    /// one, and the seed must not need one either.
    async fn seed_project(db: &PgPool) -> String {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        sqlx::query("INSERT INTO projects (id, created_at, form) VALUES ($1, $2, $3)")
            .bind(&id)
            .bind(chrono::Utc::now().to_rfc3339())
            .bind(r#"{"what":"chase late invoices","market":"India"}"#)
            .execute(db)
            .await
            .unwrap();
        id
    }

    async fn write_section(db: &PgPool, project_id: &str, key: &str, seq: i64) {
        sqlx::query(
            "INSERT INTO sections (id, project_id, key, seq, revision, status, content, created_at)
             VALUES ($1, $2, $3, $4, 1, 'done', $5, $6)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(project_id)
        .bind(key)
        .bind(seq)
        .bind(json!({ "body": format!("{key} text"), "support": "cited" }).to_string())
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(db)
        .await
        .unwrap();
    }

    /// Every one of the eighteen catalogue sections written, and a locked plan — but
    /// no gate approved. This is the shape the completeness test hinges on.
    async fn seed_all_sections(db: &PgPool, project_id: &str) {
        for s in crate::llm::SECTIONS {
            write_section(db, project_id, s.key, s.seq).await;
        }
        crate::gate::PLAN
            .insert(db, project_id, 1, &json!({ "one_liner": "a bot that chases late invoices" }), &[])
            .await
            .unwrap();
        crate::gate::PLAN.lock(db, project_id).await.unwrap();
    }

    /// …and now every phase gate locked too. Finished.
    async fn approve_every_phase(db: &PgPool, project_id: &str) {
        for phase in crate::llm::PHASES {
            phase.gate.insert(db, project_id, 1, &json!({ "ok": true }), &[]).await.unwrap();
            phase.gate.lock(db, project_id).await.unwrap();
        }
    }

    async fn cleanup(db: &PgPool, project_id: &str) {
        for t in ["sections", "phase_gates", "plans"] {
            sqlx::query(&format!("DELETE FROM {t} WHERE project_id = $1"))
                .bind(project_id)
                .execute(db)
                .await
                .unwrap();
        }
        sqlx::query("DELETE FROM projects WHERE id = $1").bind(project_id).execute(db).await.unwrap();
    }

    /* --- token ---------------------------------------------------------------- */

    #[test]
    fn a_token_is_22_base62_characters_and_not_reused() {
        let a = generate_token();
        let b = generate_token();
        assert_eq!(a.chars().count(), TOKEN_LEN);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric()), "base62 only: {a}");
        assert_ne!(a, b);
    }

    /// Idempotence, checked sequentially. This is the deterministic half of the
    /// `AND share_token IS NULL` proof — without the guard the second call overwrites
    /// and this fails every single run, where the concurrent version fails only often.
    #[tokio::test]
    async fn ensure_token_is_idempotent() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;

        let first = ensure_token(&db, &id).await.unwrap();
        let second = ensure_token(&db, &id).await.unwrap();
        assert_eq!(first, second, "a second ask must not mint a new token");

        cleanup(&db, &id).await;
    }

    /// The race the `WHERE share_token IS NULL` exists to prevent. A token that moves
    /// after being pasted into a group chat is a link that 404s.
    ///
    /// NOTE the flavor. On a current-thread runtime this test passes with the guard
    /// deleted — one thread drives both futures and the first UPDATE lands before the
    /// second reads. That exact trap wasted a cycle on the quota build. So: a
    /// multi-thread runtime, two real `spawn`s, a `Barrier` releasing them together,
    /// and eight rounds, because one round of a race proves nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_ensure_token_yields_exactly_one_token() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };

        const CALLERS: usize = 4;
        for round in 0..16 {
            let id = seed_project(&db).await;

            let gate = Arc::new(tokio::sync::Barrier::new(CALLERS));
            let mut handles = Vec::new();
            for _ in 0..CALLERS {
                let (db, id, gate) = (db.clone(), id.clone(), gate.clone());
                handles.push(tokio::spawn(async move {
                    gate.wait().await;
                    ensure_token(&db, &id).await
                }));
            }
            let mut seen = Vec::new();
            for h in handles {
                seen.push(h.await.expect("task must not panic").expect("ensure_token must not error"));
            }

            // Every caller must have been handed the same string, AND it must be the
            // one actually in the row — a later write landing after every read would
            // satisfy the first check on its own.
            let stored: Option<String> =
                sqlx::query_scalar("SELECT share_token FROM projects WHERE id = $1")
                    .bind(&id)
                    .fetch_one(&db)
                    .await
                    .unwrap();
            let distinct: HashSet<&String> = seen.iter().collect();
            assert_eq!(
                distinct.len(),
                1,
                "round {round}: {CALLERS} concurrent callers were handed {} different tokens: {seen:?}",
                distinct.len()
            );
            assert_eq!(
                Some(seen[0].clone()),
                stored,
                "round {round}: the token handed out is not the token stored"
            );

            cleanup(&db, &id).await;
        }
    }

    /* --- completeness --------------------------------------------------------- */

    /// Eighteen sections written is NOT finished. This is the test that fails if
    /// completeness is ever redefined as a section count.
    #[tokio::test]
    async fn all_eighteen_sections_written_is_not_complete_until_handoff_is_locked() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;
        seed_all_sections(&db, &id).await;

        assert_eq!(crate::llm::SECTIONS.len(), 18, "the catalogue is eighteen sections");
        assert!(
            !is_complete(&db, &id).await.unwrap(),
            "every section written but no gate approved must not be complete"
        );

        approve_every_phase(&db, &id).await;
        assert!(is_complete(&db, &id).await.unwrap(), "a locked handoff gate is complete");

        cleanup(&db, &id).await;
    }

    /// Prose, and phase TITLES. "Approve go_to_market" shipped to a user once.
    #[tokio::test]
    async fn blockers_read_as_prose_and_name_phases_by_title() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;

        // Fourteen of eighteen written leaves four, which is the count the control's
        // copy is written around.
        for s in crate::llm::SECTIONS.iter().take(14) {
            write_section(&db, &id, s.key, s.seq).await;
        }

        let b = blockers(&db, &id).await.unwrap();
        assert!(b.iter().any(|x| x == "4 sections still to write"), "got {b:?}");
        assert!(b.iter().any(|x| x == "Go to Market is not approved yet"), "got {b:?}");
        assert!(
            !b.iter().any(|x| x.contains("go_to_market")),
            "a phase name must never reach a user: {b:?}"
        );

        cleanup(&db, &id).await;
    }

    /* --- the hook ------------------------------------------------------------- */

    /// The self-hoster's case. A restrictive default gives them a toggle that silently
    /// does nothing and no code in their checkout to explain why.
    #[tokio::test]
    async fn an_unregistered_hook_lets_everyone_control_visibility() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        assert!(
            resolve_control(None, &db, "any-project").await.unwrap(),
            "unregistered must mean permissive"
        );

        let deny: ControlCheck = Box::new(|_db, _id| Box::pin(async { Ok(false) }));
        assert!(
            !resolve_control(Some(&deny), &db, "any-project").await.unwrap(),
            "a registered hook decides"
        );

        // And a hook that could not answer is neither of those two.
        let broken: ControlCheck = Box::new(|_db, _id| Box::pin(async { anyhow::bail!("down") }));
        assert!(
            resolve_control(Some(&broken), &db, "any-project").await.is_err(),
            "an unanswerable lookup must stay an error, not collapse into a bool"
        );
    }

    /* --- owner-scoped state --------------------------------------------------- */

    #[tokio::test]
    async fn an_incomplete_project_gets_blockers_and_no_link() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;

        let s = state(&db, &id, true).await.unwrap();
        assert_eq!(s["complete"], false);
        assert!(s["token"].is_null(), "no link before the blueprint is finished");
        assert!(s["path"].is_null());
        assert!(!s["blockers"].as_array().unwrap().is_empty());

        cleanup(&db, &id).await;
    }

    #[tokio::test]
    async fn a_finished_project_gets_a_path_and_never_a_url() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;
        seed_all_sections(&db, &id).await;
        approve_every_phase(&db, &id).await;

        let s = state(&db, &id, true).await.unwrap();
        assert_eq!(s["complete"], true);
        assert_eq!(s["blockers"].as_array().unwrap().len(), 0);
        let token = s["token"].as_str().expect("a finished blueprint has a token");
        assert_eq!(s["path"], json!(format!("/b/{token}")));
        let path = s["path"].as_str().unwrap();
        assert!(path.starts_with("/b/"), "a path, not a URL: {path}");
        assert!(!path.contains("://"), "the backend does not know the host: {path}");

        cleanup(&db, &id).await;
    }

    /// The two visibility fields answer different questions, and a lapsed user's
    /// control needs both to say anything honest.
    #[tokio::test]
    async fn effective_visibility_ignores_a_stored_private_when_the_owner_cannot_control() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;
        set_visibility(&db, &id, true, "private").await.unwrap();

        let paid = state(&db, &id, true).await.unwrap();
        assert_eq!(paid["visibility"], "private");
        assert_eq!(paid["effective_visibility"], "private");

        let lapsed = state(&db, &id, false).await.unwrap();
        assert_eq!(lapsed["visibility"], "private", "the stored choice survives the lapse");
        assert_eq!(lapsed["effective_visibility"], "public", "but a stranger gets public");

        cleanup(&db, &id).await;
    }

    #[tokio::test]
    async fn setting_visibility_is_refused_typed_not_failed() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;

        let err = set_visibility(&db, &id, false, "private").await.unwrap_err();
        let f = err.downcast_ref::<ShareForbidden>().expect("the refusal is typed");
        assert_eq!(f.status(), StatusCode::FORBIDDEN);

        let err = set_visibility(&db, &id, true, "unlisted").await.unwrap_err();
        let f = err.downcast_ref::<ShareForbidden>().expect("a bad value is typed too");
        assert_eq!(f.status(), StatusCode::BAD_REQUEST);
        assert!(f.to_string().contains("unlisted"), "the message names what was sent");

        // The refusal left nothing behind.
        assert_eq!(stored_visibility(&db, &id).await.unwrap(), "public");

        cleanup(&db, &id).await;
    }

    #[tokio::test]
    async fn a_fresh_project_defaults_to_public_and_the_migration_is_idempotent() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        // Re-running the migrator is a no-op — the ledger, not the catalogue, decides.
        crate::db::migrate(&db).await.unwrap();
        let id = seed_project(&db).await;
        assert_eq!(
            stored_visibility(&db, &id).await.unwrap(),
            "public",
            "the free-tier rule is the schema default"
        );
        cleanup(&db, &id).await;
    }

    /* --- the public read ------------------------------------------------------ */

    #[tokio::test]
    async fn an_unknown_token_is_invisible() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        assert!(shared(&db, "nosuchtokennosuchtoken").await.unwrap().is_none());
    }

    /// The three-way indistinguishability, and the lapse path, on one project.
    #[tokio::test]
    async fn unfinished_then_private_then_lapsed_public() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        install_test_hook();
        let id = seed_project(&db).await;
        seed_all_sections(&db, &id).await;
        let token = ensure_token(&db, &id).await.unwrap();

        // (1) Every section written, no handoff gate: invisible.
        assert!(
            shared(&db, &token).await.unwrap().is_none(),
            "an unapproved handoff must 404 even with all eighteen sections written"
        );

        approve_every_phase(&db, &id).await;
        assert!(shared(&db, &token).await.unwrap().is_some(), "finished and public is visible");

        // (2) Private, chosen by an entitled owner: invisible.
        set_visibility(&db, &id, true, "private").await.unwrap();
        assert!(
            shared(&db, &token).await.unwrap().is_none(),
            "private plus an entitled owner must 404"
        );

        // (3) The plan lapses. Nothing about the row changes — the hook's answer does.
        // This is what proves entitlement is evaluated at READ time rather than stored.
        mark_unentitled(&id);
        assert!(
            shared(&db, &token).await.unwrap().is_some(),
            "a lapsed plan reverts to the free rule and the blueprint is public again"
        );
        assert_eq!(
            stored_visibility(&db, &id).await.unwrap(),
            "private",
            "the stored choice is untouched, so re-subscribing restores it exactly"
        );

        // (4) Re-subscribed: private again, with no write anywhere.
        mark_entitled(&id);
        assert!(shared(&db, &token).await.unwrap().is_none(), "re-subscribing is non-destructive");

        mark_entitled(&id);
        cleanup(&db, &id).await;
    }

    /// **Asserted on the serialized JSON keys, not on the struct.** A field added to a
    /// shared type later is exactly how a leak happens, and a struct-level review will
    /// not catch it. This walks every key at every depth of the real response body.
    #[tokio::test]
    async fn the_public_payload_leaks_nothing() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;
        seed_all_sections(&db, &id).await;
        approve_every_phase(&db, &id).await;
        let token = ensure_token(&db, &id).await.unwrap();

        let payload = shared(&db, &token).await.unwrap().expect("visible");
        let text = serde_json::to_string(&payload).unwrap();

        let mut keys = Vec::new();
        collect_keys(&payload, &mut keys);
        for banned in [
            "owner_uid",
            "email",
            "display_name",
            "cost",
            "cost_usd",
            "pages",
            "chunks",
            "research_answers",
            "share_token",
            "billed",
            "plan_period_end",
        ] {
            assert!(!keys.iter().any(|k| k == banned), "leaked key '{banned}' in {keys:?}");
        }
        // The token is the URL, so it must not also be a field inside the body.
        assert!(!text.contains(&token), "the share token itself must not appear in the payload");

        // …and the shape the frontend was frozen against is actually there.
        assert!(payload["idea"].as_str().unwrap().contains("late invoices"));
        assert_eq!(payload["market"], "India");
        assert_eq!(payload["sections"].as_array().unwrap().len(), 18);
        assert_eq!(payload["phases"].as_array().unwrap().len(), 7);
        let s0 = &payload["sections"][0];
        let mut section_keys: Vec<String> =
            s0.as_object().unwrap().keys().cloned().collect();
        section_keys.sort();
        assert_eq!(section_keys, ["content", "key", "seq", "title"], "sections carry four fields");
        let mut top: Vec<String> = payload.as_object().unwrap().keys().cloned().collect();
        top.sort();
        assert_eq!(top, ["created_at", "idea", "market", "phases", "sections"]);

        cleanup(&db, &id).await;
    }

    fn collect_keys(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, child) in m {
                    out.push(k.clone());
                    collect_keys(child, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|c| collect_keys(c, out)),
            _ => {}
        }
    }

    /* --- the wiring, over real HTTP ------------------------------------------- *
     * These start an actual server because the thing under test IS the layering:
     * whether an unauthenticated GET reaches the handler while hosted auth is on.
     * Asserting that against the functions above would prove nothing about it.
     * -------------------------------------------------------------------------- */

    /// Just the public route, with no auth layers and so no `FIREBASE_PROJECT_ID` to
    /// set. Used where the thing under test is the handler's status mapping rather
    /// than the layering.
    async fn spawn_public_only(db: &PgPool) -> String {
        let state = Arc::new(crate::AppState {
            db: db.clone(),
            llm: crate::llm::DeepSeek::new("test-key-unused".into()),
        });
        let app = Router::new().merge(public_router()).with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    /// **A database blip must never publish a private blueprint.**
    ///
    /// `can_control == false` means "their plan lapsed", and on the public read that
    /// deliberately SERVES the document. So an entitlement lookup that merely failed
    /// must not be read as `false`. With the hook returning a bare `bool` this test
    /// gets a 200 and the blueprint in the body — the leak, stated as a test.
    #[tokio::test]
    async fn an_unanswerable_entitlement_lookup_never_publishes_a_private_blueprint() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        install_test_hook();
        let id = seed_project(&db).await;
        seed_all_sections(&db, &id).await;
        approve_every_phase(&db, &id).await;
        set_visibility(&db, &id, true, "private").await.unwrap();
        let token = ensure_token(&db, &id).await.unwrap();

        // Entitled owner, private: hidden, and the hook is answering.
        assert!(shared(&db, &token).await.unwrap().is_none(), "private starts hidden");

        // Now the lookup breaks. Not a lapse — an outage.
        mark_unanswerable(&id);
        assert!(
            shared(&db, &token).await.is_err(),
            "an unanswerable lookup must propagate, not read as a lapse"
        );

        // …and through the real handler, where the alternative would be a 200.
        let base = spawn_public_only(&db).await;
        let r = reqwest::Client::new().get(format!("{base}/shared/{token}")).send().await.unwrap();
        let status = r.status().as_u16();
        let body = r.text().await.unwrap();
        assert_ne!(status, 200, "a private blueprint was served during a lookup failure");
        assert_eq!(status, 500, "an outage is a 500, not the feature's normal answer");
        assert!(!body.contains("problem_statement"), "the blueprint must not be in the body");

        unanswerable().lock().unwrap().remove(&id);
        cleanup(&db, &id).await;
    }

    /// Mirrors main.rs: owner routes inside the auth layers, public route outside.
    async fn spawn_hosted(db: &PgPool) -> String {
        let state = Arc::new(crate::AppState {
            db: db.clone(),
            llm: crate::llm::DeepSeek::new("test-key-unused".into()),
        });
        let pool = db.clone();
        let app = Router::new()
            .merge(owner_router())
            .layer(axum::middleware::from_fn(crate::auth::owner_middleware))
            .layer(axum::middleware::from_fn(crate::auth::middleware))
            .layer(axum::middleware::from_fn(
                move |mut req: axum::extract::Request, next: axum::middleware::Next| {
                    let pool = pool.clone();
                    async move {
                        req.extensions_mut().insert(pool);
                        next.run(req).await
                    }
                },
            ))
            .route("/health", get(|| async { "ok" }))
            .merge(public_router())
            .with_state(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    /// A Firebase-shaped JWT: RS256 header with a kid, three dot-separated base64url
    /// segments. Structurally real, cryptographically junk — which is the point. The
    /// public route must not care either way.
    const FIREBASE_SHAPED_JWT: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6ImFiYzEyMyIsInR5cCI6IkpXVCJ9.\
eyJpc3MiOiJodHRwczovL3NlY3VyZXRva2VuLmdvb2dsZS5jb20vbmFrc2hhIiwiYXVkIjoibmFrc2hhIiwic3ViIjoidWlkLTEiLCJleHAiOjk5OTk5OTk5OTl9.\
c2lnbmF0dXJl";

    #[tokio::test]
    async fn the_public_route_needs_no_credential_while_hosted_auth_is_active() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        // The route placement only matters when the layers are armed, and
        // auth::middleware reads FIREBASE_PROJECT_ID. Without this the test proves
        // nothing about placement — it would pass with the route mounted inside.
        // The guard puts the variable back, so this test leaves no trap set for the
        // next one written in this binary.
        let _env = EnvGuard::set("FIREBASE_PROJECT_ID", "naksha-test");

        let id = seed_project(&db).await;
        seed_all_sections(&db, &id).await;
        approve_every_phase(&db, &id).await;
        let token = ensure_token(&db, &id).await.unwrap();

        let base = spawn_hosted(&db).await;
        let client = reqwest::Client::new();

        let r = client.get(format!("{base}/shared/{token}")).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 200, "no Authorization header must still be 200");
        let body: Value = r.json().await.unwrap();
        assert_eq!(body["sections"].as_array().unwrap().len(), 18);

        // A Firebase-shaped bearer in the same slot must be ignored, not verified.
        // Mounted inside the layers this is a 401; a handler that tried to parse it
        // would panic.
        let r = client
            .get(format!("{base}/shared/{token}"))
            .header("Authorization", format!("Bearer {FIREBASE_SHAPED_JWT}"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 200, "a JWT in the header must not 401 the public route");

        // And an owner route on the same app IS gated, which is what proves the layers
        // were actually armed for the two assertions above.
        let r = client.get(format!("{base}/projects/{id}/share")).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 401, "the owner route must still require auth");

        // Unknown token: 404, plain body, nothing that distinguishes it from private.
        let r = client.get(format!("{base}/shared/nosuchtokennosuchtoken")).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 404);
        assert!(!r.text().await.unwrap().contains("private"));

        cleanup(&db, &id).await;
    }

    /// The refusal must arrive as a 403 through the real response boundary, not as the
    /// 500 the app-wide anyhow handler would otherwise produce.
    #[tokio::test]
    async fn post_by_an_unentitled_owner_is_403_not_500() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let id = seed_project(&db).await;

        // Straight through AppError, exactly as axum would.
        let err = set_visibility(&db, &id, false, "private").await.unwrap_err();
        let resp = crate::AppError(err).into_response();
        assert_eq!(resp.status().as_u16(), 403, "a refusal is not a failure");

        let err = set_visibility(&db, &id, true, "sideways").await.unwrap_err();
        assert_eq!(crate::AppError(err).into_response().status().as_u16(), 400);

        cleanup(&db, &id).await;
    }
}
