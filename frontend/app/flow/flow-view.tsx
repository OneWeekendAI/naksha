"use client";

import { useEffect, useState, type ReactNode } from "react";
import {
  api,
  type PageRow,
  type ProjectDetail,
  type ProjectSummary,
  type ResearchState,
  type SectionsState,
  type PhaseState,
  type CostState,
} from "@/lib/api";
import { SectionView } from "./section-view";

/* ------------------------------------------------------------------ *
 * Package view — three panes.
 *
 *   20%  main titles   the deliverables you receive
 *   20%  sub titles    the processing that produces one deliverable
 *   60%  content       breathable detail for the selected sub-step
 *
 * All status and content is read live from the API for the selected
 * project. Sub-step states:
 *   done    — has actually run for this project
 *   ready   — built in code, hasn't run here yet
 *   missing — not built at all
 * ------------------------------------------------------------------ */

type State = "done" | "ready" | "missing";

type Sub = {
  id: string;
  label: string;
  scope: "shared" | "own" | "overview";
  state: State;
  /** Steps that only make sense once the section is written (an exit test, say)
   *  rather than as a prerequisite for writing it. */
  afterWrite?: boolean;
  body: (ctx: Ctx) => ReactNode;
};

type Evidence = "strong" | "partial" | "weak" | "none";

type Ctx = {
  detail: ProjectDetail | null;
  research: ResearchState | null;
  pages: PageRow[];
  deliverable: Deliverable;
  sections: SectionsState | null;
  /** Naksha's own metered cost for this project, from the llm_calls table. */
  cost: CostState | null;
  /** Gate state per phase name, e.g. phases.foundation, phases.market. */
  phases: Record<string, PhaseState | null>;
  generate: (key: string) => void;
  generating: string | null;
  genError: string | null;
  revisePhase: (phase: string, feedback: string, dismissed: string[]) => void;
  approvePhase: (phase: string) => void;
  gateBusy: boolean;
};

type Deliverable = {
  n: number;
  /** backend section key, when this deliverable has been implemented */
  key?: string;
  name: string;
  group: string;
  shipped: boolean;
  what: string;
  categories: string;
  evidence: Evidence;
  note: string;
  extra?: Sub[];
};

const EV: Record<Evidence, string> = { strong: "#060", partial: "#a60", weak: "#a00", none: "#666" };
const SC: Record<State, string> = { done: "#080", ready: "#a60", missing: "#c00" };

/* ---------- small presentational helpers ---------- */

function H({ children }: { children: ReactNode }) {
  return (
    <div style={{ fontSize: 11, fontWeight: 700, color: "#666", letterSpacing: 0.5, margin: "22px 0 8px" }}>
      {children}
    </div>
  );
}

function P({ children }: { children: ReactNode }) {
  return <p style={{ margin: "0 0 14px", lineHeight: 1.75 }}>{children}</p>;
}

function Note({ children }: { children: ReactNode }) {
  return (
    <div
      style={{
        borderLeft: "3px solid #999",
        padding: "8px 0 8px 12px",
        margin: "16px 0",
        color: "#333",
        lineHeight: 1.7,
        background: "#fafafa",
      }}
    >
      {children}
    </div>
  );
}

