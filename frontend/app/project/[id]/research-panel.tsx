"use client";

import { useCallback, useEffect, useState } from "react";
import {
  api,
  type Answer,
  type Brief,
  type BriefRevision,
  type ChunkDetail,
  type Citation,
  type ResearchAnswer,
  type ResearchState,
  type VectorizeStats,
} from "@/lib/api";

export default function ResearchPanel({ projectId, pageCount }: { projectId: string; pageCount: number }) {
  const [state, setState] = useState<ResearchState | null>(null);
  const [vectorizing, setVectorizing] = useState(false);
  const [vecStats, setVecStats] = useState<VectorizeStats | null>(null);
  const [researching, setResearching] = useState(false);
  const [error, setError] = useState("");

  const refresh = useCallback(async () => {
    try {
      setState(await api.getResearch(projectId));
    } catch {
      /* backend down or no data yet */
    }
  }, [projectId]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  async function vectorize() {
    setVectorizing(true);
    setError("");
    try {
      setVecStats(await api.vectorize(projectId));
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setVectorizing(false);
    }
  }

  async function runResearch() {
    setResearching(true);
    setError("");
    try {
      await api.runResearch(projectId);
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setResearching(false);
    }
  }

  const chunks = state?.chunk_stats.chunks ?? 0;
  const locked = state?.locked ?? false;
  const revisions = state?.brief_revisions ?? [];
  const latest = revisions[revisions.length - 1];

  return (
    <section className="mt-10">
      <div className="flex items-center justify-between mb-4 flex-wrap gap-3">
        <h2 className="text-lg font-semibold">Research</h2>
        {locked ? (
          <span className="text-sm text-[color:var(--accent)] font-semibold">
            ✓ Research locked — evidence base frozen
          </span>
        ) : (
          <div className="flex gap-3">
            <button onClick={vectorize} disabled={vectorizing || researching || pageCount === 0} className={btn}>
              {vectorizing ? "Vectorizing…" : chunks > 0 ? "Re-vectorize" : "Vectorize corpus"}
            </button>
            <button onClick={runResearch} disabled={researching || vectorizing || chunks === 0} className={btnAccent}>
              {researching ? "Researching… (~2-4 min)" : (state?.answers.length ?? 0) > 0 ? "Run research again" : "Run research"}
            </button>
          </div>
        )}
      </div>

      {error && <p className="text-[color:var(--accent)] text-sm mb-3 whitespace-pre-wrap">{error}</p>}

      <div className="flex flex-wrap gap-x-6 gap-y-1 mb-5 text-sm border border-[color:var(--line)] rounded-lg px-4 py-3 bg-[color:var(--panel)]">
        <Stat k="pages" v={pageCount} />
        <Stat k="chunks" v={chunks} />
        <Stat k="avg words/chunk" v={state?.chunk_stats.avg_words ?? 0} />
        {vecStats && <Stat k="embed time" v={`${(vecStats.duration_ms / 1000).toFixed(1)}s`} />}
        <Stat
          k="questions answered"
          v={
            state?.answers.length
              ? `${state.answers.filter((a) => a.answer.answered).length} / ${state.answers.length}`
              : 0
          }
        />
      </div>

      {chunks === 0 && !vectorizing && (
        <p className="text-sm text-[color:var(--muted)]">
          Vectorize the corpus first — chunks the {pageCount} collected pages and embeds them locally (no API cost).
        </p>
      )}

      {latest && (
        <BriefGate
          projectId={projectId}
          latest={latest}
          revisions={revisions}
          locked={locked}
          onChanged={refresh}
        />
      )}

      {(state?.answers.length ?? 0) > 0 && (
        <div className="space-y-4 mt-6">
          <h3 className="text-xs font-semibold uppercase tracking-wider text-[color:var(--muted)]">
            Question loop — {state!.answers.length} questions
          </h3>
          {state!.answers.map((a) => (
            <AnswerCard key={a.seq} item={a} />
          ))}
        </div>
      )}
    </section>
  );
}

function Stat({ k, v }: { k: string; v: string | number }) {
  return (
    <div>
      <span className="text-[color:var(--muted)]">{k}: </span>
      <span className="font-mono">{v}</span>
    </div>
  );
}

const impactColors: Record<string, string> = {
  confirm: "text-green-600 dark:text-green-400",
  change: "text-amber-600 dark:text-amber-400",
  cut: "text-[color:var(--accent)]",
  add: "text-blue-600 dark:text-blue-400",
};

/// The human gate: reject individual findings, correct in prose, then lock.
function BriefGate({
  projectId,
  latest,
  revisions,
  locked,
  onChanged,
}: {
  projectId: string;
  latest: BriefRevision;
  revisions: BriefRevision[];
  locked: boolean;
  onChanged: () => Promise<void>;
}) {
  const [dismissed, setDismissed] = useState<string[]>([]);
  const [feedback, setFeedback] = useState("");
  const [busy, setBusy] = useState<"" | "revise" | "approve">("");
  const [error, setError] = useState("");

  function toggle(finding: string) {
    setDismissed((d) => (d.includes(finding) ? d.filter((x) => x !== finding) : [...d, finding]));
  }

  async function revise() {
    setBusy("revise");
    setError("");
    try {
      await api.reviseBrief(projectId, feedback.trim(), dismissed);
      setFeedback("");
      setDismissed([]);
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
      await api.approveResearch(projectId);
      await onChanged();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy("");
    }
  }

  return (
    <div className="mt-2 space-y-4">
      <BriefCard
        brief={latest.brief}
        createdAt={latest.created_at}
        revision={latest.revision}
        locked={locked}
        dismissed={dismissed}
        onToggle={locked ? undefined : toggle}
      />

      {revisions.length > 1 && (
        <details className="text-sm">
          <summary className="cursor-pointer text-[color:var(--muted)]">
            Earlier brief revisions ({revisions.length - 1})
          </summary>
          <div className="space-y-3 mt-3">
            {[...revisions].slice(0, -1).reverse().map((r) => (
              <div key={r.revision} className="border border-[color:var(--line)] rounded-lg p-4 bg-[color:var(--panel)]">
                <p className="text-xs text-[color:var(--muted)] mb-2">
                  Revision {r.revision} · your feedback: <em>{r.feedback || "(none)"}</em>
                  {r.dismissed?.length > 0 && ` · dismissed ${r.dismissed.length} finding(s)`}
                </p>
                <p className="text-sm">{r.brief.verdict}</p>
              </div>
            ))}
          </div>
        </details>
      )}

      {!locked && (
        <div className="border border-[color:var(--line)] rounded-lg p-4 bg-[color:var(--panel)]">
          <label className="block font-semibold text-sm mb-2">
            Correct the research before it locks
            {dismissed.length > 0 && (
              <span className="text-[color:var(--accent)] font-normal"> · {dismissed.length} finding(s) marked wrong</span>
            )}
          </label>
          <textarea
            value={feedback}
            onChange={(e) => setFeedback(e.target.value)}
            rows={3}
            className="w-full px-3 py-2 rounded-lg border border-[color:var(--line)] bg-[color:var(--bg)] resize-y text-sm"
            placeholder="e.g. the pricing finding is out of date — Zotero changed plans in 2025. Weight the reddit complaints higher."
          />
          <div className="flex items-center gap-3 mt-3 flex-wrap">
            <button
              onClick={revise}
              disabled={!!busy || (!feedback.trim() && dismissed.length === 0)}
              className={btn}
            >
              {busy === "revise" ? "Revising…" : "Update brief"}
            </button>
            <button onClick={approve} disabled={!!busy} className={btnAccent}>
              {busy === "approve" ? "Locking…" : "Approve research"}
            </button>
            <span className="text-xs text-[color:var(--muted)]">
              Approving freezes pages, chunks, answers, and brief — the blueprint gets built on this.
            </span>
          </div>
          {error && <p className="text-[color:var(--accent)] text-sm mt-2 whitespace-pre-wrap">{error}</p>}
        </div>
      )}
    </div>
  );
}

function BriefCard({
  brief,
  createdAt,
  revision,
  locked,
  dismissed,
  onToggle,
}: {
  brief: Brief;
  createdAt: string;
  revision: number;
  locked: boolean;
  dismissed: string[];
  onToggle?: (finding: string) => void;
}) {
  return (
    <article className="border border-[color:var(--accent)] rounded-xl p-5 bg-[color:var(--panel)]">
      <p className="text-xs text-[color:var(--muted)]">
        Research brief · revision {revision} · {new Date(createdAt).toLocaleString()}
      </p>
      {locked && <p className="text-[color:var(--accent)] font-semibold mt-1">✓ Locked</p>}
      <p className="text-lg font-semibold mt-1">{brief.verdict}</p>
      <p className="mt-3 text-sm leading-relaxed">{brief.summary}</p>

      <BriefSection title="Key findings">
        <ul className="space-y-2">
          {brief.key_findings.map((f, i) => {
            const isDismissed = dismissed.includes(f.finding);
            return (
              <li key={i} className={`text-sm flex gap-2 ${isDismissed ? "opacity-50" : ""}`}>
                {onToggle && (
                  <button
                    onClick={() => onToggle(f.finding)}
                    title={isDismissed ? "restore this finding" : "mark this finding wrong or irrelevant"}
                    className="text-xs shrink-0 mt-0.5 px-1 rounded border border-[color:var(--line)] text-[color:var(--muted)] hover:border-[color:var(--accent)] hover:text-[color:var(--accent)]"
                  >
                    {isDismissed ? "undo" : "✕"}
                  </button>
                )}
                <span className={isDismissed ? "line-through" : ""}>
                  <span className="text-xs font-mono text-[color:var(--muted)] mr-2">{f.category}</span>
                  {f.finding}
                  <span className="ml-2">
                    {f.urls?.map((u, j) => (
                      <a key={j} href={u} target="_blank" rel="noreferrer" className="text-xs text-[color:var(--accent)] hover:underline mr-2">
                        [{j + 1}]
                      </a>
                    ))}
                  </span>
                </span>
              </li>
            );
          })}
        </ul>
      </BriefSection>

      {brief.plan_impacts?.length > 0 && (
        <BriefSection title="Plan impacts">
          <ul className="space-y-1.5">
            {brief.plan_impacts.map((p, i) => (
              <li key={i} className="text-sm">
                <b className={`uppercase text-xs mr-2 ${impactColors[p.kind] ?? ""}`}>{p.kind}</b>
                {p.impact}
              </li>
            ))}
          </ul>
        </BriefSection>
      )}

      <div className="grid md:grid-cols-2 gap-4">
        <BriefSection title="Risks">
          <ul className="space-y-1.5 text-sm list-disc pl-4">
            {brief.risks.map((r, i) => (
              <li key={i}>{r}</li>
            ))}
          </ul>
        </BriefSection>
        <BriefSection title="Unknowns (corpus couldn't answer)">
          <ul className="space-y-1.5 text-sm list-disc pl-4 text-[color:var(--muted)]">
            {brief.unknowns.map((u, i) => (
              <li key={i}>{u}</li>
            ))}
          </ul>
        </BriefSection>
      </div>
    </article>
  );
}

function BriefSection({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="mt-4">
      <h4 className="text-xs font-semibold uppercase tracking-wider text-[color:var(--muted)] mb-1.5">{title}</h4>
      {children}
    </div>
  );
}

const confColors: Record<string, string> = {
  high: "text-green-600 dark:text-green-400",
  medium: "text-amber-600 dark:text-amber-400",
  low: "text-[color:var(--muted)]",
};

function AnswerCard({ item }: { item: ResearchAnswer }) {
  const a: Answer = item.answer;
  return (
    <article className="border border-[color:var(--line)] rounded-lg p-4 bg-[color:var(--panel)]">
      <div className="flex items-start gap-2">
        <span className="text-xs font-mono px-1.5 py-0.5 rounded bg-[color:var(--bg)] border border-[color:var(--line)] shrink-0 mt-0.5">
          {item.category}
        </span>
        <p className="font-semibold text-sm">{item.question}</p>
      </div>

      {a.answered ? (
        <p className="mt-3 text-sm leading-relaxed">{a.answer}</p>
      ) : (
        <p className="mt-3 text-sm text-[color:var(--muted)] italic">Corpus doesn&apos;t answer this. {a.answer}</p>
      )}

      {a.claims?.length > 0 && (
        <ul className="mt-3 space-y-2 border-t border-[color:var(--line)] pt-3">
          {a.claims.map((c, i) => (
            <li key={i} className="text-sm">
              <span className={`text-xs font-semibold uppercase mr-2 ${confColors[c.confidence] ?? ""}`}>{c.confidence}</span>
              {c.text}
              <CitationRow citations={c.citations} />
            </li>
          ))}
        </ul>
      )}

      {a.gaps && (
        <p className="mt-3 text-xs text-[color:var(--muted)]">
          <b>Gaps:</b> {a.gaps}
        </p>
      )}

      {a.retrieved?.length > 0 && (
        <details className="mt-3 text-xs">
          <summary className="cursor-pointer text-[color:var(--muted)]">
            Retrieved chunks ({a.retrieved.length})
          </summary>
          <ul className="mt-2 space-y-1">
            {a.retrieved.map((r) => (
              <li key={r.label} className="flex gap-2 items-baseline">
                <span className="font-mono shrink-0">{r.label}</span>
                <span className="font-mono text-[color:var(--muted)] shrink-0">{r.score.toFixed(2)}</span>
                <a href={r.url} target="_blank" rel="noreferrer" className="text-[color:var(--accent)] hover:underline truncate">
                  {r.title || r.url}
                </a>
              </li>
            ))}
          </ul>
        </details>
      )}
    </article>
  );
}

function CitationRow({ citations }: { citations: Citation[] }) {
  const [open, setOpen] = useState<string | null>(null);
  const [chunk, setChunk] = useState<ChunkDetail | null>(null);

  useEffect(() => {
    if (!open) {
      setChunk(null);
      return;
    }
    api.getChunk(open).then(setChunk).catch(() => setChunk(null));
  }, [open]);

  if (!citations?.length) return null;
  return (
    <span className="ml-1">
      {citations.map((c, i) => (
        <button
          key={c.chunk_id}
          onClick={() => setOpen(open === c.chunk_id ? null : c.chunk_id)}
          title={c.url}
          className={`text-xs font-mono px-1 rounded border mr-1 hover:border-[color:var(--accent)] ${
            open === c.chunk_id ? "border-[color:var(--accent)] text-[color:var(--accent)]" : "border-[color:var(--line)] text-[color:var(--muted)]"
          }`}
        >
          {i + 1}
        </button>
      ))}
      {open && chunk && (
        <span className="block mt-2 border border-[color:var(--line)] rounded-lg bg-[color:var(--bg)] p-3 text-xs">
          <a href={chunk.url} target="_blank" rel="noreferrer" className="text-[color:var(--accent)] hover:underline break-all">
            {chunk.title || chunk.url}
          </a>
          <span className="block mt-1.5 whitespace-pre-wrap font-mono leading-relaxed max-h-60 overflow-y-auto">
            {chunk.content}
          </span>
        </span>
      )}
    </span>
  );
}

const btn =
  "font-semibold px-4 py-2 rounded-lg bg-[color:var(--ink)] text-[color:var(--bg)] disabled:opacity-50 disabled:cursor-wait text-sm";
const btnAccent =
  "font-semibold px-4 py-2 rounded-lg bg-[color:var(--accent)] text-white disabled:opacity-50 disabled:cursor-wait text-sm";
