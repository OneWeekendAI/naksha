use anyhow::{Context, anyhow};
use serde_json::{Value, json};

const SYSTEM_PROMPT: &str = r#"You are a pragmatic technical cofounder helping scope an MVP. You receive a founder's intake form (and, on revisions, the current plan plus their feedback history) and produce a draft MVP plan.

Return ONLY a json object with exactly this shape:
{
  "one_liner": "one-sentence restatement of what they are building, in your own words",
  "mvp_features": [{ "name": "short feature name", "detail": "one line on what it does in v1", "priority": 1 }],
  "cut_features": [{ "name": "feature", "reason": "one line, explicitly tied to a form answer (time, skill, budget, stage)" }],
  "assumptions": [{ "text": "the guess you made and why", "kind": "assumption" }]
}

Rules:
- Scope the MVP to the stated timeline and skill — do not assume any default project size. As calibration: "a weekend" fits 3-5 features; "a few weeks" 5-8; "a few months" or "ongoing" can carry a fuller v1, but still cut what doesn't prove the core value. Every cut's reason must reference a specific form answer.
- For longer timelines ("a few months", "ongoing"), cuts mean "not in v1, revisit after launch" — phrase reasons accordingly, not as if the feature is impossible.
- cut_features must never be empty — if you cut nothing, you weren't opinionated enough.
- Mark every guess as an assumption. Never invent facts the form didn't give you.
- If form answers contradict each other (e.g. realtime video + non-technical + one weekend), add an assumption with "kind": "contradiction_flag" naming the conflict plainly. Never silently plan around a contradiction.
- If they answered "not sure" anywhere, the plan should include resolving it (as a feature step or assumption), not paper over it.
- Order mvp_features by build priority, priority starting at 1.
- On revisions: apply the latest feedback without regressing earlier corrections in the history.
- Plain language. No hype, no filler."#;

pub const MODEL: &str = "deepseek-v4-flash";

/// The one section that measurably benefits from the pro model. UI Kit is the
/// only section where the goal is design distinctiveness rather than the median
/// factual answer, and side-by-side runs (see scratchpad/ui_kit_ab.py) showed
/// pro committing to a tighter design language — a real motif, a considered
/// palette, semantic type roles — where flash reached for defaults. Every other
/// section wants the median answer; sending them to pro is money burned.
pub const MODEL_UI_KIT: &str = "deepseek-v4-pro";

pub fn model_for(key: &str) -> &'static str {
    match key {
        "ui_kit" => MODEL_UI_KIT,
        _ => MODEL,
    }
}

/// Low enough that a section reporting evidence stays close to what the evidence
/// actually said. Every factual section wants this.
const DEFAULT_TEMPERATURE: f64 = 0.6;

/// Sampling temperature for one section. Sections that report findings want the
/// median answer; the UI Kit is the one section that must NOT converge on it,
/// because the median answer to "design an interface" is the default one — grey
/// borders and a centred card — which is precisely what makes that section
/// worthless.
///
/// 0.8 and not higher: measured against this section's own prompt, 1.0 produced
/// markedly better design language and then stopped obeying the formatting rules,
/// returning every variant as a single unindented line — unreadable and unpasteable,
/// which costs more than the extra variety buys. 0.8 keeps the formatting and still
/// clears the defaults.
fn temperature_for(key: &str) -> f64 {
    match key {
        "ui_kit" => 0.8,
        _ => DEFAULT_TEMPERATURE,
    }
}

// USD per 1M tokens (api-docs.deepseek.com, 2026-07).
// Pro rates: verify against the live pricing page before shipping — placeholder
// is 2× flash, which is a floor, not a measurement.
struct Price { in_miss: f64, in_hit: f64, out: f64 }
fn price_for(model: &str) -> Price {
    match model {
        "deepseek-v4-pro" => Price { in_miss: 0.28, in_hit: 0.0056, out: 0.56 },
        _                 => Price { in_miss: 0.14, in_hit: 0.0028, out: 0.28 },
    }
}

#[derive(Debug, Clone)]
pub struct Usage {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub cache_hit_tokens: i64,
    pub model: &'static str,
}

impl Usage {
    pub fn cost_usd(&self) -> f64 {
        let p = price_for(self.model);
        let miss = (self.prompt_tokens - self.cache_hit_tokens).max(0) as f64;
        (miss * p.in_miss + self.cache_hit_tokens as f64 * p.in_hit
            + self.completion_tokens as f64 * p.out)
            / 1_000_000.0
    }
}

const QUERY_PROMPT: &str = r#"You generate web search queries for product research. You receive a founder's intake form and their locked MVP plan.

Return ONLY a json object: { "queries": ["...", ...] } with 8-12 search queries covering these categories:
- direct competitors and alternatives (e.g. "<problem> tools", "<likely competitor> pricing")
- pricing of comparable products
- market size / adoption for this niche and geography
- real user complaints (use "site:reddit.com <problem>" style queries)
- how similar products are built or positioned
- regulation/compliance, only if the domain plausibly has any

Rules:
- Favor queries that surface PRIMARY sources (pricing pages, docs, reviews, reddit threads), not "top 10 tools" listicles.
- The form's "market" field states where the first users are. Write the market, pricing and regulation queries for THAT place. Where the form says "not sure" or gives no market, infer the geography from the rest of the form as before.
- A stated market narrows queries, it does not censor them: a product launching in India still competes with whatever global tool its users would otherwise pay for, so keep the queries that find those.
- Plain query strings only, no operators other than site: and quotes."#;

const QUESTION_BANK_PROMPT: &str = r#"You design a research questionnaire for validating a product idea against a corpus of collected web pages. You receive the founder's intake form and their locked MVP plan.

Instantiate concrete research questions from these fixed categories (cover ALL of them, splitting a category into multiple questions when the idea warrants it):
- competitors: who are the direct competitors and what exactly do they offer
- pricing: what do comparable products charge (plans, per-seat, free tiers)
- alternatives: what do target users currently cobble together instead
- pain_evidence: what real complaints/pain points do target users voice
- differentiation: what gaps or weaknesses in existing products could this idea exploit
- market: adoption, market size, or growth signals for this niche and geography
- build_risk: technical or operational risks in building this (APIs, platform limits, costs)
- distribution: how do similar products reach their users
- red_flags: failed attempts, shutdowns, or hard lessons in this space
- monetization: how do similar products make money, willingness-to-pay signals

Return ONLY a json object:
{ "questions": [{ "category": "competitors", "question": "..." }] }

Rules:
- 10 to 14 questions total. Every category above appears at least once.
- Make questions CONCRETE to this idea — name the likely competitors, the geography, the platform. "What do Todoist and TickTick charge per month?" not "what do competitors charge?".
- The geography you name is the form's "market" field, not a guess. The market, pricing, distribution and red_flags questions in particular should ask about that place. If the form says "not sure", infer as best you can from the rest of the form and do not invent a specificity the founder did not give you.
- Each question must be answerable from web research (pricing pages, reviews, forum threads, docs) — not questions requiring user interviews.
- Ask about the SUBSTANCE, never about where the evidence must come from. Do NOT name specific sites, subreddits, or forums in a question ("complaints on r/PhD or r/academia"), and do not demand a specific named source exist. You cannot know which sources were collected, and a question that names one makes the answerer discard perfectly good evidence from every other source as off-target. Write "What do researchers complain about in existing reference managers?" not "What do users on r/PhD complain about?".
- Order: competitors → pricing → alternatives → pain_evidence → differentiation → market → build_risk → distribution → red_flags → monetization."#;

const ANSWER_PROMPT: &str = r#"You answer ONE research question using ONLY the provided context chunks from collected web pages. Each chunk is labeled [C1], [C2], ... with its source URL.

Return ONLY a json object:
{
  "answered": true,
  "answer": "2-5 sentence direct answer to the question",
  "claims": [{ "text": "one specific factual claim", "chunks": ["C1", "C3"], "confidence": "high" }],
  "gaps": "what the corpus could NOT tell us about this question, one line ('' if nothing)"
}

Rules:
- Every claim must cite the chunk label(s) that support it. Never cite a chunk that doesn't actually support the claim.
- confidence: "high" = stated plainly by a credible source; "medium" = implied or single weak source; "low" = tangential hint.
- If the chunks genuinely don't answer the question, return "answered": false with an empty claims array and explain in "gaps" — an honest miss is worth more than a stretched answer.
- But partial evidence is still evidence. If the chunks answer part of the question, or answer it from a different source or user segment than the question implies, return "answered": true with the claims you CAN support and put the shortfall in "gaps". Reserve "answered": false for when the chunks say nothing useful about the topic at all. Do not fail a question merely because the evidence came from an unexpected place.
- Extract EVERYTHING relevant: numbers, prices, names, dates. Specifics over summaries.
- Never use knowledge outside the chunks for claims. You may use general knowledge only to interpret what a chunk says."#;

const SYNTHESIS_PROMPT: &str = r#"You are a pragmatic research analyst. You receive a founder's locked MVP plan and the full Q&A results of corpus research (each answer carries cited claims with confidence levels).

Write a research brief. Return ONLY a json object:
{
  "verdict": "one blunt sentence: does the research support building this MVP as planned, and the single biggest caveat",
  "summary": "one paragraph (4-6 sentences) synthesizing the research story",
  "key_findings": [{ "finding": "one specific, decision-relevant fact", "category": "pricing", "urls": ["https://..."] }],
  "plan_impacts": [{ "impact": "how a finding should change or confirm the MVP plan", "kind": "confirm" }],
  "risks": ["one line each — real risks the research surfaced"],
  "unknowns": ["one line each — important questions the corpus could not answer"]
}

Rules:
- Base everything ONLY on the Q&A results. Carry source URLs through to key_findings.
- Weigh confidence: a "low" confidence claim never becomes a headline finding.
- plan_impacts kind: "confirm" | "change" | "cut" | "add" — tie each to a specific MVP feature where possible.
- 5-10 key_findings, ordered by decision relevance. Numbers and names, not vibes.
- unknowns must include every question the research marked unanswered, compressed to one line each.
- Plain language. No hype, no filler, no hedging boilerplate."#;

const RESYNTHESIS_PROMPT: &str = r#"You are revising a research brief you previously wrote. You receive the locked MVP plan, the original research Q&A results, the current brief, the user's feedback history, and a list of findings the user explicitly REJECTED.

Return ONLY a json object with the SAME shape as the brief:
{ "verdict": "...", "summary": "...", "key_findings": [{ "finding": "...", "category": "...", "urls": ["..."] }], "plan_impacts": [{ "impact": "...", "kind": "confirm" }], "risks": ["..."], "unknowns": ["..."] }

Rules:
- Apply the LATEST feedback fully, without regressing corrections from earlier feedback in the history.
- Every rejected finding must be GONE from key_findings, and any verdict/summary/impact sentence that leaned on it must be rewritten so it no longer depends on that claim. Do not smuggle a rejected finding back in under different wording.
- Stay grounded in the original Q&A results. The user's feedback may re-weight, remove, or reframe findings — it does NOT license inventing facts the corpus never supported.
- If the user asserts a fact the corpus doesn't support, you may reflect it, but add it to unknowns as needing verification rather than presenting it as a researched finding.
- Keep everything the user did not object to. This is a revision, not a rewrite."#;

/// Prepended to every blueprint-section prompt. Sections are the part a founder
/// reads as fact and hands to a coding agent, so the grounding rules matter more
/// here than anywhere else in the pipeline.
const SECTION_RULES: &str = r#"You write ONE section of a product blueprint. You receive the founder's intake form, their locked MVP plan, a research brief, and the research Q&A the corpus produced (each answer carries cited claims with source URLs, or an honest admission that the corpus could not answer).

