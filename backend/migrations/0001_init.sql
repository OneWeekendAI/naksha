-- Naksha schema, Postgres. Ported from the SQLite schema.sql on 2026-07-27 when the
-- backend split into a Cloud Run service + Cloud Run job and the database stopped
-- being able to be a file.
--
-- Two type choices are deliberate and documented in docs/naksha/deploy.md:
--   * ids stay TEXT (not uuid) and timestamps stay ISO-8601 TEXT (not timestamptz).
--     Nothing sorts on a timestamp or does date arithmetic; ISO-8601 sorts
--     lexicographically, and ::timestamptz is available to any query that ever needs it.
--   * SQLite INTEGER is 64-bit, so it maps to BIGINT, not INTEGER. Postgres INTEGER is
--     i32 and would make every `row.get::<i64, _>("word_count")` in the codebase a
--     decode error — BIGINT is both the faithful mapping and the one that touches no
--     Rust. Same reasoning for REAL → DOUBLE PRECISION.
--   * embeddings stay a f32 little-endian byte blob (bytea, not vector). Ranking lives
--     in Rust — the MAX_PER_PAGE diversity cap, the 0.25 floor, the min-3 fallback and
--     the stored full `retrieved` set are the code NKSH-6 fixed. pgvector moves all of
--     that into SQL and re-opens those bugs. Revisit at 10x corpus size.

CREATE TABLE IF NOT EXISTS projects (
  id          TEXT PRIMARY KEY,
  created_at  TEXT NOT NULL,
  form        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS llm_calls (
  id                TEXT PRIMARY KEY,
  project_id        TEXT NOT NULL REFERENCES projects(id),
  purpose           TEXT NOT NULL,          -- draft | revise | queries | question_bank | research_qa | synthesis | section:<key>
  model             TEXT NOT NULL,
  prompt_tokens     BIGINT NOT NULL,
  completion_tokens BIGINT NOT NULL,
  total_tokens      BIGINT NOT NULL,
  cache_hit_tokens  BIGINT NOT NULL DEFAULT 0,
  cost_usd          DOUBLE PRECISION NOT NULL,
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
  word_count  BIGINT NOT NULL,
  fetched_at  TEXT NOT NULL,
  UNIQUE (project_id, url)
);

-- Embedded corpus. embedding = f32 little-endian bytes (384-dim bge-small).
CREATE TABLE IF NOT EXISTS chunks (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  page_id     TEXT NOT NULL REFERENCES pages(id),
  seq         BIGINT NOT NULL,          -- position within the page
  content     TEXT NOT NULL,
  word_count  BIGINT NOT NULL,
  embedding   BYTEA NOT NULL,
  created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chunks_project ON chunks(project_id);

CREATE TABLE IF NOT EXISTS research_answers (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  seq         BIGINT NOT NULL,          -- question order in the bank
  question    TEXT NOT NULL,
  category    TEXT NOT NULL,             -- which template it came from
  answer      TEXT NOT NULL,             -- JSON: answered/answer/claims[citations]/gaps
  created_at  TEXT NOT NULL,
  UNIQUE (project_id, seq)
);

-- Revisioned + lockable like `plans`: locked research is the frozen substrate every
-- downstream blueprint section cites from. The revision/feedback/dismissed/locked_at
-- columns arrived later on SQLite via a PRAGMA-guarded ALTER in migrate(); here they
-- are simply part of the table, and future additions get their own numbered file.
CREATE TABLE IF NOT EXISTS research_briefs (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  brief       TEXT NOT NULL,             -- JSON: verdict/summary/key_findings/plan_impacts/risks/unknowns
  revision    BIGINT NOT NULL DEFAULT 1,
  feedback    TEXT,                      -- the correction that produced the NEXT revision
  dismissed   TEXT,                      -- JSON array of finding texts the user rejected
  created_at  TEXT NOT NULL,
  locked_at   TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_research_briefs_rev ON research_briefs(project_id, revision);

CREATE TABLE IF NOT EXISTS plans (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  revision    BIGINT NOT NULL,
  plan        TEXT NOT NULL,
  feedback    TEXT,
  created_at  TEXT NOT NULL,
  locked_at   TEXT,
  UNIQUE (project_id, revision)
);

-- Blueprint sections. One row per (project, key, revision) — each row lands the moment
-- its agent finishes, so a failure halfway through a 17-section run costs one section.
CREATE TABLE IF NOT EXISTS sections (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  key         TEXT NOT NULL,             -- problem_statement | persona | ...
  seq         BIGINT NOT NULL,          -- display order in the blueprint
  revision    BIGINT NOT NULL DEFAULT 1,
  status      TEXT NOT NULL,             -- done | failed
  content     TEXT NOT NULL,             -- JSON
  error       TEXT,
  created_at  TEXT NOT NULL,
  locked_at   TEXT
);
CREATE INDEX IF NOT EXISTS idx_sections_project ON sections(project_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_sections_key_rev ON sections(project_id, key, revision);

-- Phase-level human gates. One gate per (project, phase) rather than per section:
-- seventeen separate approvals would be gate fatigue, and a persona only makes sense
-- read against its problem statement. Shares the propose→react→lock mechanics in gate.rs.
CREATE TABLE IF NOT EXISTS phase_gates (
  id          TEXT PRIMARY KEY,
  project_id  TEXT NOT NULL REFERENCES projects(id),
  phase       TEXT NOT NULL,             -- foundation | market | product | build | go_to_market | handoff
  revision    BIGINT NOT NULL DEFAULT 1,
  content     TEXT NOT NULL,             -- JSON: the phase's sections as approved
  feedback    TEXT,
  dismissed   TEXT,                      -- JSON array of rejected item ids
  created_at  TEXT NOT NULL,
  locked_at   TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_phase_gates_rev ON phase_gates(project_id, phase, revision);
