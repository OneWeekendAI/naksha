-- Postgres-migratable: TEXT uuids, ISO-8601 TEXT timestamps, JSON in TEXT (→ jsonb).
CREATE TABLE IF NOT EXISTS projects (
  id          TEXT PRIMARY KEY,
  created_at  TEXT NOT NULL,
  form        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS llm_calls (
  id                TEXT PRIMARY KEY,
  project_id        TEXT NOT NULL REFERENCES projects(id),
  purpose           TEXT NOT NULL,          -- 'draft' | 'revise' (later: pipeline phases)
  model             TEXT NOT NULL,
  prompt_tokens     INTEGER NOT NULL,
  completion_tokens INTEGER NOT NULL,
  total_tokens      INTEGER NOT NULL,
  cache_hit_tokens  INTEGER NOT NULL DEFAULT 0,
  cost_usd          REAL NOT NULL,
  created_at        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS collect_runs (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  status      TEXT NOT NULL,             -- running | done | failed
  queries     TEXT NOT NULL,             -- JSON array
  stats       TEXT,                      -- JSON: searched/fetched/stored/failed
  created_at  TEXT NOT NULL,
  finished_at TEXT
);

CREATE TABLE IF NOT EXISTS pages (
  id          TEXT PRIMARY KEY,
  run_id      TEXT NOT NULL REFERENCES collect_runs(id),
  project_id  TEXT NOT NULL REFERENCES projects(id),
  url         TEXT NOT NULL,
  title       TEXT,
  query       TEXT NOT NULL,             -- which search found it
  content     TEXT NOT NULL,             -- extracted text
  word_count  INTEGER NOT NULL,
  fetched_at  TEXT NOT NULL,
  UNIQUE (project_id, url)
);

-- Embedded corpus. embedding = f32 little-endian BLOB (384-dim bge-small);
-- brute-force cosine at this scale, → pgvector column on Postgres.
CREATE TABLE IF NOT EXISTS chunks (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  page_id     TEXT NOT NULL REFERENCES pages(id),
  seq         INTEGER NOT NULL,          -- position within the page
  content     TEXT NOT NULL,
  word_count  INTEGER NOT NULL,
  embedding   BLOB NOT NULL,
  created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chunks_project ON chunks(project_id);

CREATE TABLE IF NOT EXISTS research_answers (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  seq         INTEGER NOT NULL,          -- question order in the bank
  question    TEXT NOT NULL,
  category    TEXT NOT NULL,             -- which template it came from
  answer      TEXT NOT NULL,             -- JSON: answered/answer/claims[citations]/gaps
  created_at  TEXT NOT NULL,
  UNIQUE (project_id, seq)
);

-- Revisioned + lockable like `plans`: locked research is the frozen substrate
-- every downstream blueprint section cites from. See migrate() in main.rs for
-- the column backfill on DBs created before the gate existed.
CREATE TABLE IF NOT EXISTS research_briefs (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  brief       TEXT NOT NULL,             -- JSON: verdict/summary/key_findings/plan_impacts/risks/unknowns
  revision    INTEGER NOT NULL DEFAULT 1,
  feedback    TEXT,                      -- the correction that produced the NEXT revision
  dismissed   TEXT,                      -- JSON array of finding texts the user rejected
  created_at  TEXT NOT NULL,
  locked_at   TEXT
);

CREATE TABLE IF NOT EXISTS plans (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  revision    INTEGER NOT NULL,
  plan        TEXT NOT NULL,
  feedback    TEXT,
  created_at  TEXT NOT NULL,
  locked_at   TEXT,
  UNIQUE (project_id, revision)
);

-- Blueprint sections. One row per (project, key, revision) — sections are written
-- one at a time and each row lands the moment its agent finishes, so a failure
-- halfway through a 16-section run costs one section, not the whole pipeline.
-- Content is JSON-in-TEXT (→ jsonb on Postgres) shaped per section key.
CREATE TABLE IF NOT EXISTS sections (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  key         TEXT NOT NULL,             -- problem_statement | persona | ...
  seq         INTEGER NOT NULL,          -- display order in the blueprint
  revision    INTEGER NOT NULL DEFAULT 1,
  status      TEXT NOT NULL,             -- done | failed
  content     TEXT NOT NULL,             -- JSON
  error       TEXT,
  created_at  TEXT NOT NULL,
  locked_at   TEXT
);
CREATE INDEX IF NOT EXISTS idx_sections_project ON sections(project_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_sections_key_rev ON sections(project_id, key, revision);

-- Phase-level human gates. One gate per (project, phase) rather than per section:
-- sixteen separate approvals would be gate fatigue, and a persona only makes sense
-- read against its problem statement. Shares the propose→react→lock mechanics in
-- gate.rs with plans and research_briefs.
CREATE TABLE IF NOT EXISTS phase_gates (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  phase       TEXT NOT NULL,             -- foundation | market | product | build | gtm
  revision    INTEGER NOT NULL DEFAULT 1,
  content     TEXT NOT NULL,             -- JSON: the phase's sections as approved
  feedback    TEXT,
  dismissed   TEXT,                      -- JSON array of rejected item ids
  created_at  TEXT NOT NULL,
  locked_at   TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_phase_gates_rev ON phase_gates(project_id, phase, revision);
