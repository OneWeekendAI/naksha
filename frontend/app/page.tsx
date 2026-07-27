"use client";

import { useEffect, useMemo, useState } from "react";
import { useRouter } from "next/navigation";
import { api, type ProjectSummary } from "@/lib/api";
import { GrowText, Slot, type Option } from "./ui/inline";
import { ThemeToggle } from "./ui/theme-toggle";
import { CHAPTERS } from "./flow/story";

/* ------------------------------------------------------------------ *
 * The brief.
 *
 * Not a stack of labelled inputs — one paragraph with the answers
 * written into it. The blanks ask the questions, so a half-finished
 * page still reads as a sentence, and a finished one reads as the
 * brief that goes to the model.
 *
 * Option `value` is what the backend has always received; `label` is
 * only what makes the sentence scan.
 * ------------------------------------------------------------------ */

const STAGE: Option[] = [
  { value: "just an idea", label: "just an idea" },
  { value: "validated with people", label: "validated with people" },
  { value: "started building", label: "part-built" },
  { value: "stuck mid-build", label: "stuck mid-build" },
  { value: "not sure", label: "hard to say" },
];

const TYPE: Option[] = [
  { value: "startup attempt", label: "a startup attempt" },
  { value: "side project", label: "a side project" },
  { value: "hackathon", label: "a hackathon build" },
  { value: "client work", label: "client work" },
  { value: "learning project", label: "a learning project" },
  { value: "not sure", label: "a toss-up" },
];

const TIME: Option[] = [
  { value: "a weekend", label: "a weekend" },
  { value: "a few weeks", label: "a few weeks" },
  { value: "a few months", label: "a few months" },
  { value: "ongoing", label: "as long as it takes" },
  { value: "not sure", label: "no idea yet" },
];

const SKILL: Option[] = [
  { value: "non-technical", label: "non-technical" },
  { value: "can code a bit", label: "able to code a bit" },
  { value: "experienced dev", label: "an experienced dev" },
  { value: "team", label: "part of a team" },
  { value: "not sure", label: "somewhere in between" },
];

const BUDGET: Option[] = [
  { value: "₹0", label: "nothing — ₹0" },
  { value: "free tiers + small spend", label: "free tiers and a little spend" },
  { value: "can pay for what's needed", label: "whatever it needs" },
  { value: "not sure", label: "still working that out" },
];

/* Where the first users are. Deliberately a fixed list and not free text: this
   answer decides the blueprint's currency, its regulatory reading and which
   communities the research goes looking in, and a typed answer would sooner or
   later be a segment ("young professionals") rather than a place — which is
   exactly the thing it cannot be. "somewhere else" is an honest escape that
   leaves the question open rather than answering it wrongly. */
const MARKET: Option[] = [
  { value: "India", label: "India" },
  { value: "the US", label: "the US" },
  { value: "the UK", label: "the UK" },
  { value: "Europe", label: "Europe" },
  { value: "Southeast Asia", label: "Southeast Asia" },
  { value: "global from day one", label: "everywhere at once" },
  { value: "not sure", label: "somewhere else" },
];

type Picks = {
  stage: string | null;
  type: string | null;
  time: string | null;
  skill: string | null;
  budget: string | null;
  market: string | null;
};

