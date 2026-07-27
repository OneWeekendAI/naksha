"use client";

import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import {
  api,
  type AdoptionsState,
  type CostState,
  type PageRow,
  type PhaseState,
  type ProjectDetail,
  type Recommendation,
  type ResearchState,
  type RunRow,
  type RunsState,
  type SectionsState,
} from "@/lib/api";
import { SectionView, honestyOf, pct, type Honesty } from "./section-view";
import { MARKS } from "./doodles";
import { CHAPTERS, GATE, MAKING, SCENE, type Chapter } from "./story";
import { ThemeToggle } from "../ui/theme-toggle";

/* ------------------------------------------------------------------ *
 * Sheet 02 — the blueprint, read as a story.
 *
 * Replaces the three-pane inspector. That view repeated the same five
 * research sub-steps under all seventeen sections, which meant the one
 * genuinely shared thing in the document — how the evidence was
 * gathered — was told seventeen times, while the thing a founder
 * actually needs (what do I do next) was nowhere.
 *
 * So: one chapter at a time, the method told once, and a single next
 * move computed from state at the top of every page.
 * ------------------------------------------------------------------ */

type Phases = Record<string, PhaseState | null>;

const PHASE_NAMES = CHAPTERS.filter((c) => c.phase).map((c) => c.phase!);

async function fetchPhases(pid: string): Promise<Phases> {
  const states = await Promise.all(PHASE_NAMES.map((n) => api.getPhase(pid, n).catch(() => null)));
  return Object.fromEntries(PHASE_NAMES.map((n, i) => [n, states[i]]));
}

