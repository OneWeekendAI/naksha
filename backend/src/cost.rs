use serde_json::{Value, json};
use sqlx::Row;

/* ------------------------------------------------------------------ *
 * Measured cost.
 *
 * Every model call Naksha makes is metered into `llm_calls` at the moment it
 * happens. This module turns that into two different things, and it is worth
 * being clear that they are different:
 *
 *  1. Transparency — what generating THIS blueprint actually cost, broken down
 *     by stage. That is honest reporting, and it is shown to the user whatever
 *     they are building.
 *
 *  2. Evidence — a real, metered benchmark for what an LLM agent pipeline costs
 *     to run. That is only relevant to the founder's own financial model if the
 *     product they are building calls a model itself. For a note-taking app it
 *     is noise, and the section prompt is told to ignore it.
 *
 * The distinction matters because (2) is the first number in the whole blueprint
 * that is neither cited from the corpus nor reasoned out — it is measured. It
 * gets its own provenance, support:"measured", rather than being laundered into
 * one of the existing two.
 * ------------------------------------------------------------------ */

/// Which pipeline stage a `purpose` belongs to. `section:*` keeps its own bucket
/// because that is the part a founder is paying for per blueprint.
fn stage_of(purpose: &str) -> &'static str {
    if purpose.starts_with("section:") {
        "blueprint sections"
    } else {
        match purpose {
            "draft" | "revise" => "mvp plan",
            "queries" | "question_bank" | "research_qa" | "synthesis" | "resynthesis" => "research",
            _ => "other",
        }
    }
}

pub async fn measured(db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<Value> {
    let rows = sqlx::query(
        "SELECT purpose, model, COUNT(*) AS calls,
                -- ::BIGINT is load-bearing: Postgres SUM(bigint) returns NUMERIC, which
                -- decodes to neither i64 nor f64 and panics the handler at runtime.
                -- SUM(double precision) stays double, so cost_usd needs no cast.
                COALESCE(SUM(total_tokens),0)::BIGINT AS tokens,
                COALESCE(SUM(cost_usd),0.0) AS cost
         FROM llm_calls WHERE project_id = $1
         GROUP BY purpose, model",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    let mut stages: std::collections::BTreeMap<&str, (i64, i64, f64)> = Default::default();
    let mut by_purpose = Vec::new();
    let mut model = String::new();
    let (mut calls, mut tokens, mut cost) = (0i64, 0i64, 0.0f64);

    for r in &rows {
        let purpose: String = r.get("purpose");
        let c: i64 = r.get("calls");
        let t: i64 = r.get("tokens");
        let u: f64 = r.get("cost");
        if model.is_empty() {
            model = r.get::<String, _>("model");
        }
        let e = stages.entry(stage_of(&purpose)).or_default();
        e.0 += c;
        e.1 += t;
        e.2 += u;
        calls += c;
        tokens += t;
        cost += u;
        by_purpose.push(json!({ "purpose": purpose, "calls": c, "tokens": t, "cost_usd": u }));
    }

    by_purpose.sort_by(|a, b| {
        b["cost_usd"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["cost_usd"].as_f64().unwrap_or(0.0))
    });

    let by_stage: Vec<Value> = stages
        .iter()
        .map(|(k, (c, t, u))| json!({ "stage": k, "calls": c, "tokens": t, "cost_usd": u }))
        .collect();

    Ok(json!({
        "model": if model.is_empty() { crate::llm::MODEL.to_string() } else { model },
        "calls": calls,
        "total_tokens": tokens,
        "cost_usd": cost,
        // Two derived rates, because they answer different questions: per-call is
        // what one agent step costs, per-1K-tokens is what the model costs at any
        // volume. A founder pricing their own AI product needs the second.
        "per_call_usd": if calls > 0 { cost / calls as f64 } else { 0.0 },
        "per_1k_tokens_usd": if tokens > 0 { cost / (tokens as f64 / 1000.0) } else { 0.0 },
        "by_stage": by_stage,
        "by_purpose": by_purpose,
    }))
}
