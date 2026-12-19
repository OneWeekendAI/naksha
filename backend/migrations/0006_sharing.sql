-- Public blueprint URLs.
--
-- COMMITTED to the public repo, unlike 0004 and 0005. Sharing is not a hosted
-- feature: a self-hoster running the public build gets public blueprint URLs too,
-- because a single-user install has one owner, no plans, and nothing to gate.
-- Nothing here names `users`, `owner_uid` or any 0004_billing column, so this
-- migration plans and applies against a database that has only 0001-0003.
--
-- Style matches 0001: TEXT columns, no enums.

ALTER TABLE projects
  ADD COLUMN IF NOT EXISTS share_token TEXT,
  ADD COLUMN IF NOT EXISTS visibility  TEXT NOT NULL DEFAULT 'public';

-- 'public' | 'private'. The default is the free-tier rule written into the schema,
-- and it is also right for every row that already exists: nothing is readable until
-- its handoff gate is locked, so a default of public cannot expose an unfinished
-- blueprint.

-- Partial, deliberately. A plain UNIQUE would make every token-less project collide
-- on NULL in the engines that treat NULLs as equal, and "at most one row may have no
-- token" is the wrong constraint to reason about — every project starts with none.
CREATE UNIQUE INDEX IF NOT EXISTS idx_projects_share_token
  ON projects(share_token) WHERE share_token IS NOT NULL;
