import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { AccountModal } from "./components/AccountModal";
import { AuthTerminalModal } from "./components/AuthTerminalModal";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { UpdateModal } from "./components/UpdateModal";
import { desktopApi, isTauriRuntime, type DesktopApi } from "./lib/tauri";
import {
  INITIAL_UPDATE_STATE,
  RELEASES_PAGE_URL,
  checkTauriAppUpdate,
  relaunchTauriApp,
  type AppUpdateState,
} from "./lib/updater";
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

const EMPTY_BROWSER_SNAPSHOT: DashboardSnapshot = {
  settings: {
    globalMode: "auto",
    probeIntervalSeconds: 60,
    osNotifications: true,
    webhookUrl: "",
    locale: "zh",
    theme: "dark",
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
  const [modalDefaultVendor, setModalDefaultVendor] = useState<ProviderId>("codex");
  const [showAddModal, setShowAddModal] = useState(false);
  const [authTarget, setAuthTarget] = useState<AccountView | null>(null);
  const [busyAccounts, setBusyAccounts] = useState<Record<string, "probing" | "triggering">>({});
  const [toast, setToast] = useState<string | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const [updateState, setUpdateState] = useState<AppUpdateState>(INITIAL_UPDATE_STATE);
  const [updateModalOpen, setUpdateModalOpen] = useState(false);
  const [updateBannerDismissed, setUpdateBannerDismissed] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const load =
      isTauriRuntime() || api !== desktopApi
        ? api.getDashboard()
        : Promise.resolve(EMPTY_BROWSER_SNAPSHOT);

    load
      .then((res) => {
        if (active) setSnapshot(res);
      })
      .catch((err) => {
        if (active) setToast(err instanceof Error ? err.message : String(err));
      });

    let unlisten: (() => void) | undefined;
    if (isTauriRuntime() && api === desktopApi) {
      void listen("dashboard-updated", () => {
        void api.getDashboard().then((res) => {
          if (active) setSnapshot(res);
        });
      }).then((fn) => {
        unlisten = fn;
      });
    }

    const timer = window.setInterval(() => {
      if (isTauriRuntime() || api !== desktopApi) {
        void api
          .getDashboard()
          .then((res) => {
            if (active) setSnapshot(res);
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

  useEffect(() => {
    if (!isTauriRuntime() && !api.checkAppUpdate) return;
    if (!isTauriRuntime() && api !== desktopApi) return;
    let active = true;
    const timer = window.setTimeout(() => {
      const checker = api.checkAppUpdate ?? checkTauriAppUpdate;
      void checker()
        .then((info) => {
          if (!active || !info) return;
          setUpdateState({
            ...INITIAL_UPDATE_STATE,
            status: "available",
            info,
          });
        })
        .catch(() => undefined);
    }, 4500);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [api]);

  async function handleCheckUpdate() {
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
      progressPct: 0,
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
    const relaunch = api.relaunchApp ?? relaunchTauriApp;
    await relaunch();
  }

  if (!snapshot) {
    return <div className="loading-screen">{toast ?? "Loading Quota Resets Desktop..."}</div>;
  }

  const locale = snapshot.settings.locale;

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

  async function handleUpdateSettings(next: AppSettings) {
    const updated = await api.updateSettings(next);
    setSnapshot(updated);
  }

  async function handleSetMode(mode: TriggerMode) {
    const updated = await api.setGlobalMode(mode);
    setSnapshot(updated);
  }

  async function handleSaveAccount(acc: AccountProfile) {
    const updated = await api.upsertAccount(acc);
    setSnapshot(updated);
  }

  async function handleDeleteAccount(id: string) {
    const updated = await api.deleteAccount(id);
    setSnapshot(updated);
  }

  async function handleSaveTemplate(tpl: StrategyTemplateRecord, syncAccounts: boolean) {
    const updated = await api.upsertStrategyTemplate(tpl, syncAccounts);
    setSnapshot(updated);
  }

  async function handleDeleteTemplate(id: string) {
    const updated = await api.deleteStrategyTemplate(id);
    setSnapshot(updated);
  }

  async function handleResetTemplate(id: string, syncAccounts: boolean) {
    const updated = await api.resetBuiltinStrategyTemplate(id, syncAccounts);
    setSnapshot(updated);
    showToast(
      locale === "zh"
        ? "已恢复内置模板默认配置"
        : "Built-in template restored to defaults",
    );
  }

  async function handleSetAccountsPaused(ids: string[], paused: boolean) {
    const updated = await api.setAccountsPaused(ids, paused);
    setSnapshot(updated);
    showToast(
      locale === "zh"
        ? paused
          ? `已暂停 ${ids.length} 个账号运行`
          : `已恢复 ${ids.length} 个账号运行`
        : paused
          ? `Paused ${ids.length} account(s)`
          : `Resumed ${ids.length} account(s)`,
    );
  }

  async function handleReorderAccounts(orderedIds: string[]) {
    const updated = await api.reorderAccounts(orderedIds);
    setSnapshot(updated);
  }

  async function handleTriggerNow(id: string) {
    setBusyAccounts((prev) => ({ ...prev, [id]: "triggering" }));
    try {
      const msg = await api.triggerAccountNow(id);
      showToast(msg);
      setSnapshot(await api.getDashboard());
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
      setSnapshot(await api.getDashboard());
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
    try {
      const res = await api.probeAccountUsage(id);
      setSnapshot(res.dashboard);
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
    >
      <Sidebar
        activeTab={tab}
        onSelectTab={setTab}
        collapsed={sidebarCollapsed}
        onToggleCollapse={() => setSidebarCollapsed((c) => !c)}
        locale={locale}
        theme={snapshot.settings.theme}
        onToggleLocale={() =>
          void handleUpdateSettings({
            ...snapshot.settings,
            locale: locale === "zh" ? "en" : "zh",
          })
        }
        onToggleTheme={() =>
          void handleUpdateSettings({
            ...snapshot.settings,
            theme: snapshot.settings.theme === "dark" ? "light" : "dark",
          })
        }
        onOpenWebsite={() => void api.openExternalUrl("https://quota-resets.com")}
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
              void handleSaveAccount({ ...acc, alias: nextAlias })
            }
            onResetBreaker={(id) => void api.resetCircuitBreaker(id).then(setSnapshot)}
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
            onClearLogs={(scope) => api.clearAuditLogs(scope).then(setSnapshot)}
            onOpenLogDir={() => void api.openAuditLogDir()}
          />
        ) : null}

        {tab === "settings" ? (
          <NotificationsPage
            snapshot={snapshot}
            locale={locale}
            updateState={updateState}
            onUpdateSettings={handleUpdateSettings}
            onTestWebhook={(url) => api.testWebhook(url)}
            onOpenWebsite={() => void api.openExternalUrl("https://quota-resets.com")}
            onOpenReleases={() => void api.openExternalUrl(RELEASES_PAGE_URL)}
            onCheckUpdate={() => void handleCheckUpdate()}
            onOpenUpdateModal={() => setUpdateModalOpen(true)}
            onRelaunchUpdate={() => void handleRelaunchUpdate()}
          />
        ) : null}
      </main>

      {updateModalOpen ? (
        <UpdateModal
          updateState={updateState}
          locale={locale}
          onDownloadInstall={() => void handleDownloadAndInstall()}
          onRelaunch={() => void handleRelaunchUpdate()}
          onOpenReleases={() => void api.openExternalUrl(RELEASES_PAGE_URL)}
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
        <AuthTerminalModal
          account={authTarget}
          locale={locale}
          api={api}
          onVerified={(dashboard, summary) => {
            setSnapshot(dashboard);
            showToast(summary);
          }}
          onClose={() => setAuthTarget(null)}
        />
      ) : null}
    </div>
  );
}
