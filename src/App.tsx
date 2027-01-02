import { Suspense, lazy, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { AccountModal } from "./components/AccountModal";
import { FloatingTooltip } from "./components/FloatingTooltip";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { UpdateModal } from "./components/UpdateModal";
import { DEFAULT_PROVIDER_ID, RELEASES_PAGE_URL, WEBSITE_BASE_URL } from "./lib/constants";
import { MESSAGES, type Locale } from "./lib/i18n";
import { desktopApi, isTauriRuntime, type DesktopApi } from "./lib/tauri";
import { useAppUpdater } from "./lib/useAppUpdater";
import { AccountsPage } from "./pages/AccountsPage";
import { LogsPage } from "./pages/LogsPage";
import { NotificationsPage } from "./pages/NotificationsPage";
import { OverviewPage } from "./pages/OverviewPage";
import { TemplatesPage } from "./pages/TemplatesPage";
import type {
  AccountProfile,
  AccountView,
  AppSettings,
  DashboardSnapshot,
  ProviderId,
  StrategyTemplateRecord,
  TriggerMode,
} from "./types";

const AuthTerminalModal = lazy(() =>
  import("./components/AuthTerminalModal").then((mod) => ({ default: mod.AuthTerminalModal })),
);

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

export interface AppProps {
  api?: DesktopApi;
}

export function App({ api = desktopApi }: AppProps) {
  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [tab, setTab] = useState<NavTab>("overview");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [editingAccount, setEditingAccount] = useState<AccountProfile | null>(null);
  const [modalDefaultVendor, setModalDefaultVendor] = useState<ProviderId>(DEFAULT_PROVIDER_ID);
  const [showAddModal, setShowAddModal] = useState(false);
  const [authTarget, setAuthTarget] = useState<AccountView | null>(null);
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

  const activeLocale = snapshot?.settings.locale ?? "en";

  const {
    updateState,
    updateModalOpen,
    setUpdateModalOpen,
    updateBannerDismissed,
    setUpdateBannerDismissed,
    handleCheckUpdate,
    handleDownloadAndInstall,
    handleRelaunchUpdate,
  } = useAppUpdater(api, activeLocale, showToast);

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

  if (!snapshot) {
    const initialLocale: Locale =
      typeof navigator !== "undefined" && navigator.language.toLowerCase().startsWith("zh")
        ? "zh"
        : "en";
    return (
      <div
        className="loading-screen desktop-shell"
        aria-busy="true"
        aria-label={toast ?? MESSAGES[initialLocale].loadingDashboard}
      >
        <div className="ambient-backdrop" aria-hidden="true" />
        <aside className="sidebar skeleton-sidebar" aria-hidden="true">
          <div className="skeleton skeleton-brand" />
          <div className="skeleton-nav-list">
            {Array.from({ length: 5 }, (_, idx) => (
              <div key={idx} className="skeleton skeleton-nav-item" />
            ))}
          </div>
        </aside>
        <main className="main-pane">
          <div className="page-wrap">
            <div className="page-head">
              <div className="skeleton skeleton-title" />
              <div className="skeleton skeleton-btn-pair" />
            </div>
            <div className="overview-toolbar">
              <div className="skeleton skeleton-tabs" />
            </div>
            <div className="accounts-stack">
              {Array.from({ length: 3 }, (_, idx) => (
                <div key={idx} className="account-card skeleton-account-card">
                  <div className="skeleton skeleton-card-head" />
                  <div className="skeleton skeleton-quota-row" />
                  <div className="skeleton skeleton-quota-row short" />
                </div>
              ))}
            </div>
            {toast ? (
              <div className="toast-banner toast-floating" role="status">
                <span>{toast}</span>
              </div>
            ) : null}
          </div>
        </main>
      </div>
    );
  }

  const locale = snapshot.settings.locale;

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

  return (
    <div
      className={sidebarCollapsed ? "desktop-shell collapsed" : "desktop-shell"}
      data-theme={snapshot.settings.theme}
      data-floating-tooltips="true"
    >
      <div className="ambient-backdrop" aria-hidden="true" />
      <Sidebar
        activeTab={tab}
        onSelectTab={setTab}
        collapsed={sidebarCollapsed}
        onToggleCollapse={() => setSidebarCollapsed((c) => !c)}
        locale={locale}
        theme={snapshot.settings.theme}
        updateState={updateState}
        onOpenUpdate={() => {
          if (updateState.status === "ready_to_restart") {
            void handleRelaunchUpdate();
            return;
          }
          setUpdateModalOpen(true);
        }}
        onToggleLocale={() =>
          void runGuardedAction(() =>
            handleUpdateSettings({
              ...snapshot.settings,
              locale: locale === "zh" ? "en" : "zh",
            }),
          )
        }
        onToggleTheme={() =>
          void runGuardedAction(() =>
            handleUpdateSettings({
              ...snapshot.settings,
              theme: snapshot.settings.theme === "dark" ? "light" : "dark",
            }),
          )
        }
        onOpenWebsite={() => void runGuardedAction(() => api.openExternalUrl(WEBSITE_BASE_URL))}
      />

      <main className="main-pane">
        {toast ? (
          <div className="toast-banner toast-floating" role="status">
            <span>{toast}</span>
            <button
              type="button"
              className="toast-close-btn"
              aria-label={locale === "zh" ? "关闭提示" : "Dismiss notification"}
              onClick={() => setToast(null)}
            >
              ×
            </button>
          </div>
        ) : updateState.status === "available" &&
          updateState.info &&
          !updateModalOpen &&
          updateBannerDismissed !== updateState.info.version ? (
          <div className="toast-banner toast-floating" role="status">
            <span>
              {locale === "zh"
                ? `发现新版本 v${updateState.info.version}`
                : `Update v${updateState.info.version} available`}
            </span>
            <div className="btn-row no-wrap">
              <button
                type="button"
                className="primary-btn compact"
                onClick={() => setUpdateModalOpen(true)}
              >
                {locale === "zh" ? "查看更新" : "View Update"}
              </button>
              <button
                type="button"
                className="toast-close-btn"
                aria-label={locale === "zh" ? "关闭提示" : "Dismiss notification"}
                onClick={() => setUpdateBannerDismissed(updateState.info?.version ?? null)}
              >
                ×
              </button>
            </div>
          </div>
        ) : null}

        {tab === "overview" ? (
          <OverviewPage
            snapshot={snapshot}
            locale={locale}
            busyAccounts={busyAccounts}
            onSetGlobalMode={(m) => void handleSetMode(m)}
            onTriggerNow={(id) => void handleTriggerNow(id)}
            onProbeUsage={(id) => void handleProbeUsage(id)}
            onStartAuth={(acc) => setAuthTarget(acc)}
            onEdit={(acc) => {
              setEditingAccount(acc);
              setShowAddModal(true);
            }}
            onRenameAlias={(acc, nextAlias) =>
              void runGuardedAction(() => handleSaveAccount({ ...acc, alias: nextAlias }))
            }
            onResetBreaker={(id) =>
              void runGuardedAction(async () => {
                const callEpoch = (snapshotEpochRef.current += 1);
                commitMutationSnapshot(callEpoch, await api.resetCircuitBreaker(id));
              })
            }
            onAddAccount={(vendor) => {
              setEditingAccount(null);
              setModalDefaultVendor(vendor);
              setShowAddModal(true);
            }}
            onSetAccountsPaused={handleSetAccountsPaused}
            onReorderAccounts={handleReorderAccounts}
          />
        ) : null}

        {tab === "accounts" ? (
          <AccountsPage
            accounts={snapshot.accounts}
            templates={snapshot.templates}
            locale={locale}
            theme={snapshot.settings.theme}
            onAddAccount={() => {
              setEditingAccount(null);
              setShowAddModal(true);
            }}
            onEditAccount={(acc) => {
              setEditingAccount(acc);
              setShowAddModal(true);
            }}
            onDeleteAccount={(id) => void handleDeleteAccount(id)}
          />
        ) : null}

        {tab === "templates" ? (
          <TemplatesPage
            templates={snapshot.templates}
            accounts={snapshot.accounts}
            locale={locale}
            onSaveTemplate={handleSaveTemplate}
            onDeleteTemplate={handleDeleteTemplate}
            onResetTemplate={handleResetTemplate}
          />
        ) : null}

        {tab === "logs" ? (
          <LogsPage
            logs={snapshot.logs}
            accounts={snapshot.accounts}
            logFilePath={snapshot.logFilePath}
            locale={locale}
            theme={snapshot.settings.theme}
            onClearLogs={(scope) =>
              runGuardedAction(async () => {
                const callEpoch = (snapshotEpochRef.current += 1);
                commitMutationSnapshot(callEpoch, await api.clearAuditLogs(scope));
              })
            }
            onOpenLogDir={() => void runGuardedAction(() => api.openAuditLogDir())}
          />
        ) : null}

        {tab === "settings" ? (
          <NotificationsPage
            snapshot={snapshot}
            locale={locale}
            updateState={updateState}
            onUpdateSettings={handleUpdateSettings}
            onTestWebhook={(url) => api.testWebhook(url)}
            onOpenWebsite={() =>
              void runGuardedAction(() => api.openExternalUrl(WEBSITE_BASE_URL))
            }
            onOpenReleases={() =>
              void runGuardedAction(() => api.openExternalUrl(RELEASES_PAGE_URL))
            }
            onCheckUpdate={() => void handleCheckUpdate()}
            onOpenUpdateModal={() => setUpdateModalOpen(true)}
            onRelaunchUpdate={() => void handleRelaunchUpdate()}
          />
        ) : null}
      </main>

      <FloatingTooltip />

      {updateModalOpen ? (
        <UpdateModal
          updateState={updateState}
          locale={locale}
          onDownloadInstall={() => void handleDownloadAndInstall()}
          onRelaunch={() => void handleRelaunchUpdate()}
          onOpenReleases={() =>
            void runGuardedAction(() => api.openExternalUrl(RELEASES_PAGE_URL))
          }
          onClose={() => setUpdateModalOpen(false)}
        />
      ) : null}

      {showAddModal ? (
        <AccountModal
          initial={editingAccount}
          defaultProviderId={modalDefaultVendor}
          templates={snapshot.templates}
          locale={locale}
          onSave={handleSaveAccount}
          onManageTemplates={() => setTab("templates")}
          onClose={() => setShowAddModal(false)}
        />
      ) : null}

      {authTarget ? (
        <Suspense fallback={null}>
          <AuthTerminalModal
            account={authTarget}
            locale={locale}
            api={api}
            onVerified={(dashboard, summary) => {
              commitSnapshot(dashboard);
              showToast(summary);
            }}
            onClose={() => setAuthTarget(null)}
          />
        </Suspense>
      ) : null}
    </div>
  );
}
