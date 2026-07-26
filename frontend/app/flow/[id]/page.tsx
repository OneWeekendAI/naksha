import Blueprint from "../blueprint";

/** Sheet 02 — one project's blueprint, addressable by id. */
export default async function Page({ params }: { params: Promise<{ id: string }> }) {
  const { id } = await params;
  return <Blueprint projectId={id} />;
}
