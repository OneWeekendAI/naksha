"use client";

import { useState } from "react";
import type { SectionContent } from "@/lib/api";

/* ------------------------------------------------------------------ *
 * What this renderer actually reads off a section.
 *
 * An owner's `SectionRow` satisfies it, and so does a section from the
 * public `/shared/{token}` payload — which deliberately carries no
 * revision number, no lock stamps and no error, because a shared
 * blueprint is the conclusion rather than the working.
 *
 * Widening the prop here rather than forking a second renderer for the
 * public page is the whole point: two renderers drift, and the drift
 * shows up as a stranger reading a section the owner does not recognise.
 * The only rendering difference is the `rev N` stamp, which is omitted
 * when there is no revision to state — inventing one would be a fact the
 * payload never carried.
 * ------------------------------------------------------------------ */
export type ViewableSection = {
  key: string;
  title: string;
  content: SectionContent;
  revision?: number;
  status?: "done" | "failed";
  error?: string | null;
};

/* ------------------------------------------------------------------ *
 * Renders a written section generically from its JSON, so adding a new
 * section to the backend catalogue needs no change here.
 *
 * The only shape it knows about:
 *  - string            → paragraph
 *  - string[]          → bullets
 *  - object[] with `support` → evidence rows (corpus vs assumption)
 *  - "gaps"            → pulled out and shown last, deliberately prominent
 *
 * Presentation is entirely tokens now: this used to carry its own greys
 * and greens, which meant it read as a different application from the
 * page around it and was unreadable in the dark theme.
 * ------------------------------------------------------------------ */

const LABELS: Record<string, string> = {
  statement: "The problem",
  who_has_it: "Who has it",
  why_it_persists: "Why it persists",
  severity: "How bad is it, honestly",
  evidence: "Evidence",
  label: "Persona",
  who_they_are: "Who they are",
  current_workflow: "What they do today",
  already_pays_for: "Already pays for",
  switch_triggers: "What would make them switch",
  not_for: "Explicitly not for",
  gaps: "What the research could not establish",
  // market research
  demand_signals: "Signals that people want this",
  size_estimate: "How big is this market",
  size_basis: "How that was arrived at",
  segments: "Segments inside it",
  trend: "Direction of travel",
  where_they_gather: "Where these users gather",
  beachhead: "Narrowest segment to launch into",
  // competitors
  direct: "Direct competitors",
  indirect: "What they cope with instead",
  crowding: "How crowded this space is",
  wedge: "Your wedge",
  hardest_to_beat: "The real threat",
  what_it_is: "what it is",
  strength: "does well",
  weakness: "gap you could exploit",
  // pricing
  model: "Pricing model",
  anchors: "What comparable products charge",
  recommendation: "Where to start",
  reasoning: "Why that band",
  willingness_signals: "What this persona will actually pay",
  what_is_free: "What stays free",
  risks: "What could make this wrong",
  // mvp scope — an annotation of the plan you locked, never a rewrite of it
  features: "Your MVP features, checked against the research",
  cut_features: "What you cut — does the research agree",
  missing: "What the research says you are missing",
  scope_verdict: "Is this still the right shape",
  note: "research says",
  // the case against
  load_bearing: "The one belief everything rests on",
  why_it_might_be_false: "Why that might not be true",
  kill_test: "The cheapest way to find out",
  already_exists: "Why you might just use something that exists",
  verdict: "Verdict",
  verdict_because: "Because",
  if_you_proceed: "If you build it anyway",
  test: "the test",
  stop_if: "stop if",
  proceed_if: "carry on if",
  // feature breakdown
  behaviour: "what it does",
  states: "states",
  edge_cases: "edge cases",
  acceptance_criteria: "acceptance criteria",
  out_of_scope: "explicitly not included",
  build_order: "Build in this order",
  // ui kit
  design_language: "The position this kit takes",
  stack_note: "What these are",
  widgets: "Widgets",
  // technical architecture
  stack: "The stack",
  shape: "How it fits together",
  data_model: "Data model",
  integrations: "What it depends on",
  build_risks: "Technical risks in building this",
  skip_for_now: "Do NOT build this in v1",
  choice: "use",
  why: "why",
  alternative: "runner-up",
  fields: "fields",
  why_needed: "why it's needed",
  risk: "what breaks",
  mitigation: "what to do about it",
  // compliance
  exposure: "Regulatory exposure",
  assessment: "The honest read",
  obligations: "What actually applies to you",
  data_handling: "Good practice, not law",
  not_applicable: "Rules that do NOT apply here",
  before_launch: "Settle before your first paying user",
  professional_advice: "Do you need a professional",
  requirement: "what's required",
  applies_because: "triggered by",
  why_not: "why not",
  // financial model
  costs_to_build: "Cost to get to launch",
  costs_to_run: "Cost to run, per month",
  unit_economics: "One customer, worked through",
  breakeven: "Breakeven",
  budget_fit: "Does this fit your budget",
  scenarios: "At different sizes",
  biggest_cost_risk: "The line item most likely to blow up",
  basis: "where this number comes from",
  scales_with: "grows with",
  monthly_cost: "cost/month",
  revenue: "revenue",
  what_changes: "what changes here",
  // launch strategy
  primary_channel: "Spend the first month here",
  why_this_one: "Why that one",
  where_they_are: "Where these users actually are",
  first_100: "Getting to the first 100",
  channels_considered: "Channels considered",
  cold_start: "Is it useful to user number one",
  what_wont_work: "Do NOT try these",
  place: "place",
  what_happens_there: "what happens there",
  reachable_how: "how you'd reach them",
  step: "step",
  // validation plan
  riskiest_assumption: "The belief this all rests on",
  tests: "Cheap tests that could kill it",
  order: "Run them in this order",
  before_writing_code: "Do this before writing code",
  unknowns_covered: "Open questions, and what covers them",
  false_positives: "How these tests could tell you yes when the answer is no",
  target: "target",
  effort: "effort",
  kill_signal: "stop if",
  assumption: "assumption",
  cost: "cost",
  how_long: "how long",
  pass_looks_like: "pass",
  fail_looks_like: "fail",
  decide: "then decide",
  tested_by: "covered by",
  // name & positioning
  category: "The shelf a buyer files you on",
  positioning_statement: "Positioning",
  one_liner: "One-liner",
  elevator: "The paragraph for your landing page",
  names: "Candidate names",
  against: "Positioned against",
  words_to_avoid: "Words every incumbent already uses",
  kind: "kind",
  check: "verify before committing",
  competitor: "competitor",
  their_position: "how they position",
  your_contrast: "your contrast",
  // risks
  most_likely_to_kill_it: "The one most likely to kill this",
  ranked: "Ranked, most dangerous first",
  overrated: "Risks that do NOT matter at your size",
  kill_criteria: "Stop building if",
  likelihood: "likelihood",
  origin: "already named in",
  early_warning: "first sign it's happening",
  de_risk: "cheapest way to reduce it",
  // prompt to build — written for a coding agent, so the labels address you about it
  start: "Paste this first",
  context: "What the agent is told it is building",
  file_layout: "Where things go",
  milestones: "Build in this order",
  do_not_build: "Do NOT build these",
  conventions: "House rules for the code",
  assumptions_baked_in: "Assumptions now baked into these instructions",
  goal: "goal",
  done_when: "done when",
  build: "work",
  item: "not this",
  challenge_if: "revisit this if",
};

