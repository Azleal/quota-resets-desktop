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
import type { AccountProfile, AccountView, AppSettings, DashboardSnapshot, TriggerMode } from "./types";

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
            onResetBreaker={(id) => void api.resetCircuitBreaker(id).then(setSnapshot)}
            onOpenDetailUrl={(url) => void api.openExternalUrl(url)}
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

        {tab === "notifications" ? (
          <NotificationsPage
            snapshot={snapshot}
            locale={locale}
            onUpdateSettings={handleUpdateSettings}
            onTestWebhook={(url) => api.testWebhook(url)}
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
