/* ------------------------------------------------------------------ *
 * The blueprint as a story: chapters, scenes, and the copy for each.
 *
 * Kept out of the component because it is writing, not logic, and it is
 * the part that gets edited most.
 *
 * Two rules hold this file together:
 *
 *  1. Nothing generic lives here. How the evidence was gathered, what a
 *     citation means, why a gap is better than a guess — those are true
 *     of all seventeen sections, so they are told once in the method
 *     chapter and never repeated per section.
 *  2. A scene line says what the section answers, in one line. The long
 *     account of how a section is kept honest goes in `making`, which is
 *     folded away: it is worth reading once, not seventeen times.
 * ------------------------------------------------------------------ */

export type Chapter = {
  id: string;
  /** Where you are in the story — shown small, above the title. */
  act: string;
  title: string;
  /** One sentence. This is what a reader skimming the rail actually reads. */
  premise: string;
  /** Section keys, in reading order. Empty for the two chapters that are
   *  not made of sections. */
  keys: string[];
  /** The backend phase whose gate closes this chapter, if it has one. */
  phase?: string;
  /** What to call this chapter in "Approve ___". Chapter titles are mostly
   *  noun phrases that slot straight in, but a title phrased as a question does
   *  not — "Approve should you build this at all" is not a sentence. */
  approveAs?: string;
};

export const CHAPTERS: Chapter[] = [
  {
    id: "plan",
    act: "Prologue",
    title: "The idea, as you locked it",
    premise:
      "Everything after this is written against one paragraph. If the paragraph is wrong, nothing downstream can be right — which is why it gets locked before a single search runs.",
    keys: [],
  },
  {
    id: "method",
    act: "Before Act I",
    title: "How any of this is known",
    premise:
      "Where the evidence came from, what the marks beside each claim mean, and the one place you got to argue with it.",
    keys: [],
  },
  {
    id: "foundation",
    act: "Act I",
    title: "Whose problem is this?",
    premise:
      "The problem, the one person who has it, and the short list of decisions every later section has to conform to.",
    keys: ["problem_statement", "persona", "decision_spine"],
    phase: "foundation",
  },
  {
    id: "market",
    act: "Act II",
    title: "Who is already there?",
    premise:
      "What the research can and cannot say about demand, who you would be up against, and what to charge.",
    keys: ["market_research", "competitors", "pricing"],
    phase: "market",
  },
  {
    id: "product",
    act: "Act III",
    title: "What exactly are you shipping?",
    premise:
      "Your own feature list, argued with — then specified tightly enough to build from, and drawn.",
    keys: ["mvp_scope", "feature_breakdown", "ui_kit"],
    phase: "product",
  },
  {
    id: "build",
    act: "Act IV",
    title: "How it gets built, and what it costs",
    premise:
      "A stack sized to your skill and your weekend, the law that genuinely applies to you, and arithmetic you can check.",
    keys: ["tech_architecture", "compliance", "financial_model"],
    phase: "build",
  },
  {
    id: "go_to_market",
    act: "Act V",
    title: "Getting it in front of people",
    premise:
      "One channel for the first month, cheap tests that could prove you wrong, what to call it, and what is most likely to end this.",
    keys: ["launch_strategy", "validation_plan", "name_positioning", "risks"],
    phase: "go_to_market",
  },
  {
    id: "verdict",
    act: "Act VI",
    title: "Should you build this at all?",
    premise:
      "Everything above helps you build it. This asks whether you should — and it is allowed to say no. It comes before the build order on purpose.",
    keys: ["case_against"],
    phase: "verdict",
    approveAs: "the case against",
  },
  {
    id: "handoff",
    act: "Finale",
    title: "The order you hand to the machine",
    premise:
      "Every section above, compiled into one message. The reader is not you — it is an agent opening an empty repo with no way to ask a follow-up.",
    keys: ["build_prompt"],
    phase: "handoff",
  },
];

