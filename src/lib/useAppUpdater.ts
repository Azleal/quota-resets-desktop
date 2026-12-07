import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { MESSAGES, type Locale } from "./i18n";
import { desktopApi, isTauriRuntime, type DesktopApi } from "./tauri";
import {
  INITIAL_UPDATE_STATE,
  checkTauriAppUpdate,
  relaunchTauriApp,
  type AppUpdateState,
} from "./updater";

export function useAppUpdater(api: DesktopApi, locale: Locale, onToast: (msg: string) => void) {
  const [updateState, setUpdateState] = useState<AppUpdateState>(INITIAL_UPDATE_STATE);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState<string | null>(null);
  const manualTriggeredRef = useRef(false);
  const localeRef = useRef(locale);
  const onToastRef = useRef(onToast);
  localeRef.current = locale;
  onToastRef.current = onToast;

  const statusRef = useRef(updateState.status);
  statusRef.current = updateState.status;

  const handleCheckUpdate = useCallback(
    async (fromMenu = false) => {
      const currentStatus = statusRef.current;
      if (currentStatus === "downloading" || currentStatus === "ready_to_restart") {
        setUpdateModalOpen(true);
        return;
      }
      if (currentStatus === "checking") {
        return;
      }
      manualTriggeredRef.current = true;
      statusRef.current = "checking";
      setUpdateState((prev) => ({ ...prev, status: "checking", error: null }));
      try {
        const checker = api.checkAppUpdate ?? checkTauriAppUpdate;
        const info = await checker();
        if (!info) {
          statusRef.current = "up_to_date";
          setUpdateState({
            ...INITIAL_UPDATE_STATE,
            status: "up_to_date",
          });
          if (fromMenu) {
            onToastRef.current(MESSAGES[localeRef.current].upToDateToast);
          }
          return;
        }
        setUpdateBannerDismissed(null);
        statusRef.current = "available";
        setUpdateState({
          ...INITIAL_UPDATE_STATE,
          status: "available",
          info,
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
      }
    },
    [api],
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

  useEffect(() => {
    if (!isTauriRuntime() && !api.checkAppUpdate) return;
    if (!isTauriRuntime() && api !== desktopApi) return;
    let active = true;
    const timer = window.setTimeout(() => {
      if (manualTriggeredRef.current) return;
      const checker = api.checkAppUpdate ?? checkTauriAppUpdate;
      void checker()
        .then((info) => {
          if (!active || !info || manualTriggeredRef.current) return;
          setUpdateState((prev) =>
            prev.status === "idle"
              ? {
                  ...INITIAL_UPDATE_STATE,
                  status: "available",
                  info,
                }
              : prev,
          );
        })
        .catch(() => undefined);
    }, 4500);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [api]);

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
