//! Spotlight: type anything, get the relevant text out of the sea of text.
//!
//! Hybrid by necessity, not by taste. The two stores have opposite lifecycles:
//!
//!   blueprint (sections, answers, plan)  — rewritten constantly → Postgres FTS,
//!       computed at query time. Nothing to re-index means nothing to forget, so a
//!       rewritten section is searchable the instant it is written.
//!   corpus (chunks)                      — frozen at the research lock → the
//!       existing embed + cosine path, whose index cannot go stale.
//!
//! Embedding the blueprint into `chunks` was rejected on its failure mode: a missed
//! re-index after a rewrite silently serves an agent a decision the founder already
//! reversed. A stale hit is worse than no hit.

use serde_json::{Value, json};
use sqlx::Row;

#[derive(Debug, Clone)]
pub struct Hit {
    pub locator: String,
    pub kind: &'static str,
    pub snippet: String,
    /// 1-based position within its own list. Fusion uses position, never raw score.
    pub rank: usize,
}

impl Hit {
    pub fn to_json(&self, score: f64) -> Value {
        json!({
            "locator": self.locator,
            "kind": self.kind,
            "snippet": self.snippet,
            "score": score,
        })
    }
}

/// ~`words` words centred on the first query term that appears.
///
/// Done in Rust rather than with ts_headline because the same function must serve
/// both halves — a corpus chunk has no tsquery attached to it — and two snippet
/// styles in one result list reads as two different tools.
pub fn snippet_from(text: &str, query: &str, words: usize) -> String {
    let toks: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    if toks.is_empty() {
        return String::new();
    }
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|t| t.len() > 2)
        .collect();

    let hit = toks.iter().position(|w| {
        let lw = w.to_lowercase();
        terms.iter().any(|t| lw.contains(t.as_str()))
    });

    let start = match hit {
        // Centre the window on the match, but never start past the end.
        Some(i) => i.saturating_sub(words / 3),
        // No term matched (an FTS stem hit, or a semantic hit with no shared word).
        // The head of the text is still useful; an empty snippet is not.
        None => 0,
    };
    let end = (start + words).min(toks.len());
    let mut s = toks[start..end].join(" ");
    if start > 0 {
        s.insert_str(0, "… ");
    }
    if end < toks.len() {
        s.push_str(" …");
    }
    s
}

/// Flatten every string value out of a JSON column, at query time.
///
/// `jsonb_path_query_array(x, '$.** ? (@.type() == "string")')` walks arbitrarily
/// nested JSON, so no flattener has to be written or maintained in Rust. At ~18
/// sections and ~12 answers scoped to one project this needs neither a GIN index nor
/// a materialised column — which is exactly why it can never be stale.
const FLATTEN: &str = r#"(SELECT string_agg(v #>> '{}', ' ')
     FROM jsonb_array_elements(jsonb_path_query_array({col}::jsonb, '$.** ? (@.type() == "string")')) v)"#;

pub async fn lexical(
    db: &sqlx::PgPool,
    project_id: &str,
    query: &str,
    limit: usize,
) -> anyhow::Result<Vec<Hit>> {
    let sql = format!(
        r#"
        WITH latest_sections AS (
          SELECT DISTINCT ON (key) key, content
          FROM sections WHERE project_id = $1 AND status = 'done'
          ORDER BY key, revision DESC
        ),
        latest_plan AS (
          SELECT plan FROM plans
          WHERE project_id = $1 AND locked_at IS NOT NULL
          ORDER BY revision DESC LIMIT 1
        ),
        docs AS (
          SELECT 'section'::text AS kind, key AS ref, {flat_section} AS txt FROM latest_sections
          UNION ALL
          SELECT 'answer'::text, seq::text, coalesce(question,'') || ' ' || {flat_answer}
            FROM research_answers WHERE project_id = $1
          UNION ALL
          SELECT 'plan'::text, 'plan', {flat_plan} FROM latest_plan
        )
        SELECT kind, ref, txt,
               ts_rank(to_tsvector('english', txt), websearch_to_tsquery('english', $2)) AS rank
        FROM docs
        WHERE txt IS NOT NULL
          AND to_tsvector('english', txt) @@ websearch_to_tsquery('english', $2)
        ORDER BY rank DESC
        LIMIT $3
        "#,
        flat_section = FLATTEN.replace("{col}", "content"),
        flat_answer = FLATTEN.replace("{col}", "answer"),
        flat_plan = FLATTEN.replace("{col}", "plan"),
    );

    let rows = sqlx::query(&sql)
        .bind(project_id)
        .bind(query)
        .bind(limit as i64)
        .fetch_all(db)
        .await?;

    Ok(rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let kind: String = r.get("kind");
            let reference: String = r.get("ref");
            let txt: String = r.get("txt");
            let (kind, locator) = match kind.as_str() {
                "section" => ("section", format!("section:{reference}")),
                "answer" => ("answer", format!("answer:{reference}")),
                _ => ("plan", "plan".to_string()),
            };
            Hit { locator, kind, snippet: snippet_from(&txt, query, 40), rank: i + 1 }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_centres_on_the_match_and_is_bounded() {
        let text = (0..200).map(|i| format!("word{i}")).collect::<Vec<_>>().join(" ")
            + " razorpay subscription flow "
            + &(0..200).map(|i| format!("tail{i}")).collect::<Vec<_>>().join(" ");
        let s = snippet_from(&text, "razorpay", 40);
        assert!(s.contains("razorpay"), "the match itself must be in the snippet");
        assert!(s.split_whitespace().count() <= 42, "snippet stays bounded: {}", s.split_whitespace().count());
        assert!(s.contains("subscription"), "context after the match is included");
    }

    #[test]
    fn snippet_falls_back_to_the_head_when_no_term_matches() {
        let s = snippet_from("alpha beta gamma delta", "zeta", 40);
        assert!(s.starts_with("alpha"), "no match still returns readable text, not empty");
    }

    #[test]
    fn snippet_matching_ignores_case() {
        let s = snippet_from("the Razorpay webhook is idempotent", "razorpay", 10);
        assert!(s.contains("Razorpay"));
    }
}
