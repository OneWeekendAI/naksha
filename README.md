# Naksha

**नक्शा — the map. From idea to build-ready blueprint in one shot.**

Second OneWeekendAI product. Paired with [Kriya](https://github.com/OneWeekendAI/kriya): **Naksha plans it, Kriya builds it.**

## What it does

Type an idea. Naksha interrogates with industry-specific clarifying questions, then generates a structured blueprint in ~3-6 min:

- Problem statement, customer persona, market research
- Competitors (with live pricing from web research)
- MVP scope, feature breakdown, technical architecture
- Pricing, launch strategy, financial model
- Compliance & regulation (first-class for fintech/hardware)
- **Master build prompt** — 5-10K tokens ready to paste into Claude Code / Cursor

Every blueprint is **MCP-consumable** — connect `naksha-mcp` to your coding agent and it queries sections on demand instead of stuffing 10K tokens into one prompt.

## Status

**Pre-alpha. Not built yet.** Idea captured 2026-07-18.

Planning docs live in `landingpage/docs/naksha/`:
- [idea.md](../landingpage/docs/naksha/idea.md) — problem, product, moat, pricing
- [backend.md](../landingpage/docs/naksha/backend.md) — agent pipeline architecture (DAG + blackboard)
- [frontend.md](../landingpage/docs/naksha/frontend.md) — Next.js web app, paywall UX
- [mcp.md](../landingpage/docs/naksha/mcp.md) — MCP server design + Kriya ecosystem play

## License

MIT (planned, same as Kriya).
