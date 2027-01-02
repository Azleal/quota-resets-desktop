import { ISSUES_PAGE_URL, NEW_ISSUE_URL } from "./constants";
import type { DashboardSnapshot } from "../types";
import type { AppUpdateState } from "./updater";

export interface SanitizedDiagnosticsInput {
  appVersion: string;
  platform: string;
  snapshot: Pick<
    DashboardSnapshot,
    "accounts" | "settings" | "lastPulseStatus" | "lastPulseSyncAt"
  >;
  updateState?: Pick<AppUpdateState, "status" | "error">;
  context?: string;
}

/**
 * 仅生成严格脱敏的环境摘要用于粘贴到 GitHub Issue：
 * 绝不包含邮箱、账号别名、本地路径、Webhook URL、Token 或原始日志正文。
 */
export function buildSanitizedDiagnostics(input: SanitizedDiagnosticsInput): string {
  const { appVersion, platform, snapshot, updateState, context } = input;
  const lines = [
    `App Version: ${appVersion || "unknown"}`,
    `Platform: ${platform || "unknown"}`,
    `Global Mode: ${snapshot.settings.globalMode}`,
    `Configured Accounts: ${snapshot.accounts.length}`,
    `Attention Needed: ${snapshot.accounts.filter((a) => a.circuitBroken || !a.sessionHealthy).length}`,
    `Pulse Status: ${snapshot.lastPulseStatus ?? "none"}`,
    `Pulse Synced At: ${snapshot.lastPulseSyncAt ?? "never"}`,
    `Updater Status: ${updateState?.status ?? "idle"}`,
    `Locale / Theme: ${snapshot.settings.locale} / ${snapshot.settings.theme}`,
  ];
  if (context) {
    lines.push(`Context: ${context}`);
  }
  return lines.join("\n");
}

/**
 * 构造跳转到官方 GitHub Issue 表单的预填 URL（只携带脱敏字段）。
 */
export function buildFeedbackIssueUrl(options?: {
  appVersion?: string;
  area?: string;
  diagnostics?: string;
}): string {
  if (!options) {
    return ISSUES_PAGE_URL;
  }
  const params = new URLSearchParams({
    template: "bug_report.yml",
  });
  if (options.appVersion) {
    params.set("version", options.appVersion);
  }
  if (options.area) {
    params.set("area", options.area);
  }
  if (options.diagnostics) {
    params.set("diagnostics", options.diagnostics);
  }
  return `${NEW_ISSUE_URL}?${params.toString()}`;
}
