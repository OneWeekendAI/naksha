use anyhow::{Context, anyhow};
use chrono::Utc;
use rand::Rng;
use scraper::{Html, Selector};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use uuid::Uuid;

const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";
const RESULTS_PER_QUERY: usize = 8;
const TARGET_PAGES: usize = 50;
const HARD_CAP_PAGES: usize = 60;
const MIN_WORDS: usize = 200;
const MAX_BODY_CHARS: usize = 500_000;
const FETCH_CONCURRENCY: usize = 4;

pub struct RunSummary {
    pub queries: Vec<String>,
    pub stats: Value,
}

/// `run_id` is the `runs` row this collection belongs to; it owns the status lifecycle now,
/// so this function no longer opens or closes a run of its own. `pages.run_id` points at it,
/// which is why the id has to arrive from outside rather than being minted here.
pub async fn run_collection(
    db: &sqlx::PgPool,
    llm: &crate::llm::DeepSeek,
    project_id: &str,
    run_id: &str,
) -> anyhow::Result<RunSummary> {
    // Require a locked plan — research runs on agreed scope, not drafts.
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

    let (queries, usage) = llm.generate_queries(&form, &plan).await?;
    crate::record_call(db, project_id, "queries", &usage).await?;

    // Publish the queries before fetching starts: they are the only thing worth watching
    // during the two minutes the collector spends on the network.
    crate::runs::progress(db, run_id, json!({ "queries": queries, "current": "fetching" })).await?;

    let stats = collect(db, project_id, run_id, &queries).await?;
    crate::runs::progress(db, run_id, json!({ "stats": stats, "current": "done" })).await?;

    Ok(RunSummary { queries, stats })
}

async fn collect(
    db: &sqlx::PgPool,
    project_id: &str,
    run_id: &str,
    queries: &[String],
) -> anyhow::Result<Value> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .build()?;

    // Sequential searches with randomized delay — stay far under DDG's rate threshold.
    let mut candidates: Vec<(String, String)> = Vec::new(); // (query, url)
    let mut seen = HashSet::new();
    let mut searches_ok = 0usize;
    let mut searches_failed = 0usize;
    for (i, query) in queries.iter().enumerate() {
        if i > 0 {
            let delay = rand::rng().random_range(2000..3500);
            tokio::time::sleep(Duration::from_millis(delay)).await;
        }
        match sidecar_search(query).await {
            Ok(urls) => {
                searches_ok += 1;
                for url in urls.into_iter().take(RESULTS_PER_QUERY) {
                    // Normalize before dedupe so www/np/old Reddit variants collapse.
                    let url = normalize_url(&url);
                    if usable_url(&url) && seen.insert(url.clone()) {
                        candidates.push((query.clone(), url));
                    }
                }
            }
            Err(e) => {
                eprintln!("search failed for '{query}': {e:#}");
                searches_failed += 1;
            }
        }
    }

    // Concurrent fetch+extract, capped.
    let sem = Arc::new(Semaphore::new(FETCH_CONCURRENCY));
    let mut tasks = tokio::task::JoinSet::new();
    for (query, url) in candidates.iter().cloned() {
        let client = client.clone();
        let sem = sem.clone();
        tasks.spawn(async move {
            let _permit = sem.acquire().await.expect("semaphore closed");
            let page = fetch_and_extract(&client, &url).await;
            (query, url, page)
        });
    }

    let mut stored = 0usize;
    let mut fetched_ok = 0usize;
    let mut fetch_failed = 0usize;
    let mut too_thin = 0usize;
    while let Some(joined) = tasks.join_next().await {
        let (query, url, page) = joined?;
        match page {
            Ok((title, content, word_count)) => {
                fetched_ok += 1;
                if word_count < MIN_WORDS {
                    too_thin += 1;
                    continue;
                }
                if stored >= HARD_CAP_PAGES {
                    continue;
                }
                let inserted = sqlx::query(
                    // ON CONFLICT DO NOTHING is Postgres's INSERT OR IGNORE. The conflict
                    // target is the (project_id, url) unique constraint — the same-URL
                    // dedupe that reddit host normalization depends on.
                    "INSERT INTO pages (id, run_id, project_id, url, title, query, content, word_count, fetched_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                     ON CONFLICT (project_id, url) DO NOTHING",
                )
                .bind(Uuid::new_v4().to_string())
                .bind(run_id)
                .bind(project_id)
                .bind(&url)
                .bind(&title)
                .bind(&query)
                .bind(&content)
                .bind(word_count as i64)
                .bind(Utc::now().to_rfc3339())
                .execute(db)
                .await?;
                stored += inserted.rows_affected() as usize;
            }
            Err(e) => {
                eprintln!("fetch failed for {url}: {e:#}");
                fetch_failed += 1;
            }
        }
    }

    Ok(json!({
        "queries_total": queries.len(),
        "searches_ok": searches_ok,
        "searches_failed": searches_failed,
        "candidate_urls": candidates.len(),
        "fetched_ok": fetched_ok,
        "fetch_failed": fetch_failed,
        "too_thin": too_thin,
        "pages_stored": stored,
        "target": TARGET_PAGES,
    }))
}

