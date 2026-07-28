# Naksha

**नक्शा — the map.** Turn an idea into a researched, cited, build-ready blueprint.

## What it does

You write your idea into a one-paragraph brief. Naksha drafts an MVP plan you argue with until
it's right, researches the idea against ~50 real web pages it collects and indexes, then writes
eighteen sections grounded in that research — ending in a build prompt you paste into a coding
agent.

Every factual claim carries its source. When the research can't answer something, the section
says so instead of guessing. And before you reach the build order, you have to read **The Case
Against** — the section whose whole job is to argue you out of building this.

**The blueprint:** Problem Statement · Customer Persona · Decision Spine · Market Research ·
Competitors · Pricing · MVP Scope · Feature Breakdown · UI Kit · Technical Architecture ·
Compliance & Regulation · Financial Model · Launch Strategy · Validation Plan · Name &
Positioning · Risks · The Case Against · Prompt to Build.

Sections are written in seven phases, and each phase is gated: you read it, argue with it, and
approve it before the next one is written against it.

Pairs with [Kriya](https://github.com/OneWeekendAI/kriya) — Naksha plans it, Kriya tracks
building it.

## Run locally

You need Rust, Node 20+, [uv](https://docs.astral.sh/uv/), and a Postgres database.

```bash
# 1. Postgres
docker run -d --name naksha-pg -e POSTGRES_PASSWORD=naksha -p 5433:5432 postgres:16

# 2. Secrets (repo root)
cat > .env <<'EOF'
DATABASE_URL=postgresql://postgres:naksha@localhost:5433/postgres
DEEPSEEK_API_KEY=sk-...
EOF

# 3. Backend — migrations run on boot, serves on :1421
cd backend && cargo run -- serve

# 4. Frontend — :3000, proxies /api to the backend
cd frontend && npm install && npm run dev
```

Open <http://localhost:3000> and write your idea.

A full blueprint costs about **$0.07** in model calls — the app meters every call and shows you
the real figure.

## MCP server

Naksha exposes its blueprints to coding agents over MCP, so an agent can read a
plan, pull one section, and follow a claim back to the source it came from.

    claude mcp add naksha --transport http http://localhost:1421/mcp

Eight read-only tools: `spotlight`, `list_projects`, `get_project`,
`get_blueprint`, `get_section`, `get_build_prompt`, `get_research`, `get_page`.

Start with `spotlight` to find a fact, or `get_build_prompt` to start building.

## Tech stack

- **Backend** — Rust (axum, sqlx, reqwest), one binary, Postgres
- **Model** — DeepSeek V4 Flash, with V4 Pro for the UI Kit section
- **Research** — `ddgs` search sidecar, in-process fetch + extraction, `fastembed`
  (bge-small-en-v1.5) embeddings, cosine retrieval in Rust
- **Frontend** — Next.js 16, React 19, TypeScript, Tailwind v4
- **Deploy** — Cloud Run (one image: an HTTP service and a worker job)

## License

MIT
