"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import type { SharedBlueprint } from "@/lib/api";
import { Meter, SectionView, honestyOf } from "@/app/flow/section-view";
import { MARKS } from "@/app/flow/doodles";
import { CHAPTERS, SCENE } from "@/app/flow/story";
import { ThemeToggle } from "@/app/ui/theme-toggle";
import { NakshaWordmark } from "@/app/ui/wordmark";

/* ------------------------------------------------------------------ *
 * A blueprint as a stranger reads it.
 *
 * The same drafting sheet as /flow/[id] with everything that mutates
 * removed: no gates, no approvals, no rewrite, no adoption ticks, no run
 * banner, no next-move card, no cost. What remains is the document and
 * the one thing about it a competitor cannot copy without rebuilding
 * their pipeline — the provenance marks on every claim, and the meter
 * over them.
 *
 * It renders through `SectionView`, the owner's own renderer, on
 * purpose. A second read-only renderer would drift, and the drift would
 * appear as a stranger reading a section the owner does not recognise.
 *
 * The chapters come from the payload's phases, not from a list held
 * here: the backend owns which sections group into which act, and a
 * local copy of that would go stale the first time an eighteenth section
 * moved. `story.ts` supplies only editorial copy — the act label and the
 * premise the owner reads above the same chapter.
 * ------------------------------------------------------------------ */

type Act = {
  id: string;
  act: string;
  title: string;
  premise: string;
  keys: string[];
};

const PROLOGUE_ID = "the-idea";

function formatDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime())
    ? ""
    : d.toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" });
}

export function SharedView({ b }: { b: SharedBlueprint }) {
  const acts = useMemo<Act[]>(() => {
    const prologue: Act = {
      id: PROLOGUE_ID,
      act: "Prologue",
      title: "The idea, as it was locked",
      premise:
        "Everything after this was written against one paragraph, locked before a single search ran.",
      keys: [],
    };
    const rest = b.phases.map((p) => {
      // Editorial copy only. The phase, its title and its section keys are the
      // payload's; act and premise are the same words the owner sees above the
      // same chapter, and fall back to the payload when a phase is unknown here.
      const c = CHAPTERS.find((x) => x.phase === p.phase);
      return {
        id: p.phase,
        act: c?.act ?? "",
        title: c?.title ?? p.title,
        premise: c?.premise ?? "",
        keys: p.keys,
      };
    });
    return [prologue, ...rest];
  }, [b.phases]);

  const [open, setOpenState] = useState(PROLOGUE_ID);
  const setOpen = useCallback((id: string) => {
    setOpenState(id);
    history.replaceState(null, "", `#${id}`);
    window.scrollTo({ top: 0, behavior: "smooth" });
  }, []);

  // A chapter is linkable and survives a refresh, same as on the owner's sheet.
  useEffect(() => {
    const fromHash = () => {
      const id = location.hash.slice(1);
      if (acts.some((a) => a.id === id)) setOpenState(id);
    };
    fromHash();
    window.addEventListener("hashchange", fromHash);
    return () => window.removeEventListener("hashchange", fromHash);
  }, [acts]);

  const honesty = useMemo(() => honestyOf(b.sections), [b.sections]);
  const current = acts.find((a) => a.id === open) ?? acts[0];
  const i = acts.findIndex((a) => a.id === current.id);
  const prev = acts[i - 1];
  const next = acts[i + 1];
  const Mark = MARKS[current.id] ?? MARKS.plan;
  const written = new Set(b.sections.map((s) => s.key));

  return (
    <main className="table-surface px-4 pb-28 pt-6 sm:px-8">
      <nav className="mx-auto flex max-w-6xl items-baseline justify-between pb-7">
        <Link href="/" className="brief text-[15px] uppercase tracking-[0.34em] hover:text-[var(--oxide)]">
          naksha
        </Link>
        <span className="flex items-center gap-4">
          <Link href="/" className="stamp hover:text-[var(--oxide)]">
            make one of these →
          </Link>
          <ThemeToggle />
        </span>
      </nav>

      {/* masthead */}
      <header className="mx-auto max-w-6xl">
        <p className="stamp">a shared blueprint — read only</p>
        <h1 className="brief mt-3 max-w-4xl text-[clamp(1.5rem,1.1rem+1.7vw,2.25rem)] leading-[1.35]">
          {b.idea}
        </h1>
        <div className="stamp mt-4 flex flex-wrap gap-x-6 gap-y-1.5">
          <span>{b.sections.length} sections</span>
          {b.market && <span>{b.market}</span>}
          {formatDate(b.created_at) && <span>drawn {formatDate(b.created_at)}</span>}
        </div>
        {honesty.total > 0 && <Meter h={honesty} />}
      </header>

      <div className="mx-auto mt-12 grid max-w-6xl gap-10 lg:grid-cols-[15rem_minmax(0,1fr)]">
        {/* contents rail — no pips for unwritten sections, because a shared
            blueprint has none: it is only shareable once it is finished. */}
        <nav className="lg:sticky lg:top-6 lg:self-start">
          <p className="stamp mb-3 border-b border-[var(--rule)] pb-2">contents</p>
          <ul className="flex gap-2 overflow-x-auto pb-2 lg:block lg:overflow-visible lg:pb-0">
            {acts.map((a) => (
              <li key={a.id} className="shrink-0 lg:shrink">
                <button
                  type="button"
                  className="rail-act"
                  data-current={a.id === current.id}
                  onClick={() => setOpen(a.id)}
                >
                  {a.act && <span className="stamp block">{a.act}</span>}
                  <span className="brief block whitespace-nowrap text-[0.95rem] leading-snug lg:whitespace-normal">
                    {a.title}
                  </span>
                  {a.keys.length > 0 && (
                    <span className="mt-2 flex items-center gap-1">
                      {a.keys.map((k) => (
                        <span key={k} className="pip" data-on={written.has(k)} />
                      ))}
                    </span>
                  )}
                </button>
              </li>
            ))}
          </ul>
        </nav>

        <div className="min-w-0">
          <article key={current.id} className="rise">
            <header className="flex items-start gap-6 border-b border-[var(--rule)] pb-7">
              <span className="shrink-0">
                <Mark />
              </span>
              <span className="min-w-0">
                {current.act && <span className="stamp">{current.act}</span>}
                <h2 className="brief mt-1 text-[clamp(1.6rem,1.2rem+1.6vw,2.4rem)] leading-[1.2]">
                  {current.title}
                </h2>
                {current.premise && <p className="prose-serif mt-3 max-w-2xl">{current.premise}</p>}
              </span>
            </header>

            {current.id === PROLOGUE_ID && <Prologue b={b} />}

            {current.keys.map((key, n) => {
              const row = b.sections.find((s) => s.key === key);
              if (!row) return null;
              return (
                <section key={key} className="mt-16 scroll-mt-6" id={`scene-${key}`}>
                  <header className="flex flex-wrap items-baseline gap-x-4 gap-y-1 border-b border-[var(--rule-soft)] pb-3">
                    <span className="chapter-no text-[1.5rem] not-italic">
                      {String(n + 1).padStart(2, "0")}
                    </span>
                    <h3 className="brief text-[1.35rem]">{row.title}</h3>
                  </header>
                  {SCENE[key] && <p className="prose-serif mt-3 max-w-2xl italic">{SCENE[key]}</p>}
                  <div className="mt-7">
                    <SectionView row={row} />
                  </div>
                </section>
              );
            })}
          </article>

          <div className="mt-16 flex items-center justify-between border-t border-[var(--rule)] pt-5">
            {prev ? (
              <button type="button" className="ghost" onClick={() => setOpen(prev.id)}>
                ← {prev.title}
              </button>
            ) : (
              <span />
            )}
            {next && (
              <button type="button" className="ghost" onClick={() => setOpen(next.id)}>
                {next.title} →
              </button>
            )}
          </div>

          <Colophon />
        </div>
      </div>
    </main>
  );
}