export default function Blueprint({ projectId }: { projectId: string }) {
  const [detail, setDetail] = useState<ProjectDetail | null>(null);
  const [research, setResearch] = useState<ResearchState | null>(null);
  const [pages, setPages] = useState<PageRow[]>([]);
  const [sections, setSections] = useState<SectionsState | null>(null);
  const [phases, setPhases] = useState<Phases>({});
  const [cost, setCost] = useState<CostState | null>(null);
  const [runs, setRuns] = useState<RunsState | null>(null);
  const [adoptions, setAdoptions] = useState<AdoptionsState | null>(null);

  // The open chapter lives in the hash, so a chapter is linkable, survives a
  // refresh, and the back button walks the story rather than leaving the page.
  const [open, setOpenState] = useState("plan");
  const setOpen = useCallback((id: string) => {
    setOpenState(id);
    history.replaceState(null, "", `#${id}`);
    window.scrollTo({ top: 0, behavior: "smooth" });
  }, []);

  useEffect(() => {
    const fromHash = () => {
      const id = location.hash.slice(1);
      if (CHAPTERS.some((c) => c.id === id)) setOpenState(id);
    };
    fromHash();
    window.addEventListener("hashchange", fromHash);
    return () => window.removeEventListener("hashchange", fromHash);
  }, []);
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    const [p, r, pg, sc, ph, co, ru, ad] = await Promise.all([
      api.getProject(projectId),
      api.getResearch(projectId).catch(() => null),
      api.listPages(projectId).then((x) => x.pages).catch(() => [] as PageRow[]),
      api.getSections(projectId).catch(() => null),
      fetchPhases(projectId),
      api.getCost(projectId).catch(() => null),
      api.listRuns(projectId).catch(() => null),
      api.listAdoptions(projectId).catch(() => null),
    ]);
    setDetail(p);
    setResearch(r);
    setPages(pg);
    setSections(sc);
    setPhases(ph);
    setCost(co);
    setRuns(ru);
    setAdoptions(ad);
  }, [projectId]);

  useEffect(() => {
    setLoading(true);
    load()
      .catch((e) => setErr(String(e instanceof Error ? e.message : e)))
      .finally(() => setLoading(false));
  }, [load]);

  /** Every mutating action is the same shape: mark busy, run, reload, surface the error.
   *
   *  For the actions that start a job this only covers the enqueue — the POST
   *  returns 202 in milliseconds and the work carries on elsewhere. The reload
   *  picks up the new active run, and from there the banner below follows the
   *  server rather than this flag. */
  const run = useCallback(
    async (label: string, fn: () => Promise<unknown>) => {
      setBusy(label);
      setErr(null);
      try {
        await fn();
        await load();
      } catch (e) {
        setErr(String(e instanceof Error ? e.message : e));
      } finally {
        setBusy(null);
      }
    },
    [load],
  );

  /* ---- following a run ----
   *
   * The server is the only thing that knows a job is still going, so the page
   * asks it rather than remembering. That is what makes a refresh mid-run, a
   * second tab, and a job that outlives the browser all behave the same.
   *
   * Sections are re-fetched on every tick, not just at the end: each one is
   * persisted the moment it is written, so the chapters visibly fill in. */
  const active = runs?.active ?? null;
  const activeId = active?.id ?? null;

  useEffect(() => {
    if (!activeId) return;
    let cancelled = false;
    const t = setInterval(async () => {
      try {
        const [r, sc] = await Promise.all([
          api.listRuns(projectId),
          api.getSections(projectId).catch(() => null),
        ]);
        if (cancelled) return;
        setRuns(r);
        if (sc) setSections(sc);
        // The run ended: pull everything else, since pages, research and cost
        // have all moved and only a full load can tell what the next move is.
        if (!r.active) await load();
      } catch {
        // A dropped poll is not worth surfacing — the next tick tells the same story.
      }
    }, 2500);
    return () => {
      cancelled = true;
      clearInterval(t);
    };
  }, [activeId, projectId, load]);

  // Elapsed time needs its own tick; the poll is too coarse to count seconds with.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!activeId) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [activeId]);

  /** The most recent run, only while it is worth reporting: a failure the user
   *  has not yet acted on. A finished run needs no announcement — its output is
   *  already on the page. */
  const lastFailure = useMemo(() => {
    const last = runs?.runs?.[0];
    return last && last.status === "failed" ? last : null;
  }, [runs]);

  const written = useMemo(
    () => new Set((sections?.sections ?? []).filter((s) => s.status === "done").map((s) => s.key)),
    [sections],
  );
  const planLocked = !!detail?.revisions.some((r) => r.locked_at);
  const next = useMemo(
    () => nextMove({ detail, planLocked, pages, research, written, phases, run }),
    [detail, planLocked, pages, research, written, phases, run],
  );

  // Computed from the provenance marks already on every row — no extra model call,
  // no extra storage. It is the product's own discipline, finally visible.
  const honesty = useMemo(() => honestyOf(sections?.sections ?? []), [sections]);

  const chapter = CHAPTERS.find((c) => c.id === open) ?? CHAPTERS[0];
  const totalWritten = written.size;

  if (loading) {
    return (
      <main className="table-surface grid min-h-dvh place-items-center px-6">
        <p className="stamp">drawing the sheet…</p>
      </main>
    );
  }

  return (
    <main className="table-surface px-4 pb-28 pt-6 sm:px-8">
      <nav className="mx-auto flex max-w-6xl items-baseline justify-between pb-7">
        <Link href="/" className="brief text-[15px] uppercase tracking-[0.34em] hover:text-[var(--oxide)]">
          naksha
        </Link>
        <span className="flex items-center gap-4">
          <Link href="/" className="stamp hover:text-[var(--oxide)]">
            ← all sheets
          </Link>
          <ThemeToggle />
        </span>
      </nav>

      {/* masthead */}
      <header className="mx-auto max-w-6xl">
        <p className="stamp">sheet 02 — the blueprint</p>
        <h1 className="brief mt-3 max-w-4xl text-[clamp(1.5rem,1.1rem+1.7vw,2.25rem)] leading-[1.35]">
          {detail?.revisions.at(-1)?.plan.one_liner ?? "untitled"}
        </h1>
        <div className="stamp mt-4 flex flex-wrap gap-x-6 gap-y-1.5">
          {/* From the backend's own catalogue — a literal here drifted the moment
              an eighteenth section was added. */}
          <span>
            {totalWritten} of {sections?.available.length ?? CHAPTERS.flatMap((c) => c.keys).length} sections
          </span>
          <span>{pages.length} sources read</span>
          {research && <span>{research.chunk_stats.chunks} passages</span>}
          {cost && <span>${cost.cost_usd.toFixed(4)} spent</span>}
          <span className="font-mono">{projectId.slice(0, 8)}</span>
        </div>
        {honesty.total > 0 && <Meter h={honesty} />}
      </header>

      {/* what is happening now, or the one thing to do next — never both,
          because during a run the next move is not yet knowable */}
      <section className="mx-auto mt-8 max-w-6xl">
        {active ? (
          <RunBanner run={active} now={now} />
        ) : (
          <div className="next-card rise">
            <div className="flex flex-wrap items-center justify-between gap-5">
              <div className="min-w-0">
                <p className="stamp text-[var(--oxide)]">next move</p>
                <p className="lede mt-1.5">{next.title}</p>
                <p className="prose-serif mt-1 max-w-2xl text-[0.98rem]">{next.why}</p>
              </div>
              <div className="flex shrink-0 items-center gap-4">
                {open !== next.chapter && (
                  <button type="button" className="ghost" onClick={() => setOpen(next.chapter)}>
                    go there
                  </button>
                )}
                {next.action && (
                  <button
                    type="button"
                    className="press"
                    disabled={!!busy}
                    onClick={next.action.run}
                    title={next.action.slow ? "this one takes a couple of minutes" : undefined}
                  >
                    {busy ?? next.action.label}
                  </button>
                )}
              </div>
            </div>
            {next.action?.slow && !busy && (
              <p className="stamp mt-3">runs for a minute or two — you can close the tab, it keeps going</p>
            )}
          </div>
        )}
        {/* A job that died reports through the run row, not through the request
            that started it — that request returned 202 and succeeded. */}
        {!active && lastFailure && (
          <div className="mt-3 border-l-2 border-[var(--bad)] pl-3">
            <p className="stamp text-[var(--bad)]">{describeRun(lastFailure).label} failed</p>
            <p className="mt-1 whitespace-pre-wrap font-mono text-[12px] leading-relaxed text-[var(--bad)]">
              {lastFailure.error ?? "no error was recorded"}
            </p>
          </div>
        )}
        {err && (
          <p className="mt-3 whitespace-pre-wrap font-mono text-[12px] leading-relaxed text-[var(--bad)]">{err}</p>
        )}
      </section>

      <div className="mx-auto mt-12 grid max-w-6xl gap-10 lg:grid-cols-[15rem_minmax(0,1fr)]">
        <Rail chapters={CHAPTERS} open={open} setOpen={setOpen} written={written} phases={phases} />

        <div className="min-w-0">
          <ChapterView
            chapter={chapter}
            projectId={projectId}
            detail={detail}
            research={research}
            pages={pages}
            sections={sections}
            phases={phases}
            cost={cost}
            planLocked={planLocked}
            written={written}
            adoptions={adoptions}
            /* An active job blocks the chapter's own buttons for the same reason
               it blocks the next move: the backend allows one run per project,
               so a second press can only ever earn a rejection. */
            busy={busy ?? (active ? `${describeRun(active).label.toLowerCase()}…` : null)}
            run={run}
          />

          <ChapterNav open={open} setOpen={setOpen} />
        </div>
      </div>
    </main>
  );
}

/* ---------- the honesty meter ---------- */

/** One line saying how much of this blueprint is evidence and how much is
 *  reasoning.
 *
 *  Not a score, and deliberately not framed as one — a high cited share on a
 *  well-documented market is easy, and a low one on a niche nobody has written
 *  about is honest rather than bad. It is a disclosure. */
function Meter({ h }: { h: Honesty }) {
  const parts = [
    { key: "cited", n: h.cited, label: "cited from research", color: "var(--ok)" },
    { key: "reasoned", n: h.reasoned, label: "reasoned", color: "var(--warn)" },
    { key: "measured", n: h.measured, label: "measured", color: "var(--info)" },
    { key: "open", n: h.open, label: "open questions", color: "var(--muted)" },
  ].filter((p) => p.n > 0);

  return (
    <div className="mt-5 max-w-2xl">
      <div className="flex h-1 w-full overflow-hidden" role="img" aria-label="provenance of this blueprint">
        {parts.map((p) => (
          <span key={p.key} style={{ width: `${pct(p.n, h.total)}%`, background: p.color }} />
        ))}
      </div>
      <p className="stamp mt-2 flex flex-wrap gap-x-4 gap-y-1">
        {parts.map((p) => (
          <span key={p.key} className="flex items-center gap-1.5">
            <span className="inline-block h-1.5 w-1.5" style={{ background: p.color }} aria-hidden />
            {pct(p.n, h.total)}% {p.label}
          </span>
        ))}
      </p>
    </div>
  );
}

