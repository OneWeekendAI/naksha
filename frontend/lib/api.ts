export type Usage = {
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
  cache_hit_tokens: number;
  cost_usd: number;
};

export type PlanDraft = {
  one_liner: string;
  mvp_features: { name: string; detail: string; priority: number }[];
  cut_features: { name: string; reason: string }[];
  assumptions: { text: string; kind?: string }[];
};

export type Revision = {
  revision: number;
  plan: PlanDraft;
  feedback: string | null;
  created_at: string;
  locked_at: string | null;
};

export type ProjectDetail = {
  id: string;
  created_at: string;
  form: Record<string, string>;
  revisions: Revision[];
  usage_totals: { calls: number; total_tokens: number; cost_usd: number };
};

export type PageRow = {
  id: string;
  url: string;
  title: string | null;
  query: string;
  word_count: number;
  fetched_at: string;
};

export type PageDetail = PageRow & { project_id: string; content: string };

export type CollectStats = {
  queries_total: number;
  searches_ok: number;
  searches_failed: number;
  candidate_urls: number;
  fetched_ok: number;
  fetch_failed: number;
  too_thin: number;
  pages_stored: number;
  target: number;
};

export type VectorizeStats = {
  pages: number;
  chunks: number;
  avg_chunk_words: number;
  duration_ms: number;
};

export type Citation = { chunk_id: string; url: string; title: string | null; score: number };

export type Claim = {
  text: string;
  confidence: "high" | "medium" | "low";
  citations: Citation[];
};

export type RetrievedChunk = {
  label: string;
  chunk_id: string;
  url: string;
  title: string | null;
  score: number;
};

export type Answer = {
  answered: boolean;
  answer: string;
  claims: Claim[];
  gaps: string;
  retrieved: RetrievedChunk[];
};

export type ResearchAnswer = {
  seq: number;
  question: string;
  category: string;
  answer: Answer;
};

export type Brief = {
  verdict: string;
  summary: string;
  key_findings: { finding: string; category: string; urls: string[] }[];
  plan_impacts: { impact: string; kind: "confirm" | "change" | "cut" | "add" }[];
  risks: string[];
  unknowns: string[];
};

export type BriefRevision = {
  revision: number;
  brief: Brief;
  feedback: string | null;
  dismissed: string[];
  created_at: string;
  locked_at: string | null;
};

export type ResearchState = {
  chunk_stats: { chunks: number; pages: number; avg_words: number };
  answers: ResearchAnswer[];
  brief_revisions: BriefRevision[];
  locked: boolean;
};

export type ChunkDetail = {
  id: string;
  page_id: string;
  seq: number;
  content: string;
  word_count: number;
  url: string;
  title: string | null;
};

/** Sections are shaped per key, so content stays loosely typed and the renderer
 *  walks it generically. `support` marks corpus-traced facts vs the model's own
 *  reasoning — the whole point of the grounding rules. */
export type SectionEvidence = { text?: string; item?: string; price?: string; support: "corpus" | "assumption"; urls: string[] };

export type SectionContent = Record<string, unknown> & { gaps?: string[] };

export type SectionRow = {
  key: string;
  title: string;
  seq: number;
  revision: number;
  status: "done" | "failed";
  content: SectionContent;
  error: string | null;
  created_at: string;
  locked_at: string | null;
};

export type SectionCatalogEntry = { key: string; title: string; seq: number; categories: string[] };

export type SectionsState = { sections: SectionRow[]; available: SectionCatalogEntry[] };

/** What generating this blueprint has actually cost, metered per model call. */
export type CostBucket = { calls: number; tokens: number; cost_usd: number };
export type CostState = {
  model: string;
  calls: number;
  total_tokens: number;
  cost_usd: number;
  per_call_usd: number;
  per_1k_tokens_usd: number;
  by_stage: (CostBucket & { stage: string })[];
  by_purpose: (CostBucket & { purpose: string })[];
};

export type PhaseRevision = {
  revision: number;
  feedback: string | null;
  dismissed: string[];
  created_at: string;
  locked_at: string | null;
};

export type PhaseState = {
  phase: string;
  title: string;
  keys: string[];
  /** Phase that must be approved before these sections may be written. */
  requires: string | null;
  /** Whether that prerequisite is in fact approved. Null when there is none. */
  requires_locked: boolean | null;
  revisions: PhaseRevision[];
  locked: boolean;
};

export type PhaseCatalogEntry = { phase: string; title: string; keys: string[]; requires: string | null };

export type SectionRunResult = {
  key: string;
  title: string;
  seq: number;
  revision: number;
  content: SectionContent;
  usage: { total_tokens: number; cost_usd: number };
  duration_ms: number;
  evidence_answers: number;
};

/* ------------------------------------------------------------------ *
 * Runs.
 *
 * Everything that calls a model or the network is a job, not a request:
 * the POST returns 202 with a run id and the work happens elsewhere. So
 * these endpoints report that the work *started*, and the only honest
 * source of truth for whether it is still going is the server.
 *
 * That is deliberate rather than incidental. Progress held in React
 * state is lost by a refresh and invisible to a second tab, while the
 * job carries on regardless — the UI would say idle about a run that is
 * very much alive.
 * ------------------------------------------------------------------ */

/** What a POST that starts a job actually returns. */
export type Enqueued = { run_id: string; task: string; status: "queued" };

/** Progress is merged in by whoever is doing the work, so its shape varies
 *  by task: the collector publishes its queries, a section group counts
 *  itself off. Anything reading it must treat every key as optional. */
