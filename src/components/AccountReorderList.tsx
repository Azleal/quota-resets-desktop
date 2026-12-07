import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView } from "../types";
import { ProviderIcon } from "./ProviderIcon";

export interface AccountReorderListProps {
  accounts: AccountView[];
  locale: Locale;
  theme: "dark" | "light";
  onChangeOrder: (orderedIds: string[]) => void;
}

export function AccountReorderList({
  accounts,
  locale,
  theme,
  onChangeOrder,
}: AccountReorderListProps) {
  const t = MESSAGES[locale];
  const [draggingId, setDraggingId] = useState<string | null>(null);
  const rowRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const prevTopsRef = useRef<Map<string, number>>(new Map());
  const latestAccountsRef = useRef(accounts);
  latestAccountsRef.current = accounts;
  const onChangeRef = useRef(onChangeOrder);
  onChangeRef.current = onChangeOrder;

  function captureTops() {
    const map = new Map<string, number>();
    rowRefs.current.forEach((el, id) => {
      map.set(id, el.getBoundingClientRect().top);
    });
    prevTopsRef.current = map;
  }

  useLayoutEffect(() => {
    const prevTops = prevTopsRef.current;
    if (prevTops.size === 0) return;
    prevTopsRef.current = new Map();

    rowRefs.current.forEach((el, id) => {
      const prevTop = prevTops.get(id);
      if (prevTop === undefined) return;
      const deltaY = prevTop - el.getBoundingClientRect().top;
      if (Math.abs(deltaY) < 1) return;

      el.style.transition = "none";
      el.style.transform = `translateY(${deltaY}px)`;
      void el.offsetHeight;
      el.style.transition = "transform 220ms cubic-bezier(0.2, 0.8, 0.2, 1)";
      el.style.transform = "";
    });
  }, [accounts]);

  function moveByStep(id: string, delta: -1 | 1) {
    const ids = accounts.map((a) => a.id);
    const idx = ids.indexOf(id);
    const nextIdx = idx + delta;
    if (idx < 0 || nextIdx < 0 || nextIdx >= ids.length) return;
    captureTops();
    const copy = [...ids];
    const [moved] = copy.splice(idx, 1);
    if (!moved) return;
    copy.splice(nextIdx, 0, moved);
    onChangeOrder(copy);
  }

  useEffect(() => {
    if (!draggingId) return;

    function handlePointerMove(e: PointerEvent) {
      const currentList = latestAccountsRef.current;
      const fromIdx = currentList.findIndex((a) => a.id === draggingId);
      if (fromIdx < 0) return;

      for (let i = 0; i < currentList.length; i++) {
        const candidate = currentList[i];
        if (!candidate || candidate.id === draggingId) continue;
        const el = rowRefs.current.get(candidate.id);
        if (!el) continue;
        const rect = el.getBoundingClientRect();
        const midY = rect.top + rect.height / 2;
        if ((fromIdx < i && e.clientY > midY) || (fromIdx > i && e.clientY < midY)) {
          captureTops();
          const copy = currentList.map((a) => a.id);
          const [moved] = copy.splice(fromIdx, 1);
          if (!moved) return;
          copy.splice(i, 0, moved);
          onChangeRef.current(copy);
          break;
        }
      }
    }

    function handlePointerUp() {
      setDraggingId(null);
    }

    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", handlePointerUp);
    window.addEventListener("pointercancel", handlePointerUp);
    return () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", handlePointerUp);
      window.removeEventListener("pointercancel", handlePointerUp);
    };
  }, [draggingId]);

  return (
    <div className="reorder-list" role="list" aria-label={t.reorderBtn}>
      {accounts.map((acc, idx) => {
        const meta = PROVIDER_META_MAP[acc.providerId];
        const accent = theme === "light" ? meta.accentLight : meta.accentDark;
        const isPaused = acc.triggerMode === "paused";
        return (
          <div
            key={acc.id}
            ref={(el) => {
              if (el) rowRefs.current.set(acc.id, el);
              else rowRefs.current.delete(acc.id);
            }}
            role="listitem"
            data-reorder-id={acc.id}
            className={`reorder-row ${draggingId === acc.id ? "dragging" : ""}`}
            style={{ ["--card-accent" as string]: accent }}
            onPointerDown={(e) => {
              if ((e.target as HTMLElement).closest("button")) return;
              e.preventDefault();
              setDraggingId(acc.id);
            }}
          >
            <div className="reorder-row-main">
              <span className="reorder-grip" aria-hidden="true">
                ⋮⋮
              </span>
              <span className="reorder-index tabular">{idx + 1}</span>
              <ProviderIcon providerId={acc.providerId} color={accent} size={15} />
              <strong className="reorder-alias">{acc.alias}</strong>
              <span className="reorder-email tabular ellipsis-line">
                {acc.accountEmail ?? t.emailPending}
              </span>
              {acc.planTier ? <span className="tier-badge">{acc.planTier}</span> : null}
              {isPaused ? <span className="status-pill status-paused">{t.statusPausedBadge}</span> : null}
            </div>

            <div className="btn-row no-wrap">
              <button
                type="button"
                className="icon-btn"
                aria-label={`${acc.alias} ${locale === "zh" ? "上移" : "Move Up"}`}
                disabled={idx === 0}
                onClick={() => moveByStep(acc.id, -1)}
              >
                ↑
              </button>
              <button
                type="button"
                className="icon-btn"
                aria-label={`${acc.alias} ${locale === "zh" ? "下移" : "Move Down"}`}
                disabled={idx === accounts.length - 1}
                onClick={() => moveByStep(acc.id, 1)}
              >
                ↓
              </button>
            </div>
          </div>
        );
      })}
    </div>
  );
}