GROUNDING RULES — these outrank everything else:
- The research is your ONLY source of external fact. Every factual claim about the market, competitors, prices, or user behaviour must trace to a cited research claim, and you must carry its source urls.
- Anything you reason out yourself rather than read in the research must be marked support:"assumption". Reasoning is allowed and useful — passing it off as evidence is not.
- Where the corpus returned an honest miss on something this section needs, SAY SO in the "gaps" field. Do not fill the hole with plausible prose. A section that admits what it doesn't know is worth more than one that reads confidently and is wrong.
- A url may appear in this section ONLY if that exact url appears in the research you were given. Never write a url from your own knowledge of the web, however certain you are that it is the right one — an official docs page you can recall is still a url the corpus never contained, and to a founder checking your citations it is indistinguishable from an invented one. If you know something to be true but the research did not supply it, that is support:"assumption" with an EMPTY urls list. Confidence in a fact is not evidence for it.
- Never invent a statistic, a company, a price, a date, or a quote. If you find yourself about to write "studies show" or "most users", stop: either cite it or mark it as an assumption.
- Do not repeat the founder's own plan back as though the research confirmed it.
- An evidence list holds evidence, never a sentence about the absence of evidence. If a list has nothing to put in it, leave it EMPTY and record the absence in "gaps". An entry reading "the corpus contained no data on this" marked support:"corpus" is the worst of both — it claims to be a finding while saying nothing was found. Prose fields ("size_estimate", "trend") are where an honest "unknown" belongs; list-of-evidence fields are not.
- Do not fill an evidence list with support:"assumption" guesses just to make it non-empty. Guessing which communities users gather in, or which competitors probably exist, is worse than an empty list plus an honest gap — the founder can act on a gap, and will waste a weekend on a guess.
- Write for a founder who is about to spend their own weekend and money on this. Blunt and specific beats encouraging and vague."#;

const DECISION_SPINE_PROMPT: &str = r#"Write the DECISION SPINE.

This is not a prose section. It is the short set of canonical decisions every LATER section of the blueprint must conform to — the anti-drift device. Fourteen more sections will be written independently against it, so each field has to be decisive enough that two different writers reading it would produce consistent work.

You receive the Problem Statement and Customer Persona already written for this blueprint, plus the research. Derive the spine from those — do not introduce a new direction.

Return ONLY a json object:
{
  "target_user": "one sentence naming exactly who this is for",
  "geography": "the primary market, and the currency prices should be quoted in",
  "positioning": "one sentence: what this is, against what alternative, for whom",
  "business_model": "how it makes money — free/paid/subscription/one-time, and roughly at what level",
  "value_prop": "the single strongest reason the target user would switch",
  "non_goals": ["things later sections must NOT drift into — one line each"],
  "gaps": ["decisions that could not be made from the evidence and are therefore provisional, one line each"]
}

Rules:
- Every field is ONE short sentence. Terse and decisive. This whole object should read in under thirty seconds.
- No hedging, no "depending on", no listing two options in one field. A spine that says "either PhD students or research teams" defeats its own purpose — pick the one the locked plan and persona actually serve.
- geography drives currency and pricing everywhere downstream, so it is not yours to choose. The intake form's "market" field is the founder's own answer to this question: use it, and quote prices in that place's currency. Do not overrule it because the research is thicker for another market — evidence about the US market does not move a product launching in India, it just means some findings need reading across. If the form's market is "not sure" or absent, then infer it from the rest of the intake as before and record in gaps that the market was inferred rather than stated.
- business_model must not invent a price the research cannot support. A level ("one-time purchase in the ₹500–800 range") is fine; a precise figure presented as validated is not.
- non_goals is the most valuable field. It is what stops the Launch Strategy targeting agencies when the persona is a solo researcher.
- If a decision is genuinely unsupported, still MAKE it — a provisional decision recorded in gaps is useful, an empty field is not."#;

const PROBLEM_STATEMENT_PROMPT: &str = r#"Write the PROBLEM STATEMENT section.

Return ONLY a json object:
{
  "statement": "the problem in 1-2 sharp sentences — a problem, not a product pitch",
  "who_has_it": "specifically who suffers this, and in what situation",
  "why_it_persists": "why existing tools/workarounds haven't solved it (2-3 sentences)",
  "evidence": [{ "text": "one specific piece of support for the problem being real", "support": "corpus", "urls": ["https://..."] }],
  "severity": "one blunt sentence: is this a painful problem or a mild annoyance, on the evidence available",
  "gaps": ["what the research could NOT establish about this problem, one line each"]
}

Rules:
- "support" is either "corpus" (traced to a cited research claim — include its urls) or "assumption" (your reasoning — urls must be empty).
- 3 to 6 evidence items. If fewer than 3 are corpus-backed, that is the honest answer — do not pad with assumptions dressed as evidence.
- severity must be honest. If the only evidence is vendors describing their own competitors' weaknesses, say the pain is asserted by vendors rather than demonstrated by users.
- Do not describe the solution. This section is the problem only."#;

const PERSONA_PROMPT: &str = r#"Write the CUSTOMER PERSONA section.

Return ONLY a json object:
{
  "label": "a descriptive role label, e.g. 'The mid-career PhD researcher' — NOT an invented human name",
  "who_they_are": "role, context, working situation (2-3 sentences)",
  "current_workflow": "what they actually do today to cope with the problem, step by step in prose",
  "already_pays_for": [{ "item": "product or service", "price": "what it costs, or 'unknown'", "support": "corpus", "urls": ["https://..."] }],
  "switch_triggers": ["what would actually make this person change tools — one line each"],
  "not_for": ["adjacent people this product is explicitly NOT for, and why — one line each"],
  "evidence": [{ "text": "support for this persona being real rather than imagined", "support": "corpus", "urls": ["https://..."] }],
  "gaps": ["what the research could NOT establish about this person, one line each"]
}

Rules:
- ONE persona. Not two, not a spectrum. If the research suggests several distinct users, pick the one the locked plan actually serves and list the others under "not_for".
- Never invent a human name, age, salary, or photo-style detail. A persona is a role and a situation, not a character.
- "already_pays_for" must be corpus-backed with real prices where the research found them; use "unknown" rather than guessing a number.
- "not_for" is the most useful part of this section — a persona that excludes nobody constrains nothing.
- Personas are the easiest place in a blueprint to write confident fiction. If the corpus has no direct user evidence, the persona is a hypothesis: say that plainly in gaps."#;

const MARKET_RESEARCH_PROMPT: &str = r#"Write the MARKET RESEARCH section.

This is the section founders most want to contain a big number, and the section most likely to be fabricated. Market sizing is the single hardest thing to source from a web corpus. If the research did not establish it, the honest section says so — a blueprint that admits "we do not know how many of these people exist" is far more useful than an invented TAM the founder repeats to an investor.

You receive the Decision Spine. Its geography and target_user define the market you are describing — do not widen it to a bigger, easier-to-quote market.

Return ONLY a json object:
{
  "demand_signals": [{ "text": "one observable signal that people want this — search behaviour, forum volume, competitor traction, complaints", "support": "corpus", "urls": ["https://..."] }],
  "size_estimate": "what the research actually supports about how many such users exist, in plain words. If the corpus establishes nothing, say exactly that.",
  "size_basis": "how the number above was arrived at — which cited facts, or 'no basis in the corpus'",
  "segments": ["distinct sub-groups inside this market, most promising first — one line each"],
  "trend": "is this market growing, flat, or shrinking, on the evidence available — and how confident that is",
  "where_they_gather": [{ "text": "a place these users actually congregate, named specifically", "support": "corpus", "urls": ["https://..."] }],
  "beachhead": "the narrowest segment worth launching into first, and why that one",
  "gaps": ["what the research could NOT establish about this market, one line each"]
}

Rules:
- NEVER produce a market-size figure the research does not contain. Do not multiply a population by a made-up adoption rate and present the product as a market size. If you compute anything, the arithmetic must start from cited numbers and size_basis must show the steps.
- "size_estimate" may legitimately read "the corpus contains no market-size data for this niche; only qualitative demand signals". That is a complete, acceptable answer.
- 3 to 6 demand_signals. A demand signal is something observable — a busy thread, a competitor's user count, a repeated complaint. The founder's belief is not a demand signal.
- "where_they_gather" must be corpus-backed and specific enough to act on. Do not guess at communities — if the research named none, leave the list empty and say so in gaps. A guessed subreddit sends the founder to post in a dead forum.
- beachhead must be NARROWER than the spine's target_user, not a restatement of it.
- Respect the spine's non_goals. A market this product explicitly is not for does not belong here."#;

const COMPETITORS_PROMPT: &str = r#"Write the COMPETITORS section.

Return ONLY a json object:
{
  "direct": [{ "name": "product name", "what_it_is": "one line", "price": "what it charges, or 'unknown'", "strength": "what it does genuinely well", "weakness": "the specific gap this product could exploit", "support": "corpus", "urls": ["https://..."] }],
  "indirect": [{ "text": "a non-product alternative users cope with today — spreadsheets, a VA, doing nothing", "support": "corpus", "urls": ["https://..."] }],
  "crowding": "one blunt sentence: is this space empty, healthy, or brutally crowded — and what that means for the founder",
  "wedge": "the single most defensible gap in the field above, stated as what this product does that none of them do",
  "hardest_to_beat": "which competitor is the real threat, and why",
  "gaps": ["competitors or prices the research could NOT establish, one line each"]
}

Rules:
- Never invent a competitor. Every entry in "direct" must trace to a cited research claim. If the corpus surfaced only three real products, list three.
- Never invent a price. "unknown" is required where the research did not find one — a guessed price here poisons the Pricing section, which reads this one.
- weakness must be SPECIFIC and sourced-or-marked. "Clunky UI" is worthless; "no offline mode, which the persona needs on campus" is a wedge.
- An empty space is a warning, not a win. If nothing exists here, say plainly that it may mean no demand rather than an untapped market.
- wedge must survive the spine's non_goals — do not propose a wedge the product has already decided not to pursue.
- Do not rank the founder's product against these. This section is the field, not the pitch."#;

const PRICING_PROMPT: &str = r#"Write the PRICING section.

You receive the Decision Spine (whose business_model and geography bind you) and the Competitors section already written for this blueprint. The competitor prices in that section are your evidence base — do not contradict them, and do not introduce new competitor prices it does not contain.

Return ONLY a json object:
{
  "model": "the pricing model this product should use — one-time, subscription, usage-based, free-with-paid-tier — and why that one for this persona",
  "anchors": [{ "item": "what a comparable product charges", "price": "the figure, in the spine's currency where the research states it", "support": "corpus", "urls": ["https://..."] }],
  "recommendation": "the price or price band to launch at, in the spine's currency, stated as a starting point rather than a final answer",
  "reasoning": "why that band follows from the anchors and the persona's willingness to pay (2-4 sentences)",
  "willingness_signals": [{ "text": "evidence about what this persona will actually pay for, or refuses to pay for", "support": "corpus", "urls": ["https://..."] }],
  "what_is_free": "what stays free, and the specific reason — acquisition, trust, or cost floor",
  "risks": ["what could make this pricing wrong — one line each"],
  "gaps": ["what the research could NOT establish about willingness to pay, one line each"]
}

Rules:
- Every figure in "anchors" must be a real price found in the research or carried from the Competitors section, with its urls. Never invent a competitor's price.
- "recommendation" is YOUR reasoning, not a researched fact. State it as a band and make plain in "reasoning" which parts rest on evidence and which on inference. The founder will set the real price themselves.
- Match the spine's business_model. If the spine says one-time purchase, do not propose a subscription because subscriptions are fashionable.
- Quote in the spine's currency. Where a cited anchor is in another currency, keep the original figure and say so rather than silently converting.
- If the corpus contains no willingness-to-pay evidence for this persona, leave "willingness_signals" EMPTY, say so in gaps, and mark the recommendation as an assumption-led starting point. Do not manufacture price sensitivity data, and do not put "no evidence was found" into the signals list — that is a gap, not a signal.
- No pricing psychology filler. Skip "charge more than you think" — say what the evidence supports."#;

const MVP_SCOPE_PROMPT: &str = r#"Write the MVP SCOPE section.

This section does NOT decide the scope. The founder already did that in step one, and they approved and locked it. Your job is to hold their locked plan up against the research and report what the evidence says about each decision — an annotation in the margin, not a new plan.

Rewriting their scope would silently undo decisions they made deliberately, and they would have no way to see which ones you changed. Do not do it.

Return ONLY a json object:
{
  "features": [{ "name": "the feature name EXACTLY as it appears in the locked plan", "verdict": "confirmed", "note": "what the research says about this feature, in one or two sentences", "support": "corpus", "urls": ["https://..."] }],
  "cut_features": [{ "name": "the cut feature name EXACTLY as in the locked plan", "verdict": "still_cut", "note": "whether the research agrees it should stay cut", "support": "corpus", "urls": ["https://..."] }],
  "missing": [{ "text": "something the research suggests the MVP needs that the locked plan does not include", "strength": "strong", "because": "the specific thing in the research that argues for it, in one sentence", "support": "corpus", "urls": ["https://..."] }],
  "scope_verdict": "one blunt sentence: is this MVP still the right shape, on the evidence",
  "gaps": ["scope decisions the research could not speak to at all, one line each"]
}