/** The prologue has no section of its own — it is the idea the whole document
 *  was written against, plus the honest note about what the marks mean. A
 *  stranger has not read the method chapter and never will, so the one thing
 *  they need in order to read a claim correctly is said here, once. */
function Prologue({ b }: { b: SharedBlueprint }) {
  return (
    <div className="mt-10">
      <p className="lede max-w-2xl">{b.idea}</p>
      <div className="stamp mt-5 flex flex-wrap gap-x-6 gap-y-1.5">
        {b.market && <span>market — {b.market}</span>}
        {formatDate(b.created_at) && <span>drawn {formatDate(b.created_at)}</span>}
      </div>

      <div className="mt-10 border-l-2 border-[var(--oxide)] pl-4">
        <p className="field-label">how to read the marks</p>
        <p className="prose-serif mt-2 max-w-2xl text-[0.97rem]">
          Every claim in this blueprint says where it came from.{" "}
          <b className="text-[var(--ok)]">Cited</b> means it was traced to a page the research
          actually read, and the source is linked beside it.{" "}
          <b className="text-[var(--warn)]">Reasoned</b> means nobody found it written down and the
          model worked it out — worth reading twice.{" "}
          <b className="text-[var(--info)]">Measured</b> means it came from real metered usage. Where
          the research could not establish something, the section says so in its own words rather
          than filling the hole with a plausible number.
        </p>
      </div>
    </div>
  );
}

function Colophon() {
  return (
    <footer className="mt-20 border-t border-[var(--rule)] pt-6">
      <Link href="/" className="group inline-flex items-baseline gap-3 hover:text-[var(--oxide)]">
        <NakshaWordmark className="h-5 w-auto align-middle" />
        <span className="stamp group-hover:text-[var(--oxide)]">made with naksha</span>
      </Link>
      <p className="prose-serif mt-3 max-w-xl text-[0.97rem]">
        Write the brief. Get the blueprint. Correct it until it&rsquo;s right.
      </p>
    </footer>
  );
}
