//! Asynchronous pipeline execution.
//!
//! Everything that calls a model or the network runs as a Cloud Run *job execution*, not
//! inside the HTTP request that asked for it: collect takes ~2 minutes, research ~2, and a
//! full seventeen-section write ~10. The service writes a `runs` row, launches the job, and
//! returns 202 immediately; the frontend polls.
//!
//! A single section takes ~40s and would fit in a request. It is still a job — one
//! invocation pattern beats two, and `ui_kit` is already the kind of section that grows.
//!
//! Locally there is no Cloud Run, so the launcher spawns the same binary as a child
//! process with `run-task`. That is deliberately a real process boundary rather than a
//! `tokio::spawn`: a bug in how the job bootstraps itself should show up on a laptop, not
//! on the first deploy.

use anyhow::{Context, Result};
use chrono::Utc;
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

/// How long a `running` row may go unfinished before a read reports it failed. A container
/// that is OOM-killed or evicted never writes its own failure, and without this the UI
/// spins forever on a run that is already gone. Matches the job's task timeout.
const STALE_AFTER_SECS: i64 = 30 * 60;

#[derive(Debug, Clone, PartialEq)]
pub enum Task {
    Collect,
    Vectorize,
    Research,
    /// All sections, or an explicit subset.
    Sections(Vec<String>),
    Section(String),
}

impl Task {
    /// Wire form, stored in `runs.task` and passed to the job as NAKSHA_TASK.
    pub fn encode(&self) -> String {
        match self {
            Task::Collect => "collect".into(),
            Task::Vectorize => "vectorize".into(),
            Task::Research => "research".into(),
            Task::Sections(keys) if keys.is_empty() => "sections".into(),
            Task::Sections(keys) => format!("sections:{}", keys.join(",")),
            Task::Section(k) => format!("section:{k}"),
        }
    }

    pub fn decode(s: &str) -> Result<Task> {
        Ok(match s.split_once(':') {
            None => match s {
                "collect" => Task::Collect,
                "vectorize" => Task::Vectorize,
                "research" => Task::Research,
                "sections" => Task::Sections(vec![]),
                other => anyhow::bail!("unknown task {other:?}"),
            },
            Some(("sections", keys)) => {
                Task::Sections(keys.split(',').filter(|k| !k.is_empty()).map(str::to_string).collect())
            }
            Some(("section", key)) => Task::Section(key.to_string()),
            Some((head, _)) => anyhow::bail!("unknown task {head:?}"),
        })
    }

    /// Completes "…; {action} would change the evidence base". Checked before queueing so
    /// a locked project is refused with a 4xx-shaped error instead of a failed run row.
    fn guard_action(&self) -> &'static str {
        match self {
            Task::Collect => "collecting more pages",
            Task::Vectorize => "re-indexing the corpus",
            Task::Research => "re-running research",
            Task::Sections(_) | Task::Section(_) => "rewriting sections",
        }
    }

    /// Section writes read locked research; they must not be blocked by it.
    fn requires_unlocked_research(&self) -> bool {
        matches!(self, Task::Collect | Task::Vectorize | Task::Research)
    }
}

/// Queue a task and launch it. Returns the run id to poll.
pub async fn enqueue(db: &PgPool, project_id: &str, task: Task) -> Result<Value> {
    if task.requires_unlocked_research() {
        crate::research::ensure_unlocked(db, project_id, task.guard_action()).await?;
    }

    // One active run per project. Two concurrent `sections` executions race on the same
    // rows, and two `collect` runs double the corpus.
    if let Some(active) = active_run(db, project_id).await? {
        anyhow::bail!(
            "a {} run is already in progress for this project (run {})",
            active.0,
            active.1
        );
    }

    let run_id = Uuid::new_v4().to_string();
    let encoded = task.encode();
    sqlx::query(
        "INSERT INTO runs (id, project_id, task, status, created_at) VALUES ($1, $2, $3, 'queued', $4)",
    )
    .bind(&run_id)
    .bind(project_id)
    .bind(&encoded)
    .bind(Utc::now().to_rfc3339())
    .execute(db)
    .await?;

    match launch(project_id, &run_id, &encoded).await {
        Ok(execution) => {
            sqlx::query("UPDATE runs SET execution_name = $1 WHERE id = $2")
                .bind(&execution)
                .bind(&run_id)
                .execute(db)
                .await?;
        }
        Err(e) => {
            // A launch that never happened must not leave a row queued forever.
            fail(db, &run_id, &format!("failed to launch: {e:#}")).await?;
            return Err(e);
        }
    }

    Ok(json!({ "run_id": run_id, "task": encoded, "status": "queued" }))
}

