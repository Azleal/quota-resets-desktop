export type ProviderId = "claude" | "codex" | "agy" | "grok";
export type TriggerMode = "auto" | "scheduled" | "manual" | "paused";
export type StrategyTemplate =
  | "workday_prewarm"
  | "always_rolling"
  | "scheduled_times"
  | "notify_only";
export type WindowStatus =
  | "active_counting"
  | "ready_idle"
  | "exhausted_waiting"
  | "fixed_auto"
  | "unknown";

export interface QuotaBucketInfo {
  id: string;
  label: string;
  remainingPercent: number;
  resetAt: string | null;
  unstarted: boolean;
  windowDurationMinutes?: number | null;
}

export interface ModelQuotaGroup {
  groupName: string;
  modelsSummary: string;
  warmupModel: string | null;
  fiveHour: QuotaBucketInfo | null;
  weekly: QuotaBucketInfo | null;
}

export interface StrategyTemplateRecord {
  id: string;
  name: string;
  builtin: boolean;
  modified?: boolean;
  baseTemplate: StrategyTemplate;
  triggerMode: TriggerMode;
  activeStartHhmm: string;
  activeEndHhmm: string;
  weekdaysOnly: boolean;
  scheduledTimes: string[];
  promptText: string;
}

export interface AccountProfile {
  id: string;
  providerId: ProviderId;
  alias: string;
  isolationDir: string;
  workspaceDir: string | null;
  accountEmail: string | null;
  planTier: string | null;
  quotaGroups: ModelQuotaGroup[];
  templateId: string | null;
  triggerMode: TriggerMode;
  template: StrategyTemplate;
  activeStartHhmm: string;
  activeEndHhmm: string;
  weekdaysOnly: boolean;
  scheduledTimes: string[];
  windowDurationMinutes: number;
  promptText: string;
  windowStartedAt: string | null;
  nextResetAt: string | null;
  exhausted: boolean;
  remainingPercent: number | null;
  weeklyRemainingPercent: number | null;
  sessionHealthy: boolean;
  circuitBroken: boolean;
  circuitReason: string | null;
  lastWarmupAt: string | null;
  lastProbeAt: string | null;
}

export interface ScopeBackoffView {
  scopeKey: string;
  consecutiveFailures: number;
  maxRetries: number;
  nextRetryAt: string | null;
  halfOpenStage: number;
  circuitBroken: boolean;
  lastError: string | null;
}

export interface AccountView extends AccountProfile {
  status: WindowStatus;
  remainingSeconds: number | null;
  supportsAutoWarmup: boolean;
  supportsAuthShell: boolean;
  isolationEnvVar: string | null;
  officialDetailUrl: string;
  autoBlockReason: string | null;
  backoffStates?: ScopeBackoffView[];
  consecutiveProbeFailures?: number;
  lastProbeError?: string | null;
}

export interface AppSettings {
  globalMode: TriggerMode;
  probeIntervalSeconds: number;
  osNotifications: boolean;
  webhookUrl: string;
  locale: "zh" | "en";
  theme: "dark" | "light";
  telemetryEnabled: boolean;
  notifyOnCritical?: boolean;
  notifyOnPulseReset?: boolean;
  notifyOnWarmup?: boolean;
  quietHoursEnabled?: boolean;
  quietHoursStart?: string;
  quietHoursEnd?: string;
}

export interface PulseProviderState {
  providerId: ProviderId;
  displayName: string;
  latestResetId: string | null;
  latestResetAt: string | null;
  resetType: string | null;
  latestEventAt: string | null;
  latestEventKind: string | null;
  outageStatus: string;
  detailUrl: string;
}

export interface AuditLogEntry {
  id: number;
  createdAt: string;
  accountId: string | null;
  providerId: ProviderId;
  action: string;
  outcome: string;
  message: string;
  sentPrompt: string | null;
  inputTokens: number | null;
  outputTokens: number | null;
  totalTokens: number | null;
  costUsd: number | null;
  remainingPercent: number | null;
  durationMs: number | null;
}

export interface AuthSessionInfo {
  accountId: string;
  program: string;
  args: string[];
}

export interface ProbeActionResponse {
  dashboard: DashboardSnapshot;
  summary: string;
  authRequired: boolean;
}

export interface DoctorCheckItem {
  id: string;
  label: string;
  status: "ok" | "warn" | "error";
  detail: string;
  latencyMs: number | null;
}

export interface LogSummary7d {
  warmups: number;
  blocks: number;
  probes: number;
}

export interface DashboardSnapshot {
  settings: AppSettings;
  accounts: AccountView[];
  templates: StrategyTemplateRecord[];
  pulses: PulseProviderState[];
  logs: AuditLogEntry[];
  logSummary7d?: LogSummary7d | null;
  logFilePath: string | null;
  lastPulseSyncAt: string | null;
  lastPulseStatus: string | null;
}
