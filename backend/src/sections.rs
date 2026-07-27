use crate::llm::{self, SectionSpec};
use anyhow::{Context, anyhow};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

/// Everything a section agent is allowed to see, assembled once per run so a
/// multi-section run doesn't re-query the database per section.
struct Inputs {
    form: Value,
    plan: Value,
    brief: Value,
    answers: Vec<(String, Value)>, // (category, answer-with-question)
}

/// Sections may only be written on top of APPROVED research. The whole point of
/// the research lock is that what a section cites cannot move afterwards; writing
/// sections against an unapproved corpus would produce citations to evidence the
/// user never agreed was correct.
async fn load_inputs(db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<Inputs> {
    let row = sqlx::query(
        "SELECT p.form, pl.plan FROM projects p
         JOIN plans pl ON pl.project_id = p.id AND pl.locked_at IS NOT NULL
         WHERE p.id = $1 ORDER BY pl.revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?
    .context("project not found or has no locked plan — approve a plan first")?;

    let brief_row = sqlx::query(
        "SELECT brief FROM research_briefs
         WHERE project_id = $1 AND locked_at IS NOT NULL
         ORDER BY revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?
    .context(
        "research is not approved yet — sections cite the locked corpus, so approve the research brief first",
    )?;

    let answer_rows = sqlx::query(
        "SELECT seq, question, category, answer FROM research_answers
         WHERE project_id = $1 ORDER BY seq",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    let mut answers = Vec::new();
    for r in &answer_rows {
        let mut a: Value = serde_json::from_str(&r.get::<String, _>("answer"))?;
        // The retrieved-chunk list is for auditing retrieval, not for writing prose —
        // dropping it keeps the section prompt an order of magnitude smaller.
        if let Some(obj) = a.as_object_mut() {
            obj.remove("retrieved");
        }
        answers.push((
            r.get::<String, _>("category"),
            json!({
                "seq": r.get::<i64, _>("seq"),
                "question": r.get::<String, _>("question"),
                "answer": a,
            }),
        ));
    }

    Ok(Inputs {
        form: serde_json::from_str(&row.get::<String, _>("form"))?,
        plan: serde_json::from_str(&row.get::<String, _>("plan"))?,
        brief: serde_json::from_str(&brief_row.get::<String, _>("brief"))?,
        answers,
    })
}

/// A phase title with "the" in front, unless it brought its own.
///
/// Phase titles are mostly bare nouns — "Foundation", "Market" — that need an
/// article to read as a sentence. "The Case Against" does not, and gluing one on
/// produced "approve the the case against first".
fn article(title: &str) -> String {
    let lower = title.to_lowercase();
    if lower.starts_with("the ") || lower.starts_with("a ") || lower.starts_with("an ") {
        lower
    } else {
        format!("the {lower}")
    }
}

/// Write one section. Generic over the spec — adding a section means adding a
/// SectionSpec, never another function like this one.
pub async fn run_section(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
    key: &str,
) -> anyhow::Result<Value> {
    let spec = llm::section_spec(key).ok_or_else(|| anyhow!("unknown section '{key}'"))?;
    let inputs = load_inputs(db, project_id).await?;
    write_one(db, llm, project_id, spec, &inputs).await
}

/// Write every section in a group, in seq order, persisting each as it completes.
/// A later failure never discards an earlier success.
/// `run_id`, when present, receives coarse progress. Seventeen sections take ~10 minutes
/// with no request held open, so "which one is it on" is the only thing the user can
/// meaningfully watch — and each section already persists on completion, so reporting it
/// costs one extra UPDATE per section.
pub async fn run_group(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
    keys: &[&str],
    run_id: Option<&str>,
) -> anyhow::Result<Value> {
    let inputs = load_inputs(db, project_id).await?;
    let mut written = Vec::new();
    let mut failed = Vec::new();

    for (i, key) in keys.iter().enumerate() {
        let spec = llm::section_spec(key).ok_or_else(|| anyhow!("unknown section '{key}'"))?;
        if let Some(run) = run_id {
            let patch = json!({ "done": i, "total": keys.len(), "current": key });
            // Progress is a courtesy to the UI; failing to report it must not fail the run.
            if let Err(e) = crate::runs::progress(db, run, patch).await {
                eprintln!("progress update failed: {e:#}");
            }
        }
        match write_one(db, llm, project_id, spec, &inputs).await {
            Ok(v) => written.push(v),
            Err(e) => {
                // Record the failure against the section so it's visible in the UI,
                // then keep going — one bad section shouldn't cost the others.
                let msg = format!("{e:#}");
                eprintln!("section '{key}' failed: {msg}");
                let _ = insert_section(db, project_id, spec, 1, &json!({}), "failed", Some(&msg)).await;
                failed.push(json!({ "key": key, "error": msg }));
            }
        }
    }

    if let Some(run) = run_id {
        let _ = crate::runs::progress(db, run, json!({ "done": keys.len(), "total": keys.len(), "current": null })).await;
    }
    Ok(json!({ "written": written, "failed": failed }))
}

/// Trim a dependency to the part a dependent section can use.
///
/// Only the UI Kit needs this, and it needs it badly: its variants carry full HTML+CSS
/// markup, which is the largest payload in the blueprint and useless to any section
/// downstream. Dependents want the screen inventory — what screens exist and what each
/// is for. The markup is the founder's to paste into their build, not a section's to
/// read, and certainly not one for the Prompt to Build to try to reproduce.
fn project_dep(key: &str, mut content: Value) -> Value {
    if key == "ui_kit" {
        if let Some(widgets) = content.get_mut("widgets").and_then(Value::as_array_mut) {
            for w in widgets {
                if let Some(variants) = w.get_mut("variants").and_then(Value::as_array_mut) {
                    for v in variants {
                        if let Some(obj) = v.as_object_mut() {
                            obj.remove("html");
                        }
                    }
                }
            }
        }
    }
    content
}

async fn write_one(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
    spec: &SectionSpec,
    inputs: &Inputs,
) -> anyhow::Result<Value> {
    write_one_with_correction(db, llm, project_id, spec, inputs, "", &[]).await
}

/// The single write path. `feedback` empty means a first draft; non-empty means the
/// user corrected this section and it is being rewritten.
async fn write_one_with_correction(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
    spec: &SectionSpec,
    inputs: &Inputs,
    feedback: &str,
    dismissed: &[String],
) -> anyhow::Result<Value> {
    // An approved phase is what the remaining sections conform to; rewriting a
    // section inside it after approval would move ground already agreed. And a
    // section may not be written at all until the phase it builds on is approved.
    if let Some(phase) = llm::phase_of(spec.key) {
        phase
            .gate
            .ensure_unlocked(db, project_id, &format!("rewriting '{}'", spec.key))
            .await?;
        if let Some(req) = phase.requires {
            let prereq = llm::phase(req).ok_or_else(|| anyhow!("unknown phase '{req}'"))?;
            if !prereq.gate.is_locked(db, project_id).await? {
                return Err(anyhow!(
                    "'{}' belongs to the {} phase, which builds on the {} phase — approve {} first so the decisions these sections conform to cannot move underneath them",
                    spec.key,
                    phase.name,
                    prereq.name,
                    article(prereq.title),
                ));
            }
        }
    }

    // Feed only the categories this section declares. Sending all 13 answers to
    // every section wastes tokens and invites the model to wander off-topic.
    let relevant: Vec<&Value> = inputs
        .answers
        .iter()
        .filter(|(cat, _)| spec.categories.contains(&cat.as_str()))
        .map(|(_, v)| v)
        .collect();
    // A section that declares no categories wants none: the Prompt to Build compiles
    // sections that already did the citing. Declaring categories and matching nothing
    // is still a failure — that section expected evidence and the corpus had none.
    if relevant.is_empty() && !spec.categories.is_empty() {
        return Err(anyhow!(
            "no research answers in categories {:?} — cannot write '{}' from an empty evidence set",
            spec.categories,
            spec.key
        ));
    }
    let qa = json!(relevant);

    // Dependency sections must already be written. Refuse rather than writing a
    // spine from thin air — that's exactly the drift this section exists to prevent.
    let mut deps = serde_json::Map::new();
    for dep in spec.deps {
        let row = sqlx::query(
            "SELECT content FROM sections
             WHERE project_id = $1 AND key = $2 AND status = 'done'
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(project_id)
        .bind(dep)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| {
            anyhow!(
                "'{}' depends on '{}', which has not been written yet",
                spec.key,
                dep
            )
        })?;
        deps.insert(
            (*dep).to_string(),
            project_dep(dep, serde_json::from_str(&row.get::<String, _>("content"))?),
        );
    }
    // Naksha's own metered cost, handed to the section as a third kind of evidence:
    // not cited, not reasoned, measured. The prompt is responsible for ignoring it
    // when the founder's product does not call a model.
    let measured = if spec.measured_cost {
        Some(crate::cost::measured(db, project_id).await?)
    } else {
        None
    };
    // What the founder accepted from the research, for the sections that turn a
    // feature list into specifications. Everywhere else it would just be noise —
    // Pricing does not care which features were the founder's idea.
    let adopted = if llm::ADOPTING_SECTIONS.contains(&spec.key) {
        crate::adoptions::for_sections(db, project_id).await?
    } else {
        None
    };
    let deps = Value::Object(deps);

    let started = std::time::Instant::now();
    let correction = if feedback.is_empty() { None } else { Some((feedback, dismissed)) };
    let (content, usage) = llm
        .write_section(
            spec,
            &inputs.form,
            &inputs.plan,
            &inputs.brief,
            &qa,
            &deps,
            measured.as_ref(),
            adopted.as_ref(),
            correction,
        )
        .await?;
    crate::record_call(db, project_id, &format!("section:{}", spec.key), &usage).await?;

    let revision = next_revision(db, project_id, spec.key).await?;
    insert_section(db, project_id, spec, revision, &content, "done", None).await?;

    Ok(json!({
        "key": spec.key,
        "title": spec.title,
        "seq": spec.seq,
        "revision": revision,
        "content": content,
        "usage": {
            "total_tokens": usage.total_tokens,
            "cost_usd": usage.cost_usd(),
        },
        "duration_ms": started.elapsed().as_millis() as i64,
        "evidence_answers": relevant.len(),
        "deps": spec.deps,
    }))
}

async fn next_revision(db: &sqlx::PgPool, project_id: &str, key: &str) -> anyhow::Result<i64> {
    let row = sqlx::query("SELECT COALESCE(MAX(revision), 0) AS r FROM sections WHERE project_id = $1 AND key = $2")
        .bind(project_id)
        .bind(key)
        .fetch_one(db)
        .await?;
    Ok(row.get::<i64, _>("r") + 1)
}

async fn insert_section(
    db: &sqlx::PgPool,
    project_id: &str,
    spec: &SectionSpec,
    revision: i64,
    content: &Value,
    status: &str,
    error: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO sections (id, project_id, key, seq, revision, status, content, error, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(project_id)
    .bind(spec.key)
    .bind(spec.seq)
    .bind(revision)
    .bind(status)
    .bind(content.to_string())
    .bind(error)
    .bind(Utc::now().to_rfc3339())
    .execute(db)
    .await?;
    Ok(())
}

/// Latest revision of every section written for this project, plus the catalogue
/// of sections that exist in code so the UI can show what is still missing.
pub async fn get_sections(db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<Value> {
    let rows = sqlx::query(
        "SELECT s.key, s.seq, s.revision, s.status, s.content, s.error, s.created_at, s.locked_at
         FROM sections s
         JOIN (SELECT key, MAX(revision) AS r FROM sections WHERE project_id = $1 GROUP BY key) m
           ON m.key = s.key AND m.r = s.revision
         WHERE s.project_id = $2
         ORDER BY s.seq",
    )
    .bind(project_id)
    .bind(project_id)
    .fetch_all(db)
    .await?;

    let mut written = Vec::new();
    for r in &rows {
        let key: String = r.get("key");
        written.push(json!({
            "key": key,
            "title": llm::section_spec(&key).map(|s| s.title).unwrap_or("(unknown)"),
            "seq": r.get::<i64, _>("seq"),
            "revision": r.get::<i64, _>("revision"),
            "status": r.get::<String, _>("status"),
            "content": serde_json::from_str::<Value>(&r.get::<String, _>("content")).unwrap_or(json!({})),
            "error": r.get::<Option<String>, _>("error"),
            "created_at": r.get::<String, _>("created_at"),
            "locked_at": r.get::<Option<String>, _>("locked_at"),
        }));
    }

    let available: Vec<Value> = llm::SECTIONS
        .iter()
        .map(|s| json!({ "key": s.key, "title": s.title, "seq": s.seq, "categories": s.categories }))
        .collect();

    Ok(json!({ "sections": written, "available": available }))
}

/* ---------------- phase gates ---------------- */

/// Snapshot of the phase's sections as they currently stand, stored as the gate's
/// proposal so an approval records exactly what was approved.
async fn phase_snapshot(db: &sqlx::PgPool, project_id: &str, phase: &llm::Phase) -> anyhow::Result<Value> {
    let mut out = serde_json::Map::new();
    for key in phase.keys {
        let row = sqlx::query(
            "SELECT content, revision FROM sections
             WHERE project_id = $1 AND key = $2 AND status = 'done'
             ORDER BY revision DESC LIMIT 1",
        )
        .bind(project_id)
        .bind(*key)
        .fetch_optional(db)
        .await?;
        match row {
            Some(r) => {
                out.insert(
                    (*key).to_string(),
                    json!({
                        "revision": r.get::<i64, _>("revision"),
                        "content": serde_json::from_str::<Value>(&r.get::<String, _>("content"))?,
                    }),
                );
            }
            None => {
                return Err(anyhow!(
                    "section '{key}' has not been written yet — the {} phase is incomplete",
                    phase.name
                ));
            }
        }
    }
    Ok(Value::Object(out))
}

/// Revise a phase from the user's reaction. Rewrites every section in the phase, in
/// dependency order, so a corrected problem statement flows into the persona and
/// spine rather than leaving them stale.
pub async fn revise_phase(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
    phase_name: &str,
    feedback: &str,
    dismissed: &[String],
) -> anyhow::Result<Value> {
    let phase = llm::phase(phase_name).ok_or_else(|| anyhow!("unknown phase '{phase_name}'"))?;
    phase
        .gate
        .ensure_unlocked(db, project_id, &format!("revising the {}", phase.name))
        .await?;

    let keys = phase.keys;
    // Establish a revision 1 for the gate on first feedback, so the reaction has a
    // revision to attach to and the history reads in order.
    let history = phase.gate.history(db, project_id).await?;
    if history.is_empty() {
        let snap = phase_snapshot(db, project_id, phase).await?;
        phase.gate.insert(db, project_id, 1, &snap, &[]).await?;
    }
    let next_revision = phase.gate.next_revision(db, project_id).await?;
    phase
        .gate
        .attach_reaction(db, project_id, next_revision - 1, feedback, dismissed)
        .await?;

    // Rewrite every section in the phase, in seq order. The prompt carries the user's
    // correction, and deps resolve to the freshly rewritten upstream sections.
    let inputs = load_inputs(db, project_id).await?;
    let mut rewritten = Vec::new();
    let mut failed = Vec::new();
    for key in keys {
        let spec = llm::section_spec(key).ok_or_else(|| anyhow!("unknown section '{key}'"))?;
        match write_one_with_correction(db, llm, project_id, spec, &inputs, feedback, dismissed).await {
            Ok(v) => rewritten.push(v),
            Err(e) => {
                let msg = format!("{e:#}");
                eprintln!("{} revision: section '{key}' failed: {msg}", phase.name);
                failed.push(json!({ "key": key, "error": msg }));
            }
        }
    }

    let snap = phase_snapshot(db, project_id, phase).await?;
    phase.gate.insert(db, project_id, next_revision, &snap, &[]).await?;

    Ok(json!({ "revision": next_revision, "rewritten": rewritten, "failed": failed }))
}

/// Approve a phase: lock the gate and stamp every section it covers, so the
/// decisions later sections conform to cannot move underneath them.
pub async fn approve_phase(db: &sqlx::PgPool, project_id: &str, phase_name: &str) -> anyhow::Result<Value> {
    let phase = llm::phase(phase_name).ok_or_else(|| anyhow!("unknown phase '{phase_name}'"))?;
    let keys = phase.keys;
    if phase.gate.history(db, project_id).await?.is_empty() {
        // Approving without ever giving feedback is the common case — record what is
        // being approved before locking it.
        let snap = phase_snapshot(db, project_id, phase).await?;
        phase.gate.insert(db, project_id, 1, &snap, &[]).await?;
    } else {
        phase_snapshot(db, project_id, phase).await?; // still verify completeness
    }

    let locked_at = phase.gate.lock(db, project_id).await?;
    for key in keys {
        sqlx::query(
            "UPDATE sections SET locked_at = $1 WHERE project_id = $2 AND key = $3
             AND revision = (SELECT MAX(revision) FROM sections WHERE project_id = $4 AND key = $5)",
        )
        .bind(&locked_at)
        .bind(project_id)
        .bind(*key)
        .bind(project_id)
        .bind(*key)
        .execute(db)
        .await?;
    }
    Ok(json!({ "phase": phase.name, "locked_at": locked_at, "sections": keys }))
}

pub async fn get_phase(db: &sqlx::PgPool, project_id: &str, phase_name: &str) -> anyhow::Result<Value> {
    let phase = llm::phase(phase_name).ok_or_else(|| anyhow!("unknown phase '{phase_name}'"))?;
    let revisions = phase.gate.history(db, project_id).await?;
    let list: Vec<Value> = revisions
        .iter()
        .map(|r| {
            json!({
                "revision": r.revision,
                "feedback": r.feedback,
                "dismissed": r.dismissed,
                "created_at": r.created_at,
                "locked_at": r.locked_at,
            })
        })
        .collect();
    // `requires_locked` lets the UI say why a phase cannot be written yet, rather
    // than only discovering it when a write fails.
    let requires_locked = match phase.requires {
        Some(req) => match llm::phase(req) {
            Some(p) => Some(p.gate.is_locked(db, project_id).await?),
            None => None,
        },
        None => None,
    };
    Ok(json!({
        "phase": phase.name,
        "title": phase.title,
        "keys": phase.keys,
        "requires": phase.requires,
        "requires_locked": requires_locked,
        "revisions": list,
        "locked": phase.gate.is_locked(db, project_id).await?,
    }))
}

#[cfg(test)]
mod tests {
    use super::article;

    #[test]
    fn phase_titles_get_exactly_one_article() {
        assert_eq!(article("Foundation"), "the foundation");
        assert_eq!(article("Go to Market"), "the go to market");
        // The one that broke it: a title carrying its own article.
        assert_eq!(article("The Case Against"), "the case against");
        assert_eq!(article("An Audit"), "an audit");
    }
}
