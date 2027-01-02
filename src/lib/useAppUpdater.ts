import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { MESSAGES, type Locale } from "./i18n";
import { isTauriRuntime, type DesktopApi } from "./tauri";
import {
  INITIAL_UPDATE_STATE,
  checkTauriAppUpdate,
  relaunchTauriApp,
  type AppUpdateState,
} from "./updater";

const DEFAULT_INITIAL_DELAY_MS = 1500;
const DEFAULT_RETRY_DELAYS_MS = [30_000, 120_000] as const;
const DEFAULT_PERIODIC_INTERVAL_MS = 2 * 60 * 60 * 1000;
const DEFAULT_FOCUS_COOLDOWN_MS = 10 * 60 * 1000;

export interface UseAppUpdaterOptions {
  enableAutoCheck?: boolean;
  initialDelayMs?: number;
  retryDelaysMs?: readonly number[];
  periodicIntervalMs?: number;
  focusCooldownMs?: number;
}

export function useAppUpdater(
  api: DesktopApi,
  locale: Locale,
  onToast: (msg: string) => void,
  options?: UseAppUpdaterOptions,
) {
  const [updateState, setUpdateState] = useState<AppUpdateState>(INITIAL_UPDATE_STATE);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState<string | null>(null);
  const checkingRef = useRef(false);
  const lastAttemptAtRef = useRef(0);
  const lastFoundVersionRef = useRef<string | null>(null);
  const retryCountRef = useRef(0);
  const retryTimerRef = useRef<number | null>(null);
  const localeRef = useRef(locale);
  const onToastRef = useRef(onToast);
  localeRef.current = locale;
  onToastRef.current = onToast;

  const statusRef = useRef(updateState.status);
  statusRef.current = updateState.status;

  const clearRetryTimer = useCallback(() => {
    if (retryTimerRef.current !== null) {
      window.clearTimeout(retryTimerRef.current);
      retryTimerRef.current = null;
    }
  }, []);

  const handleCheckUpdate = useCallback(
    async (fromMenu = false) => {
      const currentStatus = statusRef.current;
      if (currentStatus === "downloading" || currentStatus === "ready_to_restart") {
        setUpdateModalOpen(true);
        return;
      }
      if (checkingRef.current || currentStatus === "checking") {
        return;
      }
      clearRetryTimer();
      checkingRef.current = true;
      lastAttemptAtRef.current = Date.now();
      const checkedAt = new Date().toISOString();
      statusRef.current = "checking";
      setUpdateState((prev) => ({
        ...prev,
        status: "checking",
        error: null,
        lastCheckedAt: checkedAt,
      }));
      try {
        const checker = api.checkAppUpdate ?? checkTauriAppUpdate;
        const info = await checker();
        retryCountRef.current = 0;
        if (!info) {
          lastFoundVersionRef.current = null;
          statusRef.current = "up_to_date";
          setUpdateState({
            ...INITIAL_UPDATE_STATE,
            status: "up_to_date",
            lastCheckedAt: checkedAt,
          });
          if (fromMenu) {
            onToastRef.current(MESSAGES[localeRef.current].upToDateToast);
          }
          return;
        }
        lastFoundVersionRef.current = info.version;
        setUpdateBannerDismissed(null);
        statusRef.current = "available";
        setUpdateState({
          ...INITIAL_UPDATE_STATE,
          status: "available",
          info,
          lastCheckedAt: checkedAt,
        });
        setUpdateModalOpen(true);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        statusRef.current = "error";
        setUpdateState((prev) => ({
          ...prev,
          status: "error",
          error: msg,
        }));
        if (fromMenu) {
          onToastRef.current(msg);
        }
      } finally {
        checkingRef.current = false;
      }
    },
    [api, clearRetryTimer],
  );

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    void listen("menu-check-updates", () => {
      if (active) {
        void handleCheckUpdate(true);
      }
    })
      .then((fn) => {
        if (!active) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => undefined);
    return () => {
      active = false;
      unlisten?.();
    };
  }, [handleCheckUpdate]);

  const autoEnabled = options?.enableAutoCheck ?? isTauriRuntime();
  const initialDelayMs = options?.initialDelayMs ?? DEFAULT_INITIAL_DELAY_MS;
  const retryDelaysMs = options?.retryDelaysMs ?? DEFAULT_RETRY_DELAYS_MS;
  const periodicIntervalMs = options?.periodicIntervalMs ?? DEFAULT_PERIODIC_INTERVAL_MS;
  const focusCooldownMs = options?.focusCooldownMs ?? DEFAULT_FOCUS_COOLDOWN_MS;

  useEffect(() => {
    if (!autoEnabled) return;
    let active = true;

    const runSilentCheck = () => {
      const currentStatus = statusRef.current;
      if (
        !active ||
        checkingRef.current ||
        currentStatus === "checking" ||
        currentStatus === "downloading" ||
        currentStatus === "ready_to_restart"
      ) {
        return;
      }
      checkingRef.current = true;
      lastAttemptAtRef.current = Date.now();
      const checkedAt = new Date().toISOString();
      const checker = api.checkAppUpdate ?? checkTauriAppUpdate;
      void checker()
        .then((info) => {
          if (!active) return;
          retryCountRef.current = 0;
          if (!info) {
            setUpdateState((prev) => ({ ...prev, lastCheckedAt: checkedAt }));
            return;
          }
          if (statusRef.current === "downloading" || statusRef.current === "ready_to_restart") {
            return;
          }
          if (lastFoundVersionRef.current !== info.version) {
            setUpdateBannerDismissed(null);
          }
          lastFoundVersionRef.current = info.version;
          statusRef.current = "available";
          setUpdateState({
            ...INITIAL_UPDATE_STATE,
            status: "available",
            info,
            lastCheckedAt: checkedAt,
          });
        })
        .catch(() => {
          if (!active) return;
          if (retryCountRef.current < retryDelaysMs.length) {
            const delay = retryDelaysMs[retryCountRef.current]!;
            retryCountRef.current += 1;
            clearRetryTimer();
            retryTimerRef.current = window.setTimeout(() => {
              if (active) runSilentCheck();
            }, delay);
          }
        })
        .finally(() => {
          checkingRef.current = false;
        });
    };

    const initialTimer = window.setTimeout(runSilentCheck, initialDelayMs);
    const periodicTimer = window.setInterval(() => {
      if (Date.now() - lastAttemptAtRef.current >= periodicIntervalMs - 1000) {
        runSilentCheck();
      }
    }, periodicIntervalMs);

    const handleResumeCheck = () => {
      if (document.visibilityState === "hidden") return;
      if (Date.now() - lastAttemptAtRef.current >= focusCooldownMs) {
        runSilentCheck();
      }
    };

    window.addEventListener("focus", handleResumeCheck);
    document.addEventListener("visibilitychange", handleResumeCheck);

    // 收到服务端 WebSocket 新版本敲门信号后，绕过冷却立即静默触发一次官方 latest.json 验签检查
    let unlistenRelease: (() => void) | undefined;
    if (isTauriRuntime()) {
      void listen("desktop-release-available", () => {
        if (active) {
          runSilentCheck();
        }
      })
        .then((fn) => {
          if (!active) {
            fn();
            return;
          }
          unlistenRelease = fn;
        })
        .catch(() => undefined);
    }

    return () => {
      active = false;
      window.clearTimeout(initialTimer);
      window.clearInterval(periodicTimer);
      clearRetryTimer();
      unlistenRelease?.();
      window.removeEventListener("focus", handleResumeCheck);
      document.removeEventListener("visibilitychange", handleResumeCheck);
    };
  }, [
    api,
    autoEnabled,
    clearRetryTimer,
    focusCooldownMs,
    initialDelayMs,
    periodicIntervalMs,
    retryDelaysMs,
  ]);

  async function handleDownloadAndInstall() {
    const info = updateState.info;
    if (!info || statusRef.current === "downloading") return;
    statusRef.current = "downloading";
    setUpdateState((prev) => ({
      ...prev,
      status: "downloading",
      progressPct: null,
      downloadedBytes: 0,
      totalBytes: null,
      error: null,
    }));
    try {
      await info.downloadAndInstall((pct, downloadedBytes, totalBytes) => {
        setUpdateState((prev) => ({
          ...prev,
          status: "downloading",
          progressPct: pct,
          downloadedBytes,
          totalBytes,
        }));
      });
      statusRef.current = "ready_to_restart";
      setUpdateState((prev) => ({
        ...prev,
        status: "ready_to_restart",
        progressPct: 100,
      }));
    } catch (err) {
      statusRef.current = "error";
      setUpdateState((prev) => ({
        ...prev,
        status: "error",
        error: err instanceof Error ? err.message : String(err),
      }));
    }
  }

  async function handleRelaunchUpdate() {
    try {
      const relaunch = api.relaunchApp ?? relaunchTauriApp;
      await relaunch();
    } catch (err) {
      onToastRef.current(err instanceof Error ? err.message : String(err));
    }
  }

  return {
    updateState,
    updateModalOpen,
    setUpdateModalOpen,
    updateBannerDismissed,
    setUpdateBannerDismissed,
    handleCheckUpdate,
    handleDownloadAndInstall,
    handleRelaunchUpdate,
  };
}
