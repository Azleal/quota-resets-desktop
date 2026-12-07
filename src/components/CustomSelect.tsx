import { useEffect, useId, useRef, useState, type ReactNode } from "react";

export interface CustomSelectOption {
  value: string;
  label: string;
  leading?: ReactNode;
}

export interface CustomSelectProps {
  id?: string;
  ariaLabel?: string;
  value: string;
  options: CustomSelectOption[];
  disabled?: boolean;
  onChange: (nextValue: string) => void;
}

export function CustomSelect({
  id,
  ariaLabel,
  value,
  options,
  disabled = false,
  onChange,
}: CustomSelectProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const generatedId = useId();
  const listboxId = `${id ?? generatedId}-listbox`;

  const selected = options.find((opt) => opt.value === value) ?? options[0] ?? null;

  useEffect(() => {
    if (!open) return;

    function handleOutside(e: MouseEvent) {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    }

    function handleKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setOpen(false);
      }
    }

    document.addEventListener("mousedown", handleOutside);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handleOutside);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open]);

  function moveSelection(delta: number) {
    if (options.length === 0) return;
    const currIdx = Math.max(
      0,
      options.findIndex((o) => o.value === value),
    );
    const nextIdx = (currIdx + delta + options.length) % options.length;
    const target = options[nextIdx];
    if (target) onChange(target.value);
  }

  return (
    <div ref={rootRef} className="custom-select">
      <button
        id={id}
        type="button"
        role="combobox"
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        data-value={value}
        disabled={disabled}
        className={`field-input custom-select-trigger ${open ? "is-open" : ""}`}
        onClick={() => setOpen((prev) => !prev)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            if (!open) setOpen(true);
            else moveSelection(1);
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            if (!open) setOpen(true);
            else moveSelection(-1);
          }
        }}
      >
        <span className="custom-select-value">
          {selected?.leading ? <span className="custom-select-icon">{selected.leading}</span> : null}
          <span className="ellipsis-line">{selected?.label ?? "--"}</span>
        </span>
        <span className={`custom-select-chevron ${open ? "rotated" : ""}`} aria-hidden="true">
          <svg width="12" height="12" viewBox="0 0 12 12" fill="none">
            <path
              d="M2.5 4.25L6 7.75L9.5 4.25"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </span>
      </button>

      {open ? (
        <ul id={listboxId} role="listbox" aria-label={ariaLabel} className="custom-select-menu">
          {options.map((opt) => {
            const isSelected = opt.value === value;
            return (
              <li key={opt.value} role="option" aria-selected={isSelected}>
                <button
                  type="button"
                  className={`custom-select-option ${isSelected ? "selected" : ""}`}
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                >
                  {opt.leading ? <span className="custom-select-icon">{opt.leading}</span> : null}
                  <span className="custom-select-option-label">{opt.label}</span>
                  {isSelected ? <span className="custom-select-check">✓</span> : null}
                </button>
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
}