/// A few field names mean genuinely different things in different sections, and the
/// global label then lies. "gaps" everywhere else is what the corpus could not
/// establish; in the Prompt to Build there is no corpus, and the gaps are what the
/// agent will be left to invent. Likewise a `note` is "research says" on a scoped
/// feature and a usage warning on a stack choice.
/// The line under the gaps box. It reads as an instruction to go and check things,
/// which is right where gaps are unanswered research questions — and wrong in the two
/// sections where "gaps" means something else entirely. A section-specific label with
/// a generic caption under it is still generic copy telling the reader the wrong thing.
const GAPS_CAPTION: Record<string, string> = {
  case_against: "Where this argument is thin — read it before you accept the verdict.",
  build_prompt: "The agent will decide these for itself unless you decide them first.",
};

const SECTION_LABELS: Record<string, Record<string, string>> = {
  build_prompt: {
    gaps: "What the agent will have to decide for itself",
    note: "using it",
    why: "why not",
  },
  case_against: {
    // Everywhere else "gaps" is a shortfall to apologise for. Here the whole
    // section is the argument, and its gaps are the reasons to doubt it.
    gaps: "Where this argument is weakest",
  },
  feature_breakdown: {
    // Risks uses `origin` for which section first named a risk. Here it marks a
    // feature the research proposed and the founder accepted — same key, opposite
    // subject, so the global label would misread every adopted feature.
    origin: "where it came from",
  },
};

function title(k: string, sec?: string) {
  return (sec && SECTION_LABELS[sec]?.[k]) ?? LABELS[k] ?? k.replace(/_/g, " ");
}

