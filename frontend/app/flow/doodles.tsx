/* ------------------------------------------------------------------ *
 * Chapter marks.
 *
 * One drawn mark per chapter, so a reader landing mid-document knows
 * which part of the story they are in before reading a word. Line art
 * only — same pen as the registration marks on sheet 01, no fills, no
 * colour beyond the oxide accent it inherits.
 *
 * Deliberately one mark per chapter, not per section: a mark per section
 * would be decoration competing with the content it sits above.
 * ------------------------------------------------------------------ */

const S = {
  fill: "none",
  stroke: "currentColor",
  strokeWidth: 1.5,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
};

function Frame({ children }: { children: React.ReactNode }) {
  return (
    <svg viewBox="0 0 64 64" width="60" height="60" className="doodle" aria-hidden {...S}>
      {children}
    </svg>
  );
}

/** Prologue — a napkin sketch: the idea before anyone checked it. */
export function MarkIdea() {
  return (
    <Frame>
      <path d="M12 10 L46 8 L52 46 L18 52 Z" style={{ "--len": 160 } as React.CSSProperties} />
      <path
        d="M20 22 C26 18, 30 28, 36 23 S44 20, 45 27"
        style={{ "--len": 60, animationDelay: "0.3s" } as React.CSSProperties}
      />
      <path d="M21 33 L40 31" style={{ "--len": 20, animationDelay: "0.5s" } as React.CSSProperties} />
      <path d="M22 40 L33 39" style={{ "--len": 12, animationDelay: "0.6s" } as React.CSSProperties} />
    </Frame>
  );
}

/** The method — a funnel: many sources in, few answers out. */
export function MarkMethod() {
  return (
    <Frame>
      <circle cx="16" cy="11" r="2.5" style={{ "--len": 18 } as React.CSSProperties} />
      <circle cx="27" cy="8" r="2.5" style={{ "--len": 18, animationDelay: "0.1s" } as React.CSSProperties} />
      <circle cx="38" cy="11" r="2.5" style={{ "--len": 18, animationDelay: "0.2s" } as React.CSSProperties} />
      <circle cx="48" cy="9" r="2.5" style={{ "--len": 18, animationDelay: "0.3s" } as React.CSSProperties} />
      <path d="M10 20 L54 20 L37 38 L37 54 L27 48 L27 38 Z" style={{ "--len": 150, animationDelay: "0.35s" } as React.CSSProperties} />
    </Frame>
  );
}

/** Foundation — a plumb bob: is this straight before anything is built on it. */
export function MarkFoundation() {
  return (
    <Frame>
      <path d="M14 8 L50 8" style={{ "--len": 36 } as React.CSSProperties} />
      <path d="M32 8 L32 38" style={{ "--len": 30, animationDelay: "0.2s" } as React.CSSProperties} />
      <path d="M26 38 L38 38 L32 52 Z" style={{ "--len": 44, animationDelay: "0.45s" } as React.CSSProperties} />
      <path d="M12 56 L52 56" style={{ "--len": 40, animationDelay: "0.6s" } as React.CSSProperties} />
    </Frame>
  );
}

/** Market — a radar sweep: who else is already out there. */
export function MarkMarket() {
  return (
    <Frame>
      <path d="M32 54 A22 22 0 0 1 32 10" style={{ "--len": 70 } as React.CSSProperties} />
      <path d="M32 46 A14 14 0 0 1 32 18" style={{ "--len": 45, animationDelay: "0.2s" } as React.CSSProperties} />
      <path d="M32 38 A6 6 0 0 1 32 26" style={{ "--len": 20, animationDelay: "0.35s" } as React.CSSProperties} />
      <path d="M32 32 L54 14" style={{ "--len": 30, animationDelay: "0.5s" } as React.CSSProperties} />
      <circle cx="46" cy="40" r="2.5" style={{ "--len": 18, animationDelay: "0.7s" } as React.CSSProperties} />
      <circle cx="41" cy="21" r="2.5" style={{ "--len": 18, animationDelay: "0.8s" } as React.CSSProperties} />
    </Frame>
  );
}