export default function Brief() {
  const router = useRouter();

  const [what, setWhat] = useState("");
  const [who, setWho] = useState("");
  const [decided, setDecided] = useState("");
  const [picks, setPicks] = useState<Picks>({
    stage: null,
    type: null,
    time: null,
    skill: null,
    budget: null,
    market: null,
  });

  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [archive, setArchive] = useState<ProjectSummary[]>([]);
  /** How far each shelved project got. The list endpoint doesn't carry it, so it
   *  is filled in behind the page — the shelf renders without waiting. */
  const [progress, setProgress] = useState<Record<string, Set<string>>>({});

  useEffect(() => {
    api
      .listProjects()
      .then(async (r) => {
        setArchive(r.projects);
        const states = await Promise.all(
          r.projects.map((p) => api.getSections(p.id).catch(() => null)),
        );
        setProgress(
          Object.fromEntries(
            r.projects.map((p, i) => [
              p.id,
              new Set((states[i]?.sections ?? []).filter((s) => s.status === "done").map((s) => s.key)),
            ]),
          ),
        );
      })
      .catch(() => {});
  }, []);

  const set = (k: keyof Picks) => (v: string) => setPicks((p) => ({ ...p, [k]: v }));

  /** The blanks in the sentence, in reading order. The tick strip counts these
   *  rather than a literal, so adding a blank to the paragraph cannot leave a
   *  stale total behind it. */
  const blanks = useMemo(
    () => [
      what.trim(),
      who.trim(),
      picks.market,
      picks.stage,
      picks.type,
      picks.time,
      picks.skill,
      picks.budget,
    ],
    [what, who, picks],
  );
  const filled = blanks.filter(Boolean).length;
  const ready = what.trim().length > 0 && who.trim().length > 0;

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (!ready || busy) return;
    setError("");
    setBusy(true);
    setStatus("reading the brief…");
    try {
      const data = await api.createProject({
        what: what.trim(),
        who: who.trim(),
        // A blank left blank is an honest "not sure" — the backend knows it.
        stage: picks.stage ?? "not sure",
        type: picks.type ?? "not sure",
        time: picks.time ?? "not sure",
        skill: picks.skill ?? "not sure",
        budget: picks.budget ?? "not sure",
        market: picks.market ?? "not sure",
        decided: decided.trim(),
      });
      setStatus("drawing the naksha…");
      router.push(`/flow/${data.project_id}`);
    } catch (err) {
      setError((err as Error).message);
      setStatus("");
      setBusy(false);
    }
  }

  function keyDown(e: React.KeyboardEvent) {
    if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) submit(e);
  }

  return (
    <main className="table-surface px-4 pb-24 pt-6 sm:px-8">
      <nav className="mx-auto flex max-w-3xl items-baseline justify-between pb-8">
        <span className="brief text-[15px] tracking-[0.34em] uppercase">naksha</span>
        <span className="flex items-center gap-4">
          <span className="stamp hidden sm:inline">a plan you can argue with</span>
          <ThemeToggle />
        </span>
      </nav>

      <form onSubmit={submit} onKeyDown={keyDown} className="mx-auto max-w-3xl">
        <section className="sheet grain rise px-6 py-8 sm:px-14 sm:py-12">
          <span className="crop crop-tl" />
          <span className="crop crop-tr" />
          <span className="crop crop-bl" />
          <span className="crop crop-br" />

          {/* the notebook margin */}
          <span
            aria-hidden
            className="pointer-events-none absolute inset-y-6 left-8 hidden w-px bg-[var(--oxide)] opacity-25 sm:block"
          />

          <header className="flex items-baseline justify-between border-b border-[var(--rule-soft)] pb-4">
            <span className="stamp">sheet 01 — the brief</span>
            <span className="stamp">rev 0</span>
          </header>

          <div className="space-y-7 pt-9">
            <p className="brief text-[clamp(1.55rem,1.05rem+1.9vw,2.3rem)] leading-[1.7]">
              I&apos;m building{" "}
              <GrowText
                name="what"
                value={what}
                onChange={setWhat}
                multiline
                ariaLabel="what are you building"
                placeholder="what are you making?"
              />{" "}
              for{" "}
              <GrowText
                name="who"
                value={who}
                onChange={setWho}
                ariaLabel="who is it for"
                placeholder="who is it for?"
              />
              , starting in{" "}
              <Slot
                value={picks.market}
                options={MARKET}
                onChange={set("market")}
                ariaLabel="where the first users are"
                placeholder="where?"
              />
              .
            </p>

            <p className="brief text-[clamp(1.2rem,0.95rem+0.9vw,1.55rem)] leading-[1.85]">
              Right now it&apos;s{" "}
              <Slot
                value={picks.stage}
                options={STAGE}
                onChange={set("stage")}
                ariaLabel="how far along"
                placeholder="how far along?"
              />
              , and I&apos;m treating it as{" "}
              <Slot
                value={picks.type}
                options={TYPE}
                onChange={set("type")}
                ariaLabel="kind of project"
                placeholder="what kind of project?"
              />
              .
            </p>

            <p className="brief text-[clamp(1.2rem,0.95rem+0.9vw,1.55rem)] leading-[1.85]">
              I can give it{" "}
              <Slot
                value={picks.time}
                options={TIME}
                onChange={set("time")}
                ariaLabel="time available"
                placeholder="how much time?"
              />
              , I&apos;m{" "}
              <Slot
                value={picks.skill}
                options={SKILL}
                onChange={set("skill")}
                ariaLabel="skill level"
                placeholder="how technical are you?"
              />
              , and for tools and infra I can spend{" "}
              <Slot
                value={picks.budget}
                options={BUDGET}
                onChange={set("budget")}
                ariaLabel="budget"
                placeholder="what can you spend?"
              />
              .
            </p>

            <p className="brief text-[clamp(1.05rem,0.9rem+0.5vw,1.25rem)] leading-[1.9] text-[var(--ink-soft)]">
              One thing already settled:{" "}
              <GrowText
                name="decided"
                value={decided}
                onChange={setDecided}
                multiline
                ariaLabel="anything already decided"
                placeholder="stack, existing code, a hard constraint — optional"
              />
            </p>
          </div>

          <footer className="mt-11 flex flex-wrap items-center justify-between gap-6 border-t border-[var(--rule-soft)] pt-7">
            <div className="flex items-center gap-3">
              <div className="flex items-center gap-1.5" aria-hidden>
                {blanks.map((_, i) => (
                  <span key={i} className="tick" data-on={i < filled} />
                ))}
              </div>
              <span className="stamp">
                {filled === blanks.length
                  ? "brief complete"
                  : `${filled} of ${blanks.length} blanks filled`}
              </span>
            </div>

            <div className="flex items-center gap-5">
              <span className="stamp hidden sm:inline">⌘ ↵</span>
              <button type="submit" className="press" disabled={!ready || busy}>
                {busy ? "drafting" : "draw the naksha"}
              </button>
            </div>
          </footer>

          {(status || error) && (
            <div className="mt-6">
              {status && (
                <p className="stamp flex items-center gap-3 text-[var(--oxide)]">
                  <span className="draw-rule h-px w-10 bg-[var(--oxide)]" />
                  {status}
                </p>
              )}
              {error && (
                <p className="mt-2 whitespace-pre-wrap font-mono text-[12px] leading-relaxed text-[var(--oxide)]">
                  {error}
                </p>
              )}
            </div>
          )}
        </section>

        {!ready && (
          <p className="stamp mt-5 pl-1">
            the first two blanks are all that&apos;s required — the rest sharpen the plan
          </p>
        )}
      </form>

      <Shelf archive={archive} progress={progress} onOpen={(id) => router.push(`/flow/${id}`)} />

      <footer className="mx-auto mt-16 max-w-3xl">
        <p className="stamp">naksha · नक्शा · the drawing before the building</p>
      </footer>
    </main>
  );
}

