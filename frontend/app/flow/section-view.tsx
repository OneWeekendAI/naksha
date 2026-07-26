"use client";

import { useState } from "react";
import type { SectionRow } from "@/lib/api";

/* ------------------------------------------------------------------ *
 * Renders a written section generically from its JSON, so adding a new
 * section to the backend catalogue needs no change here.
 *
 * The only shape it knows about:
 *  - string            → paragraph
 *  - string[]          → bullets
 *  - object[] with `support` → evidence rows (corpus vs assumption)
 *  - "gaps"            → pulled out and shown last, deliberately prominent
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
  // feature breakdown
  behaviour: "what it does",
  states: "states",
  edge_cases: "edge cases",
  acceptance_criteria: "acceptance criteria",
  out_of_scope: "explicitly not included",
  build_order: "Build in this order",
  // ui kit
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
  action: "do this",
  target: "gets you to",
  effort: "effort",
  kill_signal: "stop if",
  channel: "channel",
  // validation plan
  riskiest_assumption: "The belief this all rests on",
  tests: "Cheap tests that could kill it",
  order: "Which to run first",
  before_writing_code: "Testable with no code at all",
  unknowns_covered: "Every open question, and what tests it",
  false_positives: "How these tests could tell you yes when the answer is no",
  assumption: "attacks the belief that",
  cost: "costs",
  how_long: "time to an answer",
  pass_looks_like: "build if",
  fail_looks_like: "stop if",
  decide: "on a fail, you",
  unknown: "open question",
  tested_by: "tested by",
  // name & positioning
  category: "The shelf a buyer looks on",
  positioning_statement: "Positioning",
  one_liner: "Say this out loud",
  elevator: "For the landing page",
  names: "Candidate names",
  against: "How this reads against the real competitors",
  words_to_avoid: "Words that make you invisible",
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
const SECTION_LABELS: Record<string, Record<string, string>> = {
  build_prompt: {
    gaps: "What the agent will have to decide for itself",
    note: "using it",
    why: "why not",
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
  feature_breakdown: ["build_order", "features"],
  ui_kit: ["stack_note", "widgets"],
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
function rowRank(k: string) {
  const i = ROW_ORDER.indexOf(k);
  return i === -1 ? ROW_ORDER.length : i;
}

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
      style={{ color: "#0645ad", textDecoration: "none", fontSize: 11 }}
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

const VERDICT_COLOR: Record<string, string> = {
  confirmed: "#060",
  contradicted: "#a00",
  unsupported: "#a60",
  still_cut: "#666",
  reconsider: "#a00",
  // compliance exposure, and the confidence attached to each obligation. "verify"
  // is deliberately the same amber as an assumption: it means nobody has checked it.
  significant: "#a00",
  moderate: "#a60",
  minimal: "#060",
  cited: "#060",
  general: "#666",
  verify: "#a60",
  // launch strategy: which channel to actually spend the first month on.
  primary: "#060",
  later: "#666",
  rejected: "#a00",
  // risks: severity. Ranking is the whole value of that section, so the rating has
  // to be readable at a glance rather than buried in a detail line.
  critical: "#a00",
  serious: "#a60",
  survivable: "#666",
};

function Verdict({ v }: { v: string }) {
  return (
    <span
      style={{
        fontSize: 10,
        fontWeight: 700,
        color: VERDICT_COLOR[v] ?? "#666",
        border: `1px solid ${VERDICT_COLOR[v] ?? "#666"}`,
        padding: "1px 5px",
        marginLeft: 8,
        whiteSpace: "nowrap",
      }}
    >
      {v.replace(/_/g, " ").toUpperCase()}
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
    <div style={{ border: "1px solid #e2e2e2", padding: "10px 12px", marginBottom: 10 }}>
      {headKey && (
        <div style={{ fontWeight: 700, lineHeight: 1.6, marginBottom: 6 }}>
          {e[headKey] as string}
          {badge && <Verdict v={badge} />}
        </div>
      )}
      {rest.map(([k, val]) => (
        <div key={k} style={{ marginBottom: 8 }}>
          <div style={{ fontSize: 10, fontWeight: 700, color: "#888", letterSpacing: 0.3 }}>
            {title(k, sec).toUpperCase()}
          </div>
          {/* A launch step's `step` is a number, not a string — dropping it left the
              ordinal blank on an ordered list. */}
          {(typeof val === "string" || typeof val === "number") && (
            <div style={{ lineHeight: 1.7, fontSize: 13 }}>{val}</div>
          )}
          {Array.isArray(val) && (
            <ul style={{ paddingLeft: 18, margin: "2px 0 0", lineHeight: 1.7, fontSize: 13 }}>
              {val.map((x, i) => (
                <li key={i}>{typeof x === "string" ? x : JSON.stringify(x)}</li>
              ))}
            </ul>
          )}
        </div>
      ))}
      {urls.length > 0 && (
        <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
          {urls.map((u) => (
            <Hostname key={u} url={u} />
          ))}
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
    <div style={{ border: "1px solid #ddd", marginBottom: 22 }}>
      <div style={{ borderBottom: "1px solid #eee", padding: "8px 10px", background: "#fafafa" }}>
        <div style={{ fontWeight: 700 }}>{w.name as string}</div>
        <div style={{ fontSize: 12, color: "#666", marginTop: 2 }}>
          {w.screen as string} — {w.purpose as string}
        </div>
      </div>

      <div style={{ display: "flex", gap: 6, padding: "8px 10px", flexWrap: "wrap", alignItems: "center" }}>
        {variants.map((x, i) => (
          <button
            key={i}
            onClick={() => setActive(i)}
            style={{
              fontFamily: "inherit",
              fontSize: 11,
              padding: "3px 9px",
              border: "1px solid #999",
              background: i === active ? "#333" : "#fff",
              color: i === active ? "#fff" : "#333",
              cursor: "pointer",
            }}
          >
            {x.label}
          </button>
        ))}
        <button
          onClick={() => setShowCode((s) => !s)}
          style={{
            fontFamily: "inherit",
            fontSize: 11,
            padding: "3px 9px",
            border: "1px solid #999",
            background: "#fff",
            cursor: "pointer",
            marginLeft: "auto",
          }}
        >
          {showCode ? "show preview" : "show code"}
        </button>
      </div>

      {showCode ? (
        <pre
          style={{
            margin: 0,
            padding: 12,
            background: "#f7f7f7",
            borderTop: "1px solid #eee",
            fontSize: 11,
            lineHeight: 1.6,
            overflowX: "auto",
            maxHeight: 460,
          }}
        >
          {v.html}
        </pre>
      ) : (
        <iframe
          // sandbox="" is the whole security story: model-generated markup runs with
          // no scripts, no same-origin access and no network.
          sandbox=""
          srcDoc={`<style>body{margin:0;padding:16px;background:#fff;font-family:system-ui,-apple-system,'Segoe UI',sans-serif}</style>${v.html}`}
          title={`${w.name as string} — ${v.label}`}
          style={{ width: "100%", height: 440, border: "none", borderTop: "1px solid #eee", display: "block" }}
        />
      )}

      {typeof w.notes === "string" && (
        <div style={{ borderTop: "1px solid #eee", padding: "8px 10px", fontSize: 12, color: "#555", lineHeight: 1.6 }}>
          <b style={{ color: "#a60" }}>what is faked: </b>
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
    <div style={{ border: "1px solid #333" }}>
      <div
        style={{
          display: "flex",
          alignItems: "center",
          gap: 10,
          padding: "6px 10px",
          borderBottom: "1px solid #eee",
          background: "#fafafa",
        }}
      >
        <span style={{ fontSize: 11, color: "#666" }}>
          your first message to the coding agent
        </span>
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
          style={{
            fontFamily: "inherit",
            fontSize: 11,
            padding: "3px 9px",
            border: "1px solid #999",
            background: copied ? "#333" : "#fff",
            color: copied ? "#fff" : "#333",
            cursor: "pointer",
            marginLeft: "auto",
          }}
        >
          {copied ? "copied" : "copy"}
        </button>
      </div>
      <pre
        style={{
          margin: 0,
          padding: 12,
          fontSize: 12.5,
          lineHeight: 1.7,
          whiteSpace: "pre-wrap",
          wordBreak: "break-word",
          fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
        }}
      >
        {text}
      </pre>
    </div>
  );
}

function Field({ k, v, sec }: { k: string; v: unknown; sec?: string }) {
  if (v === null || v === undefined || (Array.isArray(v) && v.length === 0)) return null;

  if (k === "start" && typeof v === "string") {
    return (
      <div style={{ marginBottom: 22 }}>
        <div style={{ fontSize: 11, fontWeight: 700, color: "#666", letterSpacing: 0.4, marginBottom: 6 }}>
          {title(k, sec).toUpperCase()}
        </div>
        <PasteBlock text={v} />
      </div>
    );
  }

  return (
    <div style={{ marginBottom: 22 }}>
      <div style={{ fontSize: 11, fontWeight: 700, color: "#666", letterSpacing: 0.4, marginBottom: 6 }}>
        {title(k, sec).toUpperCase()}
      </div>

      {/* A one-word rating renders as a rating, not as a one-word paragraph. */}
      {typeof v === "string" &&
        (k === "exposure" ? (
          <div>
            <span style={{ marginLeft: -8 }}>
              <Verdict v={v} />
            </span>
          </div>
        ) : (
          <div style={{ lineHeight: 1.75 }}>{v}</div>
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
              .sort(([a], [b]) => rowRank(a) - rowRank(b));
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
            const accent = verdict
              ? (VERDICT_COLOR[verdict] ?? "#666")
              : measured
                ? "#05a"
                : corpus
                  ? "#080"
                  : "#a60";
            return (
              <div
                key={i}
                style={{
                  borderLeft: `3px solid ${accent}`,
                  padding: "6px 0 6px 10px",
                  marginBottom: 8,
                  background: !verdict && !corpus && !measured ? "#fdfaf3" : "transparent",
                }}
              >
                <div
                  style={{
                    fontSize: 10,
                    fontWeight: 700,
                    color: measured ? "#05a" : corpus ? "#060" : "#a60",
                    display: verdict ? "none" : "block",
                  }}
                >
                  {measured
                    ? "MEASURED — metered from real calls, not researched"
                    : corpus
                      ? "FROM RESEARCH"
                      : "ASSUMPTION — not in the corpus"}
                </div>
                <div style={{ lineHeight: 1.7, fontWeight: detail.length > 0 ? 700 : 400 }}>
                  {text}
                  {price ? ` — ${price}` : ""}
                  {badge && <Verdict v={badge} />}
                </div>
                {detail.map(([dk, dv]) => (
                  <div key={dk} style={{ lineHeight: 1.7, fontSize: 13, marginTop: 2 }}>
                    <span style={{ color: "#888", fontSize: 11 }}>{title(dk, sec)}: </span>
                    {dv as string}
                  </div>
                ))}
                {urls.length > 0 && (
                  <div style={{ marginTop: 3, display: "flex", gap: 8, flexWrap: "wrap" }}>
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
        <ul style={{ paddingLeft: 18, margin: 0, lineHeight: 1.75 }}>
          {v.map((item, i) => (
            <li key={i}>{typeof item === "string" ? item : JSON.stringify(item)}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

export function SectionView({ row }: { row: SectionRow }) {
  if (row.status === "failed") {
    return (
      <div style={{ border: "1px solid #c00", background: "#fdf4f4", padding: 12, color: "#900" }}>
        <b>This section failed to generate.</b>
        <div style={{ marginTop: 6, fontSize: 12 }}>{row.error}</div>
      </div>
    );
  }

  const { gaps, ...rest } = row.content;
  const entries = Object.entries(rest).sort(
    ([a], [b]) => fieldRank(row.key, a) - fieldRank(row.key, b),
  );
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
      <div
        style={{
          border: "1px solid #ddd",
          background: "#fafafa",
          padding: "8px 10px",
          marginBottom: 20,
          fontSize: 12,
          display: "flex",
          gap: 16,
          flexWrap: "wrap",
        }}
      >
        <span>
          revision <b>{row.revision}</b>
        </span>
        {/* Only sections that make claims get a provenance tally. The Prompt to Build
            has plenty of rows — milestones, stack, data model — but not one of them
            carries `support`, because it compiles sections that already did the
            citing. "0 from research" over it would read as a shortfall rather than as
            the design. */}
        {rows.some((e) => "support" in e || "confidence" in e) && (
          <span style={{ color: "#060" }}>
            {corpusCount} from research
          </span>
        )}
        {assumeCount > 0 && <span style={{ color: "#a60" }}>{assumeCount} assumption{assumeCount === 1 ? "" : "s"}</span>}
        {measuredCount > 0 && <span style={{ color: "#05a" }}>{measuredCount} measured</span>}
        {verifyCount > 0 && (
          <span style={{ color: "#a60" }}>{verifyCount} to verify with a professional</span>
        )}
        {Array.isArray(gaps) && gaps.length > 0 && (
          <span style={{ color: "#a00" }}>{gaps.length} open question{gaps.length === 1 ? "" : "s"}</span>
        )}
      </div>

      {entries.map(([k, v]) => (
        <Field key={k} k={k} v={v} sec={row.key} />
      ))}

      {Array.isArray(gaps) && gaps.length > 0 && (
        <div style={{ border: "1px solid #caa", background: "#fdf8f4", padding: "12px 14px", marginTop: 26 }}>
          <div style={{ fontSize: 11, fontWeight: 700, color: "#a00", letterSpacing: 0.4, marginBottom: 8 }}>
            {title("gaps", row.key).toUpperCase()}
          </div>
          <ul style={{ paddingLeft: 18, margin: 0, lineHeight: 1.75 }}>
            {(gaps as string[]).map((g, i) => (
              <li key={i}>{g}</li>
            ))}
          </ul>
          <div style={{ fontSize: 11, color: "#755", marginTop: 8 }}>
            These are the honest holes. Treat them as the cheapest things to go and verify yourself.
          </div>
        </div>
      )}
    </div>
  );
}