/* ---------- adopting what the research recommended ---------- */

const STRENGTH_COPY: Record<string, string> = {
  strong: "the research argues you should not ship without this",
  worth_considering: "worth considering",
  optional: "optional",
};

/** The one place a research suggestion can become a feature.
 *
 *  Deliberately a separate act from the annotation above it. MVP Scope reports
 *  what the evidence says about the plan the founder locked; it must not edit
 *  that plan, or they lose the ability to see which decisions were theirs. So
 *  these stay proposals until ticked, and what gets ticked is recorded apart
 *  from the plan rather than folded into it. */
function Adoption({ projectId, sections, phases, adoptions, busy, run }: ChapterProps) {
  const scope = (sections?.sections ?? []).find((s) => s.key === "mvp_scope" && s.status === "done");
  const offered = (scope?.content.missing as Recommendation[] | undefined) ?? [];

  const adopted = useMemo(
    () => new Set((adoptions?.adopted ?? []).map((a) => a.text)),
    [adoptions],
  );
  const [ticked, setTicked] = useState<Set<string>>(adopted);
  // The server is the truth; re-sync whenever it changes underneath.
  useEffect(() => setTicked(adopted), [adopted]);

  const locked = !!phases["product"]?.locked;
  const dirty =
    ticked.size !== adopted.size || [...ticked].some((t) => !adopted.has(t));

  /** The Feature Breakdown was written from an older set of ticks, so it does not
   *  specify what is now adopted. Worth saying plainly — the alternative is a
   *  blueprint that quietly disagrees with itself. */
  const breakdown = (sections?.sections ?? []).find((s) => s.key === "feature_breakdown");
  const stale =
    !!breakdown &&
    (adoptions?.adopted ?? []).some((a) => Date.parse(a.adopted_at) > Date.parse(breakdown.created_at));

  if (!scope) return null;
  if (offered.length === 0) {
    return (
      <section className="mt-8 border-t border-[var(--rule-soft)] pt-6">
        <h3 className="field-label mb-2">Nothing to add</h3>
        <p className="prose-serif text-[0.97rem] text-[var(--ink-soft)]">
          The research did not turn up anything the plan is missing. An empty list here is a
          result, not a gap.
        </p>
      </section>
    );
  }

  return (
    <section className="mt-8 border-t border-[var(--rule-soft)] pt-6">
      <h3 className="field-label mb-2">What the research would add</h3>
      <p className="prose-serif mb-5 max-w-2xl text-[0.97rem] text-[var(--ink-soft)]">
        Your locked plan is not touched by any of this. Tick anything you want built and it
        becomes a real feature — specified, drawn and handed to the coding agent alongside your
        own, and marked so you can always tell which was which.
      </p>

      <ul className="space-y-3">
        {offered.map((rec) => {
          const on = ticked.has(rec.text);
          return (
            <li key={rec.text}>
              <label className="card flex cursor-pointer items-start gap-3" data-on={on}>
                <input
                  type="checkbox"
                  className="mt-1.5 shrink-0 accent-[var(--oxide)]"
                  checked={on}
                  disabled={locked || !!busy}
                  onChange={(e) =>
                    setTicked((s) => {
                      const next = new Set(s);
                      if (e.target.checked) next.add(rec.text);
                      else next.delete(rec.text);
                      return next;
                    })
                  }
                />
                <span className="min-w-0">
                  <span className="brief text-[1.03rem]">{rec.text}</span>
                  {rec.strength && (
                    <span className="stamp ml-2 text-[var(--oxide)]">
                      {STRENGTH_COPY[rec.strength] ?? rec.strength}
                    </span>
                  )}
                  {rec.because && (
                    <span className="prose-serif mt-1 block text-[0.95rem]">{rec.because}</span>
                  )}
                </span>
              </label>
            </li>
          );
        })}
      </ul>

      <div className="mt-5 flex flex-wrap items-center gap-4">
        {!locked && (
          <button
            type="button"
            className="press"
            disabled={!dirty || !!busy}
            onClick={() =>
              run("adopting…", () => api.setAdoptions(projectId, [...ticked]))
            }
          >
            {ticked.size === 0 ? "add nothing" : `add ${ticked.size} to the MVP`}
          </button>
        )}
        {locked && <p className="stamp">this chapter is approved — the list is frozen</p>}
        {!locked && dirty && <p className="stamp">unsaved</p>}
      </div>

      {stale && !dirty && (
        <p className="stamp mt-3 text-[var(--oxide)]">
          the feature breakdown was written before this changed — rewrite it to pick these up
        </p>
      )}
    </section>
  );
}

/* ---------- what the machine is doing ---------- */

const prettyKey = (k: string) => k.replace(/_/g, " ");

/** Turn a run row into something a person reads.
 *
 *  Progress is reported by whoever is doing the work and its shape differs per
 *  task — the collector publishes its queries, a section group counts itself
 *  off, a single section reports nothing at all because its name already says
 *  everything. So the task string is the reliable part and progress only ever
 *  sharpens it. */
function describeRun(run: RunRow): { label: string; detail: string; done?: number; total?: number } {
  const p = run.progress ?? {};
  const [head, arg] = run.task.split(/:(.*)/);

  if (head === "collect") {
    const n = p.queries?.length ?? 0;
    return {
      label: "Reading the internet",
      detail:
        p.current === "fetching" && n > 0
          ? `${n} searches written — fetching and stripping every result to text`
          : "writing search queries from your locked plan",
    };
  }
  if (head === "vectorize") {
    return { label: "Indexing the corpus", detail: "splitting pages into passages and embedding them locally" };
  }
  if (head === "research") {
    return {
      label: "Working through the question bank",
      detail: "each question answered only from the passages actually retrieved for it",
    };
  }
  if (head === "section") {
    return { label: `Writing ${prettyKey(arg ?? "a section")}`, detail: "about fifteen seconds" };
  }
  // sections, or sections:a,b — the only task that can report a count.
  const total = p.total ?? (arg ? arg.split(",").length : undefined);
  const done = p.done ?? 0;
  return {
    label: "Writing sections",
    detail: p.current ? `on ${prettyKey(p.current)}` : "starting",
    done,
    total,
  };
}

