-- Research recommendations the founder chose to build.
--
-- MVP Scope annotates the locked plan and must never rewrite it, so a thing the
-- research says is missing cannot simply be appended to the plan's feature list.
-- It is a proposal until the founder accepts it, and this table is that
-- acceptance: the locked plan stays exactly as they froze it, and every feature
-- downstream can still say where it came from.
--
-- `source_section` rather than a hardcoded 'mvp_scope' because Risks and
-- Validation already produce the same shape of suggestion, and the second
-- adopter should not need a second table.
CREATE TABLE IF NOT EXISTS adoptions (
  id             TEXT PRIMARY KEY,
  project_id     TEXT NOT NULL REFERENCES projects(id),
  source_section TEXT NOT NULL,
  text           TEXT NOT NULL,
  -- The research's own argument for it, carried forward so a founder reading the
  -- feature spec months later can see why it is there without reopening Act III.
  because        TEXT,
  strength       TEXT,
  adopted_at     TEXT NOT NULL,
  -- Adopting twice is the same decision, not two features.
  UNIQUE (project_id, text)
);

CREATE INDEX IF NOT EXISTS adoptions_project_idx ON adoptions (project_id);
