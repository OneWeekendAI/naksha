"use client";

import { useEffect, useState } from "react";

type Theme = "light" | "dark";

/** Flips the sheet between paper and ink. Falls back to the OS until touched. */
export function ThemeToggle() {
  const [theme, setTheme] = useState<Theme | null>(null);

  useEffect(() => {
    const stored = (localStorage.getItem("naksha-theme") as Theme | null) ?? null;
    const system: Theme = window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
    setTheme(stored ?? system);
  }, []);

  function flip() {
    const next: Theme = theme === "dark" ? "light" : "dark";
    setTheme(next);
    document.documentElement.dataset.theme = next;
    localStorage.setItem("naksha-theme", next);
  }

  return (
    <button type="button" onClick={flip} className="stamp hover:text-[var(--oxide)] transition-colors">
      {theme === "dark" ? "paper" : "ink"}
    </button>
  );
}