/// Search via the ddgs sidecar (scripts/search.py). Search engines JS-challenge
/// plain HTTP clients now (DDG 202s even curl with browser headers); ddgs
/// impersonates a real browser and rotates backends. One retry on failure.
async fn sidecar_search(query: &str) -> anyhow::Result<Vec<String>> {
    // In the container the script sits beside the binary and ddgs is already installed, so
    // the interpreter is plain `python3`. On a laptop it is `uv run`, which resolves the
    // inline dependency block on the fly. Both are configured, not detected.
    let script = std::env::var("NAKSHA_SEARCH_SCRIPT")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/search.py").to_string());
    let runner = std::env::var("NAKSHA_PYTHON").unwrap_or_else(|_| "uv".to_string());

    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
        let mut cmd = tokio::process::Command::new(&runner);
        if runner == "uv" {
            cmd.args(["run", "--quiet"]);
        }
        let out = cmd
            .args([&script, query, &RESULTS_PER_QUERY.to_string()])
            .output()
            .await
            .with_context(|| format!("failed to run {runner} — is it installed?"))?;
        if !out.status.success() {
            eprintln!("search sidecar failed for '{query}' (attempt {}): {}", attempt + 1, String::from_utf8_lossy(&out.stderr));
            continue;
        }
        let urls: Vec<String> = serde_json::from_slice(&out.stdout).context("sidecar output was not a JSON array")?;
        return Ok(urls);
    }
    Err(anyhow!("search failed after retries"))
}

/// Rewrite Reddit URLs to old.reddit.com. `www.reddit.com` serves an ~8KB JS shell
/// to non-browser clients (always under the word floor, so every Reddit page was
/// silently dropped) and the `.json` endpoints 403. old.reddit returns full server-
/// rendered HTML with the post and comment tree. Reddit is where `pain_evidence`,
/// `red_flags` and `distribution` answers live, so this is the whole ballgame.
fn normalize_url(url: &str) -> String {
    let lower = url.to_lowercase();
    for host in ["://www.reddit.com/", "://reddit.com/", "://np.reddit.com/", "://new.reddit.com/", "://i.reddit.com/"] {
        if let Some(idx) = lower.find(host) {
            let path = &url[idx + host.len()..];
            return format!("https://old.reddit.com/{path}");
        }
    }
    url.to_string()
}

fn usable_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    if !lower.starts_with("http") {
        return false;
    }
    let skip_ext = [".pdf", ".doc", ".docx", ".ppt", ".pptx", ".xls", ".xlsx", ".zip"];
    if skip_ext.iter().any(|e| lower.split('?').next().unwrap_or("").ends_with(e)) {
        return false;
    }
    let skip_domains = ["duckduckgo.com", "youtube.com", "facebook.com", "instagram.com", "x.com", "twitter.com"];
    if skip_domains.iter().any(|d| lower.contains(d)) {
        return false;
    }
    // Live threads are sports/news tickers — noise, never evidence.
    if lower.contains("reddit.com/live/") {
        return false;
    }
    // Bare domain roots and one-segment landing pages carry no researchable prose.
    let path = lower.splitn(4, '/').nth(3).unwrap_or("");
    !path.trim_end_matches('/').is_empty()
}

