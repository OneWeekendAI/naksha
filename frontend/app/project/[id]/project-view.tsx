"use client";

import { useCallback, useEffect, useState } from "react";
import Link from "next/link";
import {
  api,
  type CollectStats,
  type PageDetail,
  type PageRow,
  type PlanDraft,
  type ProjectDetail,
} from "@/lib/api";
import ResearchPanel from "./research-panel";

export default function ProjectView({ projectId }: { projectId: string }) {
  const [project, setProject] = useState<ProjectDetail | null>(null);
  const [loadError, setLoadError] = useState("");
  const [pages, setPages] = useState<PageRow[]>([]);
  const [pagesLoaded, setPagesLoaded] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const p = await api.getProject(projectId);
      setProject(p);
    } catch (err) {
      setLoadError((err as Error).message);
    }
  }, [projectId]);

  const refreshPages = useCallback(async () => {
    try {
      const p = await api.listPages(projectId);
      setPages(p.pages);
      setPagesLoaded(true);
    } catch {
      /* no pages yet — ignored */
    }
  }, [projectId]);

  useEffect(() => {
    refresh();
    refreshPages();
  }, [refresh, refreshPages]);

  if (loadError) {
    return (
      <Shell>
        <p className="text-[color:var(--accent)]">{loadError}</p>
        <Link href="/" className="underline text-sm">← back</Link>
      </Shell>
    );
  }
  if (!project) {
    return <Shell><p className="text-[color:var(--muted)]">Loading…</p></Shell>;
  }

  const latest = project.revisions[project.revisions.length - 1];
  const locked = !!latest?.locked_at;

  return (
    <Shell>
      <header className="flex items-baseline justify-between mb-6">
        <div>
          <Link href="/" className="text-sm text-[color:var(--muted)] hover:underline">← new project</Link>
          <h1 className="text-2xl font-semibold mt-2">Project</h1>
          <p className="font-mono text-xs text-[color:var(--muted)] mt-1 break-all">{project.id}</p>
        </div>
        <UsageTotals totals={project.usage_totals} />
      </header>

      <FormRecap form={project.form} />

      <PlanFlow project={project} onChanged={refresh} />

      {locked && (
        <CorpusPanel
          projectId={project.id}
          pages={pages}
          pagesLoaded={pagesLoaded}
          onCollected={refreshPages}
        />
      )}

      {locked && pages.length > 0 && <ResearchPanel projectId={project.id} pageCount={pages.length} />}
    </Shell>
  );
}

function Shell({ children }: { children: React.ReactNode }) {
  return <main className="mx-auto max-w-4xl px-5 py-10 pb-24">{children}</main>;
}

function UsageTotals({ totals }: { totals: ProjectDetail["usage_totals"] }) {
  return (
    <div className="text-right text-xs text-[color:var(--muted)]">
      <div>{totals.calls} LLM calls</div>
      <div>{totals.total_tokens.toLocaleString()} tokens</div>
      <div>${totals.cost_usd.toFixed(5)}</div>
    </div>
  );
}