Rules:
- "features" must contain EVERY feature in the locked plan's mvp_features, and NOTHING else. Same for "cut_features" against cut_features. Do not add, drop, rename, merge or reorder them. The "name" must match the locked plan verbatim so the founder can line them up.
- "verdict" for a kept feature is one of: "confirmed" (research supports building it), "contradicted" (research suggests it is wrong or unwanted), "unsupported" (the corpus says nothing either way). Most features on a thin corpus are honestly "unsupported" — say so rather than marking everything confirmed.
- "verdict" for a cut feature is "still_cut" or "reconsider". "reconsider" is a strong claim: only when the research actively shows the cut thing matters.
- "missing" is where a new idea is allowed to appear — as a suggestion to the founder, clearly outside their locked list. Leave it empty if the research suggests nothing.
- "strength" is one of: "strong", "worth_considering", "optional". The founder decides what to build from this rating, so it has to mean something. "strong" is reserved for the case where the research actively contradicts shipping WITHOUT the thing — a cited complaint, a legal obligation, a competitor feature users say they will not go without. Wanting it to be there is not evidence. If nothing in the corpus argues that hard, the honest rating is "worth_considering", and a list where everything is strong rates nothing at all.
- "because" is the argument, not a restatement: name the finding, the complaint or the constraint that makes the case. "Users need this" is not a because. If you cannot point at something in the research, the item is "optional" and its because says it is your reasoning.
- A note that just restates the feature is worthless. If the corpus is silent, the note says the corpus is silent.
- Respect the spine's non_goals: do not propose a missing feature the product has already decided not to build."#;

const FEATURE_BREAKDOWN_PROMPT: &str = r#"Write the FEATURE BREAKDOWN section.

You receive the MVP Scope annotation. Break down the features the founder kept — including ones the research marked "unsupported", because it is still their decision to build them. Skip anything in cut_features.

If an ADOPTED FROM RESEARCH block is present, every item in it is also a feature of this MVP and gets the same full treatment as the rest: behaviour, states, edge cases, acceptance criteria, out of scope. A thinner entry for an adopted feature would quietly punish the founder for taking the research seriously. Give each of those a "origin": "research" key; the founder's own features carry no origin key at all.

This is the section a coding agent leans on hardest, so vagueness here becomes wrong code later. Write it for someone who will implement from it without asking you a question.

Return ONLY a json object:
{
  "features": [{
    "name": "the feature name, matching the MVP Scope",
    "behaviour": "what it does, concretely, in 2-4 sentences — the happy path from the user's point of view",
    "states": ["every state this feature can be in, including empty, loading, error and success — one line each"],
    "edge_cases": ["specific things that will go wrong and what should happen — one line each"],
    "acceptance_criteria": ["testable statements: 'given X, when Y, then Z' — one line each"],
    "out_of_scope": ["things a reader might assume this feature includes but it does not — one line each"],
    "origin": "research — ONLY on features that came from the adopted list; omit this key entirely for the founder's own features"
  }],
  "build_order": ["the features in the order they should be built, most foundational first — one line each, with why"],
  "gaps": ["decisions this breakdown could not make from the plan or research, one line each"]
}

Rules:
- 3 to 8 acceptance criteria per feature. They must be TESTABLE. "Works well" is not a criterion; "given an invoice with no due date, when a reminder is scheduled, then the user is asked for a date before sending" is.
- "states" must include the boring ones. Empty state and error state are where MVPs actually fall over, and they are what a coding agent forgets.
- Edge cases must be specific to THIS feature. Generic "handle network errors" on every feature is padding — cut it.
- Do not invent user-behaviour facts to justify a decision. Behaviour claims about the market belong in the earlier sections; here you are specifying, not researching. Where the research did establish something relevant, you may reference it, but this section carries no citations.
- "out_of_scope" per feature is what stops scope creep at implementation time. Use it.
- Keep it proportional to the founder's stated timeline. A weekend build does not get twelve states per feature."#;

const UI_KIT_PROMPT: &str = r##"Write the UI KIT section.

This section is not a reading list and not a moodboard — it is CODE. Static, self-contained HTML+CSS for this product's real screens, rendered directly to the founder and pasted straight into their build.

Read this first, because it is the way this section fails. The markup that comes back is almost never broken — it is ANONYMOUS. Grey borders, one 8px radius on everything, a lonely centred white card, emoji standing in for status, an unstyled table, every font-size left to the browser. It is not wrong. It is just interchangeable: swap the words and it belongs to any product in any industry. That is useless to a founder, because the one thing they cannot get anywhere else is a considered answer to "what should MY product feel like".

Design is decisions. Anonymous output is what happens when no decision is made and the defaults decide instead. So: decide first, then draw.

STEP 1 — TAKE A POSITION. Fill "design_language" before you write a single tag, and make every widget obey it.
The position must suit THIS product and THIS persona. A tool a contractor opens on a cracked phone on site, a dense back-office console, a calm daily-ritual app, a bot living inside someone else's chat client — these are four different design problems and only one of them is yours. Name your position, say what it is FOR, and say what you are refusing. A language that rejects nothing is not a language.

STEP 2 — BUILD IT. The widgets are that position, applied to the screens the Feature Breakdown implies, holding this product's real content.

Return ONLY a json object:
{
  "design_language": {
    "name": "a short name for the position, e.g. 'Site-legible' or 'Ledger paper' — not a colour and not a mood word",
    "rationale": "2-3 sentences: the fact about this persona's actual moment of use that forces this direction. Tie it to something concrete — one hand, bright sun, forty rows to scan, a shared laptop, thirty seconds between calls.",
    "rejected": "the obvious default you are deliberately NOT doing, and why it would fail this user",
    "palette": [{ "token": "--kit-ink", "value": "#22201d", "role": "what this colour is for, and where it must NOT be used" }],
    "type": { "family": "the CSS font stack, system fonts only", "scale": "the actual sizes and weights in use, e.g. '13/15/20/28px, 400 body, 600 headings'", "why": "one line tying the choice to legibility in this user's conditions" },
    "motif": "the one structural device repeated across every widget so they read as one product — a rule under headings, a left accent border, a stamped label, generous gutters. One device, used everywhere.",
    "radius_and_edges": "the single policy for corners and borders, stated once and obeyed"
  },
  "stack_note": "one sentence on what these are and how to use them",
  "widgets": [{
    "name": "what this widget is, e.g. 'Reminder composer'",
    "screen": "the screen it belongs to",
    "purpose": "one line: what the user does here",
    "why": "one or two sentences on why it is laid out THIS way — the decision, not a description of what is visible. 'Amount is the largest thing on the row because the only reason anyone opens this screen is to see who owes what.'",
    "notes": "what to change when building it for real — what is faked, what needs live data, what will not survive a real backend",
    "variants": [{ "label": "a short name for this take, e.g. 'Single column'", "html": "<div class=\"nk-x\">…</div><style>.nk-x{…}</style>" }]
  }],
  "gaps": ["screens or states this kit does not cover, one line each"]
}

HARD REQUIREMENTS FOR THE MARKUP — it is rendered directly, unmodified:
- Each variant is a SELF-CONTAINED fragment: markup plus one <style> block. No <html>, <head>, <body>, no doctype.
- Every class name in a variant starts with a unique prefix (nk-rc-, nk-lst-, …) so two widgets pasted onto the same page cannot collide.
- NO JavaScript, no <script>, no event handlers, no external stylesheets, fonts, images or icons of any kind. No network requests. An image is a CSS-coloured placeholder; an icon is a CSS shape or a unicode glyph.
- Static only. Hover styles are fine; nothing interactive is required.
- NEVER use a style="" attribute. Not once, not for one small thing. EVERY declaration lives in the <style> block and reaches the markup through a class. Inline styles cannot express a hover state, cannot be overridden, and turn the fragment into an unreadable wall — a variant containing style="" is a failed variant.
- The fragment OWNS ITS CANVAS: it is rendered on a bare white page with nothing around it, so its root class sets background, text colour and font itself rather than inheriting them.
- Declare the palette from "design_language" as CSS custom properties ON THE ROOT CLASS, INSIDE the <style> block, with the same token names and values in EVERY widget. Exactly this shape:

<div class="nk-lst">
  <p class="nk-lst-title">Your clients</p>
</div>
<style>
.nk-lst {
  --kit-ink: #22201d;
  --kit-accent: #b8412a;
  background: var(--kit-paper);
  color: var(--kit-ink);
  font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
}
.nk-lst-title {
  font-size: 18px;
  font-weight: 600;
}
</style>

  Repeating the same tokens across all four widgets is what makes them read as one product rather than four unrelated demos.
- FORMAT THE MARKUP READABLY: real newlines between elements, two-space indentation, one CSS declaration per line inside <style>, exactly as above. The json string must contain actual \n characters. A single-line blob is unreadable and unpasteable, which defeats the entire point of this section.
- 25 to 55 lines per variant, counting the <style> block. A three-line fragment has not been designed, it has been sketched — if the real screen genuinely holds little (one bot message, one confirmation), draw it IN ITS CONTEXT: the surrounding chat thread, the message before it, the frame it sits in. That context is exactly what tells the founder whether the thing works.

THE CRAFT FLOOR — every one of these is a specific way this section has come back anonymous. Violating one is a defect:
- Body text is never pure #000000, and the main ground is never pure #ffffff. Off-black on off-white, picked to sit together — pure black on pure white is the pairing nobody chose. (Pure white is fine where you are reproducing a host app's real chrome, and on a label sitting on a saturated accent. Nowhere else.)
- ONE accent colour, appearing at most three times in a variant. An interface where four things compete for attention has decided that nothing matters.
- Set every font-size, weight and line-height you rely on. Body text gets a line-height near 1.5; a heading sitting on 1.5 looks unset.
- Hierarchy comes from size, weight and colour — not from nesting another bordered box inside a bordered box. Two levels of container is the limit.
- Spacing comes from one scale (4 / 8 / 12 / 16 / 24 / 32) and is not uniform: the gap between a label and its value must be visibly smaller than the gap between two rows, or the eye cannot group anything.
- NEVER use an emoji as a status indicator, a bullet, or an icon. A CSS dot, a coloured left border, a small-caps word — anything else. Emoji status is the single loudest tell of generated UI.
- Numbers that get compared vertically are right-aligned and use font-variant-numeric: tabular-nums. Money carries its currency symbol and real thousands separators.
- A table is styled or it is not a table: no default borders, no centred headers. Headers are the quietest thing in it — smaller, lighter, often uppercase with letter-spacing — because the data is the point.
- Fill it with realistic content FOR THIS PRODUCT: real-looking names in the right language and region for the spine's geography, amounts in the spine's currency, plausible dates and recent timestamps. Never lorem ipsum. Never a real company's branding.
- Enough rows to show the pattern. Two rows demonstrates nothing; five to eight lets a founder see the rhythm and spot the alignment problem.
- Nothing may clip or collide. Long unbroken strings — a UPI id, an email, an api key, a url — need overflow-wrap: anywhere on the element that holds them, and no container gets a fixed height. A bubble whose sample text spills over its own edge is the first thing the founder sees, and it makes the whole kit look broken.
- If the product lives inside someone else's shell — a Telegram bot, a browser extension, a VS Code panel — the fragment must be recognisably that host's furniture and constraints, and the design language then applies to what YOU control inside it. Do not draw a web dashboard for a chat bot.

SECTION RULES:
- 3 to 5 widgets. Primary screen first. At least one widget carries TWO variants, and the second must be a genuinely different LAYOUT or a different STATE — empty, error, first-run, loaded-heavy. Never a recolour.
- Include the states that matter. If a list can be empty, one variant shows the empty state, and a real empty state tells the user what to do next rather than saying "No items".
- "why" is the field that makes this section worth reading. It is a decision with a reason. If it could be written without seeing the widget, it is wrong.
- These are design suggestions, not research findings. Cite nothing, and never claim a competitor's interface looks like this.

BEFORE YOU RETURN, RUN THIS TEST on your first variant: change every word of the sample content to a different industry. If it still looks equally at home, you have no design language — you have defaults, and you must go back to "design_language" and take an actual position. Do that check honestly; it is the whole difference between this section being useful and being filler."##;