/// The model emits keys in whatever order it likes — one run put "beachhead" above
/// the evidence it was drawn from. These are the reading orders from each section's
/// prompt. Per section rather than global, because the same field belongs in
/// different places: a problem statement's evidence sits mid-section, a persona's
/// comes last. Unlisted fields sort to the end rather than being dropped.
const ORDERS: Record<string, string[]> = {
  problem_statement: ["statement", "who_has_it", "why_it_persists", "evidence", "severity"],
  persona: ["label", "who_they_are", "current_workflow", "already_pays_for", "switch_triggers", "not_for", "evidence"],
  market_research: ["demand_signals", "size_estimate", "size_basis", "segments", "trend", "where_they_gather", "beachhead"],
  competitors: ["direct", "indirect", "crowding", "wedge", "hardest_to_beat"],
  pricing: ["model", "anchors", "recommendation", "reasoning", "willingness_signals", "what_is_free", "risks"],
  mvp_scope: ["scope_verdict", "features", "cut_features", "missing"],
  // Reading order is the argument's order: the belief, the case against it, the
  // test that settles it, the alternative, then the verdict. Verdict last on
  // purpose — a verdict read before its reasoning is just an opinion.
  case_against: [
    "load_bearing",
    "why_it_might_be_false",
    "kill_test",
    "already_exists",
    "verdict",
    "verdict_because",
    "if_you_proceed",
  ],
  feature_breakdown: ["build_order", "features"],
  ui_kit: ["design_language", "stack_note", "widgets"],
  tech_architecture: ["shape", "stack", "data_model", "integrations", "build_risks", "skip_for_now"],
  compliance: [
    "exposure",
    "assessment",
    "obligations",
    "not_applicable",
    "data_handling",
    "before_launch",
    "professional_advice",
  ],
  financial_model: [
    "budget_fit",
    "costs_to_build",
    "costs_to_run",
    "unit_economics",
    "breakeven",
    "scenarios",
    "biggest_cost_risk",
  ],
  launch_strategy: [
    "primary_channel",
    "why_this_one",
    "where_they_are",
    "first_100",
    "channels_considered",
    "cold_start",
    "what_wont_work",
  ],
  validation_plan: [
    "riskiest_assumption",
    "tests",
    "order",
    "before_writing_code",
    "unknowns_covered",
    "false_positives",
  ],
  name_positioning: [
    "category",
    "positioning_statement",
    "one_liner",
    "elevator",
    "names",
    "against",
    "words_to_avoid",
  ],
  risks: ["most_likely_to_kill_it", "ranked", "overrated", "kill_criteria"],
  build_prompt: [
    "start",
    "context",
    "milestones",
    "do_not_build",
    "stack",
    "data_model",
    "file_layout",
    "conventions",
    "assumptions_baked_in",
  ],
};

/// Same problem one level down: the sub-fields inside a card or evidence row. One
/// flat list shared by every row shape — the shapes don't overlap enough to need one
/// each, and anything unlisted ties at the end, where a stable sort leaves it in the
/// model's own order. Without this a launch step rendered its "STEP 1" underneath its
/// "STOP IF", because the model emitted `step` last.
const ROW_ORDER = [
  "what_it_is",
  "strength",
  "weakness",
  "what_happens_there",
  "reachable_how",
  "step",
  "target",
  "effort",
  "kill_signal",
  "assumption",
  "cost",
  "how_long",
  "pass_looks_like",
  "fail_looks_like",
  "decide",
  "kind",
  "why",
  "risk",
  "check",
  "their_position",
  "your_contrast",
  "likelihood",
  "origin",
  "early_warning",
  "de_risk",
  "tested_by",
  "why_not",
];
/// Nested single objects get their own order rather than sharing ROW_ORDER.
/// `cost` and `how_long` already sit mid-list there, after a validation test's
/// target and kill signal, and hoisting them for the kill test would quietly
/// reorder every validation row too — one list cannot hold two orders.
const NESTED_ORDER = ["test", "how_long", "cost", "stop_if", "proceed_if"];
function nestedRank(k: string) {
  const i = NESTED_ORDER.indexOf(k);
  return i === -1 ? NESTED_ORDER.length : i;
}

function rowRank(k: string) {
  const i = ROW_ORDER.indexOf(k);
  return i === -1 ? ROW_ORDER.length : i;
}

/// Fields another component renders, so this one must not.
///
/// MVP Scope's `missing` list is not a finding to read — it is a decision to make,
/// and the adoption panel below the section renders it with the tick boxes that make
/// it one. Shown here too it appeared twice on the same screen, the read-only copy
/// first, which reads as the real one. Its `strength` also inherited the global
/// "does well" label meant for a different section — the same trap as the
/// UNCITED_SECTIONS copy fix, one level down: a generic label has to be re-checked
/// against every section that starts using the key.
const OWNED_ELSEWHERE: Record<string, string[]> = {
  mvp_scope: ["missing"],
};

function fieldRank(sectionKey: string, k: string) {
  const order = ORDERS[sectionKey];
  if (!order) return 0; // unknown section: leave the model's own order alone
  const i = order.indexOf(k);
  return i === -1 ? order.length : i;
}

function Hostname({ url }: { url: string }) {
  let host = url;
  try {
    host = new URL(url).hostname.replace(/^www\./, "");
  } catch {
    /* leave as-is */
  }
  return (
    <a
      href={url}
      target="_blank"
      rel="noreferrer"
      className="font-mono text-[10px] text-[var(--info)] underline decoration-dotted underline-offset-2"
    >
      {host}
    </a>
  );
}

function isEvidenceList(v: unknown): v is Record<string, unknown>[] {
  return Array.isArray(v) && v.length > 0 && typeof v[0] === "object" && v[0] !== null && "support" in v[0]!;
}