async fn fetch_and_extract(client: &reqwest::Client, url: &str) -> anyhow::Result<(String, String, usize)> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("status {}", resp.status()));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !content_type.contains("text/html") && !content_type.is_empty() {
        return Err(anyhow!("not html: {content_type}"));
    }
    let mut body = resp.text().await?;
    body.truncate(MAX_BODY_CHARS);
    Ok(extract_text(&body))
}

/// Site furniture that survives the chrome-element filter because it sits in plain
/// `<p>`/`<li>` tags — old.reddit's search help, signup modal and legal footer, plus
/// the usual cookie/subscribe lines. Cheap substring match, checked per line.
fn is_boilerplate(text: &str) -> bool {
    const FRAGMENTS: [&str; 12] = [
        "use the following search parameters",
        "see the search faq",
        "advanced search: by author",
        "the front page of the internet",
        "join one of thousands of communities",
        "use of this site constitutes acceptance",
        "are registered trademarks",
        "by having a reddit account",
        "your username is how other community members",
        "having a hard time picking a name",
        "rendered by pid",
        "posts are automatically archived",
    ];
    let lower = text.to_lowercase();
    FRAGMENTS.iter().any(|f| lower.contains(f))
}

/// (title, extracted text, word count). Headings/paragraphs/list items outside chrome elements.
fn extract_text(body: &str) -> (String, String, usize) {
    let doc = Html::parse_document(body);
    let title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|t| t.text().collect::<String>().trim().to_string())
        .unwrap_or_default();

    let content_sel = Selector::parse("p, h1, h2, h3, li, td").expect("static selector");
    let chrome_sel = Selector::parse("nav, header, footer, aside, script, style, noscript").expect("static selector");
    let chrome_ids: HashSet<_> = doc.select(&chrome_sel).flat_map(|el| el.descendants().map(|n| n.id())).collect();

    let mut lines = Vec::new();
    let mut seen_lines = HashSet::new();
    for el in doc.select(&content_sel) {
        if chrome_ids.contains(&el.id()) {
            continue;
        }
        let text = el.text().collect::<String>();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        // Dedupe repeated nav/boilerplate lines; skip crumbs.
        if text.len() >= 30 && !is_boilerplate(&text) && seen_lines.insert(text.clone()) {
            lines.push(text);
        }
    }
    let content = lines.join("\n");
    let word_count = content.split_whitespace().count();
    (title, content, word_count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reddit_variants_all_normalize_to_old() {
        for u in [
            "https://www.reddit.com/r/agency/comments/1babnzl/late_payments/",
            "https://reddit.com/r/agency/comments/1babnzl/late_payments/",
            "https://np.reddit.com/r/agency/comments/1babnzl/late_payments/",
            "http://new.reddit.com/r/agency/comments/1babnzl/late_payments/",
        ] {
            assert_eq!(
                normalize_url(u),
                "https://old.reddit.com/r/agency/comments/1babnzl/late_payments/"
            );
        }
    }

    #[test]
    fn non_reddit_urls_pass_through() {
        let u = "https://zoho.com/invoice/pricing.html";
        assert_eq!(normalize_url(u), u);
    }

    #[test]
    fn rejects_roots_live_threads_and_binaries() {
        assert!(!usable_url("https://reddit.com/"));
        assert!(!usable_url("https://old.reddit.com/live/xyz123"));
        assert!(!usable_url("https://example.com/paper.pdf"));
        assert!(!usable_url("https://twitter.com/someone/status/1"));
        assert!(usable_url("https://old.reddit.com/r/agency/comments/1babnzl/late_payments/"));
        assert!(usable_url("https://zoho.com/invoice/pricing.html"));
    }

    #[test]
    fn strips_reddit_furniture_keeps_prose() {
        assert!(is_boilerplate("use the following search parameters to narrow your results:"));
        assert!(is_boilerplate(
            "π Rendered by PID 576765 on reddit-service-r2-loggedout at 2026-07-25"
        ));
        assert!(!is_boilerplate(
            "I ran an agency for 10+ years, chasing payments was an annoying yet delicate matter."
        ));
    }
}
