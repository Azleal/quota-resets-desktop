import { useEffect, useState } from "react";
import type { AccountView } from "../types";

export function useNowTick(enabled: boolean): number {
  const [nowMs, setNowMs] = useState(() => Date.now());

  useEffect(() => {
    if (!enabled) return;
    setNowMs(Date.now());
    const timer = window.setInterval(() => {
      setNowMs(Date.now());
    }, 1000);
    return () => window.clearInterval(timer);
  }, [enabled]);

  return nowMs;
}

export function resolveLiveRemainingSeconds(account: AccountView, nowMs: number): number | null {
  if (!account.supportsAutoWarmup) {
    if (account.nextResetAt) {
      const resetMs = Date.parse(account.nextResetAt);
      if (Number.isFinite(resetMs)) {
        return Math.max(0, Math.floor((resetMs - nowMs) / 1000));
      }
    }
    return account.remainingSeconds;
  }

  if (account.status === "ready_idle") {
    return null;
  }

  if (account.nextResetAt) {
    const resetMs = Date.parse(account.nextResetAt);
    if (Number.isFinite(resetMs)) {
      return Math.max(0, Math.floor((resetMs - nowMs) / 1000));
    }
  }

  if (account.windowStartedAt && account.windowDurationMinutes > 0) {
    const startedMs = Date.parse(account.windowStartedAt);
    if (Number.isFinite(startedMs) && startedMs <= nowMs + 60_000) {
      const derivedResetMs = startedMs + account.windowDurationMinutes * 60_000;
      return Math.max(0, Math.floor((derivedResetMs - nowMs) / 1000));
    }
  }

  return account.remainingSeconds;
}
