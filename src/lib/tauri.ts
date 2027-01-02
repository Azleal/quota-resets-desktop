import { invoke } from "@tauri-apps/api/core";
import type {
  AccountProfile,
  AppSettings,
  AuthSessionInfo,
  DashboardSnapshot,
  DoctorCheckItem,
  ProbeActionResponse,
  StrategyTemplateRecord,
  TriggerMode,
} from "../types";
import {
  ALLOWED_EXTERNAL_URL_ERR,
  GITHUB_HOST,
  GITHUB_ISSUES_PATH,
  GITHUB_RELEASES_PATH,
  WEBSITE_HOST,
  WEBSITE_WWW_HOST,
} from "./constants";
import type { AvailableUpdateInfo } from "./updater";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function normalizeSafeOfficialUrl(raw: string): string | null {
  try {
    const parsed = new URL(raw.trim());
    if (
      parsed.protocol !== "https:" ||
      parsed.username !== "" ||
      parsed.password !== "" ||
      parsed.port !== ""
    ) {
      return null;
    }
    const host = parsed.hostname.toLowerCase();
    const isWebsite = host === WEBSITE_HOST || host === WEBSITE_WWW_HOST;
    const isOfficialRepoPath = (prefix: string) =>
      parsed.pathname === prefix || parsed.pathname.startsWith(`${prefix}/`);
    const isOfficialGithub =
      host === GITHUB_HOST &&
      (isOfficialRepoPath(GITHUB_RELEASES_PATH) || isOfficialRepoPath(GITHUB_ISSUES_PATH));
    if (!isWebsite && !isOfficialGithub) {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

export interface DesktopApi {
  getDashboard(): Promise<DashboardSnapshot>;
  upsertAccount(account: AccountProfile): Promise<DashboardSnapshot>;
  deleteAccount(accountId: string): Promise<DashboardSnapshot>;
  resetCircuitBreaker(accountId: string): Promise<DashboardSnapshot>;
  triggerAccountNow(accountId: string): Promise<ProbeActionResponse>;
  probeAccountUsage(accountId: string): Promise<ProbeActionResponse>;
  startAuthSession(accountId: string, cols: number, rows: number): Promise<AuthSessionInfo>;
  writeAuthInput(accountId: string, data: string): Promise<void>;
  resizeAuthPty(accountId: string, cols: number, rows: number): Promise<void>;
  closeAuthSession(accountId: string): Promise<void>;
  setGlobalMode(mode: TriggerMode): Promise<DashboardSnapshot>;
  updateSettings(settings: AppSettings): Promise<DashboardSnapshot>;
  testWebhook(webhookUrl: string): Promise<string>;
  openExternalUrl(url: string): Promise<void>;
  clearAuditLogs(scope?: "all" | "probe" | "operations"): Promise<DashboardSnapshot>;
  upsertStrategyTemplate(
    template: StrategyTemplateRecord,
    syncAccounts?: boolean,
  ): Promise<DashboardSnapshot>;
  deleteStrategyTemplate(templateId: string): Promise<DashboardSnapshot>;
  resetBuiltinStrategyTemplate(
    templateId: string,
    syncAccounts?: boolean,
  ): Promise<DashboardSnapshot>;
  reorderAccounts(accountIds: string[]): Promise<DashboardSnapshot>;
  setAccountsPaused(accountIds: string[], paused: boolean): Promise<DashboardSnapshot>;
  openAuditLogDir(): Promise<void>;
  runEnvironmentDoctor?(): Promise<DoctorCheckItem[]>;
  getAutostartEnabled?(): Promise<boolean>;
  setAutostartEnabled?(enabled: boolean): Promise<boolean>;
  checkAppUpdate?: () => Promise<AvailableUpdateInfo | null>;
  relaunchApp?: () => Promise<void>;
}

export const desktopApi: DesktopApi = {
  getDashboard: () => invoke<DashboardSnapshot>("get_dashboard"),
  upsertAccount: (account) => invoke<DashboardSnapshot>("upsert_account", { account }),
  deleteAccount: (accountId) => invoke<DashboardSnapshot>("delete_account", { accountId }),
  resetCircuitBreaker: (accountId) =>
    invoke<DashboardSnapshot>("reset_circuit_breaker", { accountId }),
  triggerAccountNow: (accountId) =>
    invoke<ProbeActionResponse>("trigger_account_now", { accountId }),
  probeAccountUsage: (accountId) =>
    invoke<ProbeActionResponse>("probe_account_usage", { accountId }),
  startAuthSession: (accountId, cols, rows) =>
    invoke<AuthSessionInfo>("start_auth_session", { accountId, cols, rows }),
  writeAuthInput: (accountId, data) => invoke<void>("write_auth_input", { accountId, data }),
  resizeAuthPty: (accountId, cols, rows) =>
    invoke<void>("resize_auth_pty", { accountId, cols, rows }),
  closeAuthSession: (accountId) => invoke<void>("close_auth_session", { accountId }),
  setGlobalMode: (mode) => invoke<DashboardSnapshot>("set_global_mode", { mode }),
  updateSettings: (settings) => invoke<DashboardSnapshot>("update_settings", { settings }),
  testWebhook: (webhookUrl) => invoke<string>("test_webhook", { webhookUrl }),
  openExternalUrl: (url) => {
    const safe = normalizeSafeOfficialUrl(url);
    if (!safe) {
      return Promise.reject(new Error(ALLOWED_EXTERNAL_URL_ERR));
    }
    if (!isTauriRuntime()) {
      window.open(safe, "_blank", "noopener,noreferrer");
      return Promise.resolve();
    }
    return invoke<void>("open_external_url", { url: safe });
  },
  clearAuditLogs: (scope = "all") =>
    invoke<DashboardSnapshot>("clear_audit_logs", { scope }),
  upsertStrategyTemplate: (template, syncAccounts = true) =>
    invoke<DashboardSnapshot>("upsert_strategy_template", { template, syncAccounts }),
  deleteStrategyTemplate: (templateId) =>
    invoke<DashboardSnapshot>("delete_strategy_template", { templateId }),
  resetBuiltinStrategyTemplate: (templateId, syncAccounts = true) =>
    invoke<DashboardSnapshot>("reset_builtin_strategy_template", { templateId, syncAccounts }),
  reorderAccounts: (accountIds) => invoke<DashboardSnapshot>("reorder_accounts", { accountIds }),
  setAccountsPaused: (accountIds, paused) =>
    invoke<DashboardSnapshot>("set_accounts_paused", { accountIds, paused }),
  openAuditLogDir: () => invoke<void>("open_audit_log_dir"),
  runEnvironmentDoctor: () => invoke<DoctorCheckItem[]>("run_environment_doctor"),
  getAutostartEnabled: () => invoke<boolean>("get_autostart_enabled"),
  setAutostartEnabled: (enabled) => invoke<boolean>("set_autostart_enabled", { enabled }),
};