function FormRecap({ form }: { form: Record<string, string> }) {
  const entries: [string, string][] = [
    ["Building", form.what],
    ["For", form.who],
    ["Stage", form.stage],
    ["Type", form.type],
    ["Time", form.time],
    ["Skill", form.skill],
    ["Budget", form.budget],
  ];
  if (form.decided) entries.push(["Decided", form.decided]);
  return (
    <details className="mb-6 border border-[color:var(--line)] rounded-lg p-4 bg-[color:var(--panel)]">
      <summary className="cursor-pointer text-sm font-semibold">Intake form</summary>
      <dl className="mt-3 space-y-1.5 text-sm">
        {entries.map(([k, v]) => (
          <div key={k} className="grid grid-cols-[6rem_1fr] gap-3">
            <dt className="text-[color:var(--muted)]">{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
    </details>
  );
}

function PlanFlow({ project, onChanged }: { project: ProjectDetail; onChanged: () => Promise<void> }) {
  const latest = project.revisions[project.revisions.length - 1];
  const locked = !!latest?.locked_at;
  const [feedback, setFeedback] = useState("");
  const [busy, setBusy] = useState<"" | "update" | "approve">("");
  const [error, setError] = useState("");

  async function update() {
    if (!feedback.trim()) return;
    setBusy("update");
    setError("");
    try {
      await api.giveFeedback(project.id, feedback.trim());
      setFeedback("");
      await onChanged();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy("");
    }
  }

  async function approve() {
    setBusy("approve");
    setError("");
    try {
      await api.approve(project.id);
      await onChanged();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy("");
    }
  }

  return (
    <section className="space-y-4">
      <PlanCard plan={latest.plan} revision={latest.revision} locked={locked} />

      {project.revisions.length > 1 && (
        <details className="text-sm">
          <summary className="cursor-pointer text-[color:var(--muted)]">
            Earlier revisions ({project.revisions.length - 1})
          </summary>
          <div className="space-y-3 mt-3">
            {[...project.revisions].slice(0, -1).reverse().map((r) => (
              <div key={r.revision} className="border border-[color:var(--line)] rounded-lg p-4 bg-[color:var(--panel)]">
                <p className="text-xs text-[color:var(--muted)] mb-2">
                  Revision {r.revision} · your feedback: <em>{r.feedback || "(none)"}</em>
                </p>
                <p className="font-semibold">{r.plan.one_liner}</p>
              </div>
            ))}
          </div>
        </details>
      )}

      {!locked && (
        <div className="border border-[color:var(--line)] rounded-lg p-4 bg-[color:var(--panel)]">
          <label className="block font-semibold text-sm mb-2">Add, remove, or change anything</label>
          <textarea
            value={feedback}
            onChange={(e) => setFeedback(e.target.value)}
            rows={3}
            className="w-full px-3 py-2 rounded-lg border border-[color:var(--line)] bg-[color:var(--bg)] resize-y"
            placeholder="e.g. payments is the whole point, keep it. Drop the admin panel."
          />
          <div className="flex items-center gap-3 mt-3">
            <button
              onClick={update}
              disabled={!!busy || !feedback.trim()}
              className="font-semibold px-4 py-2 rounded-lg bg-[color:var(--ink)] text-[color:var(--bg)] disabled:opacity-50"
            >
              {busy === "update" ? "Updating…" : "Update plan"}
            </button>
            <button
              onClick={approve}
              disabled={!!busy}
              className="font-semibold px-4 py-2 rounded-lg bg-[color:var(--accent)] text-white disabled:opacity-50"
            >
              {busy === "approve" ? "Locking…" : "Approve plan"}
            </button>
          </div>
          {error && <p className="text-[color:var(--accent)] text-sm mt-2">{error}</p>}
        </div>
      )}
    </section>
  );
}

function PlanCard({ plan, revision, locked }: { plan: PlanDraft; revision: number; locked: boolean }) {
  return (
    <article className={`border rounded-xl p-5 bg-[color:var(--panel)] ${locked ? "border-[color:var(--accent)]" : "border-[color:var(--line)]"}`}>
      {locked && <p className="text-[color:var(--accent)] font-semibold mb-2">✓ Plan locked</p>}
      <p className="text-xs text-[color:var(--muted)]">Revision {revision}</p>
      <p className="text-lg font-semibold mt-1">{plan.one_liner}</p>

      <Section title="In the MVP">
        <ul className="space-y-1.5">
          {plan.mvp_features.map((f, i) => (
            <li key={i}>
              <b>{f.name}</b> — {f.detail}
            </li>
          ))}
        </ul>
      </Section>

      <Section title="Not in the MVP">
        <ul className="space-y-1.5">
          {plan.cut_features.map((f, i) => (
            <li key={i}>
              <b>{f.name}</b> — <span className="text-[color:var(--muted)]">{f.reason}</span>
            </li>
          ))}
        </ul>
      </Section>

      <Section title="Assumptions">
        <ul className="space-y-1.5">
          {plan.assumptions.map((a, i) => (
            <li key={i}>
              {a.kind === "contradiction_flag" && <span className="text-[color:var(--accent)] font-semibold">⚠ </span>}
              {a.text}
            </li>
          ))}
        </ul>
      </Section>
    </article>
  );
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="mt-4">
      <h2 className="text-xs font-semibold uppercase tracking-wider text-[color:var(--muted)] mb-1.5">{title}</h2>
      {children}
    </div>
  );
}

function CorpusPanel({
  projectId,
  pages,
  pagesLoaded,
  onCollected,
}: {
  projectId: string;
  pages: PageRow[];
  pagesLoaded: boolean;
  onCollected: () => Promise<void>;
}) {
  const [collecting, setCollecting] = useState(false);
  const [stats, setStats] = useState<CollectStats | null>(null);
  const [error, setError] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selected, setSelected] = useState<PageDetail | null>(null);
  const [selectedBusy, setSelectedBusy] = useState(false);
  const [filter, setFilter] = useState("");

  async function collect() {
    setCollecting(true);
    setError("");
    setStats(null);
    try {
      const res = await api.collect(projectId);
      setStats(res.stats);
      await onCollected();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setCollecting(false);
    }
  }

  useEffect(() => {
    if (!selectedId) {
      setSelected(null);
      return;
    }
    setSelectedBusy(true);
    api
      .getPage(selectedId)
      .then(setSelected)
      .catch((err) => setError((err as Error).message))
      .finally(() => setSelectedBusy(false));
  }, [selectedId]);

  const filtered = pages.filter((p) => {
    if (!filter) return true;
    const q = filter.toLowerCase();
    return (
      p.url.toLowerCase().includes(q) ||
      (p.title ?? "").toLowerCase().includes(q) ||
      p.query.toLowerCase().includes(q)
    );
  });

  const grouped = new Map<string, PageRow[]>();
  for (const p of filtered) {
    const arr = grouped.get(p.query) ?? [];
    arr.push(p);
    grouped.set(p.query, arr);
  }

  return (
    <section className="mt-10">
      <div className="flex items-center justify-between mb-4">
        <h2 className="text-lg font-semibold">Research corpus</h2>
        <button
          onClick={collect}
          disabled={collecting}
          className="font-semibold px-4 py-2 rounded-lg bg-[color:var(--ink)] text-[color:var(--bg)] disabled:opacity-50 disabled:cursor-wait"
        >
          {collecting ? "Collecting… (~2 min)" : pagesLoaded && pages.length > 0 ? "Collect again" : "Collect research pages"}
        </button>
      </div>

      {stats && <StatsRow stats={stats} />}
      {error && <p className="text-[color:var(--accent)] text-sm">{error}</p>}

      {pagesLoaded && pages.length === 0 && !collecting && !stats && (
        <p className="text-[color:var(--muted)] text-sm">No pages yet. Click collect to run the pipeline.</p>
      )}

      {pages.length > 0 && (
        <>
          <div className="mb-3 flex items-center gap-3">
            <input
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="filter by url, title, or query"
              className="flex-1 px-3 py-1.5 rounded-lg border border-[color:var(--line)] bg-[color:var(--panel)] text-sm"
            />
            <span className="text-xs text-[color:var(--muted)]">
              {filtered.length} / {pages.length}
            </span>
          </div>

          <div className="grid grid-cols-1 md:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)] gap-4">
            <PageList grouped={grouped} selectedId={selectedId} onSelect={setSelectedId} />
            <PageDetailView page={selected} busy={selectedBusy} empty={!selectedId} />
          </div>
        </>
      )}
    </section>
  );
}

function StatsRow({ stats }: { stats: CollectStats }) {
  const cells: [string, string | number][] = [
    ["queries", `${stats.searches_ok}/${stats.queries_total}`],
    ["candidates", stats.candidate_urls],
    ["fetched", stats.fetched_ok],
    ["fetch fails", stats.fetch_failed],
    ["too thin", stats.too_thin],
    ["stored", stats.pages_stored],
  ];
  return (
    <div className="flex flex-wrap gap-x-6 gap-y-1 mb-4 text-sm border border-[color:var(--line)] rounded-lg px-4 py-3 bg-[color:var(--panel)]">
      {cells.map(([k, v]) => (
        <div key={k}>
          <span className="text-[color:var(--muted)]">{k}: </span>
          <span className="font-mono">{v}</span>
        </div>
      ))}
    </div>
  );
}

function PageList({
  grouped,
  selectedId,
  onSelect,
}: {
  grouped: Map<string, PageRow[]>;
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  return (
    <div className="border border-[color:var(--line)] rounded-lg bg-[color:var(--panel)] overflow-hidden max-h-[70vh] overflow-y-auto">
      {[...grouped.entries()].map(([query, items]) => (
        <div key={query}>
          <div className="px-3 py-2 text-xs font-semibold uppercase tracking-wider bg-[color:var(--bg)] border-b border-[color:var(--line)] sticky top-0">
            {query} <span className="text-[color:var(--muted)] font-normal">({items.length})</span>
          </div>
          {items.map((p) => (
            <button
              key={p.id}
              onClick={() => onSelect(p.id)}
              className={`w-full text-left px-3 py-2 border-b border-[color:var(--line)] hover:bg-[color:var(--bg)] ${
                selectedId === p.id ? "bg-[color:var(--bg)]" : ""
              }`}
            >
              <div className="text-sm font-medium truncate">{p.title || p.url}</div>
              <div className="text-xs text-[color:var(--muted)] truncate">{p.url}</div>
              <div className="text-xs text-[color:var(--muted)] mt-0.5">{p.word_count.toLocaleString()} words</div>
            </button>
          ))}
        </div>
      ))}
    </div>
  );
}

function PageDetailView({ page, busy, empty }: { page: PageDetail | null; busy: boolean; empty: boolean }) {
  if (empty) {
    return (
      <div className="border border-dashed border-[color:var(--line)] rounded-lg p-6 text-sm text-[color:var(--muted)] flex items-center justify-center max-h-[70vh]">
        Pick a page to inspect it.
      </div>
    );
  }
  if (busy || !page) {
    return (
      <div className="border border-[color:var(--line)] rounded-lg p-6 text-sm text-[color:var(--muted)] bg-[color:var(--panel)]">
        Loading…
      </div>
    );
  }
  return (
    <article className="border border-[color:var(--line)] rounded-lg bg-[color:var(--panel)] max-h-[70vh] overflow-y-auto">
      <header className="p-4 border-b border-[color:var(--line)] sticky top-0 bg-[color:var(--panel)]">
        <h3 className="font-semibold">{page.title || "(no title)"}</h3>
        <a href={page.url} target="_blank" rel="noreferrer" className="text-sm text-[color:var(--accent)] hover:underline break-all">
          {page.url}
        </a>
        <div className="text-xs text-[color:var(--muted)] mt-1">
          {page.word_count.toLocaleString()} words · from “{page.query}” · fetched {new Date(page.fetched_at).toLocaleString()}
        </div>
      </header>
      <pre className="p-4 whitespace-pre-wrap text-sm font-mono leading-relaxed">{page.content}</pre>
    </article>
  );
}
