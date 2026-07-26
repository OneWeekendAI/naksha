"use client";

import { useEffect, useLayoutEffect, useRef, useState } from "react";

/* ------------------------------------------------------------------ *
 * Inline controls that live inside a sentence.
 *
 * The brief on the home page is one paragraph with the answers written
 * into it, so every control has to behave like a word: size itself to
 * its content, wrap with the line, and never open a box that breaks
 * the run of text.
 * ------------------------------------------------------------------ */

export type Option = { value: string; label: string };

/** A text field that grows with what is typed and wraps inside the sentence. */
export function GrowText({
  name,
  value,
  onChange,
  placeholder,
  ariaLabel,
  multiline = false,
  onEnter,
}: {
  name: string;
  value: string;
  onChange: (v: string) => void;
  placeholder: string;
  ariaLabel: string;
  multiline?: boolean;
  onEnter?: () => void;
}) {
  const ref = useRef<HTMLTextAreaElement>(null);

  // The mirror sizes the grid cell; it needs the placeholder when empty so
  // the blank still reads as a blank of the right length.
  const shadow = value || placeholder;

  function keyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === "Enter" && !multiline && !e.metaKey) {
      e.preventDefault();
      onEnter?.();
    }
  }

  return (
    <span className="grow" data-shadow={shadow} data-filled={value.trim().length > 0}>
      <textarea
        ref={ref}
        name={name}
        rows={1}
        cols={1}
        value={value}
        aria-label={ariaLabel}
        placeholder={placeholder}
        spellCheck
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={keyDown}
      />
    </span>
  );
}

/** A word in the sentence you can swap — opens a small list under itself. */
export function Slot({
  value,
  options,
  onChange,
  placeholder,
  ariaLabel,
}: {
  value: string | null;
  options: Option[];
  onChange: (v: string) => void;
  placeholder: string;
  ariaLabel: string;
}) {
  const [open, setOpen] = useState(false);
  const [cursor, setCursor] = useState(0);
  const [flip, setFlip] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const pop = useRef<HTMLSpanElement>(null);

  const chosen = options.find((o) => o.value === value) ?? null;

  useEffect(() => {
    if (!open) return;
    setCursor(Math.max(0, options.findIndex((o) => o.value === value)));

    function away(e: MouseEvent) {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false);
    }
    document.addEventListener("mousedown", away);
    return () => document.removeEventListener("mousedown", away);
  }, [open, options, value]);

  // Keep the list on screen when the word sits near the right edge.
  useLayoutEffect(() => {
    if (!open || !pop.current) return;
    const box = pop.current.getBoundingClientRect();
    setFlip(box.right > window.innerWidth - 12);
  }, [open]);

  function keyDown(e: React.KeyboardEvent) {
    if (!open) {
      if (e.key === "Enter" || e.key === " " || e.key === "ArrowDown") {
        e.preventDefault();
        setOpen(true);
      }
      return;
    }
    if (e.key === "Escape") {
      setOpen(false);
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setCursor((c) => (c + 1) % options.length);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setCursor((c) => (c - 1 + options.length) % options.length);
    } else if (e.key === "Enter" || e.key === "Tab") {
      e.preventDefault();
      onChange(options[cursor].value);
      setOpen(false);
    }
  }

  return (
    <span ref={wrap} className="relative inline-block">
      <button
        type="button"
        className="slot"
        data-filled={!!chosen}
        data-open={open}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={ariaLabel}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={keyDown}
      >
        {chosen ? chosen.label : placeholder}
      </button>

      {open && (
        // Spans, not divs: this list lives inside a <p> of running text.
        <span
          ref={pop}
          className="popover"
          role="listbox"
          aria-label={ariaLabel}
          style={{ top: "calc(100% + 8px)", left: flip ? "auto" : 0, right: flip ? 0 : "auto" }}
        >
          <span className="stamp block px-3 pt-2.5 pb-1.5">{ariaLabel}</span>
          <span className="block h-px bg-[var(--rule-soft)]" />
          {options.map((o, i) => (
            <button
              key={o.value}
              type="button"
              role="option"
              aria-selected={o.value === value}
              className="opt"
              data-active={i === cursor}
              data-chosen={o.value === value}
              onMouseEnter={() => setCursor(i)}
              onClick={() => {
                onChange(o.value);
                setOpen(false);
              }}
            >
              <span
                className="tick shrink-0"
                data-on={o.value === value}
                style={{ transform: o.value === value ? "rotate(45deg)" : undefined }}
              />
              <span>{o.label}</span>
            </button>
          ))}
        </span>
      )}
    </span>
  );
}
