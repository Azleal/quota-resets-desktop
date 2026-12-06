import { invoke } from "@tauri-apps/api/core";
import type {
  AccountProfile,
  AppSettings,
  AuthSessionInfo,
  DashboardSnapshot,
  ProbeActionResponse,
  TriggerMode,
} from "../types";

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
    if (host !== "quota-resets.com" && host !== "www.quota-resets.com") {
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
  calibrateAccountWindow(input: {
    accountId: string;
    windowStartedAt: string | null;
    nextResetAt: string | null;
    exhausted: boolean;
  }): Promise<DashboardSnapshot>;
  triggerAccountNow(accountId: string): Promise<string>;
  probeAccountUsage(accountId: string): Promise<ProbeActionResponse>;
  startAuthSession(accountId: string, cols: number, rows: number): Promise<AuthSessionInfo>;
  writeAuthInput(accountId: string, data: string): Promise<void>;
  resizeAuthPty(accountId: string, cols: number, rows: number): Promise<void>;
  closeAuthSession(accountId: string): Promise<void>;
  setGlobalMode(mode: TriggerMode): Promise<DashboardSnapshot>;
  updateSettings(settings: AppSettings): Promise<DashboardSnapshot>;
  syncPulseNow(): Promise<DashboardSnapshot>;
  testWebhook(webhookUrl: string): Promise<string>;
  openExternalUrl(url: string): Promise<void>;
}

export const desktopApi: DesktopApi = {
  getDashboard: () => invoke<DashboardSnapshot>("get_dashboard"),
  upsertAccount: (account) => invoke<DashboardSnapshot>("upsert_account", { account }),
  deleteAccount: (accountId) => invoke<DashboardSnapshot>("delete_account", { accountId }),
  resetCircuitBreaker: (accountId) =>
    invoke<DashboardSnapshot>("reset_circuit_breaker", { accountId }),
  calibrateAccountWindow: (input) =>
    invoke<DashboardSnapshot>("calibrate_account_window", input),
  triggerAccountNow: (accountId) => invoke<string>("trigger_account_now", { accountId }),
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
  syncPulseNow: () => invoke<DashboardSnapshot>("sync_pulse_now"),
  testWebhook: (webhookUrl) => invoke<string>("test_webhook", { webhookUrl }),
  openExternalUrl: (url) => {
    const safe = normalizeSafeOfficialUrl(url);
    if (!safe) {
      return Promise.reject(new Error("Only https://quota-resets.com URLs are permitted."));
    }
    if (!isTauriRuntime()) {
      window.open(safe, "_blank", "noopener,noreferrer");
      return Promise.resolve();
    }
    return invoke<void>("open_external_url", { url: safe });
  },
};
