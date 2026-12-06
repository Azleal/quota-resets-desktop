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

export interface AccountProfile {
  id: string;
  providerId: ProviderId;
  alias: string;
  isolationDir: string;
  workspaceDir: string | null;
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
  circuitBroken: boolean;
  circuitReason: string | null;
  lastWarmupAt: string | null;
  lastProbeAt: string | null;
}

export interface AccountView extends AccountProfile {
  status: WindowStatus;
  remainingSeconds: number | null;
  supportsAutoWarmup: boolean;
  isolationEnvVar: string | null;
  officialDetailUrl: string;
}

export interface AppSettings {
  globalMode: TriggerMode;
  dryRun: boolean;
  pulseUrl: string;
  rssUrl: string;
  useRssFallback: boolean;
  pollIntervalSeconds: number;
  osNotifications: boolean;
  webhookUrl: string;
  locale: "zh" | "en";
  theme: "dark" | "light";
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
  durationMs: number | null;
}

export interface DashboardSnapshot {
  settings: AppSettings;
  accounts: AccountView[];
  pulses: PulseProviderState[];
  logs: AuditLogEntry[];
  lastPulseSyncAt: string | null;
  lastPulseStatus: string | null;
}
