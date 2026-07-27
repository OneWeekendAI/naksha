use crate::{embedder, llm};
use anyhow::{Context, anyhow};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::HashMap;
use uuid::Uuid;

const CHUNK_TARGET_WORDS: usize = 350;
const CHUNK_MAX_WORDS: usize = 500;
const TOP_K: usize = 10;
const MAX_PER_PAGE: usize = 3;
const MIN_SCORE: f32 = 0.25;

/// Locked research is the frozen substrate downstream blueprint sections cite from —
/// nothing underneath it (pages, chunks, answers, brief) may shift after approval.
pub async fn ensure_unlocked(db: &sqlx::PgPool, project_id: &str, action: &str) -> anyhow::Result<()> {
    crate::gate::RESEARCH.ensure_unlocked(db, project_id, action).await
}

/// [2] VECTORIZE: chunk every collected page, embed locally, store. Idempotent — wipes and re-chunks.
pub async fn run_vectorize(db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<Value> {
    ensure_unlocked(db, project_id, "re-vectorizing").await?;
    let pages = sqlx::query("SELECT id, content FROM pages WHERE project_id = $1")
        .bind(project_id)
        .fetch_all(db)
        .await?;
    if pages.is_empty() {
        return Err(anyhow!("no pages collected — run collection first"));
    }

    let started = std::time::Instant::now();
    let mut chunks: Vec<(String, i64, String, i64)> = Vec::new(); // (page_id, seq, content, words)
    for page in &pages {
        let page_id: String = page.get("id");
        for (seq, text) in chunk_page(&page.get::<String, _>("content")).into_iter().enumerate() {
            let words = text.split_whitespace().count() as i64;
            chunks.push((page_id.clone(), seq as i64, text, words));
        }
    }

    let embeddings = embedder::embed(chunks.iter().map(|c| c.2.clone()).collect()).await?;

    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM chunks WHERE project_id = $1").bind(project_id).execute(&mut *tx).await?;
    let now = Utc::now().to_rfc3339();
    for ((page_id, seq, content, words), emb) in chunks.iter().zip(&embeddings) {
        sqlx::query(
            "INSERT INTO chunks (id, project_id, page_id, seq, content, word_count, embedding, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(project_id)
        .bind(page_id)
        .bind(seq)
        .bind(content)
        .bind(words)
        .bind(embedder::to_blob(emb))
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    let total_words: i64 = chunks.iter().map(|c| c.3).sum();
    Ok(json!({
        "pages": pages.len(),
        "chunks": chunks.len(),
        "avg_chunk_words": if chunks.is_empty() { 0 } else { total_words / chunks.len() as i64 },
        "duration_ms": started.elapsed().as_millis() as i64,
    }))
}

/// Pack the page's deduped lines into ~350-word chunks (hard cap 500), carrying the
/// last line into the next chunk as overlap so claims spanning a boundary survive.
fn chunk_page(content: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut words = 0usize;
    for line in content.lines() {
        let lw = line.split_whitespace().count();
        if !current.is_empty() && (words + lw > CHUNK_MAX_WORDS || words >= CHUNK_TARGET_WORDS) {
            chunks.push(current.join("\n"));
            let overlap = *current.last().unwrap();
            current = vec![overlap];
            words = overlap.split_whitespace().count();
        }
        current.push(line);
        words += lw;
    }
    // Tiny tails merge into the previous chunk rather than becoming noise rows.
    let tail = current.join("\n");
    let tail_words = tail.split_whitespace().count();
    if tail_words >= 40 || chunks.is_empty() {
        if !tail.trim().is_empty() {
            chunks.push(tail);
        }
    } else if let Some(last) = chunks.last_mut() {
        last.push('\n');
        last.push_str(&tail);
    }
    chunks
}

struct CorpusChunk {
    id: String,
    url: String,
    title: Option<String>,
    content: String,
    embedding: Vec<f32>,
}

/// [3] QUESTION LOOP + [4] SYNTHESIZE. Wipes previous research for the project and re-runs.
pub async fn run_research(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
) -> anyhow::Result<Value> {
    ensure_unlocked(db, project_id, "re-running the question loop").await?;
    let row = sqlx::query(
        "SELECT p.form, pl.plan FROM projects p
         JOIN plans pl ON pl.project_id = p.id AND pl.locked_at IS NOT NULL
         WHERE p.id = $1 ORDER BY pl.revision DESC LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?
    .context("project not found or has no locked plan — approve a plan first")?;
    let form: Value = serde_json::from_str(&row.get::<String, _>("form"))?;
    let plan: Value = serde_json::from_str(&row.get::<String, _>("plan"))?;

    let rows = sqlx::query(
        "SELECT c.id, c.content, c.embedding, p.url, p.title
         FROM chunks c JOIN pages p ON p.id = c.page_id WHERE c.project_id = $1",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Err(anyhow!("corpus not vectorized — run vectorize first"));
    }
    let corpus: Vec<CorpusChunk> = rows
        .iter()
        .map(|r| CorpusChunk {
            id: r.get("id"),
            url: r.get("url"),
            title: r.get("title"),
            content: r.get("content"),
            embedding: embedder::from_blob(&r.get::<Vec<u8>, _>("embedding")),
        })
        .collect();

    let (questions, usage) = llm.question_bank(&form, &plan).await?;
    crate::record_call(db, project_id, "question_bank", &usage).await?;

    sqlx::query("DELETE FROM research_answers WHERE project_id = $1").bind(project_id).execute(db).await?;
    sqlx::query("DELETE FROM research_briefs WHERE project_id = $1").bind(project_id).execute(db).await?;

    let q_embeddings = embedder::embed(questions.iter().map(|q| q.question.clone()).collect()).await?;

    let mut answers: Vec<Value> = Vec::new();
    for (seq, (q, q_emb)) in questions.iter().zip(&q_embeddings).enumerate() {
        // Top-k chunks by cosine, floor MIN_SCORE (keep at least 3 so the model can say "no answer" with context).
        let mut scored: Vec<(usize, f32)> = corpus
            .iter()
            .enumerate()
            .map(|(i, c)| (i, embedder::cosine(q_emb, &c.embedding)))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        // Diversity cap: at most MAX_PER_PAGE chunks from any one page. Long pages
        // (a 6K-word Reddit thread chunks into ~20) otherwise take half the top-k on
        // near-identical scores, crowding out every other source. Breadth of sources
        // matters more than marginal cosine when the spread is ~0.02.
        let picked: Vec<(usize, f32)> = {
            let mut per_page: HashMap<&str, usize> = HashMap::new();
            let above: Vec<_> = scored
                .iter()
                .filter(|(_, s)| *s >= MIN_SCORE)
                .filter(|(i, _)| {
                    let n = per_page.entry(corpus[*i].url.as_str()).or_insert(0);
                    *n += 1;
                    *n <= MAX_PER_PAGE
                })
                .take(TOP_K)
                .cloned()
                .collect();
            if above.len() >= 3 { above } else { scored.iter().take(3).cloned().collect() }
        };

        let mut context = String::new();
        for (label_idx, (ci, _)) in picked.iter().enumerate() {
            let c = &corpus[*ci];
            context.push_str(&format!("[C{}] {}\n{}\n\n", label_idx + 1, c.url, c.content));
        }

        let (mut ans, usage) = llm.answer_question(&q.question, &context).await?;
        crate::record_call(db, project_id, "research_qa", &usage).await?;

        // Resolve C-labels → real chunk citations, and record what was retrieved regardless.
        let resolve = |label: &str| -> Option<Value> {
            let idx: usize = label.trim_start_matches(['C', 'c']).parse().ok()?;
            let (ci, score) = picked.get(idx.checked_sub(1)?)?;
            let c = &corpus[*ci];
            Some(json!({ "chunk_id": c.id, "url": c.url, "title": c.title, "score": score }))
        };
        if let Some(claims) = ans.get_mut("claims").and_then(|v| v.as_array_mut()) {
            for claim in claims {
                let citations: Vec<Value> = claim["chunks"]
                    .as_array()
                    .map(|labels| labels.iter().filter_map(|l| l.as_str().and_then(resolve)).collect())
                    .unwrap_or_default();
                claim["citations"] = json!(citations);
            }
        }
        ans["retrieved"] = json!(
            picked
                .iter()
                .enumerate()
                .map(|(i, (ci, score))| {
                    let c = &corpus[*ci];
                    json!({ "label": format!("C{}", i + 1), "chunk_id": c.id, "url": c.url, "title": c.title, "score": score })
                })
                .collect::<Vec<_>>()
        );

        sqlx::query(
            "INSERT INTO research_answers (id, project_id, seq, question, category, answer, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(project_id)
        .bind(seq as i64)
        .bind(&q.question)
        .bind(&q.category)
        .bind(ans.to_string())
        .bind(Utc::now().to_rfc3339())
        .execute(db)
        .await?;

        answers.push(json!({ "seq": seq, "category": q.category, "question": q.question, "answer": ans }));
    }

    // [4] SYNTHESIZE — brief over the full Q&A set (citations carry URLs through).
    let qa_payload: Vec<Value> = answers
        .iter()
        .map(|a| {
            let mut slim = a.clone();
            slim["answer"].as_object_mut().map(|o| o.remove("retrieved"));
            slim
        })
        .collect();
    let (brief, usage) = llm.synthesize(&plan, &json!(qa_payload)).await?;
    crate::record_call(db, project_id, "synthesis", &usage).await?;

    crate::gate::RESEARCH.insert(db, project_id, 1, &brief, &[]).await?;

    Ok(json!({ "questions": questions.len(), "answers": answers, "brief": brief, "revision": 1 }))
}

/// Human gate: revise the brief from stored Q&A only — no re-retrieval, no re-answering.
/// One LLM call (~$0.002) versus ~$0.014 for a full research re-run.
pub async fn revise_brief(
    db: &sqlx::PgPool,
    llm: &llm::DeepSeek,
    project_id: &str,
    feedback: &str,
    dismissed: &[String],
) -> anyhow::Result<Value> {
    ensure_unlocked(db, project_id, "revising the brief").await?;

    let revisions = crate::gate::RESEARCH.history(db, project_id).await?;
    if revisions.is_empty() {
        return Err(anyhow!("no research brief yet — run research first"));
    }
    let next_revision = revisions.last().unwrap().revision + 1;

    // (brief, feedback-that-produced-the-next-revision, dismissed) — the new feedback attaches to the latest.
    let mut history: Vec<(Value, String, Vec<String>)> = revisions
        .iter()
        .map(|r| (r.content.clone(), r.feedback.clone().unwrap_or_default(), r.dismissed.clone()))
        .collect();
    let last = history.last_mut().unwrap();
    last.1 = feedback.to_string();
    last.2 = dismissed.to_vec();

    let plan: Value = {
        let row = sqlx::query(
            "SELECT plan FROM plans WHERE project_id = $1 AND locked_at IS NOT NULL ORDER BY revision DESC LIMIT 1",
        )
        .bind(project_id)
        .fetch_optional(db)
        .await?
        .context("project has no locked plan")?;
        serde_json::from_str(&row.get::<String, _>("plan"))?
    };
    let qa = stored_qa(db, project_id).await?;

    let (brief, usage) = llm.resynthesize(&plan, &qa, &history).await?;
    crate::record_call(db, project_id, "resynthesis", &usage).await?;

    crate::gate::RESEARCH
        .attach_reaction(db, project_id, next_revision - 1, feedback, dismissed)
        .await?;
    crate::gate::RESEARCH.insert(db, project_id, next_revision, &brief, &[]).await?;

    Ok(json!({ "revision": next_revision, "brief": brief, "usage": crate::usage_json(&usage) }))
}

/// Stored Q&A, minus the bulky `retrieved` list — same payload synthesis originally saw.
async fn stored_qa(db: &sqlx::PgPool, project_id: &str) -> anyhow::Result<Value> {
    let rows = sqlx::query("SELECT seq, question, category, answer FROM research_answers WHERE project_id = $1 ORDER BY seq")
        .bind(project_id)
        .fetch_all(db)
        .await?;
    let qa: Vec<Value> = rows
        .iter()
        .map(|r| -> anyhow::Result<Value> {
            let mut answer: Value = serde_json::from_str(&r.get::<String, _>("answer"))?;
            answer.as_object_mut().map(|o| o.remove("retrieved"));
            Ok(json!({
                "seq": r.get::<i64, _>("seq"),
                "category": r.get::<String, _>("category"),
                "question": r.get::<String, _>("question"),
                "answer": answer,
            }))
        })
        .collect::<anyhow::Result<_>>()?;
    Ok(json!(qa))
}
