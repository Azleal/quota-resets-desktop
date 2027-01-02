import { buildAccountId } from "./format";
import { PROVIDER_META_LIST } from "./providers";
import { isValidHhmm } from "./templateUtils";
import type {
  AccountProfile,
  AccountView,
  ProviderId,
  StrategyTemplate,
  TriggerMode,
} from "../types";

export const CONFIG_BACKUP_VERSION = 1 as const;
export const MAX_IMPORT_FILE_BYTES = 1024 * 1024;
export const MAX_IMPORT_ACCOUNTS = 100;
const MAX_SCHEDULED_TIMES = 24;
const MAX_PROMPT_CHARS = 120;
const MAX_TEMPLATE_ID_CHARS = 64;

const VALID_PROVIDERS = new Set<ProviderId>(PROVIDER_META_LIST.map((m) => m.id));
const VALID_TRIGGERS = new Set<TriggerMode>(["auto", "scheduled", "manual", "paused"]);
const VALID_TEMPLATES = new Set<StrategyTemplate>([
  "workday_prewarm",
  "always_rolling",
  "scheduled_times",
  "notify_only",
]);

export interface SanitizedAccountBackup {
  alias: string;
  providerId: ProviderId;
  templateId: string | null;
  template: StrategyTemplate;
  triggerMode: TriggerMode;
  activeStartHhmm: string;
  activeEndHhmm: string;
  weekdaysOnly: boolean;
  scheduledTimes: string[];
  windowDurationMinutes: number;
  promptText: string;
}

export interface SanitizedConfigBackup {
  version: typeof CONFIG_BACKUP_VERSION;
  exportedAt: string;
  accounts: SanitizedAccountBackup[];
}

/** 仅导出账号备注与调度策略，绝不包含邮箱、隔离目录路径、工作区路径或任何凭证。 */
export function exportSanitizedConfig(
  accounts: Array<Pick<AccountView, keyof SanitizedAccountBackup>>,
  now: Date = new Date(),
): string {
  const payload: SanitizedConfigBackup = {
    version: CONFIG_BACKUP_VERSION,
    exportedAt: now.toISOString(),
    accounts: accounts.map((acc) => ({
      alias: acc.alias.trim().slice(0, 24),
      providerId: acc.providerId,
      templateId: acc.templateId ?? null,
      template: acc.template,
      triggerMode: acc.triggerMode,
      activeStartHhmm: acc.activeStartHhmm,
      activeEndHhmm: acc.activeEndHhmm,
      weekdaysOnly: Boolean(acc.weekdaysOnly),
      scheduledTimes: [...acc.scheduledTimes],
      windowDurationMinutes: acc.windowDurationMinutes,
      promptText: acc.promptText || ".",
    })),
  };
  return JSON.stringify(payload, null, 2);
}

