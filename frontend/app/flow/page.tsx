import { redirect } from "next/navigation";

/** A blueprint without a project is nothing to look at — send them to the shelf. */
export default function Page() {
  redirect("/");
}