function KV({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <table style={{ borderCollapse: "collapse", width: "100%", margin: "0 0 16px", fontSize: 13 }}>
      <tbody>
        {rows.map(([k, v]) => (
          <tr key={k}>
            <td style={{ border: "1px solid #ddd", padding: 7, width: 150, color: "#666", verticalAlign: "top" }}>
              {k}
            </td>
            <td style={{ border: "1px solid #ddd", padding: 7 }}>{v}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function NotBuilt({ what, why }: { what: string; why: string }) {
  return (
    <>
      <div
        style={{
          border: "1px solid #c00",
          background: "#fdf4f4",
          padding: "10px 12px",
          marginBottom: 16,
          fontWeight: 700,
          color: "#900",
        }}
      >
        Not built yet.
      </div>
      <P>{what}</P>
      <Note>{why}</Note>
    </>
  );
}

/* ---------- shared sub-steps (one corpus for all 17 sections) ---------- */

function sharedSubs(r: ResearchState | null, pageCount: number): Sub[] {
  const chunks = r?.chunk_stats.chunks ?? 0;
  const answers = r?.answers ?? [];
  const answered = answers.filter((a) => a.answer.answered).length;
  const revs = r?.brief_revisions ?? [];

  return [
    {
      id: "collect",
      label: "1 · Collect sources",
      scope: "shared",
      state: pageCount > 0 ? "done" : "ready",
      body: ({ pages }) => (
        <>
          <P>
            An LLM writes 8–12 search queries from your locked plan. Those go through a small Python sidecar (ddgs),
            because search engines now serve challenge pages to plain HTTP clients — even curl with full browser
            headers. Rust then fetches each result, strips it to readable text, and discards anything under 200 words.
          </P>
          <KV
            rows={[
              ["pages stored", pageCount ? `${pageCount}` : "not run for this project"],
              ["cost", "~$0.0004 — the searching itself is free"],
              ["endpoint", <code key="a">POST /projects/:id/collect</code>],
            ]}
          />
          {pages.length > 0 && (
            <>
              <H>A FEW OF THE ACTUAL SOURCES</H>
              <div style={{ fontSize: 13 }}>
                {pages.slice(0, 8).map((p) => (
                  <div key={p.id} style={{ borderTop: "1px solid #eee", padding: "6px 0" }}>
                    <div>{p.title ?? "(no title)"}</div>
                    <div style={{ color: "#777", fontSize: 12 }}>
                      {p.url} · {p.word_count.toLocaleString()} words
                    </div>
                  </div>
                ))}
              </div>
            </>
          )}
          <Note>
            Reddit used to be invisible here. <code>www.reddit.com</code> returns an 8KB JavaScript shell with{" "}
            <b>HTTP 200</b>, so every thread quietly failed the word floor and was counted &quot;too thin&quot; rather
            than failed. Rewriting to <code>old.reddit.com</code> fixed it. A fetcher that returns 200 with thin content
            is more dangerous than one that errors.
          </Note>
        </>
      ),
    },
    {
      id: "embed",
      label: "2 · Chunk & embed",
      scope: "shared",
      state: chunks > 0 ? "done" : "ready",
      body: () => (
        <>
          <P>
            Each page is packed into ~350-word chunks (hard cap 500), carrying one line of overlap so a fact spanning a
            boundary survives. Every chunk is embedded locally — no API call, no cost.
          </P>
          <KV
            rows={[
              ["chunks", chunks ? `${chunks}` : "not run for this project"],
              ["avg words", r ? `${r.chunk_stats.avg_words}` : "—"],
              ["model", "bge-small-en-v1.5, 384 dimensions, runs on your machine"],
              ["cost", "$0"],
              ["endpoint", <code key="b">POST /projects/:id/vectorize</code>],
            ]}
          />
          <Note>
            No vector index. Embeddings are stored as raw f32 blobs and compared by brute-force cosine in Rust. At a few
            hundred chunks an index buys nothing, and this stays portable to pgvector later — only the retrieval
            function changes.
          </Note>
        </>
      ),
    },
    {
      id: "questions",
      label: "3 · Ask the question bank",
      scope: "shared",
      state: answers.length > 0 ? "done" : "ready",
      body: () => (
        <>
          <P>
            Ten fixed categories, instantiated as concrete questions for your specific idea. The categories are the
            compounding asset — the questions are disposable.
          </P>
          {answers.length > 0 ? (
            <>
              <H>THE {answers.length} QUESTIONS WRITTEN FOR THIS PROJECT</H>
              <div style={{ fontSize: 13 }}>
                {answers.map((a) => (
                  <div key={a.seq} style={{ borderTop: "1px solid #eee", padding: "8px 0" }}>
                    <span style={{ color: "#777", fontSize: 11 }}>{a.category}</span>
                    <div style={{ lineHeight: 1.6 }}>{a.question}</div>
                  </div>
                ))}
              </div>
            </>
          ) : (
            <P>Not run for this project yet.</P>
          )}
          <Note>
            Questions must never name their own sources. An earlier version asked about &quot;complaints on r/PhD&quot;
            and the answerer then discarded perfectly good evidence from other forums as off-target. The question bank
            cannot know what was collected, so naming a source only manufactures false misses.
          </Note>
        </>
      ),
    },
    {
      id: "answer",
      label: "4 · Retrieve & answer",
      scope: "shared",
      state: answers.length > 0 ? "done" : "ready",
      body: () => (
        <>
          <P>
            Per question: embed it, take the top 10 chunks by similarity (at most 3 from any one page), and let the model
            answer <b>only</b> from those chunks. Every claim carries a citation back to the exact chunk — or the answer
            is an honest miss.
          </P>
          <KV
            rows={[
              ["answered", answers.length ? `${answered} of ${answers.length}` : "not run"],
              ["honest misses", answers.length ? `${answers.length - answered}` : "—"],
              ["cost", "~$0.011 for the full loop"],
            ]}
          />
          {answers.length > 0 && (
            <>
              <H>PER QUESTION</H>
              <div style={{ fontSize: 13 }}>
                {answers.map((a) => (
                  <div key={a.seq} style={{ borderTop: "1px solid #eee", padding: "8px 0" }}>
                    <div>
                      <span style={{ color: a.answer.answered ? "#060" : "#a00", fontWeight: 700, fontSize: 11 }}>
                        {a.answer.answered ? "ANSWERED" : "MISS"}
                      </span>{" "}
                      <span style={{ color: "#777", fontSize: 11 }}>{a.category}</span>
                    </div>
                    <div style={{ lineHeight: 1.6 }}>{a.question}</div>
                    {a.answer.answered && (
                      <div style={{ color: "#555", fontSize: 12 }}>
                        {a.answer.claims.length} cited claim{a.answer.claims.length === 1 ? "" : "s"}
                      </div>
                    )}
                    {a.answer.gaps && (
                      <div style={{ color: "#777", fontSize: 12, marginTop: 2 }}>Gaps: {a.answer.gaps}</div>
                    )}
                  </div>
                ))}
              </div>
            </>
          )}
          <Note>
            The full retrieved set is stored, not just the cited chunks. That is what makes retrieval quality auditable
            separately from answer quality — and it is how two separate retrieval bugs were found after the fact.
          </Note>
        </>
      ),
    },
    {
      id: "gate",
      label: "5 · You correct, then lock",
      scope: "shared",
      state: r?.locked ? "done" : "ready",
      body: () => (
        <>
          <P>
            The only place a human intervenes in research. Reject individual findings, or write prose corrections.
            Rejecting a finding removes it <i>and</i> rewrites any sentence that leaned on it — it does not come back
            under paraphrase.
          </P>
          <KV
            rows={[
              ["brief revisions", revs.length ? `${revs.length}` : "none yet"],
              ["locked", r?.locked ? "yes — corpus is frozen" : "no — sections stay blocked until you lock"],
              ["cost per revision", "~$0.0016, vs ~$0.014 for a full re-run"],
            ]}
          />
          {revs.length > 0 && (
            <>
              <H>CURRENT VERDICT</H>
              <P>{revs[revs.length - 1].brief.verdict}</P>
              {revs[revs.length - 1].dismissed.length > 0 && (
                <P>
                  <b>{revs[revs.length - 1].dismissed.length}</b> finding(s) rejected by you.
                </P>
              )}
            </>
          )}
          <Note>
            Revising is cheap because it re-runs synthesis only over stored answers — no re-searching, no re-answering.
            Once locked, collect / vectorize / research / feedback all refuse, so the evidence base cannot shift under a
            blueprint that was built on it.
          </Note>
        </>
      ),
    },
  ];
}

/// Sections whose grounding story differs enough from "every claim is cited" that
/// the generic sentence would be untrue. Was a nested ternary until the go-to-market
/// phase needed four more cases.
const WRITE_BLURB: Record<string, string> = {
  compliance:
    "Rates your regulatory exposure first, then writes only what follows from that rating. Each claim is marked cited, general, or verify-with-a-professional, and a product with no real exposure is meant to come back with an empty obligations list and zero citations — that is the honest answer here, not a shortfall.",
  launch_strategy:
    "Two halves with different standing, kept apart on purpose. Where these users actually gather is a claim about the world and has to be cited or left empty; which channel to spend your first month on is a plan, and it is marked as reasoning. What actually worked for incumbents lives in podcasts and founder interviews the collector never reaches, so expect the plan half to be reasoning and expect it to say so.",
  validation_plan:
    "Written to help you disprove your own idea. Its real input is the list of questions the research could not answer — those are the agenda, and every one of them has to be accounted for. Each test carries a pass and a fail threshold decided before any data exists, because a threshold set afterwards is always met.",
  name_positioning:
    "Positions against the competitors the research actually found, not invented ones. It will not tell you whether a domain or a trademark is free — it cannot check, and a confident guess there is falsifiable in ten seconds — so every candidate name carries what to go and verify instead of a result.",
  risks:
    "A rollup that reads six earlier sections and ranks across them. Every risk declares which section already named it, or admits that none did — those are the ones worth this section existing. It carries the compliance rating forward rather than re-litigating it.",
  build_prompt:
    "The only section handed no research at all. It reads eight written sections and turns them into orders — deciding, sequencing and cutting rather than adding new thinking. It carries no citations because it makes no claims about the world: what arrived upstream as a finding leaves here as an instruction. What it still owes you is the gaps list and the assumptions it baked in, because those are what an agent will otherwise invent on your behalf.",
};

/// The write step. For deliverables that exist in the backend catalogue this is a
/// real generate-and-render surface; for the rest it still explains what is missing
/// and shows the evidence the section would have had to work from.
function writeSub(d: Deliverable, s: SectionsState | null): Sub {
  const row = d.key ? s?.sections.find((x) => x.key === d.key) : undefined;
  return {
    id: "write",
    label: "6 · Write the section",
    scope: "own",
    state: row?.status === "done" ? "done" : d.key ? "ready" : "missing",
    body: ({ deliverable, research, sections, generate, generating, genError }) => {
      const cats = deliverable.categories.split("·").map((c) => c.trim().split(" ")[0]);
      const mine = (research?.answers ?? []).filter((a) => cats.includes(a.category));
      const hits = mine.filter((a) => a.answer.answered);
      const current = deliverable.key ? sections?.sections.find((x) => x.key === deliverable.key) : undefined;
      const busy = generating === deliverable.key;

      return (
        <>
          {!deliverable.key ? (
            <NotBuilt
              what={`The only step that happens once per section. It will take the locked evidence plus the Decision Spine and write ${deliverable.name}.`}
              why="The generic runner now exists — adding this section means adding a SectionSpec on the backend, not another function. Foundation sections are done; this one is not written yet."
            />
          ) : (
            <>
              <P>
                {
                  // Not every section is evidence-bearing. Feature Breakdown specifies
                  // rather than researches, and the UI Kit generates markup — telling
                  // the user their claims are all cited would simply be untrue there.
                  // WRITE_BLURB holds the sections whose grounding story is its own.
                  WRITE_BLURB[deliverable.key] ??
                  (UNCITED_SECTIONS.includes(deliverable.key)
                    ? `Writes ${deliverable.name} from the approved sections above rather than from the corpus directly. It carries no citations by design — this is specification, not research — but it still has to declare in the gaps list what it could not decide.`
                    : `Takes the locked research and writes ${deliverable.name}. Every factual claim has to trace to a cited research answer; anything the model reasons out itself is marked as an assumption, and whatever the corpus could not establish goes in the gaps list rather than being filled with plausible prose.`)
                }
              </P>
              <div style={{ display: "flex", gap: 10, alignItems: "center", margin: "0 0 18px" }}>
                <button
                  onClick={() => generate(deliverable.key!)}
                  disabled={busy}
                  style={{
                    fontFamily: "inherit",
                    fontSize: 13,
                    padding: "7px 14px",
                    border: "1px solid #333",
                    background: busy ? "#eee" : "#fff",
                    cursor: busy ? "default" : "pointer",
                    fontWeight: 700,
                  }}
                >
                  {busy ? "writing…" : current ? "Rewrite section" : "Write section"}
                </button>
                {current && (
                  <span style={{ fontSize: 12, color: "#666" }}>
                    last written {new Date(current.created_at).toLocaleString()}
                  </span>
                )}
              </div>
              {genError && (
                <div style={{ border: "1px solid #c00", background: "#fdf4f4", padding: 10, marginBottom: 16, color: "#900", fontSize: 12 }}>
                  {genError}
                </div>
              )}
              {current ? (
                <SectionView row={current} />
              ) : (
                <Note>
                  Not written for this project yet. It costs about $0.0015 and takes ~15 seconds.
                </Note>
              )}
            </>
          )}

          {!current && (
            <>
              <H>EVIDENCE IT WOULD WORK FROM</H>
              {mine.length === 0 ? (
                <P>
                  No research answers map to this section for this project — it would be writing from the plan and
                  general reasoning alone, and would have to say so.
                </P>
              ) : (
                <>
                  <P>
                    {hits.length} of {mine.length} relevant questions have cited answers.
                  </P>
                  <div style={{ fontSize: 13 }}>
                    {mine.map((a) => (
                      <div key={a.seq} style={{ borderTop: "1px solid #eee", padding: "8px 0" }}>
                        <span style={{ color: a.answer.answered ? "#060" : "#a00", fontWeight: 700, fontSize: 11 }}>
                          {a.answer.answered ? "ANSWERED" : "MISS"}
                        </span>
                        <div style={{ lineHeight: 1.6 }}>{a.question}</div>
                      </div>
                    ))}
                  </div>
                </>
              )}
            </>
          )}
        </>
      );
    },
  };
}


/// Copy that has to differ per phase. Everything else about a gate is identical, so
/// only the sentences that would be wrong if shared live here.
const PHASE_COPY: Record<string, { intro: string; lockedWhy: string; lockedBanner: string; example: string }> = {
  foundation: {
    intro:
      "One gate for the whole foundation. Reject anything wrong, describe what should change, and all three sections get rewritten together in dependency order — a corrected problem statement flows into the persona and the spine rather than leaving them stale.",
    lockedBanner: "Foundation approved and locked.",
    lockedWhy:
      "The Decision Spine is now fixed. Rewriting any foundation section, or revising the phase, is refused — that is the point: the next fourteen sections are written against this spine, so it must not move underneath them.",
    example:
      "e.g. the persona is too broad — narrow it to solo freelancers, not agencies",
  },
  market: {
    intro:
      "One gate for the market picture. Reject any competitor, price or demand signal you know to be wrong, and all three sections are rewritten together — a corrected competitor price flows into Pricing, which reads its anchors from the Competitors section.",
    lockedBanner: "Market approved and locked.",
    lockedWhy:
      "The competitive field and price band are now fixed. Later sections quote these numbers, so they must not shift underneath them.",
    example:
      "e.g. Zoho Invoice is not a real competitor here — it does not serve this market at all",
  },
  product: {
    intro:
      "One gate for the product definition. Reject any verdict, acceptance criterion or widget that is wrong, and all three sections are rewritten together — a corrected scope flows into the breakdown, and the breakdown into the widgets.",
    lockedBanner: "Product approved and locked.",
    lockedWhy:
      "The feature set and its breakdown are now fixed. The build sections — architecture, and the prompt you hand to a coding agent — are written against exactly this, so it must not move underneath them.",
    example:
      "e.g. drop the escalating tone — I'd rather ship one polite reminder and see if it works",
  },
  build: {
    intro:
      "One gate for how it gets built and what it costs. Reject any stack choice, regulatory claim or cost figure that is wrong, and all three sections are rewritten together — a corrected stack changes the cost lines, because the financial model is priced off the architecture.",
    lockedBanner: "Build approved and locked.",
    lockedWhy:
      "The stack, the regulatory position and the cost model are now fixed. Check the compliance section before approving: it is the one part of this blueprint where a wrong claim can cost you money rather than time.",
    example:
      "e.g. I'm not paying for hosting — assume the free tier and say what breaks when I outgrow it",
  },
  go_to_market: {
    intro:
      "One gate for getting it in front of people. Four sections this time, and they chain harder than any earlier phase: the validation tests have to run through the channel the launch strategy picked, and the risks section ranks what the other three — plus the architecture, the costs and the compliance read — already named. Correct the channel and everything downstream of it is rewritten.",
    lockedBanner: "Go-to-market approved and locked.",
    lockedWhy:
      "Sixteen sections are now frozen. One thing is left, and it is built from all of them: the prompt you hand to a coding agent.",
    example:
      "e.g. I have no audience anywhere — assume I'm starting from zero followers and pick a channel that works from cold",
  },
  handoff: {
    intro:
      "The last gate, and the only section that is not about your product — it is the instruction set you hand to a coding agent. It compiles the scope, the architecture and the cut list into orders, and leaves out everything that does not change a line of code. Read the first block especially: it is the message you will actually paste, and a wrong decision baked into it costs you a build, not a paragraph.",
    lockedBanner: "Handoff approved and locked. The blueprint is finished.",
    lockedWhy:
      "Nothing downstream is waiting on this, so locking it changes nothing except that the blueprint is done. Copy the prompt and start building.",
    example:
      "e.g. milestone 1 is too big for one sitting — split it so the first thing I run is just the editor",
  },
};

/// A phase gate. One gate per phase rather than per section: seventeen separate
/// approvals would be gate fatigue, and a persona only makes sense read against the
/// problem statement it came from.
function PhaseGate({ ctx, phaseName }: { ctx: Ctx; phaseName: string }) {
  const { sections, phases, revisePhase, approvePhase, gateBusy } = ctx;
  const [feedback, setFeedback] = useState("");
  const [dismissed, setDismissed] = useState<string[]>([]);

  const phase = phases[phaseName] ?? null;
  const copy = PHASE_COPY[phaseName] ?? PHASE_COPY.foundation;
  const keys = phase?.keys ?? PHASE_KEYS[phaseName] ?? [];
  // Phase names are identifiers, and the first multi-word one turned every button
  // into "Approve go_to_market". The backend already ships a human title.
  const label = (phase?.title ?? phaseName).toLowerCase();

  // A phase that builds on another cannot be written, let alone approved, until that
  // one is approved. Say so here rather than letting the write fail with a 500.
  if (phase?.requires && phase.requires_locked === false) {
    return (
      <>
        <P>{copy.intro}</P>
        <Note>
          Blocked: the <b>{phase.requires}</b> phase is not approved yet. These sections are written against the
          Decision Spine, so the spine has to be frozen first — otherwise every citation here is provisional. Approve
          the {phase.requires} first.
        </Note>
      </>
    );
  }

  const written = keys.filter((k) => sections?.sections.some((x) => x.key === k && x.status === "done"));
  const complete = written.length === keys.length;
  const locked = phase?.locked ?? false;
  const revs = phase?.revisions ?? [];

  // Dismissable items: every claim-ish line across the three foundation sections.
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
            const row = it as Record<string, unknown>;
            const head = ["text", "item", "name"].find((f) => typeof row[f] === "string");
            if (head) items.push({ key: k, text: String(row[head]) });
          }
        }
      }
    }
  }

  const toggle = (t: string) =>
    setDismissed((d) => (d.includes(t) ? d.filter((x) => x !== t) : [...d, t]));

  if (!complete) {
    return (
      <>
        <P>{copy.intro}</P>
        <Note>
          Not ready yet: {written.length} of {keys.length} {label} sections written. Write the missing ones first —
          the gate needs something complete to approve.
        </Note>
      </>
    );
  }

  if (locked) {
    const lockedRev = revs.find((r) => r.locked_at);
    return (
      <>
        <div style={{ border: "1px solid #080", background: "#f4faf4", padding: "10px 12px", marginBottom: 16, color: "#050", fontWeight: 700 }}>
          {copy.lockedBanner}
        </div>
        <P>{copy.lockedWhy}</P>
        <KV
          rows={[
            ["locked at", lockedRev?.locked_at ?? "—"],
            ["revisions used", `${revs.length}`],
            ["sections frozen", keys.join(", ")],
          ]}
        />
        {revs.filter((r) => r.feedback).map((r) => (
          <div key={r.revision} style={{ borderTop: "1px solid #eee", padding: "8px 0", fontSize: 13 }}>
            <div style={{ color: "#777", fontSize: 11 }}>your correction at revision {r.revision}</div>
            <div style={{ lineHeight: 1.7 }}>{r.feedback}</div>
            {r.dismissed.length > 0 && (
              <div style={{ color: "#a00", fontSize: 12, marginTop: 4 }}>rejected {r.dismissed.length} item(s)</div>
            )}
          </div>
        ))}
      </>
    );
  }

  return (
    <>
      <P>{copy.intro}</P>

      <H>REJECT ANYTHING WRONG ({dismissed.length} selected)</H>
      <div style={{ marginBottom: 18, maxHeight: 300, overflowY: "auto", border: "1px solid #eee", padding: 8 }}>
        {items.map((it, i) => {
          const off = dismissed.includes(it.text);
          return (
            <div key={i} style={{ display: "flex", gap: 8, padding: "4px 0", fontSize: 12, alignItems: "flex-start" }}>
              <button
                onClick={() => toggle(it.text)}
                title={off ? "restore" : "reject this"}
                style={{
                  fontFamily: "inherit",
                  border: "1px solid #999",
                  background: off ? "#fdd" : "#fff",
                  cursor: "pointer",
                  width: 22,
                  flex: "0 0 auto",
                }}
              >
                {off ? "↺" : "✕"}
              </button>
              <span style={{ lineHeight: 1.6, textDecoration: off ? "line-through" : "none", color: off ? "#999" : "#222" }}>
                <span style={{ color: "#888", fontSize: 10 }}>{it.key}</span> {it.text}
              </span>
            </div>
          );
        })}
      </div>

      <H>WHAT SHOULD CHANGE</H>
      <textarea
        value={feedback}
        onChange={(e) => setFeedback(e.target.value)}
        placeholder={copy.example}
        rows={4}
        style={{ width: "100%", fontFamily: "inherit", fontSize: 13, padding: 8, border: "1px solid #999", marginBottom: 12 }}
      />

      <div style={{ display: "flex", gap: 10, alignItems: "center" }}>
        <button
          onClick={() => {
            revisePhase(phaseName, feedback, dismissed);
            setFeedback("");
            setDismissed([]);
          }}
          disabled={gateBusy || (!feedback.trim() && dismissed.length === 0)}
          style={{ fontFamily: "inherit", fontSize: 13, padding: "7px 14px", border: "1px solid #333", background: "#fff", cursor: "pointer" }}
        >
          {gateBusy ? "rewriting…" : `Rewrite ${label}`}
        </button>
        <button
          onClick={() => approvePhase(phaseName)}
          disabled={gateBusy}
          style={{ fontFamily: "inherit", fontSize: 13, padding: "7px 14px", border: "1px solid #333", background: "#ddd", cursor: "pointer", fontWeight: 700 }}
        >
          Approve {label}
        </button>
      </div>
      <div style={{ fontSize: 12, color: "#666", marginTop: 8 }}>
        Rewriting all {keys.length} costs about ${(keys.length * 0.0012).toFixed(3)}. Approving freezes them — later
        sections are written against what you approve here.
      </div>
    </>
  );
}