/// Objects without a `support` key aren't evidence — they're structure, like a
/// feature with its states and acceptance criteria. Rendered as cards rather than
/// JSON.stringify'd into a bullet.
function isCardList(v: unknown): v is Record<string, unknown>[] {
  return (
    Array.isArray(v) && v.length > 0 && typeof v[0] === "object" && v[0] !== null && !("support" in v[0]!) && !("variants" in v[0]!)
  );
}

/* ------------------------------------------------------------------ *
 * The honesty meter.
 *
 * Every claim in this blueprint already carries where it came from —
 * cited from the corpus, reasoned by the model, or metered from Naksha's
 * own usage — and until now that lived only inside each section. It is
 * the one thing about this product a competitor cannot show without
 * rebuilding their pipeline, so it belongs where a reader sees it first.
 *
 * Which sections count is derived, not listed. A section is included only
 * if it actually makes provenance-marked claims: the Prompt to Build and
 * the Case Against compile judgements from sections that already did the
 * citing, and counting their rows as "0 from research" would report a
 * design as a shortfall — the same mistake the per-section tally already
 * had to fix once.
 * ------------------------------------------------------------------ */

export type Honesty = {
  cited: number;
  reasoned: number;
  measured: number;
  /** Things the blueprint says it could not establish. Counted alongside the
   *  claims rather than hidden: an admitted unknown is a kind of answer, and a
   *  meter that ignored them would flatter every thin corpus. */
  open: number;
  total: number;
  /** Sections that make claims at all — the denominator's real scope. */
  sections: number;
};

const EMPTY_HONESTY: Honesty = { cited: 0, reasoned: 0, measured: 0, open: 0, total: 0, sections: 0 };

export function honestyOf(rows: ViewableSection[]): Honesty {
  const out = { ...EMPTY_HONESTY };

  for (const row of rows) {
    // A failed section makes no claims. A section with no status at all is a
    // public shared one, which the backend only ever emits for a finished
    // blueprint — so absent means done, not unknown.
    if (row.status && row.status !== "done") continue;
    const { gaps, ...rest } = row.content;
    const entries = Object.entries(rest).filter(([k]) => !(OWNED_ELSEWHERE[row.key] ?? []).includes(k));
    const claims = entries
      .filter(([, v]) => isEvidenceList(v) || isCardList(v))
      .flatMap(([, v]) => v as Record<string, unknown>[]);

    const cited = claims.filter((e) => e.support === "corpus" || e.confidence === "cited").length;
    // Compliance rates obligations `cited | general | verify` instead of
    // `corpus | assumption`, and Name & Positioning uses the same axis. Counting
    // only `support` dropped three claim-making sections out of the meter
    // entirely — including their gaps — and quietly under-reported the blueprint.
    // "general" is the model's own knowledge of the law and "verify" is nobody's
    // yet: neither came from the corpus, so both belong with reasoning.
    const reasoned = claims.filter(
      (e) => e.support === "assumption" || e.confidence === "general" || e.confidence === "verify",
    ).length;
    const measured = claims.filter((e) => e.support === "measured").length;

    // A section with no marked claims is not making any — skip it whole, gaps
    // included, since its "gaps" mean something else entirely.
    if (cited + reasoned + measured === 0) continue;

    out.cited += cited;
    out.reasoned += reasoned;
    out.measured += measured;
    out.open += Array.isArray(gaps) ? gaps.length : 0;
    out.sections += 1;
  }

  out.total = out.cited + out.reasoned + out.measured + out.open;
  return out;
}

export function pct(n: number, total: number): number {
  return total === 0 ? 0 : Math.round((n / total) * 100);
}

/** One line saying how much of this blueprint is evidence and how much is
 *  reasoning.
 *
 *  Not a score, and deliberately not framed as one — a high cited share on a
 *  well-documented market is easy, and a low one on a niche nobody has written
 *  about is honest rather than bad. It is a disclosure.
 *
 *  Lives here rather than in `blueprint.tsx` because the public shared page
 *  carries the same meter, and `blueprint.tsx` is a hosted, skip-worktree'd
 *  file a self-hoster's checkout may not match. Beside `honestyOf` and `pct`,
 *  which it already consumes. */