function elapsed(run: RunRow, now: number): string {
  const start = Date.parse(run.started_at ?? run.created_at);
  if (Number.isNaN(start)) return "";
  const secs = Math.max(0, Math.round((now - start) / 1000));
  return secs < 60 ? `${secs}s` : `${Math.floor(secs / 60)}m ${String(secs % 60).padStart(2, "0")}s`;
}

/** Replaces the next-move card while a job is running.
 *
 *  It reads from the server every couple of seconds, so it survives a refresh
 *  and tells two tabs the same story. */
function RunBanner({ run, now }: { run: RunRow; now: number }) {
  const { label, detail, done, total } = describeRun(run);
  const queued = run.status === "queued";
  const pct = total && total > 0 ? Math.round(((done ?? 0) / total) * 100) : null;

  return (
    <div className="next-card rise" aria-live="polite">
      <div className="flex flex-wrap items-center justify-between gap-5">
        <div className="min-w-0">
          <p className="stamp flex items-center gap-2 text-[var(--oxide)]">
            <span className="pulse-dot" aria-hidden />
            {queued ? "starting" : "working"}
          </p>
          <p className="lede mt-1.5">
            {label}
            {done !== undefined && total ? ` — ${done} of ${total}` : ""}
          </p>
          <p className="prose-serif mt-1 max-w-2xl text-[0.98rem]">{queued ? "the job is being handed over" : detail}</p>
        </div>
        <div className="shrink-0 text-right">
          <p className="stamp font-mono text-[var(--ink-soft)]">{elapsed(run, now)}</p>
        </div>
      </div>

      {pct !== null && (
        <div className="mt-4 h-px w-full bg-[var(--rule)]">
          <div className="h-px bg-[var(--oxide)] transition-[width] duration-500" style={{ width: `${pct}%` }} />
        </div>
      )}

      <p className="stamp mt-3">
        this keeps running whether or not the tab is open — sections appear below as they are written
      </p>
    </div>
  );
}

/* ---------- contents rail ---------- */

function Rail({
  chapters,
  open,
  setOpen,
  written,
  phases,
}: {
  chapters: Chapter[];
  open: string;
  setOpen: (id: string) => void;
  written: Set<string>;
  phases: Phases;
}) {
  return (
    <nav className="lg:sticky lg:top-6 lg:self-start">
      <p className="stamp mb-3 border-b border-[var(--rule)] pb-2">contents</p>
      <ul className="flex gap-2 overflow-x-auto pb-2 lg:block lg:overflow-visible lg:pb-0">
        {chapters.map((c) => {
          const locked = c.phase ? !!phases[c.phase]?.locked : false;
          const done = c.keys.length > 0 && c.keys.every((k) => written.has(k));
          return (
            <li key={c.id} className="shrink-0 lg:shrink">
              <button
                type="button"
                className="rail-act"
                data-current={c.id === open}
                onClick={() => setOpen(c.id)}
              >
                <span className="stamp block">{c.act}</span>
                <span className="brief block whitespace-nowrap text-[0.95rem] leading-snug lg:whitespace-normal">
                  {c.title}
                </span>
                {c.keys.length > 0 && (
                  <span className="mt-2 flex items-center gap-1">
                    {c.keys.map((k) => (
                      <span key={k} className="pip" data-on={written.has(k)} data-locked={locked} />
                    ))}
                    {locked && <span className="stamp ml-1 text-[var(--ok)]">✓</span>}
                    {!locked && done && <span className="stamp ml-1 text-[var(--oxide)]">!</span>}
                  </span>
                )}
              </button>
            </li>
          );
        })}
      </ul>
      <p className="stamp mt-4 hidden normal-case tracking-normal lg:block">
        A filled bar is a written section. Green means you approved the chapter and it is frozen.
      </p>
    </nav>
  );
}

function ChapterNav({ open, setOpen }: { open: string; setOpen: (id: string) => void }) {
  const i = CHAPTERS.findIndex((c) => c.id === open);
  const prev = CHAPTERS[i - 1];
  const nextC = CHAPTERS[i + 1];
  return (
    <div className="mt-16 flex items-center justify-between border-t border-[var(--rule)] pt-5">
      {prev ? (
        <button type="button" className="ghost" onClick={() => setOpen(prev.id)}>
          ← {prev.title}
        </button>
      ) : (
        <span />
      )}
      {nextC && (
        <button type="button" className="ghost" onClick={() => setOpen(nextC.id)}>
          {nextC.title} →
        </button>
      )}
    </div>
  );
}

/* ---------- one chapter ---------- */

type ChapterProps = {
  chapter: Chapter;
  projectId: string;
  detail: ProjectDetail | null;
  research: ResearchState | null;
  pages: PageRow[];
  sections: SectionsState | null;
  phases: Phases;
  cost: CostState | null;
  planLocked: boolean;
  written: Set<string>;
  busy: string | null;
  adoptions: AdoptionsState | null;
  run: (label: string, fn: () => Promise<unknown>) => Promise<void>;
};

function ChapterView(p: ChapterProps) {
  const { chapter } = p;
  const Mark = MARKS[chapter.id] ?? MARKS.plan;

  return (
    <article key={chapter.id} className="rise">
      <header className="flex items-start gap-6 border-b border-[var(--rule)] pb-7">
        <span className="shrink-0">
          <Mark />
        </span>
        <span className="min-w-0">
          <span className="stamp">{chapter.act}</span>
          <h2 className="brief mt-1 text-[clamp(1.6rem,1.2rem+1.6vw,2.4rem)] leading-[1.2]">{chapter.title}</h2>
          <p className="prose-serif mt-3 max-w-2xl">{chapter.premise}</p>
        </span>
      </header>

      {chapter.id === "plan" && <PlanChapter {...p} />}
      {chapter.id === "method" && <MethodChapter {...p} />}

      {chapter.keys.map((key, i) => (
        <Fragment key={key}>
          <Scene sectionKey={key} n={i + 1} {...p} />
          {/* Sits directly under the annotation that proposed them: the decision
              only makes sense next to the argument for it. */}
          {key === "mvp_scope" && <Adoption {...p} />}
        </Fragment>
      ))}

      {chapter.phase && <Gate phaseName={chapter.phase} {...p} />}
    </article>
  );
}

