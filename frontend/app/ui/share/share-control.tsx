"use client";

import { useCallback, useEffect, useState } from "react";
import { api, type SharePayload, type Visibility } from "@/lib/api";

/* ------------------------------------------------------------------ *
 * The share control, rendered in the /flow/[id] masthead.
 *
 * Three states, and every fact in all three arrives in one server
 * payload: whether the blueprint is finished, what is still missing,
 * whether this owner may choose a visibility, and what a stranger
 * actually gets right now.
 *
 * Nothing here is computed locally. No plan constant, no counting of
 * written sections, no "is this the last phase" arithmetic. The agent
 * keys page hardcoded AGENT_KEY_LIMIT and started lying to users the
 * moment the server's limit moved; the fix is not a better constant, it
 * is having no constant at all.
 *
 * Errors follow the same discipline one level down: a 4xx carries the
 * server's own sentence and we print it, because only the server knows
 * which rule refused. Our copy appears only where the server never got
 * to answer.
 * ------------------------------------------------------------------ */

/** Server-written clauses, joined into one sentence. The clauses are printed
 *  verbatim — they name phases by title ("Go to Market"), and rewriting them
 *  here is how a frontend starts inventing product state. */
function asProse(blockers: string[]): string {
  if (blockers.length === 0) return "";
  if (blockers.length === 1) return `${blockers[0]}.`;
  const head = blockers.slice(0, -1);
  const tail = blockers[blockers.length - 1];
  return `${head.join(", ")}, and ${tail}.`;
}