export function Meter({ h }: { h: Honesty }) {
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

const VERDICT_COLOR: Record<string, string> = {
  confirmed: "var(--ok)",
  contradicted: "var(--bad)",
  unsupported: "var(--warn)",
  still_cut: "var(--muted)",
  reconsider: "var(--bad)",
  // the case against's own verdict. "build" is green because the evidence carried
  // it, not as congratulation, and test_first is amber because it is a genuine
  // instruction to stop and go find out.
  build: "var(--ok)",
  test_first: "var(--warn)",
  // compliance exposure, and the confidence attached to each obligation. "verify"
  // is deliberately the same amber as an assumption: it means nobody has checked it.
  significant: "var(--bad)",
  moderate: "var(--warn)",
  minimal: "var(--ok)",
  cited: "var(--ok)",
  general: "var(--muted)",
  verify: "var(--warn)",
  // launch strategy: which channel to actually spend the first month on.
  primary: "var(--ok)",
  later: "var(--muted)",
  rejected: "var(--bad)",
  // risks: severity. Ranking is the whole value of that section, so the rating has
  // to be readable at a glance rather than buried in a detail line.
  critical: "var(--bad)",
  serious: "var(--warn)",
  survivable: "var(--muted)",
};

function Verdict({ v }: { v: string }) {
  return (
    <span className="badge" style={{ color: VERDICT_COLOR[v] ?? "var(--muted)" }}>
      {v.replace(/_/g, " ")}
    </span>
  );
}

/// A structural card: headline, then each remaining field as a labelled line or list.
function Card({ e, sec }: { e: Record<string, unknown>; sec?: string }) {
  // Row shapes differ per section and the headline is whichever field names the
  // thing: a competitor has `name`, a validation test has `test`, a launch step has
  // `action`, an overrated risk has `risk`. Order matters — `names` rows carry both
  // `name` and `risk`, and the name is the headline there.
  const headKey = [
    "name",
    "label",
    "text",
    "item",
    "entity",
    "area",
    "layer",
    "goal",
    "test",
    "action",
    "channel",
    "competitor",
    "unknown",
    "place",
    "risk",
  ].find((k) => typeof e[k] === "string");
  // A compliance obligation carries `confidence` where a scope feature carries
  // `verdict` and a ranked risk carries `severity` — all three are the one-word
  // judgement that belongs beside the headline.
  const badge = [e.verdict, e.confidence, e.severity].find((x) => typeof x === "string") as
    | string
    | undefined;
  const urls = (e.urls as string[]) ?? [];
  const rest = Object.entries(e)
    .filter(
      ([k]) => k !== headKey && k !== "verdict" && k !== "confidence" && k !== "severity" && k !== "urls",
    )
    .sort(([a], [b]) => rowRank(a) - rowRank(b));
  return (
    <div className="card">
      {headKey && (
        <div className="brief mb-2 text-[1.02rem] leading-snug">
          {e[headKey] as string}
          {badge && <Verdict v={badge} />}
        </div>
      )}
      {rest.map(([k, val]) => (
        <div key={k} className="mb-2.5 last:mb-0">
          <div className="field-label">{title(k, sec)}</div>
          {/* A launch step's `step` is a number, not a string — dropping it left the
              ordinal blank on an ordered list. */}
          {(typeof val === "string" || typeof val === "number") && (
            <div className="prose-serif text-[0.97rem]">{val}</div>
          )}
          {Array.isArray(val) && (
            <ul className="prose-serif ml-4 list-disc text-[0.97rem]">
              {val.map((x, i) => (
                <li key={i}>{typeof x === "string" ? x : JSON.stringify(x)}</li>
              ))}
            </ul>
          )}
        </div>
      ))}
      {urls.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-3">
          {urls.map((u) => (
            <Hostname key={u} url={u} />
          ))}
        </div>
      )}
    </div>
  );
}

/// The position the kit commits to, before any markup. Rendered as the decision it
/// is — name, the reason, what it refuses — with the palette shown as actual colour
/// rather than a list of hex strings nobody can read. This block is what makes the
/// widgets below legible as one product instead of four unrelated demos.
function DesignLanguage({ d }: { d: Record<string, unknown> }) {
  const palette = Array.isArray(d.palette) ? (d.palette as Record<string, string>[]) : [];
  const type = (d.type ?? null) as Record<string, string> | null;
  const lines: [string, unknown][] = [
    ["motif", d.motif],
    ["edges", d.radius_and_edges],
  ];
  return (
    <div className="card">
      {typeof d.name === "string" && (
        <div className="brief mb-1.5 text-[1.08rem] leading-snug">{d.name}</div>
      )}
      {typeof d.rationale === "string" && <div className="prose-serif mb-3">{d.rationale}</div>}

      {palette.length > 0 && (
        <div className="mb-3 flex flex-wrap gap-3">
          {palette.map((p, i) => (
            <div key={i} className="min-w-[7.5rem]" title={p.role}>
              <div
                className="mb-1 h-8 w-full border border-[var(--rule)]"
                style={{ background: p.value }}
              />
              <div className="stamp normal-case tracking-normal">{p.value}</div>
              {/* A custom-property name is a code identifier — uppercasing it the way
                  the stamp normally does turns it into something you cannot paste. */}
              <div className="stamp normal-case tracking-normal text-[0.62rem]">{p.token}</div>
            </div>
          ))}
        </div>
      )}

      {type && (
        <div className="mb-2.5">
          <div className="field-label">type</div>
          <div className="prose-serif text-[0.97rem]">
            {[type.family, type.scale].filter(Boolean).join(" · ")}
            {type.why ? ` — ${type.why}` : ""}
          </div>
        </div>
      )}

      {lines.map(([label, val]) =>
        typeof val === "string" ? (
          <div key={label} className="mb-2.5">
            <div className="field-label">{label}</div>
            <div className="prose-serif text-[0.97rem]">{val}</div>
          </div>
        ) : null,
      )}

      {/* What it refuses is the half of a design position that is usually missing,
          so it gets the accent rather than being buried as one more labelled line. */}
      {typeof d.rejected === "string" && (
        <div className="mt-3 border-l-2 border-[var(--oxide)] pl-3">
          <div className="field-label">deliberately not doing</div>
          <div className="prose-serif text-[0.97rem]">{d.rejected}</div>
        </div>
      )}
    </div>
  );
}

