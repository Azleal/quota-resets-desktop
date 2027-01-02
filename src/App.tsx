import { Suspense, lazy, useState } from "react";
import { AccountModal } from "./components/AccountModal";
import { FloatingTooltip } from "./components/FloatingTooltip";
import { Sidebar, type NavTab } from "./components/Sidebar";
import { UpdateModal } from "./components/UpdateModal";
import { DEFAULT_PROVIDER_ID, RELEASES_PAGE_URL, WEBSITE_BASE_URL } from "./lib/constants";
import { MESSAGES, type Locale } from "./lib/i18n";
import { desktopApi, type DesktopApi } from "./lib/tauri";
import { useAppUpdater } from "./lib/useAppUpdater";
import { useDashboardController } from "./lib/useDashboardController";
import { AccountsPage } from "./pages/AccountsPage";
import { LogsPage } from "./pages/LogsPage";
import { NotificationsPage } from "./pages/NotificationsPage";
import { OverviewPage } from "./pages/OverviewPage";
import { TemplatesPage } from "./pages/TemplatesPage";
import type { AccountProfile, AccountView, ProviderId } from "./types";

const AuthTerminalModal = lazy(() =>
  import("./components/AuthTerminalModal").then((mod) => ({ default: mod.AuthTerminalModal })),
);

export interface AppProps {
  api?: DesktopApi;
}

export function App({ api = desktopApi }: AppProps) {
  const [tab, setTab] = useState<NavTab>("overview");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [editingAccount, setEditingAccount] = useState<AccountProfile | null>(null);
  const [modalDefaultVendor, setModalDefaultVendor] = useState<ProviderId>(DEFAULT_PROVIDER_ID);
  const [showAddModal, setShowAddModal] = useState(false);
  const [authTarget, setAuthTarget] = useState<AccountView | null>(null);

  const ctrl = useDashboardController(api);
  const { snapshot, busyAccounts, toast } = ctrl;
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
  } = useAppUpdater(api, activeLocale, ctrl.showToast);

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
          void ctrl.runGuardedAction(() =>
            ctrl.handleUpdateSettings({
              ...snapshot.settings,
              locale: locale === "zh" ? "en" : "zh",
            }),
          )
        }
        onToggleTheme={() =>
          void ctrl.runGuardedAction(() =>
            ctrl.handleUpdateSettings({
              ...snapshot.settings,
              theme: snapshot.settings.theme === "dark" ? "light" : "dark",
            }),
          )
        }
        onOpenWebsite={() => void ctrl.runGuardedAction(() => api.openExternalUrl(WEBSITE_BASE_URL))}
      />

      <main className="main-pane">
        {toast ? (
          <div className="toast-banner toast-floating" role="status">
            <span>{toast}</span>
            <button
              type="button"
              className="toast-close-btn"
              aria-label={locale === "zh" ? "关闭提示" : "Dismiss notification"}
              onClick={ctrl.dismissToast}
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
            onSetGlobalMode={(m) => void ctrl.handleSetMode(m)}
            onTriggerNow={(id) => void ctrl.handleTriggerNow(id)}
            onProbeUsage={(id) => void ctrl.handleProbeUsage(id)}
            onStartAuth={(acc) => setAuthTarget(acc)}
            onEdit={(acc) => {
              setEditingAccount(acc);
              setShowAddModal(true);
            }}
            onRenameAlias={(acc, nextAlias) =>
              void ctrl.runGuardedAction(() => ctrl.handleSaveAccount({ ...acc, alias: nextAlias }))
            }
            onResetBreaker={(id) =>
              void ctrl.runGuardedAction(async () => {
                const callEpoch = ctrl.nextEpoch();
                ctrl.commitMutationSnapshot(callEpoch, await api.resetCircuitBreaker(id));
              })
            }
            onAddAccount={(vendor) => {
              setEditingAccount(null);
              setModalDefaultVendor(vendor);
              setShowAddModal(true);
            }}
            onSetAccountsPaused={ctrl.handleSetAccountsPaused}
            onReorderAccounts={ctrl.handleReorderAccounts}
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
            onDeleteAccount={(id) => void ctrl.handleDeleteAccount(id)}
            onImportAccount={ctrl.handleSaveAccount}
            onNotify={ctrl.showToast}
          />
        ) : null}

        {tab === "templates" ? (
          <TemplatesPage
            templates={snapshot.templates}
            accounts={snapshot.accounts}
            locale={locale}
            onSaveTemplate={ctrl.handleSaveTemplate}
            onDeleteTemplate={ctrl.handleDeleteTemplate}
            onResetTemplate={ctrl.handleResetTemplate}
          />
        ) : null}

        {tab === "logs" ? (
          <LogsPage
            logs={snapshot.logs}
            summary7dFromServer={snapshot.logSummary7d}
            accounts={snapshot.accounts}
            logFilePath={snapshot.logFilePath}
            locale={locale}
            theme={snapshot.settings.theme}
            onClearLogs={(scope) =>
              ctrl.runGuardedAction(async () => {
                const callEpoch = ctrl.nextEpoch();
                ctrl.commitMutationSnapshot(callEpoch, await api.clearAuditLogs(scope));
              })
            }
            onOpenLogDir={() => void ctrl.runGuardedAction(() => api.openAuditLogDir())}
          />
        ) : null}

        {tab === "settings" ? (
          <NotificationsPage
            snapshot={snapshot}
            locale={locale}
            updateState={updateState}
            onUpdateSettings={ctrl.handleUpdateSettings}
            onTestWebhook={(url) => api.testWebhook(url)}
            onOpenWebsite={() =>
              void ctrl.runGuardedAction(() => api.openExternalUrl(WEBSITE_BASE_URL))
            }
            onOpenReleases={() =>
              void ctrl.runGuardedAction(() => api.openExternalUrl(RELEASES_PAGE_URL))
            }
            onOpenIssues={(issueUrl) =>
              void ctrl.runGuardedAction(() => api.openExternalUrl(issueUrl))
            }
            onRunDoctor={api.runEnvironmentDoctor}
            onGetAutostart={api.getAutostartEnabled}
            onSetAutostart={api.setAutostartEnabled}
            onNotify={ctrl.showToast}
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
            void ctrl.runGuardedAction(() => api.openExternalUrl(RELEASES_PAGE_URL))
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
          onSave={ctrl.handleSaveAccount}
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
              ctrl.commitSnapshot(dashboard);
              ctrl.showToast(summary);
            }}
            onClose={() => setAuthTarget(null)}
          />
        </Suspense>
      ) : null}
    </div>
  );
}