async fn active_run(db: &PgPool, project_id: &str) -> Result<Option<(String, String)>> {
    let cutoff = (Utc::now() - chrono::Duration::seconds(STALE_AFTER_SECS)).to_rfc3339();
    let row = sqlx::query(
        "SELECT id, task FROM runs
         WHERE project_id = $1 AND status IN ('queued', 'running')
           AND COALESCE(started_at, created_at) > $2
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(project_id)
    .bind(&cutoff)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|r| (r.get::<String, _>("task"), r.get::<String, _>("id"))))
}

/* ------------------------------------------------------------------ *
 * Launching
 * ------------------------------------------------------------------ */

/// Start a job execution. Returns an execution identifier for log correlation.
///
/// On Cloud Run, NAKSHA_JOB names the job resource
/// (`projects/{p}/locations/{r}/jobs/{j}`) and the service's own service account token
/// authorizes the call. Without it — i.e. on a laptop — the same binary is spawned as a
/// child process instead.
async fn launch(project_id: &str, run_id: &str, task: &str) -> Result<String> {
    match std::env::var("NAKSHA_JOB") {
        Ok(job) if !job.is_empty() => launch_cloud_run(&job, project_id, run_id, task).await,
        _ => launch_local(project_id, run_id, task),
    }
}

fn launch_local(project_id: &str, run_id: &str, task: &str) -> Result<String> {
    let exe = std::env::current_exe().context("cannot find own executable to spawn the job")?;
    std::process::Command::new(exe)
        .arg("run-task")
        .env("NAKSHA_TASK", task)
        .env("NAKSHA_PROJECT", project_id)
        .env("NAKSHA_RUN", run_id)
        .spawn()
        .context("failed to spawn local job process")?;
    Ok(format!("local:{run_id}"))
}

