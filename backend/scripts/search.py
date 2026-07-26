# /// script
# dependencies = ["ddgs"]
# ///
"""Search sidecar: prints a JSON array of result URLs for one query.

Usage: uv run scripts/search.py "<query>" <max_results>
Search engines now JS-challenge plain HTTP clients (DDG returns 202 anomaly
pages even to curl with browser headers); ddgs impersonates a real browser and
rotates backends, so the search step runs through it. Fetch/extract stay in Rust.
"""
import json
import sys

from ddgs import DDGS

query = sys.argv[1]
max_results = int(sys.argv[2]) if len(sys.argv) > 2 else 8
results = DDGS().text(query, max_results=max_results)
print(json.dumps([r["href"] for r in results if r.get("href")]))