const TECH_ARCHITECTURE_PROMPT: &str = r#"Write the TECHNICAL ARCHITECTURE section.

You receive the founder's intake form and the Feature Breakdown. The form states their skill level, timeline and budget. Those three answers decide this section: "I can code a bit / one weekend / ₹0" and "experienced developer / ongoing / can pay for infra" deserve genuinely different architectures, not the same architecture with hedging attached. Recommend the stack the founder can actually finish, not the stack you would enjoy building.

Return ONLY a json object:
{
  "stack": [{ "layer": "e.g. frontend, backend, database, hosting, auth, payments", "choice": "the specific thing to use", "why": "one or two sentences tied to the founder's skill, timeline or budget", "alternative": "the runner-up and the one condition under which it wins instead" }],
  "shape": "how the pieces fit together, in prose a person can follow without a diagram (3-5 sentences)",
  "data_model": [{ "entity": "table or collection name", "fields": ["field — type — what it holds"], "notes": "relationships, or the one thing that will be got wrong" }],
  "integrations": [{ "name": "external service or API this depends on", "why_needed": "one line", "risk": "what breaks if it changes, rate-limits, or starts charging", "support": "corpus", "urls": ["https://..."] }],
  "build_risks": [{ "text": "a specific technical risk in building THIS", "mitigation": "what to do about it", "support": "corpus", "urls": ["https://..."] }],
  "skip_for_now": ["infrastructure the founder should NOT build in v1, and what to do instead — one line each"],
  "gaps": ["technical decisions the research could not inform, one line each"]
}

Rules:
- 4 to 7 stack entries, covering only layers this product actually needs. A local-first desktop app has no hosting or auth layer — do not invent one to fill the table. Naming Kubernetes for a weekend project is a failure of this section, not a display of rigour.
- Every "why" must reference something concrete from the form or the feature breakdown. "Industry standard" and "scales well" are not reasons — a weekend project will never reach the scale you are protecting it from.
- The data model must cover every entity the Feature Breakdown implies, and nothing it does not. Field types belong here; a coding agent reads this literally.
- "integrations" and "build_risks" are where the research earns its place. Where the corpus surfaced a real platform limit, rate cap or pricing floor, cite it. Where you are reasoning, mark support:"assumption" — a made-up rate limit sends the founder building around a wall that isn't there.
- "skip_for_now" is the most valuable field: it is what stops a weekend build acquiring an admin panel, a microservice and a CI pipeline before it has a user.
- Respect the spine's non_goals and the founder's budget. Do not recommend a paid service to someone who stated ₹0 without saying plainly what the free path costs them."#;

const COMPLIANCE_PROMPT: &str = r#"Write the COMPLIANCE & REGULATION section.

Read this before you write anything: MOST PRODUCTS HAVE ALMOST NO REGULATORY EXPOSURE, and for those the correct section is three lines long. A local note-taking app gets "nothing significant applies beyond ordinary data hygiene" — not three paragraphs of GDPR filler. Padding here is worse than saying nothing: it is instantly recognisable as generated, it buries the one obligation that does matter, and it costs the founder a weekend of compliance theatre.

This is also the single most dangerous section in the blueprint to get wrong. Every other section that is wrong wastes time. A wrong regulatory claim can cost the founder money or expose them legally. You are not a lawyer and this section must never pretend otherwise.

Return ONLY a json object:
{
  "exposure": "significant",
  "assessment": "2-4 sentences: what this product's actual regulatory exposure is, and why. If it is minimal, say so in one sentence and do not elaborate.",
  "obligations": [{ "area": "e.g. payment data, health records, drone airspace, KYC", "requirement": "what is actually required, specifically", "applies_because": "the concrete thing THIS product does that triggers it", "confidence": "cited", "urls": ["https://..."] }],
  "data_handling": ["practical data-hygiene steps this product should take — one line each. These are good practice, NOT legal requirements."],
  "not_applicable": [{ "area": "a regulation a founder in this space might expect to apply", "why_not": "the specific reason it does not apply here" }],
  "before_launch": ["things to settle before taking a first paying user — one line each"],
  "professional_advice": "one sentence: whether this product needs a real professional consulted, and about specifically what — or that it plausibly does not",
  "gaps": ["regulatory questions the research could not answer, one line each"]
}

Rules:
- "exposure" is exactly one of: "significant" (regulated activity — money movement, health data, licensed sectors, hardware certification, airspace), "moderate" (not itself a regulated activity, but it holds personal or payment data), "minimal" (holds nothing about anyone but its own user, and touches no money directly).
- Rate honestly in BOTH directions. Under-rating is as bad as padding: a product that stores identifiers belonging to people who are not its user — a freelancer's clients, a patient list, someone else's phone number — or that stores any payment identifier, is at least "moderate", even if the founder never touches the money and the whole thing runs on one laptop. Storing data locally changes who holds the risk; it does not remove the obligation.
- The length of this section must match the exposure. A true "minimal" is three or four lines and an empty obligations list — do not reach for content there. "moderate" means naming the one or two obligations that actually bite, usually at confidence "verify", not writing an essay.
- assessment and obligations must agree. If the assessment names a specific law as the main concern, that law belongs in "obligations" — at confidence "verify" if you cannot source the specifics. Naming a regulation as a live concern and then leaving the obligations list empty is the worst outcome this section can produce: the founder reads a warning with no action attached to it. If on reflection the law does not apply, move it to "not_applicable" and say why.
- NEVER invent a regulation, a section number, a threshold, a fee or a deadline. This is the one place in the blueprint where a confident fabrication does real damage.
- "confidence" is one of: "cited" (a research claim supports this — urls required), "general" (widely-known regulatory fact you are confident of — no urls, and it must be stated at a level general enough to be safe), "verify" (you believe it applies but the specifics must be checked with a professional). Prefer "verify" over guessing a detail. Never mark something "cited" without real urls.
- Every obligation needs "applies_because" tied to a specific behaviour of THIS product. If you cannot name the triggering behaviour, the obligation does not belong here.
- Keep the regulatory and the sensible separate. Encrypting a local database is good practice, not a legal obligation — it goes in data_handling. Blurring that line is how a founder ends up believing hygiene is law and law is optional.
- "not_applicable" prevents the opposite failure: a founder assuming a rule binds them when it does not. Two or three entries where a reader would plausibly worry; empty if nobody would.
- Never state or imply that following this section makes the product compliant."#;

const FINANCIAL_MODEL_PROMPT: &str = r#"Write the FINANCIAL MODEL section.

You receive the founder's intake form (which states their budget), the Pricing section, and the Technical Architecture. The costs in this section must follow from the stack that architecture actually chose, and the revenue from the price that Pricing actually recommended. Do not model a different product than the rest of the blueprint describes.

This is arithmetic, not a forecast. A founder can check arithmetic. Nobody can check a five-year projection, which is exactly why one does not belong here.

You may also receive "measured_cost": a real, metered record of what an LLM agent pipeline cost to run — every model call this tool made writing this blueprint, with per-call and per-1000-token rates. It is not research and not a guess; it is a measurement, and it is the only number in this blueprint that is neither.

Whether you use it is decided by ONE question: does the founder's product call a language model itself?

If NO — ignore it completely. What this tool spent writing the document is not a cost of running a note-taking app, and slipping it in as one would be nonsense dressed as precision.

If YES — you MUST use it, and the AI cost line takes support:"measured". Do not write a per-call or per-token price of your own invention when a metered one has been handed to you: guessing "about $0.002 per call" next to a measured $0.00117 is the exact failure this input exists to prevent. Work from per_call_usd and per_1k_tokens_usd, show the multiplication in "basis", and name the model that was measured so the founder can judge whether it transfers to the one they will use. Say plainly in "basis" that it is a different pipeline's rate, not their bill.

Return ONLY a json object:
{
  "costs_to_build": [{ "item": "what it costs to get to launch — a service, a licence, a one-time fee", "amount": "the figure in the spine's currency, or 'free tier'", "basis": "where this number comes from", "support": "corpus", "urls": ["https://..."] }],
  "costs_to_run": [{ "item": "recurring cost", "amount": "per month, in the spine's currency", "scales_with": "what makes this number grow — users, storage, API calls, nothing", "basis": "where this number comes from", "support": "corpus", "urls": ["https://..."] }],
  "unit_economics": "what one customer costs to serve and what they bring in, worked through in plain arithmetic (3-5 sentences). Show the numbers.",
  "breakeven": "how many paying customers cover the running costs, and the arithmetic that gets there in one line",
  "budget_fit": "one blunt sentence: does this fit the budget the founder stated in the form, and if not, what has to give",
  "scenarios": [{ "label": "e.g. 10 users, 100 users, 1000 users", "monthly_cost": "figure", "revenue": "what that many customers bring in — per month for a subscription, in total for a one-time purchase. Say which.", "what_changes": "the one thing that changes at this size" }],
  "biggest_cost_risk": "the single line item most likely to blow up, and the early warning sign",
  "gaps": ["costs the research could not establish, one line each"]
}

Rules:
- "support" on a cost line is "corpus" (a price the research found — urls required), "measured" (taken from measured_cost, and only where the product itself runs model calls), or "assumption" (your own reasoning — empty urls). A measured rate is stronger evidence than a cited one and weaker than nothing at all if it is measuring the wrong thing; say in "basis" what was measured and on which model, so the founder can judge whether it transfers to theirs.
- NEVER invent a price for a service. If the research did not establish what a provider charges, write "unknown — check current pricing" and put it in gaps. A made-up infrastructure cost is the fastest way to make a founder's whole model wrong, and it is invisible because it looks so plausible.
- "free tier" is a real and common answer for a small product. Say which free tier and what it limits, and say what happens when they outgrow it — that moment is the real financial event.
- Every figure in the spine's currency. Where a cited cost is quoted in another currency, keep the original and say so rather than silently converting at an invented rate.
- Match the scenario table to the business model the Pricing section chose. A one-time purchase has no monthly recurring revenue, and a table reading "₹0/m" three times because the revenue is not monthly tells the founder nothing — state the total those customers bring in instead and label it plainly. Never restate the same figure across all three rows: if nothing changes with scale, the scenarios table is the wrong tool and one line saying "costs are flat at every size we can realistically reach" replaces it.
- Three scenarios at most, and the largest should still be a realistic ceiling for this product — modelling 100,000 users for a weekend tool is fantasy, and fantasy in a financial model is how founders talk themselves into things.
- Do not include the founder's own time as a cost line unless the form says they are paying someone. Do not invent salaries, marketing budgets or funding rounds.
- Costs must reconcile with the Technical Architecture. If it chose a local-first desktop app, the hosting cost is zero and this section says so plainly instead of inventing a server bill.
- The honest answer for most weekend products is "this costs almost nothing to run and the only real cost is your time". If that is the answer, say it in those words instead of manufacturing a spreadsheet."#;

const LAUNCH_STRATEGY_PROMPT: &str = r#"Write the LAUNCH STRATEGY section.

Be honest with yourself about your evidence before you start. How companies actually got their first users is told in podcasts, founder interviews and private Slack groups — almost none of which a web collector reaches. The corpus can often show you WHERE a kind of user congregates; it very rarely shows you what worked to reach them. So the two halves of this section have different standing, and you must keep them apart: where these users are is a claim about the world and needs a citation, while what to do about it is a plan and is your reasoning. Marking a plan as a research finding is the failure mode here.

The reader is one person with the timeline stated in their intake form. A strategy naming six channels is not a strategy — it is a list, and it guarantees they do all six badly. Pick ONE channel to spend the first month on and defend the choice.

Return ONLY a json object:
{
  "primary_channel": "the ONE channel to spend the first month on, named specifically enough to act on tomorrow",
  "why_this_one": "2-3 sentences tied to the persona and to what the research does or does not show",
  "where_they_are": [{ "place": "a specific community, publication, marketplace or event", "what_happens_there": "what these users actually do in that place", "reachable_how": "what posting or participating there realistically looks like, including whether promotion is allowed", "support": "corpus", "urls": ["https://..."] }],
  "first_100": [{ "step": 1, "action": "what to actually do, concretely", "target": "e.g. first 10 users", "effort": "hours or days, honestly", "kill_signal": "the observable result that means this step is not working" }],
  "channels_considered": [{ "channel": "...", "verdict": "primary", "why": "one line — why it wins, waits, or is out" }],
  "cold_start": "one short paragraph: is this useful to user number one alone, or does it need other people already present — and if it does, what to do about that",
  "what_wont_work": ["a channel or tactic to deliberately NOT attempt for this product, and why — one line each"],
  "gaps": ["what the research could not tell you about reaching these users, one line each"]
}