/** 解析并严格校验导出的脱敏配置文件，丢弃所有未知/敏感字段。 */
export function parseImportedConfig(rawJson: string): SanitizedAccountBackup[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson);
  } catch {
    throw new Error("Invalid JSON file");
  }
  if (!parsed || typeof parsed !== "object") {
    throw new Error("Config root must be a JSON object");
  }
  const obj = parsed as Record<string, unknown>;
  if (obj.version !== CONFIG_BACKUP_VERSION) {
    throw new Error(`Unsupported config version: ${String(obj.version)}`);
  }
  if (!Array.isArray(obj.accounts)) {
    throw new Error("Config accounts field must be an array");
  }
  if (obj.accounts.length > MAX_IMPORT_ACCOUNTS) {
    throw new Error(`Too many accounts in import file (max ${MAX_IMPORT_ACCOUNTS})`);
  }

  const seenAliases = new Set<string>();
  return obj.accounts.map((item, idx) => {
    if (!item || typeof item !== "object") {
      throw new Error(`Account entry #${idx + 1} must be an object`);
    }
    const rec = item as Record<string, unknown>;
    const alias = typeof rec.alias === "string" ? rec.alias.trim() : "";
    if (!alias || alias.length > 24) {
      throw new Error(`Account entry #${idx + 1} has invalid alias`);
    }
    const providerId = rec.providerId as ProviderId;
    if (!VALID_PROVIDERS.has(providerId)) {
      throw new Error(`Account entry #${idx + 1} has invalid providerId`);
    }
    const dedupeKey = `${providerId}:${alias.toLowerCase()}`;
    if (seenAliases.has(dedupeKey)) {
      throw new Error(`Duplicate account alias in import file: ${alias}`);
    }
    seenAliases.add(dedupeKey);
    const template = rec.template as StrategyTemplate;
    if (!VALID_TEMPLATES.has(template)) {
      throw new Error(`Account entry #${idx + 1} has invalid template`);
    }
    const triggerMode = rec.triggerMode as TriggerMode;
    if (!VALID_TRIGGERS.has(triggerMode)) {
      throw new Error(`Account entry #${idx + 1} has invalid triggerMode`);
    }
    const activeStartHhmm =
      typeof rec.activeStartHhmm === "string" && isValidHhmm(rec.activeStartHhmm)
        ? rec.activeStartHhmm
        : "00:00";
    const activeEndHhmm =
      typeof rec.activeEndHhmm === "string" && isValidHhmm(rec.activeEndHhmm)
        ? rec.activeEndHhmm
        : "23:59";
    const rawScheduled = Array.isArray(rec.scheduledTimes) ? rec.scheduledTimes : [];
    if (rawScheduled.length > MAX_SCHEDULED_TIMES) {
      throw new Error(`Account entry #${idx + 1} exceeds max ${MAX_SCHEDULED_TIMES} scheduled times`);
    }
    const scheduledTimes = rawScheduled
      .filter((t): t is string => typeof t === "string" && isValidHhmm(t.trim()))
      .map((t) => t.trim());
    if (
      rec.scheduledTimes !== undefined &&
      rawScheduled.length > 0 &&
      scheduledTimes.length !== rawScheduled.length
    ) {
      throw new Error(`Account entry #${idx + 1} contains invalid scheduled time`);
    }
    const rawDur =
      typeof rec.windowDurationMinutes === "number" && Number.isFinite(rec.windowDurationMinutes)
        ? Math.round(rec.windowDurationMinutes)
        : 300;
    const windowDurationMinutes =
      rawDur === 0 ? 0 : Math.min(10080, Math.max(60, rawDur));
    const promptText =
      typeof rec.promptText === "string" && rec.promptText.trim()
        ? rec.promptText.trim().slice(0, MAX_PROMPT_CHARS)
        : ".";
    const templateId =
      typeof rec.templateId === "string" && rec.templateId.trim()
        ? rec.templateId.trim().slice(0, MAX_TEMPLATE_ID_CHARS)
        : null;

    return {
      alias,
      providerId,
      templateId,
      template,
      triggerMode,
      activeStartHhmm,
      activeEndHhmm,
      weekdaysOnly: Boolean(rec.weekdaysOnly),
      scheduledTimes,
      windowDurationMinutes,
      promptText,
    };
  });
}

export function toNewAccountProfile(
  item: SanitizedAccountBackup,
  suffixSeed: string = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
): AccountProfile {
  return {
    id: buildAccountId(item.providerId, item.alias, suffixSeed),
    providerId: item.providerId,
    alias: item.alias,
    isolationDir: "",
    workspaceDir: null,
    accountEmail: null,
    planTier: null,
    quotaGroups: [],
    templateId: item.templateId,
    triggerMode: item.triggerMode,
    template: item.template,
    activeStartHhmm: item.activeStartHhmm,
    activeEndHhmm: item.activeEndHhmm,
    weekdaysOnly: item.weekdaysOnly,
    scheduledTimes: item.scheduledTimes,
    windowDurationMinutes: item.windowDurationMinutes,
    promptText: item.promptText,
    windowStartedAt: null,
    nextResetAt: null,
    exhausted: false,
    remainingPercent: null,
    weeklyRemainingPercent: null,
    sessionHealthy: true,
    circuitBroken: false,
    circuitReason: null,
    lastWarmupAt: null,
    lastProbeAt: null,
  };
}