/* ------------------------------------------------------------------ *
 * The shelf — briefs already drawn.
 *
 * A list of ids was useless for the actual question being asked here:
 * which of these did I finish, and which one is waiting on me? So every
 * row carries the same spine of marks the blueprint itself uses — one
 * per section, grouped by chapter — and says how far it got.
 * ------------------------------------------------------------------ */

const BLUEPRINT_CHAPTERS = CHAPTERS.filter((c) => c.keys.length > 0);
const SECTION_TOTAL = BLUEPRINT_CHAPTERS.reduce((n, c) => n + c.keys.length, 0);

type Filter = "all" | "open" | "done";

function Shelf({
  archive,
  progress,
  onOpen,
}: {
  archive: ProjectSummary[];
  progress: Record<string, Set<string>>;
  onOpen: (id: string) => void;
}) {
  const [filter, setFilter] = useState<Filter>("all");

  const rows = archive.filter((p) => {
    const n = progress[p.id]?.size ?? 0;
    if (filter === "done") return n === SECTION_TOTAL;
    if (filter === "open") return n < SECTION_TOTAL;
    return true;
  });

  return (
    <section className="mx-auto mt-20 max-w-3xl">
      <div className="flex flex-wrap items-baseline justify-between gap-4 border-b border-[var(--rule)] pb-3">
        <h2 className="stamp">the shelf — briefs already drawn</h2>
        <span className="flex items-center gap-3">
          {(["all", "open", "done"] as Filter[]).map((f) => (
            <button
              key={f}
              type="button"
              onClick={() => setFilter(f)}
              className="stamp transition-colors"
              style={{ color: filter === f ? "var(--oxide)" : undefined }}
            >
              {f === "all" ? `all ${archive.length}` : f === "open" ? "unfinished" : "finished"}
            </button>
          ))}
        </span>
      </div>

      {archive.length === 0 ? (
        <p className="stamp pt-5 normal-case tracking-normal">
          Nothing drawn yet. The first brief you submit lands here.
        </p>
      ) : rows.length === 0 ? (
        <p className="stamp pt-5 normal-case tracking-normal">Nothing on the shelf matches that.</p>
      ) : (
        <ul>
          {rows.map((p) => {
            const written = progress[p.id] ?? new Set<string>();
            return (
              <li key={p.id}>
                <button
                  type="button"
                  onClick={() => onOpen(p.id)}
                  className="archive-row w-full border-b border-[var(--rule-soft)] px-2 py-4 text-left transition-colors"
                >
                  <span className="flex items-baseline gap-4">
                    <span className="brief min-w-0 flex-1 text-[1.05rem] leading-snug">
                      {p.one_liner || "untitled brief"}
                    </span>
                    <span className="row-arrow stamp shrink-0 text-[var(--oxide)]">→</span>
                  </span>

                  <span className="mt-2.5 flex flex-wrap items-center gap-x-4 gap-y-2">
                    {/* the same spine the blueprint uses: one mark per section, grouped by chapter */}
                    <span className="flex items-center gap-1.5">
                      {BLUEPRINT_CHAPTERS.map((c) => (
                        <span key={c.id} className="flex w-[2.2rem] gap-[2px]">
                          {c.keys.map((k) => (
                            <span key={k} className="pip" data-on={written.has(k)} />
                          ))}
                        </span>
                      ))}
                    </span>
                    <span className="stamp">{stageOf(written, p)}</span>
                    <span className="stamp ml-auto hidden sm:inline">
                      {p.page_count} sources · rev {p.revision} · {p.id.slice(0, 6)}
                    </span>
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/** Where a project actually got to, in the story's own language. */
function stageOf(written: Set<string>, p: ProjectSummary): string {
  if (written.size >= SECTION_TOTAL) return "finished — ready to build";
  if (written.size === 0) {
    if (p.page_count > 0) return "researched, nothing written yet";
    return p.locked ? "plan locked, no research yet" : "brief only";
  }
  const finishedChapters = BLUEPRINT_CHAPTERS.filter((c) => c.keys.every((k) => written.has(k)));
  const last = finishedChapters.at(-1);
  return last
    ? `${written.size} of ${SECTION_TOTAL} written — through ${last.act}`
    : `${written.size} of ${SECTION_TOTAL} written`;
}