/// UI Kit widgets: the generated markup is rendered in a fully sandboxed iframe —
/// no scripts, no same-origin, no network — because it is model-written HTML. The
/// code sits behind a toggle so the page stays readable, and is what you paste.
function Widget({ w }: { w: Record<string, unknown> }) {
  const variants = (w.variants as { label: string; html: string }[]) ?? [];
  const [active, setActive] = useState(0);
  const [showCode, setShowCode] = useState(false);
  const v = variants[active];
  if (!v) return null;

  return (
    <div className="mb-6 border border-[var(--rule)]">
      <div className="border-b border-[var(--rule-soft)] px-3 py-2.5">
        <div className="brief text-[1.02rem]">{w.name as string}</div>
        <div className="stamp mt-0.5">
          {w.screen as string} — {w.purpose as string}
        </div>
        {/* The layout decision and its reason. Without it a widget is just a picture;
            with it the founder can disagree with the thinking rather than the pixels. */}
        {typeof w.why === "string" && (
          <div className="prose-serif mt-1.5 text-[0.95rem]">{w.why}</div>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-2 px-3 py-2">
        {variants.map((x, i) => (
          <button
            key={i}
            onClick={() => setActive(i)}
            className="stamp border px-2 py-1 transition-colors"
            style={{
              borderColor: i === active ? "var(--ink)" : "var(--rule)",
              background: i === active ? "var(--ink)" : "transparent",
              color: i === active ? "var(--sheet)" : "var(--muted)",
            }}
          >
            {x.label}
          </button>
        ))}
        <button
          onClick={() => setShowCode((s) => !s)}
          className="stamp ml-auto border border-[var(--rule)] px-2 py-1 hover:text-[var(--oxide)]"
        >
          {showCode ? "preview" : "code"}
        </button>
      </div>

      {showCode ? (
        <pre className="paste max-h-[28rem] border-0 border-t border-[var(--rule-soft)]">{v.html}</pre>
      ) : (
        <iframe
          // sandbox="" is the whole security story: model-generated markup runs with
          // no scripts, no same-origin access and no network.
          sandbox=""
          // Only margin and breathing room are imposed. The fragment is instructed to
          // own its canvas — background, colour and font — and forcing white here
          // silently overrode any kit that committed to a warm or dark ground, which
          // is most of what "take a design position" is supposed to produce.
          srcDoc={`<style>html{background:#fff}body{margin:0;padding:16px}</style>${v.html}`}
          title={`${w.name as string} — ${v.label}`}
          className="block w-full border-0 border-t border-[var(--rule-soft)]"
          style={{ height: 440 }}
        />
      )}

      {typeof w.notes === "string" && (
        <div className="border-t border-[var(--rule-soft)] px-3 py-2 text-[0.85rem] leading-relaxed text-[var(--ink-soft)]">
          <b className="text-[var(--warn)]">what is faked: </b>
          {w.notes}
        </div>
      )}
    </div>
  );
}

/// The opening order from the Prompt to Build — the one field in the blueprint that
/// is not meant to be read so much as pasted. So it renders as what it is: fixed
/// width, newlines preserved, and a button that puts it on the clipboard. Wrapping it
/// in the usual prose paragraph would collapse the line breaks the prompt is
/// explicitly instructed to produce, and those breaks are what stop an agent skimming
/// five instructions as one sentence.
function PasteBlock({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="border border-[var(--ink)]">
      <div className="flex items-center gap-3 border-b border-[var(--rule)] px-3 py-2">
        <span className="stamp">your first message to the coding agent</span>
        <button
          onClick={() => {
            navigator.clipboard.writeText(text).then(
              () => {
                setCopied(true);
                setTimeout(() => setCopied(false), 1600);
              },
              () => setCopied(false),
            );
          }}
          className="stamp ml-auto border px-2.5 py-1 transition-colors"
          style={{
            borderColor: copied ? "var(--ok)" : "var(--rule)",
            color: copied ? "var(--ok)" : "var(--muted)",
          }}
        >
          {copied ? "copied" : "copy"}
        </button>
      </div>
      <pre className="paste max-h-none border-0">{text}</pre>
    </div>
  );
}

function Field({ k, v, sec }: { k: string; v: unknown; sec?: string }) {
  if (v === null || v === undefined || (Array.isArray(v) && v.length === 0)) return null;

  if (k === "design_language" && v && typeof v === "object" && !Array.isArray(v)) {
    return (
      <div className="mb-7">
        <div className="field-label mb-1.5">{title(k, sec)}</div>
        <DesignLanguage d={v as Record<string, unknown>} />
      </div>
    );
  }

  if (k === "start" && typeof v === "string") {
    return (
      <div className="mb-7">
        <div className="field-label mb-2">{title(k, sec)}</div>
        <PasteBlock text={v} />
      </div>
    );
  }

  /* A single nested object — the Case Against's kill test is the first one in the
     blueprint. Every other section either states a value or lists rows, so an
     object here matched no branch and rendered as a heading with nothing under
     it: the most important field in the section, silently invisible. Rendered as
     one card of labelled rows, with the two thresholds set apart, since the whole
     point of that pair is that you can tell them apart at a glance. */
  if (v && typeof v === "object" && !Array.isArray(v)) {
    const o = v as Record<string, unknown>;
    const outcomes = ["stop_if", "proceed_if"];
    return (
      <div className="mb-7">
        <div className="field-label mb-1.5">{title(k, sec)}</div>
        <div className="card">
          {Object.entries(o)
            .filter(([, val]) => typeof val === "string" && val)
            .sort(([a], [b]) => nestedRank(a) - nestedRank(b))
            .map(([kk, val]) => (
              <div key={kk} className="mb-2.5 last:mb-0">
                <span
                  className="stamp"
                  style={outcomes.includes(kk) ? { color: kk === "stop_if" ? "var(--bad)" : "var(--ok)" } : undefined}
                >
                  {title(kk, sec)}
                </span>
                <div className="prose-serif mt-0.5 text-[0.98rem]">{val as string}</div>
              </div>
            ))}
        </div>
      </div>
    );
  }

  return (
    <div className="mb-7">
      <div className="field-label mb-1.5">{title(k, sec)}</div>

      {/* A one-word rating renders as a rating, not as a one-word paragraph. */}
      {typeof v === "string" &&
        (k === "exposure" || k === "verdict" ? (
          <div className="-ml-2">
            <Verdict v={v} />
          </div>
        ) : (
          <div className="prose-serif">{v}</div>
        ))}

      {isEvidenceList(v) && (
        <div>
          {v.map((e, i) => {
            const corpus = e.support === "corpus";
            // A third provenance: metered from Naksha's own llm_calls rather than
            // read in the corpus or reasoned out. It is stronger than either, and
            // conflating it with "corpus" would claim a source that doesn't exist.
            const measured = e.support === "measured";
            // Rows are shaped per section: a demand signal has `text`, a competitor has
            // `name` + `weakness`, a price anchor has `item` + `price`. Take whichever
            // headline exists and render every other string field beneath it, so a new
            // section shape needs no change here.
            const headKey = ["text", "name", "item", "place"].find((k) => typeof e[k] === "string");
            const text = headKey ? (e[headKey] as string) : "";
            const price = e.price as string | undefined;
            const urls = (e.urls as string[]) ?? [];
            const detail = Object.entries(e)
              .filter(
                ([k, val]) =>
                  typeof val === "string" &&
                  k !== headKey &&
                  k !== "support" &&
                  k !== "price" &&
                  k !== "verdict" &&
                  k !== "severity",
              )
              .sort(([a], [b]) => nestedRank(a) - nestedRank(b));
            // Where a row carries a verdict, the verdict IS the signal and the
            // corpus/assumption banner actively misleads — "FROM RESEARCH" sitting
            // above "UNSUPPORTED" reads as a contradiction. `support` there describes
            // where the note came from, not what the verdict is.
            const verdict = typeof e.verdict === "string" ? e.verdict : null;
            // A ranked risk carries BOTH: `severity` is the rating, and the
            // corpus/assumption banner still says where the risk came from. Unlike a
            // verdict, severity does not replace the provenance — most risks are
            // reasoning, and that is worth seeing next to how bad they would be.
            const badge = verdict ?? (typeof e.severity === "string" ? e.severity : null);
            // The provenance mark is a single letter in the margin rather than a
            // banner over every row: seventeen sections of "FROM RESEARCH" is noise,
            // and the colour already carries the meaning.
            const kind = verdict ? "verdict" : measured ? "measured" : corpus ? "corpus" : "assumption";
            return (
              <div
                key={i}
                className="ev"
                data-kind={kind}
                style={verdict ? { borderLeftColor: VERDICT_COLOR[verdict] ?? "var(--muted)" } : undefined}
              >
                <div className="prose-serif text-[1rem] text-[var(--ink)]">
                  {text}
                  {price ? ` — ${price}` : ""}
                  {badge && <Verdict v={badge} />}
                  {!verdict && (
                    <span
                      className="stamp ml-2 align-[2px]"
                      style={{
                        color: measured ? "var(--info)" : corpus ? "var(--ok)" : "var(--warn)",
                      }}
                      title={
                        measured
                          ? "metered from real calls"
                          : corpus
                            ? "cited from the research"
                            : "reasoned, not found in the research"
                      }
                    >
                      {measured ? "measured" : corpus ? "cited" : "reasoned"}
                    </span>
                  )}
                </div>
                {detail.map(([dk, dv]) => (
                  <div key={dk} className="prose-serif text-[0.95rem]">
                    <span className="stamp">{title(dk, sec)} </span>
                    {dv as string}
                  </div>
                ))}
                {urls.length > 0 && (
                  <div className="mt-1 flex flex-wrap gap-3">
                    {urls.map((u) => (
                      <Hostname key={u} url={u} />
                    ))}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      {k === "widgets" && Array.isArray(v) && (
        <div>
          {(v as Record<string, unknown>[]).map((w, i) => (
            <Widget key={i} w={w} />
          ))}
        </div>
      )}

      {k !== "widgets" && isCardList(v) && (
        <div>
          {v.map((e, i) => (
            <Card key={i} e={e} sec={sec} />
          ))}
        </div>
      )}

      {k !== "widgets" && !isEvidenceList(v) && !isCardList(v) && Array.isArray(v) && (
        <ul className="prose-serif ml-4 list-disc">
          {v.map((item, i) => (
            <li key={i}>{typeof item === "string" ? item : JSON.stringify(item)}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function SectionView({ row }: { row: ViewableSection }) {
  if (row.status === "failed") {
    return (
      <div className="border border-[var(--bad)] bg-[var(--bad-wash)] p-4">
        <div className="brief text-[1.05rem] text-[var(--bad)]">This section failed to generate.</div>
        <div className="stamp mt-1.5 normal-case tracking-normal">{row.error}</div>
      </div>
    );
  }

  const { gaps, ...rest } = row.content;
  const entries = Object.entries(rest)
    .filter(([k]) => !(OWNED_ELSEWHERE[row.key] ?? []).includes(k))
    .sort(([a], [b]) => fieldRank(row.key, a) - fieldRank(row.key, b));
  // Compliance rates each obligation with `confidence` rather than `support`,
  // because "cited" and "I am confident this is general law" are different claims.
  // Both count toward the same tally so the header does not read "0 from research"
  // above a section full of cited obligations.
  const rows = entries
    .filter(([, v]) => isEvidenceList(v) || isCardList(v))
    .flatMap(([, v]) => v as Record<string, unknown>[]);
  const corpusCount = rows.filter((e) => e.support === "corpus" || e.confidence === "cited").length;
  const assumeCount = rows.filter((e) => e.support === "assumption").length;
  const measuredCount = rows.filter((e) => e.support === "measured").length;
  const verifyCount = rows.filter((e) => e.confidence === "verify").length;

  return (
    <div>
      {/* Only sections that make claims get a provenance tally. The Prompt to Build
          has plenty of rows — milestones, stack, data model — but not one of them
          carries `support`, because it compiles sections that already did the
          citing. "0 from research" over it would read as a shortfall rather than as
          the design. */}
      <div className="stamp mb-6 flex flex-wrap gap-x-5 gap-y-1">
        {typeof row.revision === "number" && <span>rev {row.revision}</span>}
        {rows.some((e) => "support" in e || "confidence" in e) && (
          <span style={{ color: "var(--ok)" }}>{corpusCount} cited</span>
        )}
        {assumeCount > 0 && (
          <span style={{ color: "var(--warn)" }}>
            {assumeCount} reasoned
          </span>
        )}
        {measuredCount > 0 && <span style={{ color: "var(--info)" }}>{measuredCount} measured</span>}
        {verifyCount > 0 && <span style={{ color: "var(--warn)" }}>{verifyCount} to verify</span>}
        {Array.isArray(gaps) && gaps.length > 0 && (
          <span style={{ color: "var(--bad)" }}>
            {gaps.length} open question{gaps.length === 1 ? "" : "s"}
          </span>
        )}
      </div>

      {entries.map(([k, v]) => (
        <Field key={k} k={k} v={v} sec={row.key} />
      ))}

      {Array.isArray(gaps) && gaps.length > 0 && (
        <div className="mt-8 border-l-2 border-[var(--bad)] bg-[var(--bad-wash)] px-4 py-3.5">
          <div className="field-label mb-2" style={{ color: "var(--bad)" }}>
            {title("gaps", row.key)}
          </div>
          <ul className="prose-serif ml-4 list-disc">
            {(gaps as string[]).map((g, i) => (
              <li key={i}>{g}</li>
            ))}
          </ul>
          <div className="stamp mt-3 normal-case tracking-normal">
            {GAPS_CAPTION[row.key] ?? "The honest holes — the cheapest things to go and check yourself."}
          </div>
        </div>
      )}
    </div>
  );
}
