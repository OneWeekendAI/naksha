//! Research recommendations the founder chose to build.
//!
//! MVP Scope annotates the locked plan and never rewrites it — that rule exists so a
//! founder can always see which decisions were theirs. But it left the research with
//! nowhere to go: a thing the corpus said the MVP needed was written into `missing`
//! and then ignored by every section downstream, because Feature Breakdown only
//! breaks down features the founder kept. A recommendation you cannot act on is a
//! recommendation the tool did not really make.
//!
//! So adoption is a separate, explicit act. The locked plan stays frozen, the
//! annotation stays an annotation, and what changes is a short list of things the
//! founder ticked. Downstream sections read the plan *and* this list, and every
//! feature that came from here is marked so it never quietly reads as the founder's
//! own idea.
//!
//! Same propose → react → lock shape as plans and research briefs: the model proposes,
//! the human reacts, the phase gate freezes the result.

use anyhow::{Context, Result};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

/// The section whose suggestions can currently be adopted. A constant rather than a
/// parameter because only one section proposes today; the column exists so the second
/// one does not need a second table.
const SOURCE: &str = "mvp_scope";

/// What the founder has adopted, oldest first.
pub async fn list(db: &PgPool, project_id: &str) -> Result<Value> {
    let rows = sqlx::query(
        "SELECT id, source_section, text, because, strength, adopted_at
         FROM adoptions WHERE project_id = $1 ORDER BY adopted_at, text",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    let adopted: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "source_section": r.get::<String, _>("source_section"),
                "text": r.get::<String, _>("text"),
                "because": r.get::<Option<String>, _>("because"),
                "strength": r.get::<Option<String>, _>("strength"),
                "adopted_at": r.get::<String, _>("adopted_at"),
            })
        })
        .collect();

    Ok(json!({ "adopted": adopted, "source": SOURCE }))
}

/// Replace the adopted set with exactly these suggestions.
///
/// Set semantics, not append: the UI is a column of tick boxes, and unticking has to
/// mean something. Each text must match a suggestion the section actually wrote —
/// the request names *which* of the model's proposals to accept, and cannot smuggle
/// in a feature no section ever argued for. That keeps `origin: "research"`
/// downstream honest; a client-supplied string carrying that label would be a lie the
/// blueprint then repeats.
pub async fn set(db: &PgPool, project_id: &str, texts: &[String]) -> Result<Value> {
    // Locking the phase freezes the sections written from these choices. Changing them
    // afterwards would leave a Feature Breakdown specifying features nobody adopted.
    let phase = crate::llm::phase_of(SOURCE).context("mvp_scope belongs to no phase")?;
    phase
        .gate
        .ensure_unlocked(db, project_id, "adopting or dropping a recommendation")
        .await?;

    let offered = offered(db, project_id).await?;
    if offered.is_empty() && !texts.is_empty() {
        anyhow::bail!(
            "there are no recommendations to adopt — write the MVP Scope section first, and if it \
             found nothing missing there is nothing here to accept"
        );
    }

    let mut chosen = Vec::new();
    for t in texts {
        let found = offered.iter().find(|o| o.text == *t).with_context(|| {
            format!(
                "no recommendation matching {t:?} — only what the MVP Scope section proposed can be adopted"
            )
        })?;
        chosen.push(found.clone());
    }

    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM adoptions WHERE project_id = $1 AND source_section = $2")
        .bind(project_id)
        .bind(SOURCE)
        .execute(&mut *tx)
        .await?;

    let now = Utc::now().to_rfc3339();
    for c in &chosen {
        sqlx::query(
            "INSERT INTO adoptions (id, project_id, source_section, text, because, strength, adopted_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(project_id)
        .bind(SOURCE)
        .bind(&c.text)
        .bind(&c.because)
        .bind(&c.strength)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    list(db, project_id).await
}

#[derive(Clone)]
struct Offer {
    text: String,
    because: Option<String>,
    strength: Option<String>,
}

/// The `missing` entries of the latest MVP Scope revision — everything on offer.
async fn offered(db: &PgPool, project_id: &str) -> Result<Vec<Offer>> {
    let row = sqlx::query(
        "SELECT content FROM sections
         WHERE project_id = $1 AND key = $2 AND status = 'done'
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(project_id)
    .bind(SOURCE)
    .fetch_optional(db)
    .await?;

    let Some(row) = row else { return Ok(vec![]) };
    let content: Value = serde_json::from_str(&row.get::<String, _>("content"))?;

    Ok(content
        .get("missing")
        .and_then(|m| m.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|i| {
                    Some(Offer {
                        text: i.get("text")?.as_str()?.to_string(),
                        because: i.get("because").and_then(|b| b.as_str()).map(str::to_string),
                        strength: i.get("strength").and_then(|s| s.as_str()).map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// The adopted list as a section input, or `None` when nothing was adopted.
///
/// `None` rather than an empty array on purpose: an empty block still tells a model
/// there is a thing here to reason about, and the sections that read this are the ones
/// most prone to filling a container because it exists.
pub async fn for_sections(db: &PgPool, project_id: &str) -> Result<Option<Value>> {
    let v = list(db, project_id).await?;
    let adopted = v["adopted"].as_array().cloned().unwrap_or_default();
    if adopted.is_empty() {
        return Ok(None);
    }
    Ok(Some(json!(
        adopted
            .iter()
            .map(|a| json!({ "text": a["text"], "because": a["because"] }))
            .collect::<Vec<_>>()
    )))
}
