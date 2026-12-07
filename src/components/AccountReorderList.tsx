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

interface DragSession {
  id: string;
  startClientY: number;
  baseTops: number[];
  rowHeight: number;
  rowPitch: number;
  left: number;
  top: number;
  width: number;
}

interface SwapGuard {
  blockedTargetIdx: number;
  mustPassClientY: number;
  blockWhenGreater: boolean;
}

export function AccountReorderList({
  accounts,
  locale,
  theme,
  onChangeOrder,
}: AccountReorderListProps) {
  const t = MESSAGES[locale];
  const [dragSession, setDragSession] = useState<DragSession | null>(null);
  const ghostRef = useRef<HTMLDivElement | null>(null);
  const rowRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const prevTopsRef = useRef<Map<string, number>>(new Map());
  const swapGuardRef = useRef<SwapGuard | null>(null);
  const latestAccountsRef = useRef(accounts);
  latestAccountsRef.current = accounts;
  const onChangeRef = useRef(onChangeOrder);
  onChangeRef.current = onChangeOrder;

  function captureTops(excludeId?: string) {
    const map = new Map<string, number>();
    rowRefs.current.forEach((el, id) => {
      if (id === excludeId) return;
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
      el.style.transform = `translate3d(0, ${deltaY}px, 0)`;
      void el.offsetHeight;
      el.style.transition = "transform 200ms cubic-bezier(0.22, 1, 0.36, 1)";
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

  function startDrag(e: React.PointerEvent<HTMLDivElement>, accId: string) {
    if ((e.target as HTMLElement).closest("button")) return;
    if (typeof e.button === "number" && e.button !== 0) return;
    const rowEl = rowRefs.current.get(accId);
    if (!rowEl) return;
    e.preventDefault();

    const rects = accounts.map((a) => rowRefs.current.get(a.id)?.getBoundingClientRect());
    const validTops = rects.filter((r): r is DOMRect => Boolean(r)).map((r) => r.top);
    const selfRect = rowEl.getBoundingClientRect();
    const pitch =
      validTops.length >= 2 && validTops[1] !== undefined && validTops[0] !== undefined
        ? Math.max(24, validTops[1] - validTops[0])
        : selfRect.height + 8;

    swapGuardRef.current = null;
    setDragSession({
      id: accId,
      startClientY: e.clientY,
      baseTops: validTops,
      rowHeight: selfRect.height,
      rowPitch: pitch,
      left: selfRect.left,
      top: selfRect.top,
      width: selfRect.width,
    });
  }

  useEffect(() => {
    if (!dragSession) return;
    const session = dragSession;

    function handlePointerMove(e: PointerEvent) {
      const deltaY = e.clientY - session.startClientY;
      if (ghostRef.current) {
        ghostRef.current.style.transform = `translate3d(0, ${deltaY}px, 0)`;
      }

      const currentList = latestAccountsRef.current;
      const fromIdx = currentList.findIndex((a) => a.id === session.id);
      if (fromIdx < 0 || currentList.length < 2) return;

      const ghostCenterY = session.top + deltaY + session.rowHeight / 2;
      const anchorTop = session.baseTops[fromIdx] ?? session.top + fromIdx * session.rowPitch;
      const slotCenter = anchorTop + session.rowHeight / 2;
      const threshold = Math.max(8, session.rowPitch * 0.36);

      let candidateIdx = fromIdx;
      let movingDown = false;
      if (ghostCenterY >= slotCenter + threshold && fromIdx < currentList.length - 1) {
        candidateIdx = fromIdx + 1;
        movingDown = true;
      } else if (ghostCenterY <= slotCenter - threshold && fromIdx > 0) {
        candidateIdx = fromIdx - 1;
      }

      if (candidateIdx === fromIdx) return;

      const guard = swapGuardRef.current;
      if (guard && guard.blockedTargetIdx === candidateIdx) {
        const stillBlocked = guard.blockWhenGreater
          ? e.clientY > guard.mustPassClientY
          : e.clientY < guard.mustPassClientY;
        if (stillBlocked) return;
      }

      const deadband = Math.max(12, session.rowPitch * 0.28);
      swapGuardRef.current = {
        blockedTargetIdx: fromIdx,
        mustPassClientY: movingDown ? e.clientY - deadband : e.clientY + deadband,
        blockWhenGreater: movingDown,
      };

      captureTops(session.id);
      const copy = currentList.map((a) => a.id);
      const [moved] = copy.splice(fromIdx, 1);
      if (!moved) return;
      copy.splice(candidateIdx, 0, moved);
      onChangeRef.current(copy);
    }

    function handlePointerUp() {
      swapGuardRef.current = null;
      setDragSession(null);
    }

    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", handlePointerUp);
    window.addEventListener("pointercancel", handlePointerUp);
    return () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", handlePointerUp);
      window.removeEventListener("pointercancel", handlePointerUp);
    };
  }, [dragSession]);

  const draggedAccount = dragSession
    ? accounts.find((a) => a.id === dragSession.id) ?? null
    : null;
  const draggedIndex = dragSession
    ? accounts.findIndex((a) => a.id === dragSession.id)
    : -1;

  function renderRowContent(acc: AccountView, idx: number, accent: string, isGhost = false) {
    const isPaused = acc.triggerMode === "paused";
    return (
      <>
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

        {!isGhost ? (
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
        ) : null}
      </>
    );
  }

  return (
    <div className="reorder-list" role="list" aria-label={t.reorderBtn}>
      {accounts.map((acc, idx) => {
        const meta = PROVIDER_META_MAP[acc.providerId];
        const accent = theme === "light" ? meta.accentLight : meta.accentDark;
        const isPlaceholder = dragSession?.id === acc.id;

        return (
          <div
            key={acc.id}
            ref={(el) => {
              if (el) rowRefs.current.set(acc.id, el);
              else rowRefs.current.delete(acc.id);
            }}
            role="listitem"
            data-reorder-id={acc.id}
            className={`reorder-row ${isPlaceholder ? "reorder-row-placeholder" : ""}`}
            style={{
              ["--card-accent" as string]: accent,
              ...(isPlaceholder ? { minHeight: `${dragSession.rowHeight}px` } : {}),
            }}
            onPointerDown={(e) => startDrag(e, acc.id)}
          >
            {isPlaceholder ? (
              <span className="reorder-placeholder-hint">
                {locale === "zh" ? `目标位置 #${idx + 1}` : `Drop slot #${idx + 1}`}
              </span>
            ) : (
              renderRowContent(acc, idx, accent)
            )}
          </div>
        );
      })}

      {dragSession && draggedAccount ? (
        <div
          ref={ghostRef}
          className="reorder-row reorder-ghost-floating"
          aria-hidden="true"
          style={{
            position: "fixed",
            left: `${dragSession.left}px`,
            top: `${dragSession.top}px`,
            width: `${dragSession.width}px`,
            ["--card-accent" as string]:
              theme === "light"
                ? PROVIDER_META_MAP[draggedAccount.providerId].accentLight
                : PROVIDER_META_MAP[draggedAccount.providerId].accentDark,
          }}
        >
          {renderRowContent(
            draggedAccount,
            draggedIndex >= 0 ? draggedIndex : 0,
            theme === "light"
              ? PROVIDER_META_MAP[draggedAccount.providerId].accentLight
              : PROVIDER_META_MAP[draggedAccount.providerId].accentDark,
            true,
          )}
        </div>
      ) : null}
    </div>
  );
}