/** One line per section: what it answers. Not how it was made. */
export const SCENE: Record<string, string> = {
  problem_statement: "The problem, and the evidence that it is real.",
  persona: "One person you are building for. Not three.",
  decision_spine: "The decisions every later section has to obey.",
  market_research: "Demand, size, and where the research had to admit it does not know.",
  competitors: "Who is already there, what they charge, and the gap they left.",
  pricing: "A price band to start from, anchored to real numbers.",
  mvp_scope: "Your locked feature list, with a verdict against every line.",
  feature_breakdown: "Each kept feature, specified tightly enough to build from.",
  ui_kit: "The screens — as markup you can paste, not a moodboard.",
  tech_architecture: "The stack, chosen for your skill level and your timeline.",
  compliance: "What law actually applies to you, and what does not.",
  financial_model: "What it costs to build, to run, and to break even.",
  launch_strategy: "The one channel to spend your first month on.",
  validation_plan: "Cheap tests that could kill the idea before you build it.",
  name_positioning: "What to call it, and what to position it against.",
  risks: "What is most likely to end this, ranked.",
  case_against: "The argument that you should not build this — and the cheapest way to settle it.",
  build_prompt: "The message you paste into a coding agent to start.",
};

/**
 * The long account, folded away. Every line here is specific to its own
 * section — the shared story about citations and gaps is deliberately absent,
 * because it belongs to the method chapter.
 */
export const MAKING: Record<string, string> = {
  problem_statement:
    "Reddit threads reach the corpus now, so real complaints exist — but answers still lean on blog 'cons' lists more than genuine user voice. Where the evidence is absent this section has to say so rather than assert the pain.",
  persona:
    "The weakest evidence type in the whole blueprint: personas really want interviews, and the corpus only has public writing. One persona rather than three, because hedging across segments turns everything downstream to mush.",
  decision_spine:
    "Not prose — an anti-drift device. Fourteen sections are written independently against it, so each field has to be decisive enough that two different writers would produce consistent work. Its non-goals field is what stops the launch chapter targeting agencies when your persona is a solo freelancer.",
  market_research:
    "The section most likely to be fabricated, so it is the one built to refuse. Market-size figures sit behind analyst paywalls the collector cannot reach. It shows its arithmetic in a separate field, so an invented multiplication has nowhere to hide — in testing it cited the real population numbers it found and then said plainly that the addressable subset is unknown.",
  competitors:
    "The best-supported section in the blueprint. 'Unknown' is required where the research found no price, because a guess here would poison Pricing, which reads its anchors from this section. An empty field is reported as a possible warning sign, not as an untapped market.",
  pricing:
    "What rivals charge is not what your user will pay, so the recommendation is marked as reasoning rather than a finding — you set the real price. It obeys the spine's business model: told one-time, it will not propose a subscription. Foreign anchors stay in their original currency instead of being silently converted.",
  mvp_scope:
    "It annotates, it never rewrites. Rewriting would silently undo choices you locked with no way to see which ones changed, so feature names must match your plan verbatim, nothing may be added or dropped, and new ideas can only appear under 'missing'. On a real project it returned the keep and cut lists identical — and two of the founder's own features came back contradicted.",
  feature_breakdown:
    "The section a coding agent leans on hardest, so vagueness here becomes wrong code later. Acceptance criteria have to be testable given/when/then statements; 'works well' is not one. Sized to your stated timeline, so a weekend build does not get twelve states per feature.",
  ui_kit:
    "Not a moodboard and not a reading list — it is code. Framework-free fragments with prefixed class names so two cannot collide, no JavaScript, no external assets, no images: a placeholder is a CSS box. Rendered here in a fully sandboxed frame because it is model-written markup, and each widget says plainly what is faked.",
  tech_architecture:
    "Scaled to the skill level, timeline and budget you gave in the form — 'can code a bit, one weekend, ₹0' gets a genuinely different architecture, not the same one with hedging. 'Industry standard' and 'scales well' are rejected as reasons, because a weekend project never reaches the scale they protect against.",
  compliance:
    "Conditional, never boilerplate: a minimal rating means an empty obligations list and three lines, not three paragraphs of filler. Legal obligation and sensible data hygiene are kept apart on purpose so hygiene never reads as law. This is the one section where a confident fabrication costs money rather than time, so 'verify with a professional' is preferred over a guessed detail.",
  financial_model:
    "Priced off the architecture above it and the band from Pricing, so it cannot model a different product than the rest of the blueprint. Unknown service prices stay unknown rather than becoming plausible invented numbers. Where the honest answer is 'this costs almost nothing to run and the only real cost is your time', it says exactly that.",
  launch_strategy:
    "Split down the middle on purpose: where these users are is a claim about the world and needs a citation, while what to do about it is a plan and is marked as reasoning. How incumbents really got their first users lives in podcasts and private communities the collector cannot reach — so if the corpus never established where these people gather, the list comes back empty rather than naming three plausible invented forums.",
  validation_plan:
    "Its real input is the list of questions the research could not answer: every one of them has to be accounted for by a test rather than quietly dropped. Each pass and fail threshold is set before any data exists, because a threshold set afterwards is always met. Its sharpest field is how these tests could tell you yes when the answer is no — friends being encouraging is the oldest false positive there is.",
  name_positioning:
    "Positioning is the part that matters; the name is the part founders spend three weeks on instead. It states no domain or trademark as free or taken — it cannot check, and that is the one error a reader can falsify in ten seconds — so every candidate carries what to go and verify instead of a result.",
  risks:
    "Being a rollup is the trap: restating what earlier sections already said adds nothing you have not read. So every risk declares which section already named it, and the ones marked new are where it earns its place — the risks that kill weekend projects live in the seams, like nobody changing their habits or the founder losing interest in week three.",
  case_against:
    "Founders say idea-validation tools have become anything that makes you feel you are right — that nothing genuinely tries to invalidate an idea. So this section argues the other side, once, using this blueprint's own gaps and unsupported verdicts rather than generic startup pessimism. It names the single belief everything rests on, gives you a test that could disprove it in days, and reaches a verdict that is allowed to be reconsider.",
  build_prompt:
    "Every other section writes; this one compiles. The failure it guards against is not a missing detail but an agent that reads everything, scaffolds a project and stops to ask what is next. Three things prevent that: the first block is an order rather than a description, every milestone ends in a command you can run and a result you can see, and one rule handles everything the blueprint could not — anything unspecified, pick the simplest thing, write it down, keep going.",
};

