import { cache } from "react";
import type { Metadata } from "next";
import { notFound } from "next/navigation";
import { getShared, type SharedBlueprint } from "@/lib/api";
import { SharedView } from "./shared-view";

/* ------------------------------------------------------------------ *
 * /b/<token> — a finished blueprint, public, read-only.
 *
 * A server component. It reads the backend directly rather than through
 * the /api rewrite: that rewrite exists so a browser can reach the
 * backend, and this code already runs somewhere the backend is
 * reachable. It also sends no credential — the route is mounted outside
 * the auth layers, and every request it will ever receive is anonymous.
 *
 * The backend answers 404 for an unknown token, an unfinished blueprint
 * and a private one alike, so all three land on the same not-found page.
 * A 403 would confirm that something exists behind the token, which is
 * the fact the 404 exists to withhold.
 * ------------------------------------------------------------------ */

type Props = { params: Promise<{ token: string }> };

/** One backend read per request, shared by generateMetadata and the page.
 *  Without this the metadata pass and the render pass each fetch, and the
 *  two could disagree about a blueprint that changed between them. */
const load = cache(async (token: string): Promise<SharedBlueprint | null> => getShared(token));

/** The problem statement, in the words the blueprint used. Falls back to the
 *  idea one-liner — never to invented copy, because a share card is the first
 *  thing anyone sees of this product. */
function problemOf(b: SharedBlueprint): string {
  const row = b.sections.find((s) => s.key === "problem_statement");
  const statement = row?.content?.statement;
  const text = typeof statement === "string" && statement.trim() ? statement : b.idea;
  return text.length > 200 ? `${text.slice(0, 197).trimEnd()}…` : text;
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const { token } = await params;
  const b = await load(token);
  if (!b) return { title: "Not found — Naksha", robots: { index: false, follow: false } };

  const title = b.idea.length > 90 ? `${b.idea.slice(0, 87).trimEnd()}…` : b.idea;
  return {
    title: `${title} — a Naksha blueprint`,
    description: problemOf(b),
    openGraph: {
      title: `${title} — a Naksha blueprint`,
      description: problemOf(b),
      type: "article",
    },
    // Deliberate, and a separate decision from "public".
    //
    // Free accounts cannot turn sharing off, so indexing their idea into a
    // search engine is a promise nobody made them. "Anyone with the link" and
    // "findable by strangers who were never given the link" are different
    // products, and only the first one was agreed to. Opt-in indexing belongs
    // with a public gallery, which is a later weekend.
    robots: { index: false, follow: false },
  };
}

export default async function Page({ params }: Props) {
  const { token } = await params;
  const b = await load(token);
  if (!b) notFound();
  return <SharedView b={b} />;
}
