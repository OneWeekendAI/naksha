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

/// The same walk, but collecting field NAMES instead of values.
///
/// A blueprint's keys are content, not schema furniture: `non_goals`,
/// `do_not_build`, `stop_if`, `build_order`. An agent asking "what are the
/// non-goals?" is naming a key, and indexing values alone made the section that is
/// literally about them unfindable.
///
/// `.keyvalue()` errors on anything that is not an object, so the type filter is
/// load-bearing rather than an optimisation — `$.**.keyvalue()` fails outright the
/// moment the JSON contains an array or a scalar, which every section does.
///
/// Underscores split under the default parser (`non_goals` → `non`, `goal`), so
/// natural phrasing matches without the keys needing to be humanised first.
const FLATTEN_KEYS: &str = r#"(SELECT string_agg(v #>> '{}', ' ')
     FROM jsonb_array_elements(jsonb_path_query_array({col}::jsonb, '$.** ? (@.type() == "object").keyvalue().key')) v)"#;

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
          -- The section's own key joins its field names in the matched text: an
          -- agent searching "decision spine" is naming the section, and the key
          -- lives in a column rather than inside the JSON, so the flattener never
          -- saw it.
          SELECT 'section'::text AS kind, key AS ref,
                 {flat_section} AS txt, key || ' ' || {keys_section} AS keys
            FROM latest_sections
          UNION ALL
          SELECT 'answer'::text, seq::text,
                 coalesce(question,'') || ' ' || {flat_answer}, {keys_answer}
            FROM research_answers WHERE project_id = $1
          UNION ALL
          SELECT 'plan'::text, 'plan', {flat_plan}, {keys_plan} FROM latest_plan
        )
        SELECT kind, ref, txt,
               ts_rank(to_tsvector('english', txt || ' ' || coalesce(keys,'')),
                       websearch_to_tsquery('english', $2)) AS rank
        FROM docs
        WHERE txt IS NOT NULL
          AND to_tsvector('english', txt || ' ' || coalesce(keys,''))
              @@ websearch_to_tsquery('english', $2)
        ORDER BY rank DESC
        LIMIT $3
        "#,
        // Two different texts on purpose: keys are matched against but never shown.
        // `txt` alone feeds the snippet, because a snippet made of field names is
        // unreadable noise — keys are for finding, values are for reading.
        flat_section = FLATTEN.replace("{col}", "content"),
        flat_answer = FLATTEN.replace("{col}", "answer"),
        flat_plan = FLATTEN.replace("{col}", "plan"),
        keys_section = FLATTEN_KEYS.replace("{col}", "content"),
        keys_answer = FLATTEN_KEYS.replace("{col}", "answer"),
        keys_plan = FLATTEN_KEYS.replace("{col}", "plan"),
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

/// Reciprocal rank fusion constant. 60 is the standard value from the original RRF
/// paper; it flattens the head just enough that rank 1 does not dominate rank 2.
const RRF_K: f64 = 60.0;

/// Semantic half: the corpus only.
///
/// Reuses the retrieval path research.rs already uses — embed the query, brute-force
/// cosine over the project's chunks. At a few hundred chunks this is trivially fast
/// and needs no vector index.
pub async fn semantic(
    db: &sqlx::PgPool,
    project_id: &str,
    query: &str,
    limit: usize,
) -> anyhow::Result<Vec<Hit>> {
    let rows = sqlx::query(
        "SELECT c.id, c.page_id, c.content, c.embedding, p.url
         FROM chunks c JOIN pages p ON p.id = c.page_id
         WHERE c.project_id = $1",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    if rows.is_empty() {
        // Not an error: a project whose corpus is not vectorised yet still has a
        // searchable blueprint, and failing here would take the lexical half down
        // with it.
        return Ok(Vec::new());
    }

    let q = crate::embedder::embed(vec![query.to_string()])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("embedding the query returned nothing"))?;

    let mut scored: Vec<(usize, f32)> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let e = crate::embedder::from_blob(&r.get::<Vec<u8>, _>("embedding"));
            (i, crate::embedder::cosine(&q, &e))
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));

    // One hit per page. A long page chunks into ~20 near-identical scores and would
    // otherwise fill the whole result list — the same diversity problem research.rs
    // solved with MAX_PER_PAGE, except a spotlight result list is shorter, so the
    // cap here is one.
    let mut seen: std::collections::HashSet<String> = Default::default();
    let mut hits = Vec::new();
    for (i, _) in scored {
        let page_id: String = rows[i].get("page_id");
        if !seen.insert(page_id.clone()) {
            continue;
        }
        hits.push(Hit {
            locator: format!("page:{page_id}"),
            kind: "page",
            snippet: snippet_from(&rows[i].get::<String, _>("content"), query, 40),
            rank: hits.len() + 1,
        });
        if hits.len() >= limit {
            break;
        }
    }
    Ok(hits)
}