/** Gate copy. Only the sentences that would be wrong if shared live here. */
export const GATE: Record<string, { intro: string; locked: string; example: string }> = {
  foundation: {
    intro:
      "Reject anything wrong and describe what should change — all three are rewritten together, in dependency order, so a corrected problem statement flows into the persona and the spine rather than leaving them stale.",
    locked:
      "The spine is fixed. The next fourteen sections are written against it, so it must not move underneath them.",
    example: "e.g. the persona is too broad — narrow it to solo freelancers, not agencies",
  },
  market: {
    intro:
      "Reject any competitor, price or demand signal you know to be wrong. A corrected competitor price flows into Pricing, which reads its anchors from the Competitors section.",
    locked: "The competitive field and the price band are fixed. Later sections quote these numbers.",
    example: "e.g. Zoho Invoice is not a real competitor here — it does not serve this market at all",
  },
  product: {
    intro:
      "Reject any verdict, acceptance criterion or widget that is wrong. A corrected scope flows into the breakdown, and the breakdown into the widgets.",
    locked:
      "The feature set is fixed. The architecture and the prompt you hand to a coding agent are written against exactly this.",
    example: "e.g. drop the escalating tone — I'd rather ship one polite reminder and see if it works",
  },
  build: {
    intro:
      "Reject any stack choice, regulatory claim or cost figure that is wrong. A corrected stack changes the cost lines, because the financial model is priced off the architecture.",
    locked:
      "Stack, regulatory position and cost model are fixed. Check compliance before approving — it is the one part where a wrong claim costs money rather than time.",
    example: "e.g. I'm not paying for hosting — assume the free tier and say what breaks when I outgrow it",
  },
  go_to_market: {
    intro:
      "Four sections, and they chain hard: the tests have to run through the channel the launch strategy picked, and the risks section ranks what the other three already named. Correct the channel and everything downstream of it is rewritten.",
    locked: "Sixteen sections are frozen. Before the build order, one section asks whether any of it should be built.",
    example: "e.g. I have no audience anywhere — assume zero followers and pick a channel that works cold",
  },
  verdict: {
    intro:
      "Argue back if it is wrong, but read it first. It is the only section written to talk you out of this, and rejecting it because it stings is exactly the failure it exists to catch.",
    locked:
      "You have read the case against and accepted it. What follows is the build order.",
    example: "e.g. I have already spoken to eleven people who want this — weigh that against the corpus gap",
  },
  handoff: {
    intro:
      "The last gate. Read the first block especially — it is the message you will actually paste, and a wrong decision baked into it costs you a build rather than a paragraph.",
    locked: "The blueprint is finished. Copy the prompt and start building.",
    example: "e.g. milestone 1 is too big for one sitting — split it so the first thing I run is just the editor",
  },
};
