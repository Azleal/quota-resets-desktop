import { useEffect, useRef, useState } from "react";
import { desktopApi, isTauriRuntime, type DesktopApi } from "./tauri";
import {
  INITIAL_UPDATE_STATE,
  checkTauriAppUpdate,
  relaunchTauriApp,
  type AppUpdateState,
} from "./updater";

export function useAppUpdater(api: DesktopApi, onError: (msg: string) => void) {
  const [updateState, setUpdateState] = useState<AppUpdateState>(INITIAL_UPDATE_STATE);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState<string | null>(null);
  const manualTriggeredRef = useRef(false);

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

  async function handleCheckUpdate() {
    manualTriggeredRef.current = true;
    setUpdateState((prev) => ({ ...prev, status: "checking", error: null }));
    try {
      const checker = api.checkAppUpdate ?? checkTauriAppUpdate;
      const info = await checker();
      if (!info) {
        setUpdateState({
          ...INITIAL_UPDATE_STATE,
          status: "up_to_date",
        });
        return;
      }
      setUpdateBannerDismissed(null);
      setUpdateState({
        ...INITIAL_UPDATE_STATE,
        status: "available",
        info,
      });
      setUpdateModalOpen(true);
    } catch (err) {
      setUpdateState((prev) => ({
        ...prev,
        status: "error",
        error: err instanceof Error ? err.message : String(err),
      }));
    }
  }

  async function handleDownloadAndInstall() {
    const info = updateState.info;
    if (!info) return;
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
      setUpdateState((prev) => ({
        ...prev,
        status: "ready_to_restart",
        progressPct: 100,
      }));
    } catch (err) {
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
      onError(err instanceof Error ? err.message : String(err));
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