/// Fallback for the first render, before /phases has answered. The backend is the
/// authority; this only avoids an empty gate flashing on load.
/// Sections that build on the sections above them rather than on the corpus, so the
/// "every claim is cited" promise would be a lie for them.
const UNCITED_SECTIONS = ["feature_breakdown", "ui_kit", "build_prompt"];

const PHASE_KEYS: Record<string, string[]> = {
  foundation: ["problem_statement", "persona", "decision_spine"],
  market: ["market_research", "competitors", "pricing"],
  product: ["mvp_scope", "feature_breakdown", "ui_kit"],
  build: ["tech_architecture", "compliance", "financial_model"],
  go_to_market: ["launch_strategy", "validation_plan", "name_positioning", "risks"],
  handoff: ["build_prompt"],
};

/// Which phase a section belongs to, so a deliverable can find its own gate.
function phaseOf(key?: string): string | null {
  if (!key) return null;
  return Object.entries(PHASE_KEYS).find(([, keys]) => keys.includes(key))?.[0] ?? null;
}

function phaseGateSub(phaseName: string, phase: PhaseState | null): Sub {
  return {
    // Distinct from the research gate's "gate" id — a collision made the lookup
    // return whichever came first, which was always the research one.
    id: "phase_gate",
    label: `Correct & approve the ${(phase?.title ?? phaseName).toLowerCase()}`,
    scope: "own",
    // Blocked on an unapproved prerequisite is not "ready" — the gate cannot be used
    // at all until the phase it builds on is approved.
    state: phase?.locked ? "done" : phase?.requires_locked === false ? "missing" : "ready",
    body: (ctx) => <PhaseGate ctx={ctx} phaseName={phaseName} />,
  };
}

