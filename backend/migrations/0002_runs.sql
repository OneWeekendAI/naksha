-- Async pipeline execution (docs/naksha/deploy.md §3).
--
-- collect_runs was already a run-tracking table for exactly one task. Every pipeline
-- stage now needs the same thing — a Cloud Run job execution takes 2-10 minutes with no
-- browser attached — so it generalizes rather than being copied four times.

CREATE TABLE IF NOT EXISTS runs (
  id             TEXT PRIMARY KEY,
  project_id     TEXT NOT NULL REFERENCES projects(id),
  task           TEXT NOT NULL,   -- collect | vectorize | research | sections | section:<key>
  status         TEXT NOT NULL,   -- queued | running | done | failed
  progress       JSONB,           -- {done, total, current} and task-specific keys
  error          TEXT,            -- failure text; a dead request tells the user nothing
  execution_name TEXT,            -- Cloud Run execution, for log correlation
  created_at     TEXT NOT NULL,
  started_at     TEXT,
  finished_at    TEXT
);
CREATE INDEX IF NOT EXISTS idx_runs_project ON runs(project_id, created_at DESC);

-- Carry existing collect history across. queries/stats were separate TEXT columns
-- holding JSON; they become keys of the generic progress object.
INSERT INTO runs (id, project_id, task, status, progress, created_at, finished_at)
SELECT id, project_id, 'collect', status,
       jsonb_strip_nulls(jsonb_build_object(
         'queries', queries::jsonb,
         'stats',   CASE WHEN stats IS NULL THEN NULL ELSE stats::jsonb END
       )),
       created_at, finished_at
FROM collect_runs
ON CONFLICT (id) DO NOTHING;

-- pages.run_id pointed at collect_runs; repoint it before dropping that table. The
-- constraint name is Postgres's default for the column.
ALTER TABLE pages DROP CONSTRAINT IF EXISTS pages_run_id_fkey;
ALTER TABLE pages ADD CONSTRAINT pages_run_id_fkey
  FOREIGN KEY (run_id) REFERENCES runs(id);

DROP TABLE IF EXISTS collect_runs;
