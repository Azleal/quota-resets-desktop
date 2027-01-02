import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { desktopApi, isTauriRuntime, type DesktopApi } from "./tauri";
import type {
  AccountProfile,
  AppSettings,
  DashboardSnapshot,
  StrategyTemplateRecord,
  TriggerMode,
} from "../types";

const EMPTY_BROWSER_SNAPSHOT: DashboardSnapshot = {
  settings: {
    globalMode: "auto",
    probeIntervalSeconds: 60,
    osNotifications: true,
    webhookUrl: "",
    locale: "zh",
    theme: "dark",
    telemetryEnabled: true,
  },
  accounts: [],
  templates: [],
  pulses: [],
  logs: [],
  logFilePath: null,
  lastPulseSyncAt: null,
  lastPulseStatus: null,
};

/**
 * 桌面端仪表盘状态控制器：统一管理快照 epoch 防乱序、事件监听、轮询、Toast 与全部变更动作。
 */
export function useDashboardController(api: DesktopApi) {
  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [busyAccounts, setBusyAccounts] = useState<Record<string, "probing" | "triggering">>({});
  const [toast, setToast] = useState<string | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const snapshotEpochRef = useRef(0);

  function showToast(msg: string) {
    setToast(msg);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToast(null);
      toastTimerRef.current = null;
    }, 3600);
  }

  function commitSnapshot(next: DashboardSnapshot) {
    snapshotEpochRef.current += 1;
    setSnapshot(next);
  }

  function commitMutationSnapshot(expectedEpoch: number, next: DashboardSnapshot) {
    if (snapshotEpochRef.current === expectedEpoch) {
      snapshotEpochRef.current += 1;
      setSnapshot(next);
      return;
    }
    const pollEpoch = snapshotEpochRef.current;
    void api
      .getDashboard()
      .then((latest) => {
        if (snapshotEpochRef.current === pollEpoch) {
          commitSnapshot(latest);
        }
      })
      .catch(() => undefined);
  }

  useEffect(() => {
    let active = true;
    const initEpoch = snapshotEpochRef.current;
    const load =
      isTauriRuntime() || api !== desktopApi
        ? api.getDashboard()
        : Promise.resolve(EMPTY_BROWSER_SNAPSHOT);

    load
      .then((res) => {
        if (active && snapshotEpochRef.current === initEpoch) {
          commitSnapshot(res);
        }
      })
      .catch((err) => {
        if (active) setToast(err instanceof Error ? err.message : String(err));
      });

    let unlisten: (() => void) | undefined;
    if (isTauriRuntime() && api === desktopApi) {
      void listen("dashboard-updated", () => {
        const pollEpoch = snapshotEpochRef.current;
        void api
          .getDashboard()
          .then((res) => {
            if (active && snapshotEpochRef.current === pollEpoch) {
              commitSnapshot(res);
            }
          })
          .catch(() => undefined);
      })
        .then((fn) => {
          if (!active) {
            fn();
            return;
          }
          unlisten = fn;
        })
        .catch(() => undefined);
    }

    const timer = window.setInterval(() => {
      if (isTauriRuntime() || api !== desktopApi) {
        const pollEpoch = snapshotEpochRef.current;
        void api
          .getDashboard()
          .then((res) => {
            if (active && snapshotEpochRef.current === pollEpoch) {
              commitSnapshot(res);
            }
          })
          .catch(() => undefined);
      }
    }, 15_000);

    return () => {
      active = false;
      window.clearInterval(timer);
      unlisten?.();
    };
  }, [api]);

  useEffect(() => {
    if (!snapshot) return;
    document.documentElement.dataset.theme = snapshot.settings.theme;
    document.documentElement.lang = snapshot.settings.locale === "zh" ? "zh-CN" : "en";
  }, [snapshot]);

  useEffect(() => {
    return () => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, []);

  async function runGuardedAction(action: () => Promise<void>) {
    try {
      await action();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleUpdateSettings(next: AppSettings) {
    const callEpoch = (snapshotEpochRef.current += 1);
    commitMutationSnapshot(callEpoch, await api.updateSettings(next));
  }

  async function handleSetMode(mode: TriggerMode) {
    await runGuardedAction(async () => {
      const callEpoch = (snapshotEpochRef.current += 1);
      commitMutationSnapshot(callEpoch, await api.setGlobalMode(mode));
    });
  }

  async function handleSaveAccount(acc: AccountProfile) {
    const callEpoch = (snapshotEpochRef.current += 1);
    commitMutationSnapshot(callEpoch, await api.upsertAccount(acc));
  }

  async function handleDeleteAccount(id: string) {
    await runGuardedAction(async () => {
      const callEpoch = (snapshotEpochRef.current += 1);
      commitMutationSnapshot(callEpoch, await api.deleteAccount(id));
    });
  }

  async function handleSaveTemplate(tpl: StrategyTemplateRecord, syncAccounts: boolean) {
    const callEpoch = (snapshotEpochRef.current += 1);
    commitMutationSnapshot(callEpoch, await api.upsertStrategyTemplate(tpl, syncAccounts));
  }

  async function handleDeleteTemplate(id: string) {
    const callEpoch = (snapshotEpochRef.current += 1);
    commitMutationSnapshot(callEpoch, await api.deleteStrategyTemplate(id));
  }

  async function handleResetTemplate(id: string, syncAccounts: boolean) {
    const locale = snapshot?.settings.locale ?? "en";
    const callEpoch = (snapshotEpochRef.current += 1);
    commitMutationSnapshot(
      callEpoch,
      await api.resetBuiltinStrategyTemplate(id, syncAccounts),
    );
    showToast(
      locale === "zh"
        ? "已恢复内置模板默认配置"
        : "Built-in template restored to defaults",
    );
  }

  async function handleSetAccountsPaused(ids: string[], paused: boolean) {
    const locale = snapshot?.settings.locale ?? "en";
    await runGuardedAction(async () => {
      const callEpoch = (snapshotEpochRef.current += 1);
      commitMutationSnapshot(callEpoch, await api.setAccountsPaused(ids, paused));
      showToast(
        locale === "zh"
          ? paused
            ? `已暂停 ${ids.length} 个账号运行`
            : `已恢复 ${ids.length} 个账号运行`
          : paused
            ? `Paused ${ids.length} account(s)`
            : `Resumed ${ids.length} account(s)`,
      );
    });
  }

  async function handleReorderAccounts(orderedIds: string[]) {
    await runGuardedAction(async () => {
      const callEpoch = (snapshotEpochRef.current += 1);
      commitMutationSnapshot(callEpoch, await api.reorderAccounts(orderedIds));
    });
  }

  async function handleTriggerNow(id: string) {
    setBusyAccounts((prev) => ({ ...prev, [id]: "triggering" }));
    const callEpoch = (snapshotEpochRef.current += 1);
    try {
      const res = await api.triggerAccountNow(id);
      commitMutationSnapshot(callEpoch, res.dashboard);
      showToast(res.summary);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
      try {
        if (snapshotEpochRef.current === callEpoch) {
          commitMutationSnapshot(callEpoch, await api.getDashboard());
        }
      } catch {
        // ignore secondary fetch error after surfacing primary trigger failure
      }
    } finally {
      setBusyAccounts((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
    }
  }

  async function handleProbeUsage(id: string) {
    setBusyAccounts((prev) => ({ ...prev, [id]: "probing" }));
    const callEpoch = (snapshotEpochRef.current += 1);
    try {
      const res = await api.probeAccountUsage(id);
      commitMutationSnapshot(callEpoch, res.dashboard);
      showToast(res.summary);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyAccounts((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
    }
  }

  function nextEpoch(): number {
    return (snapshotEpochRef.current += 1);
  }

  return {
    snapshot,
    busyAccounts,
    toast,
    showToast,
    dismissToast: () => setToast(null),
    commitSnapshot,
    commitMutationSnapshot,
    nextEpoch,
    runGuardedAction,
    handleUpdateSettings,
    handleSetMode,
    handleSaveAccount,
    handleDeleteAccount,
    handleSaveTemplate,
    handleDeleteTemplate,
    handleResetTemplate,
    handleSetAccountsPaused,
    handleReorderAccounts,
    handleTriggerNow,
    handleProbeUsage,
  };
}