/// Whole-document pass, not part of any one section. It only appears under the final
/// deliverable — listing it under every section made one pending job look like seventeen.
const PATCH_SUB: Sub = {
  id: "patch",
  label: "Consistency patch (whole document)",
  scope: "shared",
  state: "missing",
  body: () => (
    <>
      <NotBuilt
        what="A final pass across all seventeen sections, catching drift — Pricing quoting one currency while the Financial Model assumes another, or the Persona saying solo researchers while Launch Strategy targets agencies."
        why="It must emit patches, never rewrites. A full rewrite would re-hallucinate content that was already grounded in the corpus and destroy the citations. The Decision Spine is the primary defence against drift; this is only the backstop that checks it held."
      />
      <H>WHY IT IS BUILT LAST, NOT SKIPPED</H>
      <P>
        It compares sections that were written independently of each other. Within a phase there is little to catch —
        the Persona already reads the Problem Statement, and the Decision Spine reads both, so they cannot easily
        contradict one another. Drift becomes possible once Market, Product, Build and Go-to-market sections are
        written in parallel against the spine rather than against each other.
      </P>
      <P>
        Running it against three mutually-derived sections would be theatre. It gets built once there is real
        disagreement for it to find.
      </P>
    </>
  ),
};

/* ---------- MVP Plan sub-steps ---------- */

