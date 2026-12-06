import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { AccountModal } from "./components/AccountModal";
import { AuthTerminalModal } from "./components/AuthTerminalModal";
import { CalibrateModal } from "./components/CalibrateModal";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { desktopApi, isTauriRuntime, type DesktopApi } from "./lib/tauri";
import { AccountsPage } from "./pages/AccountsPage";
import { LogsPage } from "./pages/LogsPage";
import { NotificationsPage } from "./pages/NotificationsPage";
import { OverviewPage } from "./pages/OverviewPage";
import { TemplatesPage } from "./pages/TemplatesPage";
import type { AccountProfile, AccountView, AppSettings, DashboardSnapshot, TriggerMode } from "./types";

const BROWSER_PREVIEW_SNAPSHOT: DashboardSnapshot = {
  settings: {
    globalMode: "auto",
    dryRun: true,
    pulseUrl: "https://quota-resets.com/api/v1/pulse.json",
    rssUrl: "https://quota-resets.com/rss.xml",
    useRssFallback: false,
    pollIntervalSeconds: 180,
    probeIntervalSeconds: 60,
    osNotifications: true,
    webhookUrl: "",
    locale: "zh",
    theme: "dark",
  },
  accounts: [
    {
      id: "claude-default",
      providerId: "claude",
      alias: "Claude Code · 主力账号",
      isolationDir: "",
      workspaceDir: null,
      triggerMode: "auto",
      template: "workday_prewarm",
      activeStartHhmm: "07:30",
      activeEndHhmm: "21:30",
      weekdaysOnly: true,
      scheduledTimes: ["08:00", "13:30"],
      windowDurationMinutes: 300,
      promptText: ".",
      windowStartedAt: null,
      nextResetAt: null,
      exhausted: false,
      remainingPercent: 100,
      weeklyRemainingPercent: 95,
      sessionHealthy: true,
      circuitBroken: false,
      circuitReason: null,
      lastWarmupAt: null,
      lastProbeAt: null,
      status: "unknown",
      remainingSeconds: null,
      supportsAutoWarmup: true,
      supportsAuthShell: true,
      isolationEnvVar: "CLAUDE_CONFIG_DIR",
      officialDetailUrl: "https://quota-resets.com/providers/claude",
    },
  ],
  pulses: [],
  logs: [],
  lastPulseSyncAt: null,
  lastPulseStatus: null,
};

export interface AppProps {
  api?: DesktopApi;
}

export function App({ api = desktopApi }: AppProps) {
  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [tab, setTab] = useState<NavTab>("overview");
  const [editingAccount, setEditingAccount] = useState<AccountProfile | null>(null);
  const [showAddModal, setShowAddModal] = useState(false);
  const [calibrating, setCalibrating] = useState<AccountView | null>(null);
  const [authTarget, setAuthTarget] = useState<AccountView | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const load = isTauriRuntime() || api !== desktopApi
      ? api.getDashboard()
      : Promise.resolve(BROWSER_PREVIEW_SNAPSHOT);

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

  if (!snapshot) {
    return <div className="loading-screen">{toast ?? "Loading Quota Resets Desktop..."}</div>;
  }

  const locale = snapshot.settings.locale;

  function showToast(msg: string) {
    setToast(msg);
    window.setTimeout(() => setToast(null), 4000);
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

  async function handleTriggerNow(id: string) {
    try {
      const msg = await api.triggerAccountNow(id);
      showToast(msg);
      setSnapshot(await api.getDashboard());
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
      setSnapshot(await api.getDashboard());
    }
  }

  async function handleProbeUsage(id: string) {
    try {
      const res = await api.probeAccountUsage(id);
      setSnapshot(res.dashboard);
      showToast(res.summary);
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <div className="desktop-shell" data-theme={snapshot.settings.theme}>
      <Sidebar
        activeTab={tab}
        onSelectTab={setTab}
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
          <div className="toast-banner" role="status">
            {toast}
          </div>
        ) : null}

        {tab === "overview" ? (
          <OverviewPage
            snapshot={snapshot}
            locale={locale}
            onSetGlobalMode={(m) => void handleSetMode(m)}
            onTriggerNow={(id) => void handleTriggerNow(id)}
            onProbeUsage={(id) => void handleProbeUsage(id)}
            onStartAuth={(acc) => setAuthTarget(acc)}
            onCalibrate={(acc) => setCalibrating(acc)}
            onEdit={(acc) => {
              setEditingAccount(acc);
              setShowAddModal(true);
            }}
            onResetBreaker={(id) =>
              void api.resetCircuitBreaker(id).then(setSnapshot)
            }
            onOpenDetailUrl={(url) => void api.openExternalUrl(url)}
            onSyncPulse={() =>
              void api.syncPulseNow().then(setSnapshot).catch((e) => showToast(String(e)))
            }
            onAddAccount={() => {
              setEditingAccount(null);
              setShowAddModal(true);
            }}
          />
        ) : null}

        {tab === "accounts" ? (
          <AccountsPage
            accounts={snapshot.accounts}
            locale={locale}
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
            snapshot={snapshot}
            locale={locale}
            onUpdateSettings={handleUpdateSettings}
          />
        ) : null}

        {tab === "notifications" ? (
          <NotificationsPage
            snapshot={snapshot}
            locale={locale}
            onUpdateSettings={handleUpdateSettings}
            onTestWebhook={(url) => api.testWebhook(url)}
            onSyncNow={() =>
              void api.syncPulseNow().then(setSnapshot).catch((e) => showToast(String(e)))
            }
          />
        ) : null}

        {tab === "logs" ? <LogsPage logs={snapshot.logs} locale={locale} /> : null}
      </main>

      {showAddModal ? (
        <AccountModal
          initial={editingAccount}
          locale={locale}
          onSave={handleSaveAccount}
          onClose={() => setShowAddModal(false)}
        />
      ) : null}

      {calibrating ? (
        <CalibrateModal
          account={calibrating}
          locale={locale}
          onSubmit={async (input) => {
            const updated = await api.calibrateAccountWindow(input);
            setSnapshot(updated);
          }}
          onClose={() => setCalibrating(null)}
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