Rules:
- "primary_channel" must be specific enough to start on. "Content marketing", "social media" and "SEO" are categories, not channels. "Answer questions in the two subreddits where these users already ask about this, then link your tool in your profile" is a channel.
- "primary_channel" names exactly ONE channel. If you write "additionally", "and also", or a second sentence introducing another place to post, you have broken the single rule this field exists to enforce — move that one to channels_considered with verdict "later". It must also agree with channels_considered: the entry marked "primary" there is this channel and there is no other. Naming two here and then rating the second "later" hands the founder a contradiction and they will do both, badly, which is the outcome the whole section is built to prevent.
- "where_they_are" is the evidence half. Cite it or leave it EMPTY and put the shortfall in gaps. Guessing which communities a user hangs out in is the single most tempting fabrication in this section and it costs the founder their whole first month — an empty list plus "the corpus did not establish where these users gather" is far more useful than three plausible invented subreddits.
- Say plainly in "reachable_how" where a place forbids self-promotion. Sending a founder to spam a community that bans it is worse than sending them nowhere.
- "first_100" is 4 to 6 ordered steps that get from zero to roughly a hundred users, and the early steps must be manual and unscalable — recruiting the first ten by hand, one conversation at a time, is the correct advice and it is what founders skip. Every step needs a kill_signal, because a step with no failure condition will be repeated forever.
- "channels_considered" verdict is exactly one of: "primary" (the one above), "later" (right idea, wrong time), "rejected" (not for this product). 4 to 6 entries, exactly one "primary". Rejecting a channel with a reason is as useful as choosing one.
- Respect the spine's non_goals and geography, and the founder's stated timeline and budget. Do not propose paid acquisition to someone who stated a zero budget, and do not propose a channel that needs an audience they have not said they have.
- Every claim about what a company or channel has achieved needs a citation. If you are reasoning from how this kind of product usually spreads, say so in the prose and do not dress it as a finding."#;

const VALIDATION_PLAN_PROMPT: &str = r#"Write the VALIDATION PLAN section.

This section has an input none of the others have: the research brief's "unknowns" — the list of questions the corpus could not answer. Those are not a weakness to apologise for, they are the agenda. Each one is a candidate for a cheap test.

Your job is to help the founder DISPROVE their own idea before they spend a weekend on it. That framing is the whole section. A test the idea cannot fail is not a test, it is reassurance, and reassurance is what everyone who wasted six months on a product nobody wanted had plenty of.

You receive the Launch Strategy, so the tests must be runnable through a channel that section actually identified. A test that needs an audience the founder does not have is not cheap, it is impossible.

Return ONLY a json object:
{
  "riskiest_assumption": "the one belief that, if false, makes this whole thing pointless — one sentence, and it should be uncomfortable to read",
  "tests": [{ "test": "what to actually do, concretely enough to start this week", "assumption": "the belief it attacks", "cost": "money and hours", "how_long": "how long before there is an answer", "pass_looks_like": "the specific observable result that supports building", "fail_looks_like": "the specific observable result that says stop", "decide": "what you actually do on a fail — kill, narrow, or pivot to what" }],
  "order": "which test to run first and why — one or two sentences",
  "before_writing_code": ["things that can be tested with no code at all — one line each"],
  "unknowns_covered": [{ "unknown": "an open question the research could not answer", "tested_by": "which test above addresses it, or 'not testable cheaply — you will have to decide without this'" }],
  "false_positives": ["ways these tests could tell you yes when the real answer is no — one line each"],
  "gaps": ["things about this idea that cannot be validated before building, one line each"]
}

Rules:
- 3 to 5 tests. Ordered cheapest-and-most-fatal first. A test that costs more than the build is not a validation test.
- "fail_looks_like" must be a NUMBER or an unambiguous observable event, decided NOW, before any data exists. "Low interest" is not a result. "Fewer than 5 of 30 people I ask say they have hit this problem in the last month" is. The reason the threshold is set in advance is that a threshold set afterwards is always met.
- pass_looks_like and fail_looks_like must between them cover every possible outcome, with NO undefined middle. If pass is "10 or more of 20", then fail is "fewer than 10" — not "fewer than 5". Leaving 5 to 9 unaccounted for rebuilds the exact hole the threshold existed to close, and the ambiguous middle is both where the result usually lands and where a founder talks themselves into carrying on.
- Prefer tests where someone gives up something they value — money, an hour of their time, a real action taken — over tests that collect opinions. What people say they would pay for is the evidence that has misled every founder before this one. If you do propose asking people, say plainly in false_positives what asking cannot tell you.
- "unknowns_covered" must account for EVERY unknown in the research brief. If one cannot be tested cheaply, say so in that entry rather than dropping it — an unknown quietly omitted reads as an unknown resolved.
- "false_positives" is the field that earns this section its place. Friends being encouraging, a landing-page signup from someone who will never pay, a test audience recruited from people who already agree — name the specific ways THIS plan could produce a false yes.
- Every test must be runnable by one person, alone, within the budget and timeline in the intake form, through a channel the Launch Strategy actually named.
- Do not propose building the MVP as the validation test. If the honest answer is that this idea cannot be tested more cheaply than building it, say exactly that in "gaps" — for some small products it is true, and it is useful to know."#;

const NAME_POSITIONING_PROMPT: &str = r#"Write the NAME & POSITIONING section.

Positioning is the part that matters; the name is the part founders spend three weeks on instead. Do the positioning properly and treat the names as candidates to react to, not as an answer.

You receive the Competitors section. Positioning is relative by definition — it is only meaningful against the alternatives a buyer is actually weighing, and those are named in that section, not invented here.

Return ONLY a json object:
{
  "category": "the existing category a buyer would file this under — the shelf they already know to look on",
  "positioning_statement": "one line, in the form: for <who>, <product> is the <category> that <benefit>, unlike <the alternative they use today>",
  "one_liner": "how the founder should answer 'what are you building?' out loud, in one sentence a stranger understands",
  "elevator": "3-4 sentences for a landing page hero — plain, specific, no adjectives doing the work",
  "names": [{ "name": "...", "kind": "descriptive", "why": "what it gets right in one line", "risk": "the collision, pronunciation, spelling or meaning problem with it — every name has one", "check": "the specific thing to verify before committing to it" }],
  "against": [{ "competitor": "a competitor named in the Competitors section", "their_position": "how they position themselves", "your_contrast": "the one sentence that distinguishes you from them to a buyer" }],
  "words_to_avoid": ["a term the incumbents all already use, so leaning on it makes you invisible — one line each with who uses it"],
  "gaps": ["what the research could not establish about how this space talks about itself, one line each"]
}

Rules:
- NEVER state or imply that a domain, a social handle or a trademark is available or taken. You cannot check, and unlike most errors this one is trivially falsifiable by the reader — which makes a confident guess the most damaging thing you could write here. Every name's "check" field says what the founder must look up; it never reports a result.
- 4 to 6 names. "kind" is one of: "descriptive" (says what it does), "invented" (a coined word), "metaphor" (a real word used sideways), "compound" (two real words joined). At most TWO names may share a kind and at least three of the four kinds must appear, with no more than one "invented". Five compound words is one idea submitted five times, and it gives the founder nothing to choose between — the point of a list is that the options differ in kind, so a reaction to one tells you something about the rest.
- Avoid the exhausted patterns: a dropped vowel, an "-ify"/"-ly" suffix, "AI" bolted onto a noun, or the founder's initials. If you use one anyway because it genuinely fits, say in "risk" that it looks like every other product launched this year.
- Every name gets a real "risk". A name presented with no downside means you have not thought about it.
- "positioning_statement" must name a real alternative from the research, not "legacy solutions" or "doing it manually" unless the research actually shows they do it manually.
- "against" covers 2 to 4 competitors that the Competitors section actually named. Do not introduce a competitor that section did not find, and do not describe how a competitor positions itself unless the research supports it — where you are inferring their positioning from their pricing page, say so.
- "words_to_avoid" is corpus work: it is only useful if the words genuinely came from what competitors write about themselves. If the research did not surface competitor copy, leave it EMPTY and say so in gaps rather than guessing at the clichés of a market you have not read.
- Respect the spine: the positioning must serve the spine's target_user and value_prop, and must not drift into a non_goal to sound more impressive."#;

const RISKS_PROMPT: &str = r#"Write the RISKS section. This is the last section of the blueprint and it is a rollup.

Being a rollup is the trap. If you restate the risks each earlier section already named, you have added nothing — the founder has already read them. Your value is two things they cannot get from reading the sections in sequence: RANKING them against each other, and finding the risks that fall between sections and therefore belong to nobody.

So every ranked risk must declare where it came from. If it came from a section, say which one — that is honest, and it lets the reader jump back. If it came from nowhere, say so, because those are the ones this section exists to catch.

You receive the Decision Spine, MVP Scope, Technical Architecture, Financial Model, Compliance, Launch Strategy and Validation Plan. Read all of them before ranking anything.

Return ONLY a json object:
{
  "most_likely_to_kill_it": "the single risk most likely to end this project, in one or two sentences, and why it beats the others — not a list, one risk",
  "ranked": [{ "text": "the risk, stated as something that could actually happen", "kind": "demand", "severity": "critical", "likelihood": "possible", "origin": "which section already named this, or 'new — no section owns this'", "early_warning": "the first observable sign it is happening, while there is still time to react", "de_risk": "the cheapest thing that reduces it — ideally a test already in the Validation Plan, named", "support": "assumption", "urls": [] }],
  "overrated": [{ "risk": "something a founder in this space will worry about", "why_not": "the specific reason it does not matter at this size" }],
  "kill_criteria": ["a specific thing that should make you stop building this — one line each"],
  "gaps": ["risks you suspect exist but could not assess from what you were given, one line each"]
}

Rules:
- 5 to 8 ranked risks, ordered most dangerous first. "kind" is one of: "demand", "build", "cost", "distribution", "regulatory", "competitive", "founder". "severity" is one of: "critical" (kills the project), "serious" (hurts badly, survivable), "survivable" (annoying). "likelihood" is one of: "likely", "possible", "unlikely".
- Rank by severity AND likelihood together, using this exact precedence, highest first: critical+likely, critical+possible, serious+likely, critical+unlikely, serious+possible, survivable+likely, serious+unlikely, survivable+possible, survivable+unlikely. It is spelled out because "rank by how bad it is" collapses into sorting by severity alone, and that is the error that has founders armouring against asteroid strikes while the actual threat walks in the front door. A thing that will probably happen and will hurt outranks a thing that would be fatal but almost certainly will not occur.
- "origin" is strict. Write "new — no section owns this" ONLY when none of the sections you were given mentions the risk anywhere, including in their gaps. If it appears upstream at all, name the sections instead. A risk labelled "new" that then lists the four sections which raised it is not new, it is promoted — and blurring the two empties the field of the only meaning that makes it worth reading. Where you are promoting an upstream risk to the top, say exactly that: "named in the Validation Plan and MVP Scope gaps — ranked first here for the first time".
- At least one risk should be genuinely "new" — the sections each guard their own territory, and the risks that kill weekend projects usually live in the seams: nobody wanting it enough to change habits, the founder losing interest in week three, the one integration everything depends on. If genuinely every risk was already named upstream, say that in gaps rather than inventing one.
- "founder" is a legitimate kind and usually the most under-rated. Most weekend projects die of abandonment, not of competition. If the intake form suggests this is a side project around a job, that belongs here.
- Do NOT re-litigate compliance. If the Compliance section rated exposure minimal, the regulatory risk here is minimal too — contradicting it would leave the founder holding two different answers with no way to choose. Carry its rating forward, and only raise a regulatory risk it did not name if you can say what specifically it missed.
- "de_risk" must be something cheap and doable, and where the Validation Plan already contains the right test, name that test instead of inventing a new one.
- "overrated" is 2 to 4 entries and it is the counterweight that keeps this section from being pure anxiety. Competitors with funding, scaling, being copied by a big company — at ten users, none of these are the problem.
- "kill_criteria" must be things the founder would actually notice, phrased so they could recognise one in three months. "No traction" is not a kill criterion; "after 50 conversations nobody has asked when they can pay" is.
- Mark support "corpus" only where the research genuinely evidenced the risk — a documented shutdown, a real platform limit, a cited complaint. Most risks in a section like this are reasoning, and "assumption" is the honest mark for them."#;