/* ---------- prologue: the locked plan ---------- */

function PlanChapter({ detail, planLocked, busy, run }: ChapterProps) {
  const [feedback, setFeedback] = useState("");
  const last = detail?.revisions.at(-1);
  if (!detail || !last) return null;

  return (
    <section className="pt-9">
      <p className="lede">{last.plan.one_liner}</p>

      <h3 className="field-label mt-9 mb-3">What you are building, in the end</h3>
      <ol className="space-y-3">
        {last.plan.mvp_features.map((f) => (
          <li key={f.name} className="card">
            <div className="brief text-[1.05rem]">{f.name}</div>
            <div className="prose-serif text-[0.97rem]">{f.detail}</div>
          </li>
        ))}
      </ol>

      {last.plan.cut_features.length > 0 && (
        <>
          <h3 className="field-label mt-9 mb-3">Cut, and why</h3>
          <ul className="space-y-2">
            {last.plan.cut_features.map((f) => (
              <li key={f.name} className="ev" data-kind="assumption">
                <span className="brief text-[1rem]">{f.name}</span>
                <div className="prose-serif text-[0.95rem]">{f.reason}</div>
              </li>
            ))}
          </ul>
        </>
      )}

      {last.plan.assumptions.length > 0 && (
        <>
          <h3 className="field-label mt-9 mb-3">What had to be assumed</h3>
          <ul className="prose-serif ml-4 list-disc">
            {last.plan.assumptions.map((a, i) => (
              <li key={i}>{a.text}</li>
            ))}
          </ul>
        </>
      )}

      <details className="fold mt-9 border-t border-[var(--rule-soft)] pt-3">
        <summary>the answers this was drafted from, and every round since</summary>
        <dl className="mt-4 space-y-3">
          {Object.entries(detail.form).map(([k, v]) => (
            <div key={k}>
              <dt className="field-label">{k}</dt>
              <dd className="prose-serif text-[0.97rem]">{v || "—"}</dd>
            </div>
          ))}
        </dl>
        {detail.revisions
          .filter((r) => r.feedback)
          .map((r) => (
            <div key={r.revision} className="mt-5 border-l-2 border-[var(--rule)] pl-4">
              <div className="stamp">your correction before revision {r.revision}</div>
              <div className="prose-serif text-[0.97rem]">{r.feedback}</div>
            </div>
          ))}
      </details>

      {!planLocked && (
        <div className="mt-9 border border-[var(--rule)] p-5">
          <p className="prose-serif">
            Nothing has been researched yet. Correct the plan as many times as you like — each round is a new revision,
            not an overwrite — then lock it. Research only ever runs against a scope you agreed to, so you never pay to
            research features you were about to cut.
          </p>
          <textarea
            value={feedback}
            onChange={(e) => setFeedback(e.target.value)}
            rows={3}
            placeholder="e.g. drop the reminders — the whole point is that it works without them"
            className="mt-4 w-full border border-[var(--rule)] bg-[var(--paper)] p-3 font-mono text-[13px] outline-none focus:border-[var(--oxide)]"
          />
          <div className="mt-3 flex flex-wrap items-center gap-4">
            <button
              type="button"
              className="ghost"
              disabled={!!busy || !feedback.trim()}
              onClick={() =>
                run("rewriting…", () => api.giveFeedback(detail.id, feedback)).then(() => setFeedback(""))
              }
            >
              rewrite the plan
            </button>
            <button
              type="button"
              className="press"
              disabled={!!busy}
              onClick={() => run("locking…", () => api.approve(detail.id))}
            >
              lock the plan
            </button>
          </div>
        </div>
      )}
    </section>
  );
}

/* ---------- the method, told once ---------- */