export type RunProgress = {
  current?: string | null;
  done?: number;
  total?: number;
  queries?: string[];
  stats?: CollectStats;
  result?: unknown;
};

export type RunRow = {
  id: string;
  task: string;
  /** A `running` row past the staleness cutoff is reported as failed — a
   *  container that is evicted never writes its own failure. */
  status: "queued" | "running" | "done" | "failed";
  progress: RunProgress | null;
  error: string | null;
  execution_name: string | null;
  created_at: string;
  started_at: string | null;
  finished_at: string | null;
};

export type RunsState = { active: RunRow | null; runs: RunRow[] };

/* ------------------------------------------------------------------ *
 * Adoptions.
 *
 * MVP Scope annotates the locked plan and never rewrites it, so what the
 * research says is missing arrives as a proposal. Adopting one is the
 * founder's act, recorded separately, which is what lets a feature spec
 * later say where it came from.
 * ------------------------------------------------------------------ */

/** One of MVP Scope's `missing` entries — a suggestion, not yet a feature. */
export type Recommendation = {
  text: string;
  /** How hard the research argues for it. "strong" means the corpus
   *  contradicts shipping without it, not that it would be nice. */
  strength?: "strong" | "worth_considering" | "optional";
  because?: string;
  support?: "corpus" | "assumption";
  urls?: string[];
};

export type Adoption = {
  id: string;
  source_section: string;
  text: string;
  because: string | null;
  strength: string | null;
  adopted_at: string;
};

export type AdoptionsState = { adopted: Adoption[]; source: string };

async function req<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(`/api${path}`, {
    ...init,
    headers: { "Content-Type": "application/json", ...(init?.headers ?? {}) },
    cache: "no-store",
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error((data as { error?: string }).error ?? res.statusText);
  return data as T;
}

export type ProjectSummary = {
  id: string;
  created_at: string;
  one_liner: string;
  revision: number;
  locked: boolean;
  page_count: number;
};

export const api = {
  listProjects: () => req<{ projects: ProjectSummary[] }>("/projects"),
  createProject: (form: Record<string, string>) =>
    req<{ project_id: string; revision: number; plan: PlanDraft; usage: Usage }>(
      "/projects",
      { method: "POST", body: JSON.stringify({ form }) },
    ),
  giveFeedback: (id: string, feedback: string) =>
    req<{ project_id: string; revision: number; plan: PlanDraft; usage: Usage }>(
      `/projects/${id}/feedback`,
      { method: "POST", body: JSON.stringify({ feedback }) },
    ),
  approve: (id: string) => req<{ locked_at: string }>(`/projects/${id}/approve`, { method: "POST" }),
  getProject: (id: string) => req<ProjectDetail>(`/projects/${id}`),
  collect: (id: string) => req<Enqueued>(`/projects/${id}/collect`, { method: "POST" }),
  listPages: (id: string) => req<{ count: number; pages: PageRow[] }>(`/projects/${id}/pages`),
  getPage: (pageId: string) => req<PageDetail>(`/pages/${pageId}`),
  vectorize: (id: string) => req<Enqueued>(`/projects/${id}/vectorize`, { method: "POST" }),
  runResearch: (id: string) => req<Enqueued>(`/projects/${id}/research`, { method: "POST" }),
  listRuns: (id: string) => req<RunsState>(`/projects/${id}/runs`),
  listAdoptions: (id: string) => req<AdoptionsState>(`/projects/${id}/adoptions`),
  /** Sends the whole set to keep — unticking is a POST without that text. */
  setAdoptions: (id: string, texts: string[]) =>
    req<AdoptionsState>(`/projects/${id}/adoptions`, {
      method: "POST",
      body: JSON.stringify({ texts }),
    }),
  getResearch: (id: string) => req<ResearchState>(`/projects/${id}/research`),
  reviseBrief: (id: string, feedback: string, dismissed: string[]) =>
    req<{ revision: number; brief: Brief; usage: Usage }>(`/projects/${id}/research/feedback`, {
      method: "POST",
      body: JSON.stringify({ feedback, dismissed }),
    }),
  approveResearch: (id: string) =>
    req<{ locked_at: string }>(`/projects/${id}/research/approve`, { method: "POST" }),
  getChunk: (chunkId: string) => req<ChunkDetail>(`/chunks/${chunkId}`),
  getSections: (id: string) => req<SectionsState>(`/projects/${id}/sections`),
  getCost: (id: string) => req<CostState>(`/projects/${id}/cost`),
  runSection: (id: string, key: string) =>
    req<Enqueued>(`/projects/${id}/sections/${key}`, { method: "POST" }),
  listPhases: () => req<{ phases: PhaseCatalogEntry[] }>("/phases"),
  getPhase: (id: string, phase: string) => req<PhaseState>(`/projects/${id}/phases/${phase}`),
  revisePhase: (id: string, phase: string, feedback: string, dismissed: string[]) =>
    req<{ revision: number; rewritten: SectionRunResult[]; failed: { key: string; error: string }[] }>(
      `/projects/${id}/phases/${phase}/feedback`,
      { method: "POST", body: JSON.stringify({ feedback, dismissed }) },
    ),
  approvePhase: (id: string, phase: string) =>
    req<{ phase: string; locked_at: string; sections: string[] }>(
      `/projects/${id}/phases/${phase}/approve`,
      { method: "POST" },
    ),
  runSections: (id: string, keys?: string[]) =>
    req<Enqueued>(`/projects/${id}/sections`, {
      method: "POST",
      body: JSON.stringify({ keys: keys ?? null }),
    }),
};