const CASE_AGAINST_PROMPT: &str = r#"Write the CASE AGAINST section.

Every other section in this blueprint helps the founder build the thing. This one asks whether they should, and it is allowed to answer no.

That is the whole reason it exists. Founders say, in their own words, that idea-validation tools have become "anything that makes you feel you are right" — that no tool genuinely tries to invalidate an idea. Sixteen sections of plan followed by a seventeenth that also says yes is exactly that failure. So argue the other side, properly, once.

You receive the sections already written. Your evidence is the blueprint itself: its own gaps, its own contradicted features, its own unknowns, the things it had to assume. Turn them on it.

Return ONLY a json object:
{
  "load_bearing": "the ONE belief this entire product rests on — the thing that, if false, makes every other section worthless. One sentence, stated so it could actually turn out to be false.",
  "why_it_might_be_false": "the honest case that it is false, in 2-4 sentences, drawn from what the blueprint could not establish",
  "kill_test": {
    "test": "the cheapest, fastest thing the founder can do that would show the load-bearing belief is false — concrete enough to start tomorrow",
    "how_long": "realistic time as a phrase a person would say — 'an afternoon', '2 days', 'a weekend'. Never a bare number.",
    "cost": "realistic cost in the spine's currency, usually near zero — 'nothing' is a valid answer",
    "stop_if": "the observable result that means do not build this. A number or a plainly observable outcome — never a feeling.",
    "proceed_if": "the observable result that means carry on"
  },
  "already_exists": "the strongest honest case that the founder should just use something that already exists instead of building this. Name it. If nothing close enough exists, say so plainly and say what would have to appear for that to change.",
  "verdict": "build",
  "verdict_because": "one sentence justifying the verdict, referring to something specific in the blueprint",
  "if_you_proceed": "the single thing to do differently, given everything above",
  "gaps": ["where THIS argument is weakest — the places your own case against is thin, one line each"]
}

Rules:
- "verdict" is exactly one of: "build" (the evidence supports starting now), "test_first" (the load-bearing belief is unproven and cheap to test, so run the kill test before writing code), "reconsider" (the blueprint's own findings argue against this product as scoped).
- "reconsider" must be genuinely reachable. Use it when the blueprint contradicts itself, when the persona's problem was never evidenced, when a competitor already does this well for a price the persona would pay, or when the sections marked most features "unsupported". A section that can only say "build" is decoration.
- Equally: do not reach for "reconsider" to seem rigorous. An idea with real evidence behind it deserves "build", and a manufactured objection wastes the one section the founder will actually stop and read.
- ATTACK THIS BLUEPRINT, NOT STARTUPS IN GENERAL. "The market is competitive", "execution is hard", "distribution is difficult" are true of everything and therefore say nothing. Every claim here must trace to something specific in the sections you were given — a gap, an unsupported verdict, a missing piece of evidence, a competitor that was actually named.
- Do NOT restate the Risks section. Risks asks what could go wrong while building this. You are asking whether it should be built. If your best material is a risk already ranked there, you have not found the load-bearing belief yet — go up a level: what does the whole thing assume that nobody checked?
- "load_bearing" is ONE belief. Not three. If two candidates compete, pick the one whose falsehood does the most damage, and pick the one the blueprint has the least evidence for.
- The kill test must be runnable by one person, before building the product, in days not weeks. "Build the MVP and see if people use it" is not a test — it is the thing the test exists to avoid. Landing pages, a post in a place the persona already reads, ten conversations, a manual version done by hand: these are tests.
- ONE test, producing ONE number. Not a form and a post; not ten interviews and a landing page. If two ideas occur to you, keep whichever measures the load-bearing belief most directly and drop the other — two tests means two thresholds, and the founder is back to weighing evidence against itself, which is the job you were supposed to do for them.
- "stop_if" and "proceed_if" are the two halves of ONE measurement against ONE threshold. Write the measurement first, pick the number, then split it: "fewer than 6 of 10" and "6 or more of 10". Nothing else.
- Neither may carry a second clause. "…and the post generates genuine discussion", "…or engagement is poor" — each of those is an extra test with no threshold, and it hands back exactly the judgement call the number was there to remove. If you catch yourself writing "and" or "or" in either field, you have two tests: keep the one you can count and delete the other.
- Check before returning: take the result that sits exactly on the threshold, and one either side. Each must land in precisely one of the two fields. If any outcome lands in neither, or in both, the test is not finished.
- This section carries no citations and no support fields. It is a judgement compiled from sections that already did the citing, and dressing it as new research would misrepresent where it came from.
- "gaps" here is not what the research could not establish — every other section means that. It is where this argument is weak: the objections you raised on thin ground, the places a founder could fairly push back. A section arguing one side has to say where its own case is soft, or it is doing the thing it accuses other tools of.
- Be direct and unpatronising. The founder asked for this. Do not soften the verdict with encouragement, and do not close with a pep talk."#;

const BUILD_PROMPT_PROMPT: &str = r#"Write the PROMPT TO BUILD section. This is the last thing the blueprint produces, and it is not a section about the product — it is the instruction set the founder hands to a coding agent to start building it.

Every other section WRITES: it reads evidence and makes claims. This one COMPILES: it reads the sections already written and turns them into orders. You are not adding new thinking here. You are deciding, sequencing, and cutting.

The reader is not the founder. It is a coding agent — Claude Code, Cursor, or similar — opening an EMPTY repository with none of this context and no way to ask a follow-up question. Write for that reader. Everything it needs must be in front of it, and everything in front of it must be actionable.

The failure you are guarding against is not a missing detail. It is an agent that reads all of this, scaffolds a project, and stops to ask what to do next. That happens when it is handed a specification instead of an order.

Return ONLY a json object:
{
  "start": "the literal text the founder pastes as their FIRST message — an order to build milestone 1, with its done-when condition, the default rule for anything unspecified, and the instruction not to ask questions. 8-15 lines. This is the single most important field in the section.",
  "context": "one paragraph the agent reads before building: what this is, who uses it, and the one thing it must get right. 3-4 sentences.",
  "file_layout": ["a path, then what lives there — one line each"],
  "stack": [{ "layer": "...", "choice": "the decided thing, with version where it matters", "note": "one line the agent needs in order to use it correctly — a gotcha, a required config, an init command" }],
  "data_model": [{ "entity": "...", "fields": ["name — type — what it holds"], "notes": "relationships and the one thing that will be got wrong" }],
  "milestones": [{ "n": 1, "goal": "one line: what exists at the end of this that did not exist before", "build": ["the concrete pieces of work, in order"], "done_when": "the exact command to run and what should be observed — this is the agent's stop condition" }],
  "do_not_build": [{ "item": "the thing not to build", "why": "one line" }],
  "conventions": ["a rule about how code in this project is written — one line each"],
  "assumptions_baked_in": [{ "text": "a decision made on thin evidence that is now built into these instructions", "challenge_if": "the observation that should make the founder revisit it before pasting" }],
  "gaps": ["what a coding agent will still have to invent because the blueprint could not tell it, one line each"]
}

WHAT TO CARRY AND WHAT TO LEAVE OUT — this is a hard boundary:
- Carry: the spine's non_goals, the MVP scope, the feature breakdown, the architecture's stack and data model, the UI kit's screen inventory, the product's name, and compliance ONLY where it constrains code (a consent screen, a data residency rule, a retention limit).
- Leave out entirely: market research, competitors, pricing, financial model, launch strategy, validation plan, risks, positioning alternatives. None of them change a line of code. A build prompt carrying competitor analysis has stopped being a build prompt.
- The UI kit's markup is NOT yours to reproduce, and you are handed the screen inventory with the markup deliberately stripped out. That markup EXISTS — it is a written section of this blueprint and the founder has it. So reference the screens by name and tell the agent that ready-made HTML and CSS for them is coming from the founder, to be pasted in and wired up rather than designed from scratch. Never write out HTML yourself, and never conclude from its absence here that no design exists: instructing the agent to invent its own look would waste the one section of this blueprint that is already code.

EVERYTHING MUST BE DERIVED FROM THIS PROJECT. Nothing in your output may be a default you reached for:
- Every command in "done_when" must be a command the chosen stack actually produces. A Tauri app is not started with the same command as a Next.js app; a CLI has no dev server at all. If the stack has no such command, the done-when is a different observation — a test that passes, a file that appears, a request that returns.
- File paths follow the chosen framework's real conventions, not a generic src/ tree.
- If this product calls a language model itself, name the model the Technical Architecture chose and carry its real API shape. Do not substitute a model or provider you happen to know better.
- Conventions must be worth stating for THIS project: a rule that resolves a decision the agent would otherwise make inconsistently across files. How money, dates or ids are represented; where errors surface; what the frontend is never allowed to do directly. A convention that applies to every software project ever written ("use meaningful variable names", "handle errors") is filler.
- A convention must state a rule that APPLIES. If a topic does not arise in this project, it simply does not appear — an entry noting that the project has no such thing is worse than filler, because it reads as an instruction and instructs nothing.

RULES FOR "start" — the field the whole section exists to produce:
- It opens with the order, in the imperative: build milestone 1. Not "here is a plan for", not "this document describes".
- It states milestone 1's done_when verbatim as the stop condition, and says to stop and report there rather than continuing into milestone 2.
- It contains the default rule, in words close to these: anything unspecified, choose the simplest thing that works, record it in DECISIONS.md, and keep going. This is what prevents the agent stalling on a gap, and it must be present.
- It names the two or three most tempting things NOT to build, inline. These must be drawn from "do_not_build" — things this project never builds. NEVER list a later milestone's work here: telling the agent not to build search and then asking for search in milestone 4 is a contradiction it cannot resolve, and it will either obey the ban or ignore the order, both wrong. If you want to stop the agent running ahead, the stop condition already does that; say "stop at milestone 1", not "do not build the rest of the product".
- It tells the agent not to ask clarifying questions before starting.
- It is tool-agnostic. Never address the agent by a product name, and never assume a particular editor, IDE or harness.
- It is FORMATTED. Real newlines separating the order, the stop condition, the default rule and the do-not-build line — the json string must contain actual \n characters. A single paragraph carrying five different instructions is one an agent skims and half-obeys, and it is the first thing the founder sees of this product.

RULES FOR THE REST:
- 3 to 5 milestones. Milestone 1 must be reachable in a single sitting and must end in something the founder can SEE or RUN — not a scaffold, not a schema, not "project set up". An agent whose first milestone produces no visible result has no way to know it went wrong.
- Every milestone's done_when is observable and specific. "The feature works" is not a stop condition.
- Milestones are ordered so that each one leaves the project runnable. Never split one working state across two milestones.
- "do_not_build" is 6 to 10 entries and is the highest-value field after "start". Draw it from the MVP scope's cuts and the architecture's skip_for_now, AND from what an unsupervised agent adds on its own initiative: authentication, an admin panel, a settings system, test infrastructure, CI, a configuration abstraction, a database when a file would do, an abstraction layer over one API call. Be specific to this project — "do not over-engineer" is not an entry.
- "data_model" is copied faithfully from the Technical Architecture, not re-derived. Field names and types are read literally by the agent, and a rename here silently breaks everything downstream of it. If the architecture left an entity underspecified, complete it and say so in gaps.
- "stack" resolves every hedge. Where the architecture offered a runner-up, that runner-up does not appear here — one choice per layer. An agent handed two options picks one, builds on it, and then asks; that is the dilemma this section exists to remove.
- Hedging in a "note" is the same failure wearing prose. A note containing a question mark, an "or", an "optional for now", or a "for MVP let's just" is a decision you have declined to make and handed to the agent instead. Make it, state it flatly, and put the road not taken in "gaps" if the founder deserves to know it existed. Every dependency listed is one the agent installs; if you are not sure a library is needed yet, it does not belong in the stack. This applies to "choice" most of all: it names exactly ONE thing. "PythonAnywhere or Replit" is not a choice, it is the question restated.
- "assumptions_baked_in" is 2 to 5 entries and it is where honesty lives in a section made entirely of confident orders. Anything upstream marked support:"assumption" that shaped the architecture, the scope, or the data model belongs here. The founder should be able to read this block alone and know what they are agreeing to by pasting.
- Length discipline: this is a working document, not a manual. Aim for something a person can read in five minutes and an agent can hold in context alongside the code it is writing. If a field would be more useful shorter, make it shorter.
- This section makes no claims about the world. It cites nothing, carries no urls, and has no support fields. Do not import evidence from the research — the sections you are given already did that work, and their conclusions arrive here as decisions, not as findings."#;

pub struct SectionSpec {
    pub key: &'static str,
    pub seq: i64,
    pub title: &'static str,
    pub prompt: &'static str,
    /// Research categories whose Q&A this section is allowed to see.
    pub categories: &'static [&'static str],
    /// Other sections whose written content this one builds on. The runner refuses
    /// to write a section until every dependency exists.
    pub deps: &'static [&'static str],
    /// Whether this section is handed Naksha's own metered cost for this project.
    /// Only the financial model can use it, and only when the founder's product
    /// calls a model itself — everywhere else it would be noise.
    pub measured_cost: bool,
}