function MethodChapter({ research, pages, cost, busy, run, detail }: ChapterProps) {
  const [feedback, setFeedback] = useState("");
  const [dropped, setDropped] = useState<string[]>([]);
  const answers = research?.answers ?? [];
  const answered = answers.filter((a) => a.answer.answered).length;
  const brief = research?.brief_revisions.at(-1)?.brief;

  const steps = [
    {
      n: "01",
      label: "Search",
      value: pages.length ? `${pages.length} pages kept` : "not run",
      text: "A model writes a dozen search queries from your locked plan. Every result is fetched, stripped to readable text, and anything under 200 words is thrown away.",
    },
    {
      n: "02",
      label: "Break up",
      value: research?.chunk_stats.chunks ? `${research.chunk_stats.chunks} passages` : "not run",
      text: "Each page is cut into passages of roughly 350 words, overlapping by a line so a fact spanning a boundary survives. They are indexed on your machine — no API call, no cost.",
    },
    {
      n: "03",
      label: "Ask",
      value: answers.length ? `${answers.length} questions` : "not run",
      text: "Ten fixed categories — competitors, pricing, pain, distribution, red flags and the rest — are turned into concrete questions about your specific idea.",
    },
    {
      n: "04",
      label: "Answer",
      value: answers.length ? `${answered} answered, ${answers.length - answered} honest misses` : "not run",
      text: "Each question retrieves its ten best passages, and the model may answer only from those. Every claim carries a citation back to the exact passage — or the answer is a recorded miss.",
    },
    {
      n: "05",
      label: "You argue",
      value: research?.locked ? "locked" : "open",
      text: "The one place a human interrupts. Reject a finding and it is removed — along with any sentence that leaned on it. Then you lock, and the evidence can no longer shift under the blueprint.",
    },
  ];

  return (
    <section className="pt-9">
      <ol className="border-t border-[var(--rule-soft)]">
        {steps.map((s) => (
          <li key={s.n} className="grid gap-x-5 gap-y-1 border-b border-[var(--rule-soft)] py-5 sm:grid-cols-[3rem_9rem_minmax(0,1fr)]">
            <span className="chapter-no text-[1.4rem] not-italic">{s.n}</span>
            <span>
              <span className="brief block text-[1.05rem]">{s.label}</span>
              <span className="stamp">{s.value}</span>
            </span>
            <span className="prose-serif text-[0.98rem]">{s.text}</span>
          </li>
        ))}
      </ol>

      <h3 className="field-label mt-10 mb-3">What the marks beside each claim mean</h3>
      <div className="grid gap-3 sm:grid-cols-2">
        <p className="ev prose-serif text-[0.95rem]" data-kind="corpus">
          <span className="stamp text-[var(--ok)]">cited</span> — traced to a passage in a page that was actually read.
          The hostname beside it is the source; click it.
        </p>
        <p className="ev prose-serif text-[0.95rem]" data-kind="assumption">
          <span className="stamp text-[var(--warn)]">reasoned</span> — the model worked it out. Nothing in the research
          says it. Treat it as a starting position, not a fact.
        </p>
        <p className="ev prose-serif text-[0.95rem]" data-kind="measured">
          <span className="stamp text-[var(--info)]">measured</span> — metered from real model calls this tool made.
          Neither cited nor reasoned, so it is marked as its own thing.
        </p>
        <p className="prose-serif border-l-[3px] border-[var(--bad)] bg-[var(--bad-wash)] py-1.5 pl-3.5 text-[0.95rem]">
          <span className="stamp text-[var(--bad)]">open questions</span> — what the research could not establish. Every
          section ends with its own list rather than filling the hole with plausible prose.
        </p>
      </div>

      {brief && (
        <>
          <h3 className="field-label mt-10 mb-3">The verdict it came back with</h3>
          <p className="lede">{brief.verdict}</p>
          <p className="prose-serif mt-3">{brief.summary}</p>

          {brief.key_findings.length > 0 && (
            <>
              <h3 className="field-label mt-8 mb-3">
                {research?.locked ? "What it found" : "What it found — reject anything wrong"}
              </h3>
              <ul>
                {brief.key_findings.map((f, i) => {
                  const off = dropped.includes(f.finding);
                  return (
                    <li key={i} className="ev flex items-start gap-3" data-kind="corpus">
                      {!research?.locked && (
                        <button
                          type="button"
                          className="stamp mt-1 shrink-0 border border-[var(--rule)] px-1.5 hover:border-[var(--bad)] hover:text-[var(--bad)]"
                          onClick={() =>
                            setDropped((d) => (off ? d.filter((x) => x !== f.finding) : [...d, f.finding]))
                          }
                        >
                          {off ? "↺" : "✕"}
                        </button>
                      )}
                      <span className={off ? "prose-serif line-through opacity-50" : "prose-serif"}>
                        {f.finding}
                        <span className="mt-1 flex flex-wrap gap-3">
                          {f.urls.slice(0, 4).map((u) => (
                            <a
                              key={u}
                              href={u}
                              target="_blank"
                              rel="noreferrer"
                              className="font-mono text-[10px] text-[var(--info)] underline decoration-dotted underline-offset-2"
                            >
                              {hostOf(u)}
                            </a>
                          ))}
                        </span>
                      </span>
                    </li>
                  );
                })}
              </ul>
            </>
          )}

          {brief.unknowns.length > 0 && (
            <>
              <h3 className="field-label mt-8 mb-3">What it could not answer</h3>
              <ul className="prose-serif ml-4 list-disc">
                {brief.unknowns.map((u, i) => (
                  <li key={i}>{u}</li>
                ))}
              </ul>
              <p className="stamp mt-2 normal-case tracking-normal">
                These become the agenda for the validation plan in Act V — every one has to be covered by a test.
              </p>
            </>
          )}
        </>
      )}

      {research && !research.locked && answers.length > 0 && detail && (
        <div className="mt-9 border border-[var(--rule)] p-5">
          <p className="prose-serif">
            Correcting is cheap: it re-writes the summary over the answers already stored, without searching or asking
            anything again. Locking freezes the evidence so a blueprint cannot be built on ground that later moves.
          </p>
          <textarea
            value={feedback}
            onChange={(e) => setFeedback(e.target.value)}
            rows={3}
            placeholder="e.g. the pricing findings are all US SaaS — my users are in India and won't pay in dollars"
            className="mt-4 w-full border border-[var(--rule)] bg-[var(--paper)] p-3 font-mono text-[13px] outline-none focus:border-[var(--oxide)]"
          />
          <div className="mt-3 flex flex-wrap items-center gap-4">
            <button
              type="button"
              className="ghost"
              disabled={!!busy || (!feedback.trim() && dropped.length === 0)}
              onClick={() =>
                run("rewriting…", () => api.reviseBrief(detail.id, feedback, dropped)).then(() => {
                  setFeedback("");
                  setDropped([]);
                })
              }
            >
              rewrite the summary {dropped.length > 0 && `(${dropped.length} rejected)`}
            </button>
            <button
              type="button"
              className="press"
              disabled={!!busy}
              onClick={() => run("locking…", () => api.approveResearch(detail.id))}
            >
              lock the evidence
            </button>
          </div>
        </div>
      )}

      {answers.length > 0 && (
        <details className="fold mt-9 border-t border-[var(--rule-soft)] pt-3">
          <summary>
            every question it asked, and what came back ({answers.length})
          </summary>
          <ol className="mt-3">
            {answers.map((a) => (
              <li key={a.seq} className="border-b border-[var(--rule-soft)] py-4">
                <div className="stamp flex flex-wrap gap-x-4">
                  <span>{a.category}</span>
                  <span style={{ color: a.answer.answered ? "var(--ok)" : "var(--warn)" }}>
                    {a.answer.answered ? "answered" : "no answer in the corpus"}
                  </span>
                </div>
                <p className="brief mt-1 text-[1.02rem]">{a.question}</p>
                {a.answer.claims.map((c, i) => (
                  <p key={i} className="prose-serif mt-2 text-[0.95rem]">
                    {c.text}
                    <span className="ml-2 inline-flex flex-wrap gap-2">
                      {c.citations.slice(0, 3).map((cite) => (
                        <a
                          key={cite.chunk_id}
                          href={cite.url}
                          target="_blank"
                          rel="noreferrer"
                          className="font-mono text-[10px] text-[var(--info)] underline decoration-dotted underline-offset-2"
                        >
                          {hostOf(cite.url)}
                        </a>
                      ))}
                    </span>
                  </p>
                ))}
                {a.answer.gaps && <p className="stamp mt-1.5 normal-case tracking-normal">{a.answer.gaps}</p>}
              </li>
            ))}
          </ol>
        </details>
      )}

      <details className="fold mt-9 border-t border-[var(--rule-soft)] pt-3">
        <summary>the sources it actually read ({pages.length})</summary>
        <ul className="mt-3">
          {pages.slice(0, 40).map((pg) => (
            <li key={pg.id} className="border-b border-[var(--rule-soft)] py-2">
              <a
                href={pg.url}
                target="_blank"
                rel="noreferrer"
                className="prose-serif text-[0.95rem] text-[var(--ink)] hover:text-[var(--oxide)]"
              >
                {pg.title ?? pg.url}
              </a>
              <div className="stamp normal-case tracking-normal">
                {hostOf(pg.url)} · {pg.word_count.toLocaleString()} words
              </div>
            </li>
          ))}
        </ul>
      </details>

      {cost && (
        <p className="stamp mt-8 normal-case tracking-normal">
          Everything above, and every section in this blueprint, has cost ${cost.cost_usd.toFixed(4)} across{" "}
          {cost.calls} model calls — metered, not estimated.
        </p>
      )}
    </section>
  );
}