async fn launch_cloud_run(job: &str, project_id: &str, run_id: &str, task: &str) -> Result<String> {
    let token = metadata_token().await?;
    let body = json!({
        "overrides": {
            "containerOverrides": [{
                "env": [
                    { "name": "NAKSHA_TASK",    "value": task },
                    { "name": "NAKSHA_PROJECT", "value": project_id },
                    { "name": "NAKSHA_RUN",     "value": run_id },
                ]
            }]
        }
    });
    let res = reqwest::Client::new()
        .post(format!("https://run.googleapis.com/v2/{job}:run"))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .context("Cloud Run jobs.run request failed")?;

    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    if !status.is_success() {
        anyhow::bail!("Cloud Run jobs.run returned {status}: {text}");
    }
    // The response is a long-running operation; its name identifies the execution.
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
    Ok(v.get("metadata")
        .and_then(|m| m.get("name"))
        .or_else(|| v.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("unknown")
        .to_string())
}

async fn metadata_token() -> Result<String> {
    let resp = reqwest::Client::new()
        // `service-accounts` is plural, and `default` is required: the singular form and
        // the bare `/token` both return a 404 whose body is a plain "404 page not found",
        // which decodes as neither JSON nor an obvious routing mistake.
        .get("http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token")
        .header("Metadata-Flavor", "Google")
        .send()
        .await
        .context("metadata server unreachable — is this running on Cloud Run?")?;
    let status = resp.status();
    let text = resp.text().await.context("reading metadata server response body")?;
    if !status.is_success() {
        anyhow::bail!("metadata server returned {status}: {text}");
    }
    let v: Value = serde_json::from_str(&text)
        .with_context(|| format!("metadata server response was not JSON (status {status}): {text}"))?;
    Ok(v.get("access_token").and_then(|t| t.as_str()).context("no access_token in metadata response")?.to_string())
}

/* ------------------------------------------------------------------ *
 * The job side
 * ------------------------------------------------------------------ */

/// Run one task to completion. This is the whole body of `naksha run-task`.
pub async fn execute(db: &PgPool, llm: &crate::llm::DeepSeek, run_id: &str, project_id: &str, task: Task) -> Result<()> {
    sqlx::query("UPDATE runs SET status = 'running', started_at = $1 WHERE id = $2")
        .bind(Utc::now().to_rfc3339())
        .bind(run_id)
        .execute(db)
        .await?;

    let result: Result<Value> = match &task {
        Task::Collect => crate::collector::run_collection(db, llm, project_id, run_id).await.map(|s| {
            json!({ "queries": s.queries, "stats": s.stats })
        }),
        Task::Vectorize => crate::research::run_vectorize(db, project_id).await,
        Task::Research => crate::research::run_research(db, llm, project_id).await,
        Task::Sections(keys) => {
            let owned: Vec<String> = if keys.is_empty() {
                crate::llm::SECTIONS.iter().map(|s| s.key.to_string()).collect()
            } else {
                keys.clone()
            };
            let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
            crate::sections::run_group(db, llm, project_id, &refs, Some(run_id)).await
        }
        Task::Section(key) => crate::sections::run_section(db, llm, project_id, key).await,
    };

    match result {
        Ok(v) => {
            sqlx::query(
                "UPDATE runs SET status = 'done', finished_at = $1,
                 progress = COALESCE(progress, '{}'::jsonb) || $2::jsonb WHERE id = $3",
            )
            .bind(Utc::now().to_rfc3339())
            .bind(json!({ "result": v }).to_string())
            .bind(run_id)
            .execute(db)
            .await?;
            Ok(())
        }
        Err(e) => {
            let msg = format!("{e:#}");
            fail(db, run_id, &msg).await?;
            anyhow::bail!(msg)
        }
    }
}

async fn fail(db: &PgPool, run_id: &str, error: &str) -> Result<()> {
    sqlx::query("UPDATE runs SET status = 'failed', error = $1, finished_at = $2 WHERE id = $3")
        .bind(error)
        .bind(Utc::now().to_rfc3339())
        .bind(run_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Merge coarse progress into the run row. Callers report what they can cheaply —
/// sections already persist one row per completed section, so `{done, total, current}`
/// costs nothing extra.
pub async fn progress(db: &PgPool, run_id: &str, patch: Value) -> Result<()> {
    sqlx::query("UPDATE runs SET progress = COALESCE(progress, '{}'::jsonb) || $1::jsonb WHERE id = $2")
        .bind(patch.to_string())
        .bind(run_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Runs for a project, newest first. A `running` row past the stale cutoff is *reported*
/// failed rather than being rewritten: the container may yet come back, and a read should
/// not mutate state.
pub async fn list(db: &PgPool, project_id: &str) -> Result<Value> {
    let cutoff = (Utc::now() - chrono::Duration::seconds(STALE_AFTER_SECS)).to_rfc3339();
    let rows = sqlx::query(
        "SELECT id, task, status, progress, error, execution_name, created_at, started_at, finished_at,
                (status IN ('queued','running') AND COALESCE(started_at, created_at) <= $2) AS stale
         FROM runs WHERE project_id = $1 ORDER BY created_at DESC LIMIT 20",
    )
    .bind(project_id)
    .bind(&cutoff)
    .fetch_all(db)
    .await?;

    let runs: Vec<Value> = rows
        .iter()
        .map(|r| {
            let stale: bool = r.get("stale");
            let status: String = r.get("status");
            json!({
                "id": r.get::<String, _>("id"),
                "task": r.get::<String, _>("task"),
                "status": if stale { "failed".to_string() } else { status },
                "progress": r.get::<Option<Value>, _>("progress"),
                "error": if stale {
                    Some("the job stopped without reporting a result — it was probably evicted or ran out of memory".to_string())
                } else {
                    r.get::<Option<String>, _>("error")
                },
                "execution_name": r.get::<Option<String>, _>("execution_name"),
                "created_at": r.get::<String, _>("created_at"),
                "started_at": r.get::<Option<String>, _>("started_at"),
                "finished_at": r.get::<Option<String>, _>("finished_at"),
            })
        })
        .collect();

    let active = runs.iter().find(|r| matches!(r["status"].as_str(), Some("queued") | Some("running"))).cloned();
    Ok(json!({ "active": active, "runs": runs }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_encoding_round_trips() {
        for t in [
            Task::Collect,
            Task::Vectorize,
            Task::Research,
            Task::Sections(vec![]),
            Task::Sections(vec!["pricing".into(), "risks".into()]),
            Task::Section("ui_kit".into()),
        ] {
            assert_eq!(Task::decode(&t.encode()).unwrap(), t, "round trip {:?}", t.encode());
        }
    }

    #[test]
    fn unknown_tasks_are_refused() {
        // The job trusts NAKSHA_TASK from an execution override; an unrecognised value
        // must stop rather than silently doing nothing and reporting success.
        assert!(Task::decode("").is_err());
        assert!(Task::decode("drop_tables").is_err());
        assert!(Task::decode("phase:market").is_err());
    }
}