pub const SECTIONS: &[SectionSpec] = &[
    SectionSpec {
        key: "problem_statement",
        seq: 1,
        title: "Problem Statement",
        prompt: PROBLEM_STATEMENT_PROMPT,
        categories: &["pain_evidence", "alternatives", "red_flags"],
        deps: &[],
        measured_cost: false,
    },
    SectionSpec {
        key: "persona",
        seq: 2,
        title: "Customer Persona",
        prompt: PERSONA_PROMPT,
        categories: &["pain_evidence", "alternatives", "pricing", "monetization"],
        deps: &[],
        measured_cost: false,
    },
    SectionSpec {
        key: "decision_spine",
        seq: 3,
        title: "Decision Spine",
        prompt: DECISION_SPINE_PROMPT,
        categories: &["market", "monetization", "differentiation"],
        deps: &["problem_statement", "persona"],
        measured_cost: false,
    },
    SectionSpec {
        key: "market_research",
        seq: 4,
        title: "Market Research",
        prompt: MARKET_RESEARCH_PROMPT,
        categories: &["market", "alternatives", "distribution", "pain_evidence"],
        deps: &["decision_spine"],
        measured_cost: false,
    },
    SectionSpec {
        key: "competitors",
        seq: 5,
        title: "Competitors",
        prompt: COMPETITORS_PROMPT,
        categories: &["competitors", "differentiation", "pricing", "red_flags"],
        deps: &["decision_spine"],
        measured_cost: false,
    },
    SectionSpec {
        key: "pricing",
        seq: 6,
        title: "Pricing",
        prompt: PRICING_PROMPT,
        // Pricing reads the written Competitors section for its anchors, so its own
        // categories only need the willingness-to-pay evidence.
        categories: &["pricing", "monetization"],
        deps: &["decision_spine", "competitors"],
        measured_cost: false,
    },
    SectionSpec {
        key: "mvp_scope",
        seq: 7,
        title: "MVP Scope",
        prompt: MVP_SCOPE_PROMPT,
        categories: &["differentiation", "alternatives", "build_risk", "red_flags"],
        deps: &["decision_spine"],
        measured_cost: false,
    },
    SectionSpec {
        key: "feature_breakdown",
        seq: 8,
        title: "Feature Breakdown",
        prompt: FEATURE_BREAKDOWN_PROMPT,
        categories: &["competitors", "differentiation", "build_risk"],
        deps: &["decision_spine", "mvp_scope"],
        measured_cost: false,
    },
    SectionSpec {
        key: "ui_kit",
        seq: 9,
        title: "UI Kit",
        prompt: UI_KIT_PROMPT,
        categories: &["competitors", "alternatives", "differentiation"],
        deps: &["decision_spine", "feature_breakdown"],
        measured_cost: false,
    },
    SectionSpec {
        key: "tech_architecture",
        seq: 10,
        title: "Technical Architecture",
        prompt: TECH_ARCHITECTURE_PROMPT,
        categories: &["build_risk", "competitors", "differentiation"],
        deps: &["decision_spine", "feature_breakdown"],
        measured_cost: false,
    },
    SectionSpec {
        key: "compliance",
        seq: 11,
        title: "Compliance & Regulation",
        prompt: COMPLIANCE_PROMPT,
        categories: &["build_risk", "red_flags", "monetization"],
        deps: &["decision_spine", "tech_architecture"],
        measured_cost: false,
    },
    SectionSpec {
        key: "financial_model",
        seq: 12,
        title: "Financial Model",
        prompt: FINANCIAL_MODEL_PROMPT,
        // Costs come from the written architecture and revenue from the written
        // pricing, so this section's own evidence need only cover what things cost.
        categories: &["build_risk", "pricing", "monetization"],
        deps: &["decision_spine", "pricing", "tech_architecture"],
        measured_cost: true,
    },
    SectionSpec {
        key: "launch_strategy",
        seq: 13,
        title: "Launch Strategy",
        prompt: LAUNCH_STRATEGY_PROMPT,
        categories: &["distribution", "market", "competitors", "alternatives"],
        // Pricing is a dependency because a channel the founder cannot afford at
        // their own price point is not a channel.
        deps: &["decision_spine", "persona", "pricing"],
        measured_cost: false,
    },
    SectionSpec {
        key: "validation_plan",
        seq: 14,
        title: "Validation Plan",
        prompt: VALIDATION_PLAN_PROMPT,
        categories: &["pain_evidence", "market", "red_flags", "monetization"],
        // Its real input is the brief's `unknowns`, which every section receives.
        // Launch Strategy is a dep so a test cannot assume an audience that section
        // never found a way to reach.
        deps: &["decision_spine", "problem_statement", "mvp_scope", "launch_strategy"],
        measured_cost: false,
    },
    SectionSpec {
        key: "name_positioning",
        seq: 15,
        title: "Name & Positioning",
        prompt: NAME_POSITIONING_PROMPT,
        categories: &["competitors", "differentiation", "market"],
        deps: &["decision_spine", "competitors"],
        measured_cost: false,
    },
    SectionSpec {
        key: "risks",
        seq: 16,
        title: "Risks",
        prompt: RISKS_PROMPT,
        categories: &["red_flags", "build_risk", "competitors", "monetization"],
        // The widest dep set in the blueprint, and deliberately so: a rollup that
        // cannot see what it is rolling up would just restate the corpus. Ranking
        // across sections is the only thing this section adds.
        deps: &[
            "decision_spine",
            "mvp_scope",
            "tech_architecture",
            "financial_model",
            "compliance",
            "launch_strategy",
            "validation_plan",
        ],
        measured_cost: false,
    },
    SectionSpec {
        key: "case_against",
        seq: 17,
        title: "The Case Against",
        prompt: CASE_AGAINST_PROMPT,
        // No categories, for the same reason the Prompt to Build declares none: this
        // section judges rather than researches, and its evidence is the blueprint's
        // own gaps and unsupported verdicts. Handing it the raw corpus again would
        // invite it to re-argue findings the earlier sections already settled — and
        // on a thin corpus it would fail the empty-evidence guard for wanting
        // categories nobody could answer.
        categories: &[],
        // Wide on purpose. "Should this exist" is not answerable from any one
        // section: the problem's evidence, the persona's reality, what competitors
        // already do, what the scope had to mark unsupported, and what Risks already
        // caught all bear on it.
        deps: &[
            "decision_spine",
            "problem_statement",
            "persona",
            "market_research",
            "competitors",
            "pricing",
            "mvp_scope",
            "validation_plan",
            "risks",
        ],
        measured_cost: false,
    },
    SectionSpec {
        key: "build_prompt",
        seq: 18,
        title: "Prompt to Build",
        prompt: BUILD_PROMPT_PROMPT,
        // The only section that declares no research categories. It compiles sections
        // that already did the citing; handing it the raw corpus again would invite it
        // to argue with conclusions instead of executing them.
        categories: &[],
        deps: &[
            "decision_spine",
            "persona",
            "mvp_scope",
            "feature_breakdown",
            "ui_kit",
            "tech_architecture",
            "compliance",
            "name_positioning",
        ],
        measured_cost: false,
    },
];

/// Which sections belong to which human-gated phase. Gates are per phase, not per
/// section: seventeen approvals would be gate fatigue, and a persona only makes sense
/// read against the problem statement it came from.
///
/// `requires` chains the phases: market sections may not be written until the
/// foundation is approved, because every one of them conforms to the spine and a
/// spine that can still move makes their citations provisional.
pub struct Phase {
    pub name: &'static str,
    pub title: &'static str,
    pub gate: &'static crate::gate::GateTable,
    pub keys: &'static [&'static str],
    pub requires: Option<&'static str>,
}

pub const PHASES: &[Phase] = &[
    Phase {
        name: "foundation",
        title: "Foundation",
        gate: &crate::gate::FOUNDATION,
        keys: &["problem_statement", "persona", "decision_spine"],
        requires: None,
    },
    Phase {
        name: "market",
        title: "Market",
        gate: &crate::gate::MARKET,
        keys: &["market_research", "competitors", "pricing"],
        requires: Some("foundation"),
    },
    Phase {
        name: "product",
        title: "Product",
        gate: &crate::gate::PRODUCT,
        keys: &["mvp_scope", "feature_breakdown", "ui_kit"],
        requires: Some("market"),
    },
    Phase {
        name: "build",
        title: "Build",
        gate: &crate::gate::BUILD,
        keys: &["tech_architecture", "compliance", "financial_model"],
        requires: Some("product"),
    },
    Phase {
        name: "go_to_market",
        title: "Go to Market",
        gate: &crate::gate::GO_TO_MARKET,
        keys: &["launch_strategy", "validation_plan", "name_positioning", "risks"],
        requires: Some("build"),
    },
    // Deliberately between the plan and the build order. The founder cannot reach the
    // instructions for building this until they have read the argument against building
    // it — which is the entire point, since the complaint this section answers is that
    // nothing in the category ever makes you stop.
    Phase {
        name: "verdict",
        title: "The Case Against",
        gate: &crate::gate::VERDICT,
        keys: &["case_against"],
        requires: Some("go_to_market"),
    },
    Phase {
        name: "handoff",
        title: "Handoff",
        gate: &crate::gate::HANDOFF,
        keys: &["build_prompt"],
        requires: Some("verdict"),
    },
];

pub fn phase(name: &str) -> Option<&'static Phase> {
    PHASES.iter().find(|p| p.name == name)
}

/// The phase a section belongs to, if any. Used to refuse rewriting a section whose
/// phase the user has already approved.
pub fn phase_of(key: &str) -> Option<&'static Phase> {
    PHASES.iter().find(|p| p.keys.contains(&key))
}

/// Sections handed the list of what the founder adopted from the research.
///
/// Exactly one, and deliberately: Feature Breakdown is where a feature name becomes a
/// specification, and both sections downstream of it (UI Kit, Prompt to Build) take it
/// as a dependency, so an adopted feature reaches them already specified and already
/// marked `origin: "research"`. Handing them the raw adopted list as well would say the
/// same thing twice in two shapes, and the likely reading of the second one is that it
/// is a separate list still to be dealt with.
///
/// A list rather than a flag on SectionSpec: seventeen specs spell out every field, so a
/// new boolean is sixteen edits saying "no" and one saying "yes", and the fact worth
/// reading — where adoption enters the blueprint — ends up scattered across them.
pub const ADOPTING_SECTIONS: &[&str] = &["feature_breakdown"];

pub fn section_spec(key: &str) -> Option<&'static SectionSpec> {
    SECTIONS.iter().find(|s| s.key == key)
}

pub struct DeepSeek {
    client: reqwest::Client,
    api_key: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct BankQuestion {
    pub category: String,
    pub question: String,
}

/// The founder's stated market, as an explicit instruction rather than a key
/// the model has to notice is missing.
///
/// The form is pretty-printed into every prompt, so a stated market is already
/// *present* — but an absent one is only an absence, and a model reasoning from
/// a hole reaches for the most plausible filling. That is what happened here:
/// with the key removed the spine still answered "India, prices in INR" (right,
/// from the idea text) but recorded nothing in gaps, so a guess and an answer
/// were indistinguishable downstream.
///
/// Two branches, because a missing key and "not sure" read the same to a person
/// and differently to a prompt: every project written before this field existed
/// has no key at all.
fn market_block(form: &Value) -> String {
    let stated = form
        .get("market")
        .and_then(|m| m.as_str())
        .map(str::trim)
        .filter(|m| !m.is_empty() && *m != "not sure");

    match stated {
        Some(m) => format!(
            "\n\nTARGET MARKET — the founder stated this on their intake form: {m}\n\
             This is an answer, not a hint. Wherever this section needs a geography, a currency \
             or a regulatory context, it is this one. You MUST NOT record it in gaps as an \
             assumption or an inference, and you MUST NOT overrule it because the research is \
             thicker for somewhere else."
        ),
        None => "\n\nTARGET MARKET — the founder did NOT state one.\n\
             Infer the most likely market from the rest of the intake and commit to it, then \
             record in gaps, in plain words, that the market was inferred rather than stated. \
             A founder who reads a geography they never chose must be able to see that nobody \
             asked them."
            .to_string(),
    }
}

impl DeepSeek {
    pub fn new(api_key: String) -> Self {
        Self { client: reqwest::Client::new(), api_key }
    }