/// Reciprocal rank fusion.
///
/// Combines by rank position, never by raw score. A ts_rank of 0.6 and a cosine
/// similarity of 0.6 are unrelated quantities; normalising them into one number is a
/// fiction that silently mis-orders results. RRF never asserts they are comparable.
///
/// Ties break on locator so the output is deterministic — otherwise the tests flake
/// and an agent gets a different answer to the same question.
pub fn fuse(lists: Vec<Vec<Hit>>, limit: usize) -> Vec<(Hit, f64)> {
    let mut acc: std::collections::HashMap<String, (Hit, f64)> = Default::default();
    for list in lists {
        for h in list {
            let contribution = 1.0 / (RRF_K + h.rank as f64);
            acc.entry(h.locator.clone())
                .and_modify(|e| e.1 += contribution)
                .or_insert((h, contribution));
        }
    }
    let mut out: Vec<(Hit, f64)> = acc.into_values().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.locator.cmp(&b.0.locator)));
    out.truncate(limit);
    out
}

/// Both halves, fused. Each half is asked for `limit` so a strong list can supply
/// most of the final result rather than being truncated to half of it up front.
pub async fn search(
    db: &sqlx::PgPool,
    project_id: &str,
    query: &str,
    limit: usize,
) -> anyhow::Result<Vec<(Hit, f64)>> {
    let lex = lexical(db, project_id, query, limit).await?;
    let sem = semantic(db, project_id, query, limit).await?;
    Ok(fuse(vec![lex, sem], limit))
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

    fn hit(locator: &str, kind: &'static str, rank: usize) -> Hit {
        Hit { locator: locator.into(), kind, snippet: "s".into(), rank }
    }

    #[test]
    fn fusion_interleaves_the_two_lists_by_position() {
        let lex = vec![hit("section:pricing", "section", 1), hit("section:risks", "section", 2)];
        let sem = vec![hit("page:a", "page", 1), hit("page:b", "page", 2)];
        let fused = fuse(vec![lex, sem], 10);
        assert_eq!(fused.len(), 4);
        // Rank-1 from each list ties and must both outrank either rank-2.
        let top: Vec<&str> = fused[..2].iter().map(|(h, _)| h.locator.as_str()).collect();
        assert!(top.contains(&"section:pricing"), "lexical rank 1 in the top two: {top:?}");
        assert!(top.contains(&"page:a"), "semantic rank 1 in the top two: {top:?}");
    }

    #[test]
    fn fusion_never_compares_raw_scores() {
        // A list of one at rank 1 must beat a list whose rank 1 is also 1 only by
        // tie-break, never by magnitude — proven by both getting the same fused score.
        let a = fuse(vec![vec![hit("x", "section", 1)]], 10);
        let b = fuse(vec![vec![hit("y", "page", 1)]], 10);
        assert_eq!(a[0].1, b[0].1, "equal ranks produce equal fused scores");
    }

    #[test]
    fn fusion_respects_the_limit_and_is_ordered() {
        let lex = (1..=8).map(|i| hit(&format!("section:s{i}"), "section", i)).collect();
        let sem = (1..=8).map(|i| hit(&format!("page:p{i}"), "page", i)).collect();
        let fused = fuse(vec![lex, sem], 5);
        assert_eq!(fused.len(), 5, "limit is applied after fusion, not before");
        for w in fused.windows(2) {
            assert!(w[0].1 >= w[1].1, "fused list is ordered by score descending");
        }
    }

    #[test]
    fn fusion_is_deterministic_across_runs() {
        let build = || vec![
            vec![hit("section:a", "section", 1), hit("section:b", "section", 2)],
            vec![hit("page:a", "page", 1), hit("page:b", "page", 2)],
        ];
        let one: Vec<String> = fuse(build(), 10).into_iter().map(|(h, _)| h.locator).collect();
        let two: Vec<String> = fuse(build(), 10).into_iter().map(|(h, _)| h.locator).collect();
        assert_eq!(one, two, "ties must break deterministically or tests flake");
    }

    async fn pool() -> Option<sqlx::PgPool> {
        let url = std::env::var("DATABASE_URL").ok()?;
        sqlx::postgres::PgPoolOptions::new().max_connections(2).connect(&url).await.ok()
    }

    /// A blueprint's field NAMES carry meaning — `non_goals`, `do_not_build`,
    /// `stop_if`. An agent asking "what are the non-goals?" is naming a key, and
    /// before this the flattener extracted string values only, so the section that
    /// was literally about them could not be found lexically.
    ///
    /// The fixture keeps keys and values disjoint on purpose: nothing in the values
    /// contains the key words, so a hit can only be explained by keys being indexed.
    #[tokio::test]
    async fn a_section_is_findable_by_its_field_names_not_only_its_values() {
        let Some(db) = pool().await else {
            eprintln!("skipping: DATABASE_URL not set");
            return;
        };
        let project_id = format!("test-{}", uuid::Uuid::new_v4());
        let now = chrono::Utc::now().to_rfc3339();
        sqlx::query("INSERT INTO projects (id, created_at, form) VALUES ($1, $2, '{}')")
            .bind(&project_id)
            .bind(&now)
            .execute(&db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO sections (id, project_id, key, seq, revision, status, content, created_at)
             VALUES ($1, $2, 'decision_spine', 3, 1, 'done', $3, $4)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&project_id)
        .bind(r#"{"zqmarker_fieldname":["a quiet sentence about otters"],"nested":[{"zqdeep_keyname":"more otters"}]}"#)
        .bind(&now)
        .execute(&db)
        .await
        .unwrap();

        let top = lexical(&db, &project_id, "zqmarker fieldname", 5).await.unwrap();
        assert_eq!(top.len(), 1, "a top-level field name must be searchable");
        assert_eq!(top[0].locator, "section:decision_spine");

        let nested = lexical(&db, &project_id, "zqdeep keyname", 5).await.unwrap();
        assert_eq!(nested.len(), 1, "a field name nested inside an array of objects must be searchable too");

        // Keys are for finding; values are for reading. A snippet made of field
        // names would be unreadable noise, so the snippet must still come from the
        // prose the section actually contains.
        // The section's own key is an identifier a user will search by name.
        let by_key = lexical(&db, &project_id, "decision spine", 5).await.unwrap();
        assert_eq!(by_key.len(), 1, "a section must be findable by its own key");
        assert_eq!(by_key[0].locator, "section:decision_spine");

        let by_value = lexical(&db, &project_id, "otters", 5).await.unwrap();
        assert_eq!(by_value.len(), 1, "values remain searchable");
        assert!(
            by_value[0].snippet.contains("otters"),
            "snippet comes from values: {:?}",
            by_value[0].snippet
        );
        assert!(
            !by_value[0].snippet.contains("zqmarker_fieldname"),
            "field names must not leak into the snippet: {:?}",
            by_value[0].snippet
        );

        for t in ["sections", "projects"] {
            let col = if t == "projects" { "id" } else { "project_id" };
            sqlx::query(&format!("DELETE FROM {t} WHERE {col} = $1"))
                .bind(&project_id)
                .execute(&db)
                .await
                .unwrap();
        }
    }
}
