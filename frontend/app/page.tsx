"use client";

import { useEffect, useState, FormEvent } from "react";
import { useRouter } from "next/navigation";
import { api, type ProjectSummary } from "@/lib/api";

const stages = ["just an idea", "validated with people", "started building", "stuck mid-build", "not sure"];
const kinds = ["startup attempt", "side project", "hackathon", "client work", "learning project", "not sure"];
const times = ["a weekend", "a few weeks", "a few months", "ongoing", "not sure"];
const skills = ["non-technical", "can code a bit", "experienced dev", "team", "not sure"];
const budgets = ["₹0", "free tiers + small spend", "can pay for what's needed", "not sure"];

export default function Home() {
  const router = useRouter();
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const [existing, setExisting] = useState<ProjectSummary[]>([]);

  useEffect(() => {
    api.listProjects().then((r) => setExisting(r.projects)).catch(() => {});
  }, []);

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    setError("");
    setBusy(true);
    setStatus("Drafting your plan…");
    try {
      const form = Object.fromEntries(new FormData(e.currentTarget).entries()) as Record<string, string>;
      const data = await api.createProject(form);
      router.push(`/project/${data.project_id}`);
    } catch (err) {
      setError((err as Error).message);
      setStatus("");
      setBusy(false);
    }
  }

  return (
    <main className="mx-auto max-w-2xl px-5 py-10 pb-24">
      <h1 className="text-2xl font-semibold">Naksha</h1>
      <p className="text-[color:var(--muted)] mt-1 mb-2">
        Fill the form. Get a draft MVP plan. Correct it until it&apos;s right.
      </p>
      <p className="mb-8">
        <a href="/flow" className="text-sm underline text-[color:var(--muted)]">
          flow map — every stage with dummy data →
        </a>
      </p>

      <form onSubmit={submit} className="space-y-5">
        <Field label="What are you building?" hint="(2–3 sentences)">
          <textarea name="what" rows={3} required className={textareaCls} />
        </Field>

        <Field label="Who is it for?" hint="(one line)">
          <input name="who" required className={inputCls} />
        </Field>

        <Select label="What stage are you at?" name="stage" options={stages} />
        <Select label="What is this?" name="type" options={kinds} />
        <Select label="Time you can give it" name="time" options={times} />
        <Select label="Your skill level" name="skill" options={skills} />
        <Select label="Budget for tools & infra" name="budget" options={budgets} />

        <Field label="Anything already decided?" hint="(optional — stack, existing code, constraints)">
          <textarea name="decided" rows={2} className={textareaCls} />
        </Field>

        <div className="flex items-center gap-3 pt-2">
          <button type="submit" disabled={busy} className={btnPrimary}>
            Draft my MVP plan
          </button>
          <span className="text-sm text-[color:var(--muted)]">{status}</span>
        </div>
        {error && <p className="text-[color:var(--accent)] whitespace-pre-wrap">{error}</p>}
      </form>

      <hr className="my-10 border-[color:var(--line)]" />

      <div>
        <label className="block font-semibold text-sm mb-2">
          Or open an existing project <span className="text-[color:var(--muted)] font-normal">({existing.length})</span>
        </label>
        {existing.length === 0 ? (
          <p className="text-sm text-[color:var(--muted)]">No projects yet.</p>
        ) : (
          <ul className="border border-[color:var(--line)] rounded-lg divide-y divide-[color:var(--line)] bg-[color:var(--panel)] overflow-hidden">
            {existing.map((p) => (
              <li key={p.id}>
                <button
                  type="button"
                  onClick={() => router.push(`/project/${p.id}`)}
                  className="w-full text-left px-4 py-3 hover:bg-[color:var(--bg)]"
                >
                  <div className="flex items-center gap-2 text-sm font-medium">
                    <span className="truncate">{p.one_liner || "(no one-liner)"}</span>
                    {p.locked && <span className="text-xs text-[color:var(--accent)] shrink-0">✓ locked</span>}
                  </div>
                  <div className="text-xs text-[color:var(--muted)] mt-0.5 flex gap-3">
                    <span>rev {p.revision}</span>
                    <span>{p.page_count} pages</span>
                    <span>{new Date(p.created_at).toLocaleString()}</span>
                    <span className="font-mono truncate">{p.id.slice(0, 8)}</span>
                  </div>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </main>
  );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div>
      <label className="block font-semibold text-sm mb-1.5">
        {label} {hint && <span className="text-[color:var(--muted)] font-normal">{hint}</span>}
      </label>
      {children}
    </div>
  );
}

function Select({ label, name, options }: { label: string; name: string; options: string[] }) {
  return (
    <Field label={label}>
      <select name={name} defaultValue={options[0]} className={inputCls}>
        {options.map((o) => (
          <option key={o}>{o}</option>
        ))}
      </select>
    </Field>
  );
}

const inputCls =
  "w-full px-3 py-2 rounded-lg border border-[color:var(--line)] bg-[color:var(--panel)] focus:outline-none focus:border-[color:var(--accent)]";
const textareaCls = `${inputCls} resize-y`;
const btnPrimary =
  "font-semibold px-5 py-2 rounded-lg bg-[color:var(--ink)] text-[color:var(--bg)] disabled:opacity-50 disabled:cursor-wait";
const btnSecondary =
  "font-semibold px-4 py-2 rounded-lg border border-[color:var(--line)] bg-[color:var(--panel)] text-[color:var(--ink)] disabled:opacity-40";
