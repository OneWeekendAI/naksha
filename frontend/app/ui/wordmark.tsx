import { useId } from "react";

/**
 * The "crease" wordmark — the fold reading from the logo directions sheet: a
 * single crease through "naksha", the far panel dropped to half opacity as if
 * catching less light, oxide marking the only place the fold shows.
 */
export function NakshaWordmark({ className = "h-6 w-auto align-middle" }: { className?: string }) {
  const uid = useId();
  const lft = `naksha-crease-lft-${uid}`;
  const rgt = `naksha-crease-rgt-${uid}`;

  return (
    <svg viewBox="0 0 520 170" role="img" aria-label="naksha" className={className}>
      <defs>
        <clipPath id={lft}>
          <polygon points="0,0 246,0 206,170 0,170" />
        </clipPath>
        <clipPath id={rgt}>
          <polygon points="246,0 520,0 520,170 206,170" />
        </clipPath>
      </defs>
      <g clipPath={`url(#${lft})`}>
        <text
          x="30"
          y="118"
          fontSize="104"
          fill="var(--ink)"
          className="font-[family-name:var(--font-serif)]"
        >
          naksha
        </text>
      </g>
      <g clipPath={`url(#${rgt})`} opacity={0.55}>
        <text
          x="30"
          y="118"
          fontSize="104"
          fill="var(--ink)"
          className="font-[family-name:var(--font-serif)]"
        >
          naksha
        </text>
      </g>
      <line x1="246" y1="-4" x2="206" y2="174" stroke="var(--oxide)" strokeWidth="1.25" />
    </svg>
  );
}