function hostOf(url: string) {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

/* ---------- one section, as a scene ---------- */

function Scene({
  sectionKey,
  n,
  projectId,
  sections,
  phases,
  busy,
  run,
}: ChapterProps & { sectionKey: string; n: number }) {
  const row = sections?.sections.find((s) => s.key === sectionKey && s.status === "done");
  const failed = sections?.sections.find((s) => s.key === sectionKey && s.status === "failed");
  const catalogue = sections?.available.find((s) => s.key === sectionKey);
  const title = row?.title ?? catalogue?.title ?? sectionKey.replace(/_/g, " ");
  const phase = CHAPTERS.find((c) => c.keys.includes(sectionKey))?.phase;
  const locked = phase ? !!phases[phase]?.locked : false;
  const blockedBy = phase && phases[phase]?.requires_locked === false ? phases[phase]?.requires : null;

  return (
    <section className="mt-16 scroll-mt-6" id={`scene-${sectionKey}`}>
      <header className="flex flex-wrap items-baseline gap-x-4 gap-y-1 border-b border-[var(--rule-soft)] pb-3">
        <span className="chapter-no text-[1.5rem] not-italic">{String(n).padStart(2, "0")}</span>
        <h3 className="brief text-[1.35rem]">{title}</h3>
        {locked && <span className="stamp text-[var(--ok)]">frozen</span>}
        <span className="ml-auto flex items-center gap-4">
          {row && !locked && (
            <button
              type="button"
              className="ghost"
              disabled={!!busy}
              onClick={() => run("writing…", () => api.runSection(projectId, sectionKey))}
            >
              rewrite
            </button>
          )}
        </span>
      </header>

      <p className="prose-serif mt-3 max-w-2xl italic">{SCENE[sectionKey]}</p>

      <div className="mt-7">
        {row ? (
          <SectionView row={row} />
        ) : blockedBy ? (
          <p className="prose-serif border-l-[3px] border-[var(--warn)] bg-[var(--warn-wash)] py-2 pl-4">
            Waiting on the <b>{blockedBy}</b> chapter. These sections are written against decisions you have not frozen
            yet, so writing them now would make every line provisional.
          </p>
        ) : failed ? (
          <SectionView row={failed} />
        ) : (
          <div className="border border-dashed border-[var(--rule)] p-6">
            <p className="prose-serif">Not written yet. About fifteen seconds, and a fraction of a cent.</p>
            <button
              type="button"
              className="press mt-4"
              disabled={!!busy}
              onClick={() => run("writing…", () => api.runSection(projectId, sectionKey))}
            >
              write it
            </button>
          </div>
        )}
      </div>

      {MAKING[sectionKey] && (
        <details className="fold mt-6 border-t border-[var(--rule-soft)] pt-2">
          <summary>how this one is kept honest</summary>
          <p className="prose-serif mt-2 max-w-2xl text-[0.97rem]">{MAKING[sectionKey]}</p>
        </details>
      )}
    </section>
  );
}

/* ---------- the gate that closes a chapter ---------- */

function Gate({
  phaseName,
  projectId,
  phases,
  sections,
  busy,
  run,
}: ChapterProps & { phaseName: string }) {
  const [feedback, setFeedback] = useState("");
  const [dropped, setDropped] = useState<string[]>([]);
  const phase = phases[phaseName] ?? null;
  const copy = GATE[phaseName] ?? GATE.foundation;
  const keys = phase?.keys ?? CHAPTERS.find((c) => c.phase === phaseName)?.keys ?? [];
  const label = (phase?.title ?? phaseName).toLowerCase();
  // Phase titles are mostly bare nouns ("foundation", "market") that need an
  // article in front. "The Case Against" brings its own, and "rewrite the the
  // case against" is what happens when you assume they never do.
  const the = /^(the|a|an)\s/.test(label) ? "" : "the ";

  if (phase?.requires && phase.requires_locked === false) return null;

  const done = keys.filter((k) => sections?.sections.some((x) => x.key === k && x.status === "done"));
  const complete = done.length === keys.length;

  if (phase?.locked) {
    return (
      <section className="mt-16 border-t-2 border-[var(--ok)] pt-6">
        <p className="stamp text-[var(--ok)]">chapter approved and frozen</p>
        <p className="prose-serif mt-2 max-w-2xl">{copy.locked}</p>
        {(phase.revisions ?? [])
          .filter((r) => r.feedback)
          .map((r) => (
            <div key={r.revision} className="mt-4 border-l-2 border-[var(--rule)] pl-4">
              <div className="stamp">your correction at revision {r.revision}</div>
              <div className="prose-serif text-[0.97rem]">{r.feedback}</div>
            </div>
          ))}
      </section>
    );
  }

  if (!complete) {
    return (
      <section className="mt-16 border-t border-[var(--rule)] pt-6">
        <p className="stamp">this chapter is not finished</p>
        <p className="prose-serif mt-2 max-w-2xl">
          {done.length} of {keys.length} sections written. Write the rest before approving — the gate corrects and
          freezes them together, because they are read against each other.
        </p>
      </section>
    );
  }

  // Every claim-ish line across the chapter's sections, offered for rejection.
  const items: { key: string; text: string }[] = [];
  for (const k of keys) {
    const row = sections?.sections.find((x) => x.key === k && x.status === "done");
    if (!row) continue;
    for (const [field, v] of Object.entries(row.content)) {
      if (field === "gaps") continue;
      if (typeof v === "string" && v.length > 25) items.push({ key: k, text: v });
      if (Array.isArray(v)) {
        for (const it of v) {
          if (typeof it === "string" && it.length > 20) items.push({ key: k, text: it });
          else if (it && typeof it === "object") {
            // Row headlines are keyed per section: `text` for a demand signal, `item`
            // for a price anchor, `name` for a competitor. Missing `name` here meant
            // competitors were unrejectable while the gate copy invited rejecting them.
            const r = it as Record<string, unknown>;
            const head = ["text", "item", "name"].find((f) => typeof r[f] === "string");
            if (head) items.push({ key: k, text: String(r[head]) });
          }
        }
      }
    }
  }

  return (
    <section className="mt-16 border-t-2 border-[var(--oxide)] pt-6">
      <p className="stamp text-[var(--oxide)]">your turn — this chapter is waiting on you</p>
      <p className="prose-serif mt-2 max-w-2xl">{copy.intro}</p>

      <details className="fold mt-5">
        <summary>reject specific lines ({dropped.length} selected)</summary>
        <div className="mt-3 max-h-80 overflow-y-auto border border-[var(--rule-soft)] p-3">
          {items.map((it, i) => {
            const off = dropped.includes(it.text);
            return (
              <div key={i} className="flex items-start gap-3 py-1">
                <button
                  type="button"
                  onClick={() =>
                    setDropped((d) => (off ? d.filter((x) => x !== it.text) : [...d, it.text]))
                  }
                  className="stamp mt-1 shrink-0 border border-[var(--rule)] px-1.5 hover:border-[var(--bad)] hover:text-[var(--bad)]"
                >
                  {off ? "↺" : "✕"}
                </button>
                <span className={off ? "prose-serif text-[0.93rem] line-through opacity-50" : "prose-serif text-[0.93rem]"}>
                  {it.text}
                </span>
              </div>
            );
          })}
        </div>
      </details>

      <textarea
        value={feedback}
        onChange={(e) => setFeedback(e.target.value)}
        rows={3}
        placeholder={copy.example}
        className="mt-5 w-full border border-[var(--rule)] bg-[var(--paper)] p-3 font-mono text-[13px] outline-none focus:border-[var(--oxide)]"
      />

      <div className="mt-4 flex flex-wrap items-center gap-5">
        <button
          type="button"
          className="ghost"
          disabled={!!busy || (!feedback.trim() && dropped.length === 0)}
          onClick={() =>
            run("rewriting…", () => api.revisePhase(projectId, phaseName, feedback, dropped)).then(() => {
              setFeedback("");
              setDropped([]);
            })
          }
        >
          rewrite {the}{label}
        </button>
        <button
          type="button"
          className="press"
          disabled={!!busy}
          onClick={() => run("approving…", () => api.approvePhase(projectId, phaseName))}
        >
          approve &amp; freeze
        </button>
      </div>
    </section>
  );
}

/* ---------- what to do next ---------- */

type Move = {
  chapter: string;
  title: string;
  why: string;
  action?: { label: string; run: () => void; slow?: boolean };
};

function nextMove({
  detail,
  planLocked,
  pages,
  research,
  written,
  phases,
  run,
}: {
  detail: ProjectDetail | null;
  planLocked: boolean;
  pages: PageRow[];
  research: ResearchState | null;
  written: Set<string>;
  phases: Phases;
  run: (label: string, fn: () => Promise<unknown>) => Promise<void>;
}): Move {
  const id = detail?.id ?? "";

  if (!planLocked) {
    return {
      chapter: "plan",
      title: "Lock the plan.",
      why: "Nothing can be researched against a scope that might still change. Correct it until it is right, then freeze it.",
      action: { label: "lock the plan", run: () => run("locking…", () => api.approve(id)) },
    };
  }

  if (pages.length === 0) {
    return {
      chapter: "method",
      title: "Go and read the internet.",
      why: "A dozen searches written from your plan, then every result fetched and stripped to text. This is the evidence every later chapter has to cite.",
      action: { label: "collect sources", run: () => run("searching…", () => api.collect(id)), slow: true },
    };
  }

  if ((research?.chunk_stats.chunks ?? 0) === 0) {
    return {
      chapter: "method",
      title: "Index what was collected.",
      why: `${pages.length} pages are stored but not yet searchable. Indexing runs on your machine and costs nothing.`,
      action: { label: "index the pages", run: () => run("indexing…", () => api.vectorize(id)) },
    };
  }

  if ((research?.answers.length ?? 0) === 0) {
    return {
      chapter: "method",
      title: "Ask the question bank.",
      why: "Ten categories become concrete questions about your idea, each answered only from the passages that were actually retrieved.",
      action: { label: "run the research", run: () => run("researching…", () => api.runResearch(id)), slow: true },
    };
  }

  if (!research?.locked) {
    return {
      chapter: "method",
      title: "Argue with the evidence, then lock it.",
      why: "This is the one place you get to throw findings out. After this the corpus is frozen and every section is written against it.",
      action: { label: "lock the evidence", run: () => run("locking…", () => api.approveResearch(id)) },
    };
  }

  for (const c of CHAPTERS) {
    if (!c.phase || c.keys.length === 0) continue;
    const phase = phases[c.phase];
    if (phase?.locked) continue;
    if (phase?.requires_locked === false) continue;

    const missing = c.keys.filter((k) => !written.has(k));
    if (missing.length > 0) {
      const key = missing[0];
      return {
        chapter: c.id,
        title: `Write ${SCENE[key] ? key.replace(/_/g, " ") : key}.`,
        why: `${c.act} — ${c.title} ${missing.length === 1 ? "needs its last section." : `has ${missing.length} sections left.`} About fifteen seconds each.`,
        action: { label: "write it", run: () => run("writing…", () => api.runSection(id, key)) },
      };
    }
    return {
      chapter: c.id,
      title: `Approve ${c.approveAs ?? c.title.toLowerCase().replace(/\?$/, "")}.`,
      why: "Every section in this chapter is written. Read it, reject what is wrong, then freeze it so the next chapter can be written against it.",
      action: { label: "approve the chapter", run: () => run("approving…", () => api.approvePhase(id, c.phase!)) },
    };
  }

  return {
    chapter: "handoff",
    title: "It's finished. Go and build it.",
    why: "All seventeen sections are written and frozen. The last chapter is the message you paste into a coding agent.",
  };
}