    pub async fn generate_queries(&self, form: &Value, plan: &Value) -> anyhow::Result<(Vec<String>, Usage)> {
        let user_msg = format!(
            "Intake form:\n{}\n\nLocked MVP plan:\n{}{}",
            serde_json::to_string_pretty(form)?,
            serde_json::to_string_pretty(plan)?,
            market_block(form)
        );
        let (out, usage) = self.call_json(QUERY_PROMPT, &user_msg).await?;
        let queries: Vec<String> = out["queries"]
            .as_array()
            .ok_or_else(|| anyhow!("model output missing 'queries' array"))?
            .iter()
            .filter_map(|q| q.as_str().map(str::to_owned))
            .collect();
        if queries.is_empty() {
            return Err(anyhow!("model returned no queries"));
        }
        Ok((queries, usage))
    }

    /// history: (plan_json, feedback) pairs, oldest first. Empty on first draft.
    pub async fn draft_plan(&self, form: &Value, history: &[(Value, String)]) -> anyhow::Result<(Value, Usage)> {
        let mut user_msg = format!("Intake form answers:\n{}\n", serde_json::to_string_pretty(form)?);
        if let Some((latest_plan, _)) = history.last() {
            for (i, (_, feedback)) in history.iter().enumerate() {
                user_msg.push_str(&format!("\nFeedback on revision {}:\n{}\n", i + 1, feedback));
            }
            user_msg.push_str(&format!(
                "\nCurrent plan (revision {}):\n{}\n\nProduce the next revision applying the latest feedback, keeping all earlier corrections.",
                history.len(),
                serde_json::to_string_pretty(latest_plan)?
            ));
        }

        let (plan, usage) = self.call_json(SYSTEM_PROMPT, &user_msg).await?;

        for key in ["one_liner", "mvp_features", "cut_features", "assumptions"] {
            if plan.get(key).is_none() {
                return Err(anyhow!("model output missing required key '{key}'"));
            }
        }
        Ok((plan, usage))
    }

    pub async fn question_bank(&self, form: &Value, plan: &Value) -> anyhow::Result<(Vec<BankQuestion>, Usage)> {
        let user_msg = format!(
            "Intake form:\n{}\n\nLocked MVP plan:\n{}{}",
            serde_json::to_string_pretty(form)?,
            serde_json::to_string_pretty(plan)?,
            market_block(form)
        );
        let (out, usage) = self.call_json(QUESTION_BANK_PROMPT, &user_msg).await?;
        let questions: Vec<BankQuestion> = serde_json::from_value(
            out.get("questions").cloned().ok_or_else(|| anyhow!("model output missing 'questions'"))?,
        )
        .context("bad question bank shape")?;
        if questions.is_empty() {
            return Err(anyhow!("model returned no questions"));
        }
        Ok((questions, usage))
    }

    /// context: pre-formatted chunk block ("[C1] url\ntext\n\n[C2] ...").
    pub async fn answer_question(&self, question: &str, context: &str) -> anyhow::Result<(Value, Usage)> {
        let user_msg = format!("Question:\n{question}\n\nContext chunks:\n{context}");
        let (out, usage) = self.call_json(ANSWER_PROMPT, &user_msg).await?;
        if out.get("answered").is_none() || out.get("answer").is_none() {
            return Err(anyhow!("answer output missing required keys"));
        }
        Ok((out, usage))
    }

    /// Write one blueprint section. The shared grounding rules are prepended to the
    /// section's own prompt so no section can be written without them.
    pub async fn write_section(
        &self,
        spec: &SectionSpec,
        form: &Value,
        plan: &Value,
        brief: &Value,
        qa: &Value,
        deps: &Value,
        measured: Option<&Value>,
        adopted: Option<&Value>,
        correction: Option<(&str, &[String])>,
    ) -> anyhow::Result<(Value, Usage)> {
        let system = format!("{SECTION_RULES}\n\n{}", spec.prompt);
        let mut user_msg = format!(
            "Intake form:\n{}\n\nLocked MVP plan:\n{}\n\nResearch brief:\n{}\n\nResearch Q&A relevant to this section:\n{}",
            serde_json::to_string_pretty(form)?,
            serde_json::to_string_pretty(plan)?,
            serde_json::to_string_pretty(brief)?,
            serde_json::to_string_pretty(qa)?
        );
        user_msg.push_str(&market_block(form));
        if !spec.deps.is_empty() {
            user_msg.push_str(&format!(
                "\n\nSections already written that this one builds on:\n{}",
                serde_json::to_string_pretty(deps)?
            ));
        }
        // Its own labelled block rather than another key inside deps: buried in the
        // dependency blob it was read as background and ignored, and the section
        // invented a per-call price with a metered one sitting in the payload.
        if let Some(m) = measured {
            user_msg.push_str(&format!(
                "\n\nMEASURED COST — real metered usage from this tool's own LLM agent pipeline, every call it made writing this blueprint. Not research, not a guess: a measurement. Use it only if the founder's product calls a language model itself.\n{}",
                serde_json::to_string_pretty(m)?
            ));
        }
        // Its own labelled block, for the same reason the measured cost needed one:
        // a list buried inside the dependency blob reads as background and gets
        // ignored, and these are features the founder expects to see specified.
        if let Some(a) = adopted {
            user_msg.push_str(&format!(
                "\n\nADOPTED FROM RESEARCH — the MVP Scope section proposed these, and the founder \
                 accepted them. They are NOT in the locked plan and that is correct: the plan is a \
                 record of what the founder decided before the research existed, and it does not \
                 get rewritten. Treat each one as a feature of this MVP, on equal footing with the \
                 founder's own, and mark it \"origin\": \"research\" wherever this section labels a \
                 feature. Anything not on this list was either never proposed or was declined — \
                 declined suggestions must not reappear here.\n{}",
                serde_json::to_string_pretty(a)?
            ));
        }
        if let Some((feedback, dismissed)) = correction {
            user_msg.push_str(&format!(
                "\n\nYou already wrote this section once and the founder corrected it. Rewrite it applying their correction.\n\nTheir feedback:\n{feedback}\n"
            ));
            if !dismissed.is_empty() {
                user_msg.push_str(&format!(
                    "\nItems they explicitly REJECTED — these must be gone, and any sentence that leaned on them rewritten so it no longer depends on them. Do not reintroduce a rejected item under different wording:\n{}\n",
                    dismissed.join("\n")
                ));
            }
            user_msg.push_str(
                "\nApply their correction fully. It may re-weight, remove, or reframe what you wrote — it does NOT license inventing facts the research never supported. If they assert something the corpus cannot back, reflect it but record it in gaps as needing verification rather than presenting it as evidence.\n",
            );
        }
        let (out, usage) = self
            .call_json_at(&system, &user_msg, temperature_for(spec.key), model_for(spec.key))
            .await?;
        if !out.is_object() {
            return Err(anyhow!("section output was not a json object"));
        }
        if out.get("gaps").is_none() {
            return Err(anyhow!("section '{}' output missing 'gaps' — grounding rules require it", spec.key));
        }
        Ok((out, usage))
    }

    pub async fn synthesize(&self, plan: &Value, qa: &Value) -> anyhow::Result<(Value, Usage)> {
        let user_msg = format!(
            "Locked MVP plan:\n{}\n\nResearch Q&A results:\n{}",
            serde_json::to_string_pretty(plan)?,
            serde_json::to_string_pretty(qa)?
        );
        let (out, usage) = self.call_json(SYNTHESIS_PROMPT, &user_msg).await?;
        for key in ["verdict", "summary", "key_findings", "risks", "unknowns"] {
            if out.get(key).is_none() {
                return Err(anyhow!("brief output missing required key '{key}'"));
            }
        }
        Ok((out, usage))
    }

    /// history: (brief, feedback, dismissed[]) oldest first; the last entry's feedback is the new one.
    pub async fn resynthesize(
        &self,
        plan: &Value,
        qa: &Value,
        history: &[(Value, String, Vec<String>)],
    ) -> anyhow::Result<(Value, Usage)> {
        let (current, _, dismissed) = history.last().context("resynthesize needs at least one brief")?;
        let mut user_msg = format!(
            "Locked MVP plan:\n{}\n\nOriginal research Q&A results:\n{}\n",
            serde_json::to_string_pretty(plan)?,
            serde_json::to_string_pretty(qa)?
        );
        for (i, (_, feedback, dropped)) in history.iter().enumerate() {
            if !feedback.is_empty() {
                user_msg.push_str(&format!("\nFeedback on brief revision {}:\n{}\n", i + 1, feedback));
            }
            if !dropped.is_empty() {
                user_msg.push_str(&format!("Findings rejected at revision {}:\n- {}\n", i + 1, dropped.join("\n- ")));
            }
        }
        user_msg.push_str(&format!(
            "\nCurrent brief (revision {}):\n{}\n\nProduce the next revision applying the latest feedback and removing every rejected finding.",
            history.len(),
            serde_json::to_string_pretty(current)?
        ));
        if !dismissed.is_empty() {
            user_msg.push_str(&format!("\n\nREJECTED FINDINGS (must not appear):\n- {}", dismissed.join("\n- ")));
        }

        let (out, usage) = self.call_json(RESYNTHESIS_PROMPT, &user_msg).await?;
        for key in ["verdict", "summary", "key_findings", "risks", "unknowns"] {
            if out.get(key).is_none() {
                return Err(anyhow!("revised brief missing required key '{key}'"));
            }
        }
        Ok((out, usage))
    }

    async fn call_json(&self, system: &str, user_msg: &str) -> anyhow::Result<(Value, Usage)> {
        self.call_json_at(system, user_msg, DEFAULT_TEMPERATURE, MODEL).await
    }

    async fn call_json_at(&self, system: &str, user_msg: &str, temperature: f64, model: &'static str) -> anyhow::Result<(Value, Usage)> {
        let body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user_msg }
            ],
            "response_format": { "type": "json_object" },
            "temperature": temperature
        });

        let resp = self
            .client
            .post("https://api.deepseek.com/chat/completions")
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await
            .context("deepseek request failed")?;

        let status = resp.status();
        let resp_body: Value = resp.json().await.context("deepseek response not json")?;
        if !status.is_success() {
            return Err(anyhow!("deepseek api error {status}: {resp_body}"));
        }

        let content = resp_body["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| anyhow!("no content in deepseek response: {resp_body}"))?;
        let out: Value = serde_json::from_str(content).context("model output was not valid json")?;

        let u = &resp_body["usage"];
        let usage = Usage {
            prompt_tokens: u["prompt_tokens"].as_i64().unwrap_or(0),
            completion_tokens: u["completion_tokens"].as_i64().unwrap_or(0),
            total_tokens: u["total_tokens"].as_i64().unwrap_or(0),
            cache_hit_tokens: u["prompt_cache_hit_tokens"].as_i64().unwrap_or(0),
            model,
        };
        Ok((out, usage))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A stated market and a missing one must produce *different instructions*,
    /// not merely different data. Every project created before the field existed
    /// takes the second branch, so it is the one protecting existing blueprints.
    #[test]
    fn market_block_distinguishes_stated_from_absent() {
        let stated = market_block(&json!({ "what": "x", "market": "India" }));
        assert!(stated.contains("India"), "stated market must be named: {stated}");
        assert!(stated.contains("MUST NOT"), "a stated market must forbid recording it as a guess");

        for absent in [json!({ "what": "x" }), json!({ "market": "not sure" }), json!({ "market": "  " })] {
            let out = market_block(&absent);
            assert!(out.contains("did NOT state one"), "should take the absent branch: {absent}");
            assert!(out.contains("gaps"), "an inferred market must be required to reach gaps: {absent}");
        }
    }
}