function planSubs(p: ProjectDetail | null): Sub[] {
  const revs = p?.revisions ?? [];
  const rounds = Math.max(0, revs.length - 1);
  const locked = revs.some((r) => r.locked_at);
  return [
    {
      id: "form",
      label: "1 · Fill the form",
      scope: "own",
      state: p ? "done" : "ready",
      body: ({ detail }) => (
        <>
          <P>
            Eight fixed questions. Deliberately not a conversation — the draft plan does the clarifying work, because
            people correct a concrete plan far better than they answer &quot;what&apos;s unclear?&quot;
          </P>
          {detail && (
            <>
              <H>WHAT YOU ANSWERED</H>
              <KV rows={Object.entries(detail.form).map(([k, v]) => [k, v || "—"])} />
            </>
          )}
        </>
      ),
    },
    {
      id: "draft",
      label: "2 · Draft plan",
      scope: "own",
      state: revs.length ? "done" : "ready",
      body: ({ detail }) => {
        const r = detail?.revisions[0];
        return (
          <>
            <P>
              A first plan you can argue with: what&apos;s in, what&apos;s cut and why, and what had to be assumed. Size
              scales to your stated timeline — a weekend gets three to five features, not twelve.
            </P>
            {r ? (
              <>
                <H>REVISION 1</H>
                <P>
                  <i>{r.plan.one_liner}</i>
                </P>
                <div style={{ fontSize: 13, lineHeight: 1.8 }}>
                  {r.plan.mvp_features.map((f) => (
                    <div key={f.name}>
                      <b>{f.name}</b> — {f.detail}
                    </div>
                  ))}
                </div>
              </>
            ) : (
              <P>Not generated for this project.</P>
            )}
          </>
        );
      },
    },
    {
      id: "revise",
      label: "3 · Correct it",
      scope: "own",
      state: rounds > 0 ? "done" : "ready",
      body: ({ detail }) => (
        <>
          <P>
            Free-text feedback, no cap on rounds. Each round produces a new revision rather than overwriting the last,
            so the reasoning trail survives.
          </P>
          <KV rows={[["rounds used", rounds ? `${rounds}` : "none on this project"]]} />
          {(detail?.revisions ?? [])
            .filter((r) => r.feedback)
            .map((r) => (
              <div key={r.revision} style={{ borderTop: "1px solid #eee", padding: "8px 0", fontSize: 13 }}>
                <div style={{ color: "#777", fontSize: 11 }}>feedback that produced revision {r.revision}</div>
                <div style={{ lineHeight: 1.7 }}>{r.feedback}</div>
              </div>
            ))}
        </>
      ),
    },
    {
      id: "lock",
      label: "4 · Approve & lock",
      scope: "own",
      state: locked ? "done" : "ready",
      body: ({ detail }) => {
        const l = detail?.revisions.find((r) => r.locked_at);
        return (
          <>
            <P>
              Approving freezes the plan. Research only ever runs against an agreed scope, never a draft — otherwise
              you&apos;d be paying to research features you were about to cut.
            </P>
            <KV
              rows={[
                ["status", l ? "locked" : "not locked — collection is blocked"],
                ["locked at", l?.locked_at ?? "—"],
              ]}
            />
            <Note>
              This propose → react → lock rhythm appears twice already (plan, research) and the Decision Spine will be
              the third. Worth extracting before it&apos;s written again.
            </Note>
          </>
        );
      },
    },
  ];
}

/* ---------- deliverables ---------- */