/** Product — a crate with the lid lifted: what is actually in the box. */
export function MarkProduct() {
  return (
    <Frame>
      <path d="M14 26 L32 18 L50 26 L32 34 Z" style={{ "--len": 80 } as React.CSSProperties} />
      <path d="M14 26 L14 44 L32 52 L32 34" style={{ "--len": 60, animationDelay: "0.25s" } as React.CSSProperties} />
      <path d="M50 26 L50 44 L32 52" style={{ "--len": 42, animationDelay: "0.4s" } as React.CSSProperties} />
      <path d="M20 14 L38 6 L54 13" style={{ "--len": 42, animationDelay: "0.55s" } as React.CSSProperties} />
    </Frame>
  );
}

/** Build — a truss: the part that has to hold weight. */
export function MarkBuild() {
  return (
    <Frame>
      <path d="M8 48 L32 10 L56 48 Z" style={{ "--len": 140 } as React.CSSProperties} />
      <path d="M18 32 L46 32" style={{ "--len": 28, animationDelay: "0.35s" } as React.CSSProperties} />
      <path d="M18 32 L32 48 L46 32" style={{ "--len": 44, animationDelay: "0.5s" } as React.CSSProperties} />
      <path d="M4 56 L60 56" style={{ "--len": 56, animationDelay: "0.7s" } as React.CSSProperties} />
    </Frame>
  );
}

/** Go to market — a paper dart on a plotted trajectory. */
export function MarkLaunch() {
  return (
    <Frame>
      <path d="M6 54 C18 50, 30 40, 38 24" strokeDasharray="4 4" style={{ "--len": 60 } as React.CSSProperties} />
      <path d="M52 8 L34 22 L40 26 Z" style={{ "--len": 50, animationDelay: "0.35s" } as React.CSSProperties} />
      <path d="M52 8 L40 26 L48 34 Z" style={{ "--len": 50, animationDelay: "0.5s" } as React.CSSProperties} />
    </Frame>
  );
}

/** The handoff — a rolled drawing passed on. */
export function MarkHandoff() {
  return (
    <Frame>
      <path d="M18 16 L18 44" style={{ "--len": 28 } as React.CSSProperties} />
      <path
        d="M18 16 C12 16, 12 24, 18 24 M18 44 C12 44, 12 52, 18 52"
        style={{ "--len": 40, animationDelay: "0.2s" } as React.CSSProperties}
      />
      <path d="M18 16 L44 12 L44 40 L18 44" style={{ "--len": 90, animationDelay: "0.35s" } as React.CSSProperties} />
      <path d="M40 52 L56 52 M50 46 L56 52 L50 58" style={{ "--len": 40, animationDelay: "0.6s" } as React.CSSProperties} />
    </Frame>
  );
}

/** Act VI — a balance, tipped. Not the blind scales of a fair hearing: this
 *  chapter argues one side on purpose, and the beam should look like it has
 *  already moved. */
export function MarkVerdict() {
  return (
    <Frame>
      <path d="M32 14 L32 44" style={{ "--len": 30 } as React.CSSProperties} />
      <path d="M24 50 L40 50" style={{ "--len": 16, animationDelay: "0.15s" } as React.CSSProperties} />
      <path d="M32 44 L27 50 M32 44 L37 50" style={{ "--len": 16, animationDelay: "0.2s" } as React.CSSProperties} />
      <path d="M13 20 L51 27" style={{ "--len": 39, animationDelay: "0.3s" } as React.CSSProperties} />
      <path d="M13 20 L13 27" style={{ "--len": 7, animationDelay: "0.45s" } as React.CSSProperties} />
      <path d="M6 27 Q13 37 20 27" style={{ "--len": 20, animationDelay: "0.5s" } as React.CSSProperties} />
      <path d="M51 27 L51 32" style={{ "--len": 5, animationDelay: "0.55s" } as React.CSSProperties} />
      <path d="M45 32 Q51 39 57 32" style={{ "--len": 18, animationDelay: "0.6s" } as React.CSSProperties} />
    </Frame>
  );
}

export const MARKS: Record<string, () => React.JSX.Element> = {
  plan: MarkIdea,
  method: MarkMethod,
  foundation: MarkFoundation,
  market: MarkMarket,
  product: MarkProduct,
  build: MarkBuild,
  go_to_market: MarkLaunch,
  verdict: MarkVerdict,
  handoff: MarkHandoff,
};