export function ShareControl({ projectId }: { projectId: string }) {
  const [share, setShare] = useState<SharePayload | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  /** Private has been chosen but not applied — the lapse disclosure is on
   *  screen and waiting. The consequence is stated where it happens rather
   *  than in /pricing, because surprise is the failure mode. */
  const [confirming, setConfirming] = useState(false);

  // The backend returns a path, not a URL: it does not know this site's host
  // and must not guess it. The host is added here, after mount, so the server
  // render and the first client render agree.
  const [origin, setOrigin] = useState("");
  useEffect(() => setOrigin(window.location.origin), []);

  useEffect(() => {
    let live = true;
    api
      .getShare(projectId)
      .then((r) => live && setShare(r))
      .catch((e: Error) => live && setErr(e.message))
      .finally(() => live && setLoading(false));
    return () => {
      live = false;
    };
  }, [projectId]);

  const apply = useCallback(
    async (v: Visibility) => {
      setBusy(true);
      setErr(null);
      try {
        // The POST returns the same shape as the GET, so the control re-renders
        // from the server's answer rather than from what we asked for.
        setShare(await api.setShare(projectId, v));
        setConfirming(false);
      } catch (e) {
        setErr((e as Error).message);
      } finally {
        setBusy(false);
      }
    },
    [projectId],
  );

  if (loading) {
    return <p className="stamp mt-5">checking whether this can be shared…</p>;
  }

  if (!share) {
    return err ? <p className="prose-serif mt-5 text-[0.95rem] text-[var(--bad)]">{err}</p> : null;
  }

  const url = share.path ? `${origin}${share.path}` : "";

  return (
    <div className="mt-5 max-w-2xl border-t border-[var(--rule)] pt-4">
      <p className="stamp">sharing</p>

      {!share.complete ? (
        /* No link and no toggle — not a disabled one. An unfinished blueprint
           has nothing to hand a stranger, so the control says what is left
           instead of offering a control that cannot work. */
        <p className="prose-serif mt-2 text-[0.97rem]">
          Sharing unlocks when the blueprint is finished. {asProse(share.blockers)}
        </p>
      ) : (
        <>
          <div className="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-2">
            <code className="min-w-0 flex-1 break-all border border-[var(--rule)] bg-[var(--paper)] px-2.5 py-1.5 font-mono text-[12.5px] text-[var(--ink-soft)]">
              {url}
            </code>
            <button
              type="button"
              className="stamp shrink-0 border px-2.5 py-1.5 transition-colors"
              style={{
                borderColor: copied ? "var(--ok)" : "var(--rule)",
                color: copied ? "var(--ok)" : "var(--muted)",
              }}
              onClick={() => {
                navigator.clipboard.writeText(url).then(
                  () => {
                    setCopied(true);
                    setTimeout(() => setCopied(false), 1600);
                  },
                  () => setCopied(false),
                );
              }}
            >
              {copied ? "copied" : "copy link"}
            </button>
          </div>

          {share.can_control ? (
            <>
              <div className="mt-3 flex flex-wrap items-center gap-2">
                {(["public", "private"] as Visibility[]).map((v) => {
                  const on = share.visibility === v;
                  return (
                    <button
                      key={v}
                      type="button"
                      className="stamp border px-2.5 py-1 transition-colors disabled:opacity-40"
                      aria-pressed={on}
                      disabled={busy}
                      style={{
                        borderColor: on ? "var(--ink)" : "var(--rule)",
                        background: on ? "var(--ink)" : "transparent",
                        color: on ? "var(--sheet)" : "var(--muted)",
                      }}
                      onClick={() => {
                        if (on) return;
                        // Public applies straight away; private stops to show
                        // what a lapse would do to it.
                        if (v === "private") setConfirming(true);
                        else {
                          setConfirming(false);
                          void apply("public");
                        }
                      }}
                    >
                      {v}
                    </button>
                  );
                })}
                {busy && <span className="stamp">saving…</span>}
              </div>

              {confirming && (
                <div className="mt-3 border-l-2 border-[var(--warn)] bg-[var(--warn-wash)] px-3.5 py-3">
                  <p className="field-label" style={{ color: "var(--warn)" }}>
                    before you make it private
                  </p>
                  <p className="prose-serif mt-1.5 text-[0.97rem]">
                    Private lasts as long as your plan does. If it lapses, this blueprint becomes
                    public again — Naksha keeps your choice and restores it the moment you
                    re-subscribe, but it will not hold a private blueprint private on a free plan.
                  </p>
                  <div className="mt-3 flex flex-wrap items-center gap-3">
                    <button type="button" className="press" disabled={busy} onClick={() => void apply("private")}>
                      {busy ? "saving…" : "make it private"}
                    </button>
                    <button
                      type="button"
                      className="ghost"
                      disabled={busy}
                      onClick={() => setConfirming(false)}
                    >
                      keep it public
                    </button>
                  </div>
                </div>
              )}

              {/* The two fields answer different questions, and this is the case
                  where they disagree: the owner chose private, the plan no
                  longer carries it, and a stranger with the link is reading it
                  right now. Saying so is the whole mitigation. */}
              {share.visibility === "private" && share.effective_visibility === "public" && (
                <p className="prose-serif mt-3 text-[0.97rem] text-[var(--warn)]">
                  You chose private, but your plan no longer covers it — anyone with this link can
                  read the blueprint right now. Re-subscribe and your choice takes effect again.
                </p>
              )}

              {share.effective_visibility === "private" && (
                <p className="stamp mt-3 normal-case tracking-normal">
                  The link is yours to keep. Nobody else can open it while this is private.
                </p>
              )}
            </>
          ) : (
            /* No toggle at all rather than a dead one. A control that is
               present and inert reads as a bug in the product; a sentence
               reads as the deal. */
            <p className="prose-serif mt-3 text-[0.97rem]">
              Free blueprints are public. Upgrade to make a blueprint private.
            </p>
          )}
        </>
      )}

      {/* Set as prose, not as a `stamp`: this is very often the server's own
          sentence, and `.stamp` uppercases (it outranks Tailwind's
          `normal-case`, which lives in a layer). A refusal shouted in capitals
          reads as a log line that leaked into the page. */}
      {err && <p className="prose-serif mt-3 text-[0.95rem] text-[var(--bad)]">{err}</p>}
    </div>
  );
}
