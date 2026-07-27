# /// script
# requires-python = ">=3.11"
# dependencies = ["psycopg[binary]>=3.2"]
# ///
"""One-shot port of the local SQLite database into Postgres.

Written for the Cloud Run migration (docs/naksha/deploy.md). It exists mainly to carry
the two test fixtures across — 8b499567 (Telegram/UPI reminder bot) and 154fccb4
(local-first note app) — because every prompt lesson in step2-research.md was found by
comparing section output between those two projects. Recreating them would cost real
money and would not reproduce the same corpus anyway.

Idempotent: every insert is ON CONFLICT DO NOTHING, so re-running tops up rather than
duplicating. Table order is FK order.

Usage:
    uv run scripts/port_sqlite_to_pg.py [--db data/naksha.db] [--only ID [ID ...]]
"""

import argparse
import os
import sqlite3
import sys

import psycopg

# FK order. Column lists are explicit rather than SELECT * so a schema drift shows up
# here as a loud error instead of a silently misaligned row.
TABLES = [
    ("projects", ["id", "created_at", "form"]),
    ("plans", ["id", "project_id", "revision", "plan", "feedback", "created_at", "locked_at"]),
    ("collect_runs", ["id", "project_id", "status", "queries", "stats", "created_at", "finished_at"]),
    ("pages", ["id", "run_id", "project_id", "url", "title", "query", "content", "word_count", "fetched_at"]),
    ("chunks", ["id", "project_id", "page_id", "seq", "content", "word_count", "embedding", "created_at"]),
    ("research_answers", ["id", "project_id", "seq", "question", "category", "answer", "created_at"]),
    ("research_briefs", ["id", "project_id", "brief", "revision", "feedback", "dismissed", "created_at", "locked_at"]),
    ("sections", ["id", "project_id", "key", "seq", "revision", "status", "content", "error", "created_at", "locked_at"]),
    ("phase_gates", ["id", "project_id", "phase", "revision", "content", "feedback", "dismissed", "created_at", "locked_at"]),
    ("llm_calls", ["id", "project_id", "purpose", "model", "prompt_tokens", "completion_tokens",
                   "total_tokens", "cache_hit_tokens", "cost_usd", "created_at"]),
]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--db", default="data/naksha.db")
    ap.add_argument("--only", nargs="*", help="project ids (or unique prefixes) to port; default all")
    args = ap.parse_args()

    url = os.environ.get("DATABASE_URL")
    if not url:
        print("DATABASE_URL not set", file=sys.stderr)
        return 1

    src = sqlite3.connect(args.db)
    src.row_factory = sqlite3.Row

    ids = [r["id"] for r in src.execute("SELECT id FROM projects")]
    if args.only:
        ids = [i for i in ids if any(i.startswith(p) for p in args.only)]
        if not ids:
            print("no projects matched --only", file=sys.stderr)
            return 1
    print(f"porting {len(ids)} project(s)")

    with psycopg.connect(url) as dst:
        for table, cols in TABLES:
            collist = ", ".join(f'"{c}"' for c in cols)
            key = "id" if table == "projects" else "project_id"
            rows = src.execute(
                f"SELECT {collist} FROM {table} WHERE {key} IN ({','.join('?' * len(ids))})", ids
            ).fetchall()

            placeholders = ", ".join(["%s"] * len(cols))
            sql = f'INSERT INTO {table} ({collist}) VALUES ({placeholders}) ON CONFLICT DO NOTHING'
            with dst.cursor() as cur:
                for r in rows:
                    # sqlite3 hands BLOBs back as bytes, which psycopg maps to bytea —
                    # the f32 little-endian embedding survives byte-for-byte.
                    cur.execute(sql, tuple(r))
            dst.commit()
            print(f"  {table}: {len(rows)}")

    src.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