const D: Deliverable[] = [
  {
    n: 0,
    name: "MVP Plan",
    group: "What you get today",
    shipped: true,
    what: "A locked scope agreement: what's in the MVP, what's cut and why, what was assumed.",
    categories: "— comes from your intake form —",
    evidence: "strong",
    note: "The only deliverable that exists end to end today.",
  },
  {
    n: 1,
    key: "problem_statement",
    name: "Problem Statement",
    group: "Blueprint — foundation",
    shipped: true,
    what: "The problem, who has it, and the evidence it's real.",
    categories: "pain_evidence · alternatives",
    evidence: "partial",
    note: "Reddit threads now reach the corpus, so real complaints exist — but answers still lean on blog 'cons' lists over genuine user voice. Where evidence is absent this section has to say so rather than assert the pain.",
  },
  {
    n: 2,
    key: "persona",
    name: "Customer Persona",
    group: "Blueprint — foundation",
    shipped: true,
    what: "One concrete primary user: role, workflow, what they already pay for, what makes them switch.",
    categories: "pain_evidence · alternatives",
    evidence: "partial",
    note: "The weakest evidence type — personas really want interviews, and the corpus only has public writing. One persona, not three: hedging across segments turns everything downstream to mush.",
  },
  {
    n: 3,
    key: "decision_spine",
    name: "Decision Spine",
    group: "Blueprint — foundation",
    shipped: true,
    what: "The short set of canonical decisions every later section must conform to: target user, geography, positioning, business model, value prop, and explicit non-goals.",
    categories: "market · monetization · differentiation",
    evidence: "partial",
    note: "Not prose — an anti-drift device. Fourteen sections get written independently against it, so each field has to be decisive enough that two writers would produce consistent work. Its non_goals field is the one that stops Launch Strategy targeting agencies when the persona is a solo freelancer.",
  },
  {
    n: 4,
    key: "market_research",
    name: "Market Research",
    group: "Blueprint — market",
    shipped: true,
    what: "Demand signals, what the research can and cannot say about size, segments, where these users gather, and the narrowest beachhead worth launching into.",
    categories: "market · alternatives · distribution · pain_evidence",
    evidence: "weak",
    note: "The section most likely to be fabricated, so it is the one built to refuse. TAM figures sit behind analyst paywalls the collector cannot reach. In testing it cited the real freelancer-population numbers it found and then said plainly that the addressable subset is unknown — rather than multiplying its way to a number. size_basis exists to show the arithmetic, so a made-up multiplication has nowhere to hide.",
  },
  {
    n: 5,
    key: "competitors",
    name: "Competitors",
    group: "Blueprint — market",
    shipped: true,
    what: "Competitor cards — what each is, what it charges, its real strength, and the specific gap you could exploit — plus indirect alternatives, how crowded the space is, and your wedge.",
    categories: "competitors · differentiation · pricing · red_flags",
    evidence: "strong",
    note: "The best-supported deliverable: answered with specific cited facts in every run. 'unknown' is required where the research found no price — a guess here would poison Pricing, which reads its anchors from this section. An empty field is reported as a possible warning sign, not an untapped market.",
  },
  {
    n: 6,
    key: "pricing",
    name: "Pricing",
    group: "Blueprint — market",
    shipped: true,
    what: "A price band and model to start from, anchored to what comparable products actually charge, with what stays free and what could make the whole thing wrong.",
    categories: "pricing · monetization",
    evidence: "strong",
    note: "Real competitor numbers come through reliably, but what rivals charge is not what your user will pay — so the recommendation is labelled as reasoning, not a finding, and you set the real price. It obeys the spine's business model: when the spine says one-time, it will not propose a subscription. Quotes in the spine's currency and keeps foreign anchors in their original currency rather than silently converting.",
  },
  {
    n: 7,
    key: "mvp_scope",
    name: "MVP Scope",
    group: "Blueprint — product",
    shipped: true,
    what: "Your locked keep/cut list with a research verdict against every line — confirmed, contradicted, or unsupported — plus anything the research says you are missing.",
    categories: "differentiation · alternatives · build_risk · red_flags + your locked plan",
    evidence: "partial",
    note: "It annotates, it never rewrites. Your decision on this: rewriting would silently undo choices you locked, with no way to see which ones changed. So the feature names must match your plan verbatim, nothing may be added or dropped, and new ideas can only appear under 'missing'. Verified on a real project — the keep and cut lists came back identical, and two of the founder's own features came back contradicted.",
  },
  {
    n: 8,
    key: "feature_breakdown",
    name: "Feature Breakdown",
    group: "Blueprint — product",
    shipped: true,
    what: "Each kept feature decomposed: what it does, every state including empty and error, specific edge cases, testable acceptance criteria, and what it explicitly does not include — plus the order to build them in.",
    categories: "competitors · differentiation · build_risk",
    evidence: "partial",
    note: "The section a coding agent leans on hardest, so vagueness here becomes wrong code later. Acceptance criteria must be testable given/when/then statements — 'works well' is not one. It carries no citations by design: this is specification, not research. Sized to your stated timeline, so a weekend build doesn't get twelve states per feature.",
  },
  {
    n: 9,
    key: "ui_kit",
    name: "UI Kit",
    group: "Blueprint — product",
    shipped: true,
    what: "Pasteable static HTML+CSS widgets for your product's main screens, in variants — filled, empty, error — so you can see what the thing looks like and start from real markup rather than a blank file.",
    categories: "— built from the feature breakdown —",
    evidence: "none",
    note: "Not a moodboard and not a reading list: it is code. Framework-free fragments with prefixed class names so two can't collide, no JavaScript, no external assets, no images — a placeholder is a CSS box. Rendered here in a fully sandboxed frame because it is model-written markup. These are design suggestions, not research findings, and each widget says plainly what is faked.",
  },
  {
    n: 10,
    key: "tech_architecture",
    name: "Technical Architecture",
    group: "Blueprint — build",
    shipped: true,
    what: "The stack layer by layer with a named runner-up for each, how the pieces fit together in prose, a data model with field types, the external services you depend on and what breaks if they change — plus what not to build in v1.",
    categories: "build_risk · competitors · differentiation",
    evidence: "partial",
    note: "Scaled to the skill level, timeline and budget you gave in the form. 'Can code a bit, one weekend, ₹0' gets a genuinely different architecture — not the same one with hedging. Every choice has to cite something concrete from your form or your feature breakdown; 'industry standard' and 'scales well' are rejected as reasons, because a weekend project never reaches the scale they protect against.",
  },
  {
    n: 11,
    key: "compliance",
    name: "Compliance & Regulation",
    group: "Blueprint — build",
    shipped: true,
    what: "An exposure rating — significant, moderate or minimal — then only the obligations that actually apply, each tied to the specific thing your product does that triggers it, plus the rules a founder in this space might expect to apply but which don't.",
    categories: "build_risk · red_flags · monetization",
    evidence: "weak",
    note: "Conditional, never boilerplate: a minimal rating means an empty obligations list and three lines, not three paragraphs of GDPR filler. Legal obligation and sensible data hygiene are kept in separate fields on purpose, so hygiene never reads as law. Each claim is marked cited, general, or verify-with-a-professional — this is the one section where a confident fabrication costs money rather than time, so 'verify' is preferred over a guessed detail.",
  },
  {
    n: 12,
    key: "financial_model",
    name: "Financial Model",
    group: "Blueprint — build",
    shipped: true,
    what: "What it costs to build, what it costs to run each month and what makes that number grow, unit economics worked through as visible arithmetic, breakeven in customers, and two or three size scenarios.",
    categories: "build_risk · pricing · monetization",
    evidence: "partial",
    note: "Priced off the architecture above it and the price band from Pricing, so it can't model a different product than the rest of the blueprint. Arithmetic you can check, not a five-year projection nobody can. Unknown service prices stay 'unknown — check current pricing' rather than becoming a plausible invented number, and if the honest answer is 'this costs almost nothing to run and the only real cost is your time', it says exactly that.",
    extra: [
      {
        id: "cost",
        label: "· Read measured cost",
        scope: "own",
        state: "done",
        body: ({ cost }) => (
          <>
            <P>
              Every model call Naksha makes is metered into <code>llm_calls</code>{" "}the moment it happens — tokens in,
              tokens out, cache hits, and the cost at DeepSeek&apos;s published rates. This step reads that table back.
            </P>
            <P>
              It does two different jobs, and they are worth keeping apart. The first is plain honesty: this is what
              generating your blueprint actually cost, not an estimate of it. The second only applies if{" "}
              <b>the product you are building calls a language model itself</b> — then these are real metered rates from
              a real agent pipeline, and the Financial Model above is allowed to use them as a cost anchor marked{" "}
              <b>measured</b>{" "}rather than guessing an API bill. If your product doesn&apos;t call a model, the section is
              told to ignore this completely: what this tool spent writing your document is not a cost of running your
              note-taking app.
            </P>
            {cost ? (
              <>
                <H>WHAT THIS BLUEPRINT HAS COST SO FAR</H>
                <KV
                  rows={[
                    ["model", cost.model],
                    ["calls", `${cost.calls}`],
                    ["tokens", cost.total_tokens.toLocaleString()],
                    ["total", `$${cost.cost_usd.toFixed(4)}`],
                    ["per call", `$${cost.per_call_usd.toFixed(5)}`],
                    ["per 1K tokens", `$${cost.per_1k_tokens_usd.toFixed(5)}`],
                  ]}
                />
                <H>BY STAGE</H>
                <table style={{ borderCollapse: "collapse", width: "100%", fontSize: 13, marginBottom: 16 }}>
                  <tbody>
                    {cost.by_stage.map((b) => (
                      <tr key={b.stage}>
                        <td style={{ border: "1px solid #ddd", padding: 7, color: "#666" }}>{b.stage}</td>
                        <td style={{ border: "1px solid #ddd", padding: 7, width: 70, textAlign: "right" }}>
                          {b.calls}
                        </td>
                        <td style={{ border: "1px solid #ddd", padding: 7, width: 110, textAlign: "right" }}>
                          {b.tokens.toLocaleString()}
                        </td>
                        <td style={{ border: "1px solid #ddd", padding: 7, width: 90, textAlign: "right" }}>
                          ${b.cost_usd.toFixed(4)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                <H>THE FIVE MOST EXPENSIVE STEPS</H>
                <table style={{ borderCollapse: "collapse", width: "100%", fontSize: 13, marginBottom: 16 }}>
                  <tbody>
                    {cost.by_purpose.slice(0, 5).map((b) => (
                      <tr key={b.purpose}>
                        <td style={{ border: "1px solid #ddd", padding: 7 }}>
                          <code>{b.purpose}</code>
                        </td>
                        <td style={{ border: "1px solid #ddd", padding: 7, width: 70, textAlign: "right" }}>
                          {b.calls}
                        </td>
                        <td style={{ border: "1px solid #ddd", padding: 7, width: 90, textAlign: "right" }}>
                          ${b.cost_usd.toFixed(4)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </>
            ) : (
              <P>No calls recorded for this project yet.</P>
            )}
            <Note>
              A measured number is a third kind of evidence. The rest of the blueprint is either cited from the corpus
              or marked as an assumption — this is neither, so it carries its own provenance rather than being laundered
              into one of the other two. It is also the one figure here that can quietly stop being true: it measures{" "}
              <code>{cost?.model ?? "deepseek-v4-flash"}</code>{" "}at today&apos;s rates, on this pipeline&apos;s prompt
              sizes. Read it as a rate to reason from, not as your bill.
            </Note>
          </>
        ),
      },
    ],
  },
  {
    n: 13,
    key: "launch_strategy",
    name: "Launch Strategy",
    group: "Blueprint — go to market",
    shipped: true,
    what: "One channel to spend the first month on and why that one, the places these users demonstrably are, an ordered path to the first hundred users with a stop signal on every step, and the channels deliberately rejected.",
    categories: "distribution · market · competitors · alternatives",
    evidence: "weak",
    note: "Deliberately split down the middle: where these users are is a claim about the world and needs a citation, while what to do about it is a plan and is marked as reasoning. How incumbents actually got their users lives in podcasts and founder interviews the collector cannot reach, so if the corpus never established where these people gather, the list comes back empty with a gap rather than three plausible invented subreddits — a guess there costs you your whole first month. One channel, not six: a strategy naming six channels guarantees you do all six badly.",
  },
  {
    n: 14,
    key: "validation_plan",
    name: "Validation Plan",
    group: "Blueprint — go to market",
    shipped: true,
    what: "The riskiest belief this all rests on, three to five cheap tests that could kill it, each with a pass and fail threshold set in advance — plus every open question from the research and which test covers it.",
    categories: "pain_evidence · market · red_flags · monetization + the brief's unknowns",
    evidence: "strong",
    note: "The one section with a grounded input the others lack: every unknown the corpus could not answer is a candidate cheap test, and all of them must be accounted for rather than quietly dropped. Each fail condition has to be a number or an observable event decided now, because a threshold set afterwards is always met. Tests must run through the channel the Launch Strategy actually picked. Its best field is 'how these tests could tell you yes when the answer is no' — friends being encouraging is the oldest false positive there is.",
  },
  {
    n: 15,
    key: "name_positioning",
    name: "Name & Positioning",
    group: "Blueprint — go to market",
    shipped: true,
    what: "The category a buyer would file you under, a positioning line against the alternative they use today, a one-liner and landing-page paragraph, four to six candidate names each with its real downside, and the words every incumbent already uses.",
    categories: "competitors · differentiation · market",
    evidence: "partial",
    note: "Positioning is the part that matters; the name is the part founders spend three weeks on instead. It positions against competitors the research actually found, never invented ones. It states no domain or trademark as available or taken — it cannot check, and that is the one error a reader can falsify in ten seconds, so each name carries what to go and verify instead of a result. At most one coined word, and it names the exhausted patterns rather than producing six of them.",
    extra: [
      {
        id: "domain",
        label: "· Check domains",
        scope: "own",
        state: "missing",
        body: () => (
          <NotBuilt
            what="A real RDAP or DNS lookup per candidate name, run here and shown beside each one."
            why="A model asserting 'naksha.com is available' is fabricated and trivially checkable — the worst possible combination, because being wrong is inexcusable. So the section now refuses to claim it: every candidate name carries a 'verify before committing' line instead of an availability result, and the promise of availability has been taken out of the deliverable rather than faked. That makes this a genuine addition rather than a patch over a lie. It is cheap to build and needs no API key."
          />
        ),
      },
    ],
  },
  {
    n: 16,
    key: "risks",
    name: "Risks",
    group: "Blueprint — go to market",
    shipped: true,
    what: "The single risk most likely to end this, then five to eight ranked by severity and likelihood together — each with where it came from, the first observable warning sign, and the cheapest thing that reduces it — plus the risks that do not matter at your size.",
    categories: "red_flags · build_risk · competitors · monetization + a rollup of six sections",
    evidence: "partial",
    note: "The widest dependency set in the blueprint, and being a rollup is the trap: restating what the earlier sections already said adds nothing you haven't read. So every risk declares its origin, and the ones marked 'new — no section owns this' are where it earns its place, because the risks that kill weekend projects live in the seams — nobody changing their habits, the founder losing interest in week three. It carries the compliance rating forward rather than re-litigating it, so you are never left holding two different regulatory answers. 'Risks that do NOT matter at your size' is the counterweight that stops it becoming pure anxiety.",
  },
  {
    n: 17,
    key: "build_prompt",
    name: "Prompt to Build",
    group: "Blueprint — the payoff",
    shipped: true,
    what: "The message you paste into a coding agent to start: an opening order, three to five milestones each with the exact command that proves it done, the stack with every choice already made, the data model, the file layout, and six to ten things not to build.",
    categories: "no research at all — it compiles eight written sections",
    evidence: "none",
    note: "Every other section writes; this one compiles. The reader is not you, it is an agent opening an empty repo with no way to ask a follow-up question, so the failure it guards against is not a missing detail but an agent that reads everything, scaffolds a project and stops to ask what's next. Three things prevent that: the first block is an order rather than a description, every milestone ends in a command you can run and a result you can see, and one line handles everything the blueprint could not — anything unspecified, pick the simplest thing, write it down, keep going. Every hedge upstream is collapsed to one choice here, because an agent handed two options picks one, builds on it, and then asks. Market, pricing, competitors, financials, launch and risks are all deliberately left out: none of them change a line of code. What stays in that you might not expect is 'assumptions baked in' — the thin-evidence calls that are now load-bearing, so you know what you are agreeing to before you paste.",
    extra: [
      {
        id: "mcp",
        label: "· Serve it over MCP",
        scope: "own",
        state: "missing",
        afterWrite: true,
        body: () => (
          <NotBuilt
            what="An MCP server exposing the blueprint as tools — build_order, milestone, data_model, stack, do_not_build, ui — plus record_decision so the agent writes its improvised choices back."
            why="Pasting is a snapshot: the agent carries the whole thing from the first token and its decisions die in a chat log. Served over MCP the same blocks get pulled at the moment they are needed, and record_decision closes the loop, which is the difference between a document and a live plan. Deliberately phase two — the section already emits discrete blocks, so this is a server over data that exists rather than a change to how the blueprint is written."
          />
        ),
      },
    ],
  },
];

/* ---------- page ---------- */

/// Every phase gate's state in one shot. Keyed by phase name so a deliverable can
/// look up its own gate without the page knowing which phases exist.
async function fetchPhases(pid: string): Promise<Record<string, PhaseState | null>> {
  const names = Object.keys(PHASE_KEYS);
  const states = await Promise.all(names.map((n) => api.getPhase(pid, n).catch(() => null)));
  return Object.fromEntries(names.map((n, i) => [n, states[i]]));
}

export default function FlowPage() {
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [pid, setPid] = useState("");
  const [detail, setDetail] = useState<ProjectDetail | null>(null);
  const [research, setResearch] = useState<ResearchState | null>(null);
  const [pages, setPages] = useState<PageRow[]>([]);
  const [sections, setSections] = useState<SectionsState | null>(null);
  const [phaseStates, setPhaseStates] = useState<Record<string, PhaseState | null>>({});
  const [cost, setCost] = useState<CostState | null>(null);
  const [gateBusy, setGateBusy] = useState(false);
  const [generating, setGenerating] = useState<string | null>(null);
  const [genError, setGenError] = useState<string | null>(null);
  const [dn, setDn] = useState(0);
  const [subId, setSubId] = useState("overview");
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);

  useEffect(() => {
    api
      .listProjects()
      .then((d) => {
        setProjects(d.projects);
        const best = [...d.projects].sort((a, b) => b.page_count - a.page_count)[0];
        if (best) setPid(best.id);
      })
      .catch((e) => setErr(String(e)));
  }, []);

  useEffect(() => {
    if (!pid) return;
    setLoading(true);
    setErr(null);
    Promise.all([
      api.getProject(pid),
      api.getResearch(pid).catch(() => null),
      api.listPages(pid).then((p) => p.pages).catch(() => [] as PageRow[]),
      api.getSections(pid).catch(() => null),
      fetchPhases(pid),
      api.getCost(pid).catch(() => null),
    ])
      .then(([p, r, pg, sc, ph, co]) => {
        setDetail(p);
        setResearch(r);
        setPages(pg);
        setSections(sc);
        setPhaseStates(ph);
        setCost(co);
      })
      .catch((e) => setErr(String(e)))
      .finally(() => setLoading(false));
  }, [pid]);

  const deliverable = D.find((x) => x.n === dn)!;
  const summary = projects.find((p) => p.id === pid);
  const pageCount = summary?.page_count ?? 0;

  const overview: Sub = {
    id: "overview",
    label: "Overview",
    scope: "overview",
    state: deliverable.shipped ? "done" : "missing",
    body: ({ deliverable: dl }) => (
      <>
        <P>{dl.what}</P>
        <KV
          rows={[
            ["status", dl.shipped ? "built and in use" : "not built"],
            ["research it uses", dl.categories],
            [
              "evidence strength",
              <b key="e" style={{ color: EV[dl.evidence] }}>
                {dl.evidence.toUpperCase()}
              </b>,
            ],
          ]}
        />
        <Note>{dl.note}</Note>
        {dl.n !== 0 && (
          <p style={{ margin: 0, lineHeight: 1.75, color: "#666" }}>
            Pick a sub-step on the left to see exactly what it does and what it has produced for this project.
          </p>
        )}
      </>
    ),
  };

  const rawSubs: Sub[] =
    dn === 0
      ? [overview, ...planSubs(detail)]
      : [
          overview,
          ...sharedSubs(research, pageCount),
          ...(deliverable.extra ?? []).filter((x) => !x.afterWrite),
          writeSub(deliverable, sections),
          ...(deliverable.extra ?? []).filter((x) => x.afterWrite),
          ...(phaseOf(deliverable.key)
            ? [phaseGateSub(phaseOf(deliverable.key)!, phaseStates[phaseOf(deliverable.key)!] ?? null)]
            : []),
          // Whole-document step: shown only on the last deliverable, where it runs.
          ...(deliverable.n === D.length - 1 ? [PATCH_SUB] : []),
        ];

  // Renumber sub-step labels from their actual position. Hardcoded numbers drift the
  // moment a step is inserted (the gate and the patch both claimed "7").
  let stepNo = 0;
  const subs = rawSubs.map((s) => {
    if (s.scope === "overview") return s;
    stepNo += 1;
    return { ...s, label: `${stepNo} · ${s.label.replace(/^\d+ · |^· /, "")}` };
  });

  const sub = subs.find((s) => s.id === subId) ?? subs[0];
  const refreshSections = () =>
    // Cost is refetched with the sections: writing one just spent money, and a
    // stale total under a freshly written section is the kind of small lie that
    // makes a measured number stop being trusted.
    Promise.all([api.getSections(pid), fetchPhases(pid), api.getCost(pid).catch(() => null)]).then(
      ([sc, ph, co]) => {
        setSections(sc);
        setPhaseStates(ph);
        setCost(co);
      },
    );

  const generate = (key: string) => {
    setGenerating(key);
    setGenError(null);
    api
      .runSection(pid, key)
      .then(refreshSections)
      .catch((e) => setGenError(String(e instanceof Error ? e.message : e)))
      .finally(() => setGenerating(null));
  };

  const revisePhase = (phase: string, feedback: string, dismissed: string[]) => {
    setGateBusy(true);
    setGenError(null);
    api
      .revisePhase(pid, phase, feedback, dismissed)
      .then(refreshSections)
      .catch((e) => setGenError(String(e instanceof Error ? e.message : e)))
      .finally(() => setGateBusy(false));
  };

  const approvePhase = (phase: string) => {
    setGateBusy(true);
    setGenError(null);
    api
      .approvePhase(pid, phase)
      .then(refreshSections)
      .catch((e) => setGenError(String(e instanceof Error ? e.message : e)))
      .finally(() => setGateBusy(false));
  };

  const ctx: Ctx = {
    detail,
    research,
    pages,
    deliverable,
    sections,
    cost,
    phases: phaseStates,
    generate,
    generating,
    genError,
    revisePhase,
    approvePhase,
    gateBusy,
  };

  return (
    <>
      <style>{`
        .fl-wrap { display:flex; flex-direction:column; height:100vh; font-family: ui-monospace, Menlo, monospace;
                   background:#fff; color:#000; }
        .fl-head { padding:14px 18px; border-bottom:1px solid #ccc; flex:0 0 auto; }
        .fl-cols { display:grid; grid-template-columns:20% 20% 60%; flex:1 1 auto; min-height:0; }
        .fl-pane { overflow-y:auto; min-height:0; }
        .fl-p1 { border-right:1px solid #ddd; padding:10px; }
        .fl-p2 { border-right:1px solid #ddd; padding:10px; }
        .fl-p3 { padding:26px 34px 60px; }
        .fl-read { max-width:68ch; font-size:14px; }
        @media (max-width: 900px) {
          .fl-wrap { height:auto; }
          .fl-cols { grid-template-columns:1fr; }
          .fl-pane { overflow:visible; }
          .fl-p1, .fl-p2 { border-right:none; border-bottom:1px solid #ddd; }
          .fl-p3 { padding:20px 16px 40px; }
        }
      `}</style>

      <div className="fl-wrap">
        <div className="fl-head">
          <div style={{ display: "flex", gap: 14, alignItems: "baseline", flexWrap: "wrap" }}>
            <b style={{ fontSize: 15 }}>Naksha — what&apos;s in the package</b>
            <select
              value={pid}
              onChange={(e) => setPid(e.target.value)}
              style={{ fontFamily: "inherit", fontSize: 12, padding: 4, border: "1px solid #999", maxWidth: 460 }}
            >
              {projects.length === 0 && <option value="">— no projects —</option>}
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.one_liner.slice(0, 64)} ({p.page_count}p{p.locked ? ", locked" : ""})
                </option>
              ))}
            </select>
            {loading && <span style={{ fontSize: 12, color: "#a60" }}>loading…</span>}
            {err && <span style={{ fontSize: 12, color: "#c00" }}>error: {err}</span>}
          </div>
        </div>

        <div className="fl-cols">
          {/* 20% — main titles */}
          <div className="fl-pane fl-p1">
            <div style={{ fontSize: 10, fontWeight: 700, color: "#999", marginBottom: 8 }}>DELIVERABLES</div>
            {D.map((x, i) => {
              const newGroup = i === 0 || D[i - 1].group !== x.group;
              return (
                <div key={x.n}>
                  {newGroup && (
                    <div style={{ fontSize: 10, fontWeight: 700, color: "#888", margin: "12px 0 4px" }}>
                      {x.group.toUpperCase()}
                    </div>
                  )}
                  <button
                    onClick={() => {
                      setDn(x.n);
                      setSubId("overview");
                    }}
                    style={{
                      display: "block",
                      width: "100%",
                      textAlign: "left",
                      border: "none",
                      borderLeft: `3px solid ${x.shipped ? "#080" : "#ddd"}`,
                      background: dn === x.n ? "#eee" : "transparent",
                      padding: "6px 8px",
                      marginBottom: 2,
                      fontSize: 12.5,
                      fontFamily: "inherit",
                      cursor: "pointer",
                      fontWeight: dn === x.n ? 700 : 400,
                      lineHeight: 1.35,
                    }}
                  >
                    {x.name}
                  </button>
                </div>
              );
            })}
          </div>

          {/* 20% — sub titles */}
          <div className="fl-pane fl-p2">
            <div style={{ fontSize: 10, fontWeight: 700, color: "#999", marginBottom: 8 }}>
              {deliverable.name.toUpperCase()}
            </div>
            {subs.map((s) => (
              <button
                key={s.id}
                onClick={() => setSubId(s.id)}
                style={{
                  display: "block",
                  width: "100%",
                  textAlign: "left",
                  border: "none",
                  borderLeft: `3px solid ${s.scope === "overview" ? "#bbb" : SC[s.state]}`,
                  background: sub.id === s.id ? "#eee" : "transparent",
                  padding: "7px 8px",
                  marginBottom: 2,
                  fontSize: 12.5,
                  fontFamily: "inherit",
                  cursor: "pointer",
                  fontWeight: sub.id === s.id ? 700 : 400,
                  lineHeight: 1.35,
                }}
              >
                {s.label}
                {s.scope !== "overview" && (
                  <div style={{ fontSize: 10, color: SC[s.state], fontWeight: 400 }}>
                    {s.state}
                    {s.scope === "shared" ? " · shared" : ""}
                  </div>
                )}
              </button>
            ))}
          </div>

          {/* 60% — content */}
          <div className="fl-pane fl-p3">
            <div className="fl-read">
              <div style={{ marginBottom: 18 }}>
                <div style={{ fontSize: 11, color: "#888" }}>{deliverable.name}</div>
                <h2 style={{ fontSize: 19, fontWeight: 700, margin: "2px 0 0" }}>
                  {sub.label.replace(/^\d+ · |^· /, "")}
                </h2>
                {sub.scope !== "overview" && (
                  <div style={{ fontSize: 11, color: SC[sub.state], marginTop: 4 }}>
                    {sub.state}
                    {sub.scope === "shared" ? " · runs once per project, shared by all sections" : " · this section only"}
                  </div>
                )}
              </div>
              {sub.body(ctx)}
            </div>
          </div>
        </div>
      </div>
    </>
  );
}
