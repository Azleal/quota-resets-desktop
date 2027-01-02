import { vi } from "vitest";
import type { DesktopApi } from "../lib/tauri";
import type {
  AccountProfile,
  AccountView,
  AppSettings,
  DashboardSnapshot,
  StrategyTemplateRecord,
} from "../types";

export function makeSnapshot(): DashboardSnapshot {
  return {
    settings: {
      globalMode: "auto",
      probeIntervalSeconds: 60,
      osNotifications: true,
      webhookUrl: "",
      locale: "en",
      theme: "dark",
      telemetryEnabled: true,
    },
    accounts: [
      {
        id: "claude-main",
        providerId: "claude",
        alias: "Claude Main",
        isolationDir: "~/.quota-resets-desktop/profiles/claude/main",
        workspaceDir: null,
        accountEmail: "alice@example.com",
        planTier: "Claude Max",
        quotaGroups: [
          {
            groupName: "Claude Session Pool",
            modelsSummary: "Sonnet / Opus / Haiku",
            warmupModel: null,
            fiveHour: {
              id: "claude-5h",
              label: "5h",
              remainingPercent: 88.5,
              resetAt: "2026-12-06T20:00:00.000Z",
              unstarted: false,
            },
            weekly: {
              id: "claude-weekly",
              label: "weekly",
              remainingPercent: 95.0,
              resetAt: "2026-12-12T00:00:00.000Z",
              unstarted: false,
            },
          },
        ],
        triggerMode: "auto",
        templateId: "preset:always_rolling",
        template: "always_rolling",
        activeStartHhmm: "00:00",
        activeEndHhmm: "23:59",
        weekdaysOnly: false,
        scheduledTimes: ["08:00"],
        windowDurationMinutes: 300,
        promptText: ".",
        windowStartedAt: null,
        nextResetAt: null,
        exhausted: false,
        remainingPercent: 88.5,
        weeklyRemainingPercent: 95.0,
        sessionHealthy: true,
        circuitBroken: true,
        circuitReason: "Rate limit reached",
        lastWarmupAt: null,
        lastProbeAt: null,
        status: "ready_idle",
        remainingSeconds: 0,
        supportsAutoWarmup: true,
        supportsAuthShell: true,
        isolationEnvVar: "CLAUDE_CONFIG_DIR",
        officialDetailUrl: "https://quota-resets.com/providers/claude",
        autoBlockReason: null,
      },
      {
        id: "agy-work",
        providerId: "agy",
        alias: "AGY Work",
        isolationDir: "~/.quota-resets-desktop/profiles/agy/work",
        workspaceDir: "/tmp/ws",
        accountEmail: null,
        planTier: "2 个模型分档池",
        quotaGroups: [
          {
            groupName: "Gemini Models",
            modelsSummary: "Gemini 4 Neon, Gemini 4 Hydrogen, Gemini 4 Carbon",
            warmupModel: null,
            fiveHour: {
              id: "gemini-5h",
              label: "5h",
              remainingPercent: 99.6,
              resetAt: "2026-12-06T20:00:00.000Z",
              unstarted: false,
            },
            weekly: {
              id: "gemini-weekly",
              label: "weekly",
              remainingPercent: 70.0,
              resetAt: "2026-12-12T22:00:00.000Z",
              unstarted: false,
            },
          },
          {
            groupName: "Claude and GPT models",
            modelsSummary: "Claude Opus 5.5, Claude Sonnet 5.5",
            warmupModel: "claude-sonnet-5-5-low",
            fiveHour: {
              id: "3p-5h",
              label: "5h",
              remainingPercent: 100.0,
              resetAt: null,
              unstarted: true,
            },
            weekly: {
              id: "3p-weekly",
              label: "weekly",
              remainingPercent: 15.0,
              resetAt: "2026-12-09T15:00:00.000Z",
              unstarted: false,
            },
          },
        ],
        triggerMode: "auto",
        templateId: "preset:always_rolling",
        template: "always_rolling",
        activeStartHhmm: "00:00",
        activeEndHhmm: "23:59",
        weekdaysOnly: false,
        scheduledTimes: [],
        windowDurationMinutes: 300,
        promptText: ".",
        windowStartedAt: null,
        nextResetAt: null,
        exhausted: false,
        remainingPercent: 99.6,
        weeklyRemainingPercent: 15.0,
        sessionHealthy: true,
        circuitBroken: false,
        circuitReason: null,
        lastWarmupAt: null,
        lastProbeAt: null,
        status: "active_counting",
        remainingSeconds: 1200,
        supportsAutoWarmup: true,
        supportsAuthShell: true,
        isolationEnvVar: "HOME (Isolated AGY Profile)",
        officialDetailUrl: "https://quota-resets.com/providers/agy",
        autoBlockReason: "Outside active hours 09:00-21:00",
      },
      {
        id: "grok-1",
        providerId: "grok",
        alias: "Grok Weekly",
        isolationDir: "",
        workspaceDir: null,
        accountEmail: null,
        planTier: null,
        quotaGroups: [],
        triggerMode: "manual",
        templateId: "preset:notify_only",
        template: "notify_only",
        activeStartHhmm: "00:00",
        activeEndHhmm: "23:59",
        weekdaysOnly: false,
        scheduledTimes: [],
        windowDurationMinutes: 0,
        promptText: "",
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
        status: "fixed_auto",
        remainingSeconds: null,
        supportsAutoWarmup: false,
        supportsAuthShell: false,
        isolationEnvVar: null,
        officialDetailUrl: "https://quota-resets.com/providers/grok",
        autoBlockReason: null,
      },
    ],
    templates: [
      {
        id: "preset:always_rolling",
        name: "Always Rolling (24/7 Recommended)",
        builtin: true,
        baseTemplate: "always_rolling",
        triggerMode: "auto",
        activeStartHhmm: "00:00",
        activeEndHhmm: "23:59",
        weekdaysOnly: false,
        scheduledTimes: [],
        promptText: ".",
      },
      {
        id: "preset:workday_prewarm",
        name: "Workday Pre-warm",
        builtin: true,
        baseTemplate: "workday_prewarm",
        triggerMode: "auto",
        activeStartHhmm: "07:30",
        activeEndHhmm: "21:30",
        weekdaysOnly: true,
        scheduledTimes: [],
        promptText: ".",
      },
      {
        id: "preset:notify_only",
        name: "Notify Only",
        builtin: true,
        baseTemplate: "notify_only",
        triggerMode: "manual",
        activeStartHhmm: "00:00",
        activeEndHhmm: "23:59",
        weekdaysOnly: false,
        scheduledTimes: [],
        promptText: ".",
      },
    ],
    pulses: [
      {
        providerId: "claude",
        displayName: "Claude Code",
        latestResetId: "ev-1",
        latestResetAt: "2026-12-05T10:00:00.000Z",
        resetType: "regular",
        latestEventAt: "2026-12-05T10:00:00.000Z",
        latestEventKind: "reset",
        outageStatus: "operational",
        detailUrl: "https://quota-resets.com/providers/claude",
      },
    ],
    logs: [
      {
        id: 1,
        createdAt: "2026-12-06T00:00:00.000Z",
        accountId: "claude-main",
        providerId: "claude",
        action: "warmup_sent",
        outcome: "ok",
        message: "Live window opened",
        sentPrompt: "hi [model: gemini-4-neon]",
        inputTokens: 12,
        outputTokens: 4,
        totalTokens: 16,
        costUsd: 0.0012,
        remainingPercent: 100,
        durationMs: 420,
      },
      {
        id: 2,
        createdAt: "2026-12-06T00:05:00.000Z",
        accountId: "agy-work",
        providerId: "agy",
        action: "probe",
        outcome: "ok",
        message: "Gemini Models: 5h 99.6% / 周 70.0%",
        sentPrompt: null,
        inputTokens: null,
        outputTokens: null,
        totalTokens: null,
        costUsd: null,
        remainingPercent: 99.6,
        durationMs: 7200,
      },
    ],
    logFilePath: "/tmp/logs/audit-logs.jsonl",
    lastPulseSyncAt: "2026-12-06T00:00:00.000Z",
    lastPulseStatus: "304 Not Modified",
  };
}

export function makeMockApi(initialState = makeSnapshot()): DesktopApi {
  let state = initialState;
  return {
    getDashboard: vi.fn(() => Promise.resolve(state)),
    upsertAccount: vi.fn((acc: AccountProfile) => {
      state = {
        ...state,
        accounts: [
          ...state.accounts.filter((a) => a.id !== acc.id),
          {
            ...acc,
            status: "unknown",
            remainingSeconds: null,
            supportsAutoWarmup: acc.providerId !== "grok",
            supportsAuthShell: acc.providerId !== "grok",
            isolationEnvVar: acc.providerId === "codex" ? "CODEX_HOME" : "CLAUDE_CONFIG_DIR",
            officialDetailUrl: `https://quota-resets.com/providers/${acc.providerId}`,
            autoBlockReason: null,
          },
        ],
      };
      return Promise.resolve(state);
    }),
    deleteAccount: vi.fn((id: string) => {
      state = { ...state, accounts: state.accounts.filter((a) => a.id !== id) };
      return Promise.resolve(state);
    }),
    resetCircuitBreaker: vi.fn((id: string) => {
      state = {
        ...state,
        accounts: state.accounts.map((a) =>
          a.id === id ? { ...a, circuitBroken: false, circuitReason: null, backoffStates: [] } : a,
        ),
      };
      return Promise.resolve(state);
    }),
    triggerAccountNow: vi.fn((accountId: string) => {
      state = {
        ...state,
        accounts: state.accounts.map((a) =>
          a.id === accountId
            ? {
                ...a,
                remainingPercent: 99.89,
                quotaGroups: a.quotaGroups.map((g, idx) =>
                  idx === 0 && g.fiveHour
                    ? { ...g, fiveHour: { ...g.fiveHour, remainingPercent: 99.89, unstarted: false } }
                    : g,
                ),
              }
            : a,
        ),
      };
      return Promise.resolve({
        dashboard: state,
        summary: "Window activated · 5h 99.89%",
        authRequired: false,
      });
    }),
    probeAccountUsage: vi.fn(() =>
      Promise.resolve({
        dashboard: state,
        summary: "5h Left: 88.5% · Weekly: 95.0%",
        authRequired: false,
      }),
    ),
    startAuthSession: vi.fn((accountId: string) =>
      Promise.resolve({ accountId, program: "claude", args: ["auth", "login"] }),
    ),
    writeAuthInput: vi.fn(() => Promise.resolve()),
    resizeAuthPty: vi.fn(() => Promise.resolve()),
    closeAuthSession: vi.fn(() => Promise.resolve()),
    setGlobalMode: vi.fn((mode) => {
      state = { ...state, settings: { ...state.settings, globalMode: mode } };
      return Promise.resolve(state);
    }),
    updateSettings: vi.fn((settings: AppSettings) => {
      state = { ...state, settings };
      return Promise.resolve(state);
    }),
    testWebhook: vi.fn(() => Promise.resolve("Webhook sent OK")),
    openExternalUrl: vi.fn(() => Promise.resolve()),
    clearAuditLogs: vi.fn((scope = "all") => {
      state = {
        ...state,
        logs:
          scope === "probe"
            ? state.logs.filter((l) => l.action !== "probe")
            : scope === "operations"
              ? state.logs.filter((l) => l.action === "probe")
              : [],
      };
      return Promise.resolve(state);
    }),
    upsertStrategyTemplate: vi.fn((tpl: StrategyTemplateRecord, syncAccounts = true) => {
      const saved: StrategyTemplateRecord = { ...tpl, modified: tpl.builtin };
      state = {
        ...state,
        templates: [...state.templates.filter((item) => item.id !== saved.id), saved],
        accounts: syncAccounts
          ? state.accounts.map((acc) =>
              acc.templateId === saved.id
                ? {
                    ...acc,
                    triggerMode: acc.triggerMode === "paused" ? "paused" : saved.triggerMode,
                    template: saved.baseTemplate,
                    activeStartHhmm: saved.activeStartHhmm,
                    activeEndHhmm: saved.activeEndHhmm,
                    weekdaysOnly: saved.weekdaysOnly,
                    scheduledTimes: saved.scheduledTimes,
                    promptText: saved.promptText,
                  }
                : acc,
            )
          : state.accounts,
      };
      return Promise.resolve(state);
    }),
    deleteStrategyTemplate: vi.fn((templateId: string) => {
      state = {
        ...state,
        templates: state.templates.filter((item) => item.id !== templateId),
      };
      return Promise.resolve(state);
    }),
    resetBuiltinStrategyTemplate: vi.fn((templateId: string, syncAccounts = true) => {
      const defaults: Record<string, Partial<StrategyTemplateRecord>> = {
        "preset:workday_prewarm": {
          activeStartHhmm: "07:30",
          activeEndHhmm: "21:30",
          weekdaysOnly: true,
          scheduledTimes: [],
          promptText: ".",
        },
        "preset:always_rolling": {
          activeStartHhmm: "00:00",
          activeEndHhmm: "23:59",
          weekdaysOnly: false,
          scheduledTimes: [],
          promptText: ".",
        },
      };
      const def = defaults[templateId] ?? {};
      state = {
        ...state,
        templates: state.templates.map((item) =>
          item.id === templateId ? { ...item, ...def, modified: false } : item,
        ),
        accounts: syncAccounts
          ? state.accounts.map((acc) =>
              acc.templateId === templateId ? { ...acc, ...def } : acc,
            )
          : state.accounts,
      };
      return Promise.resolve(state);
    }),
    reorderAccounts: vi.fn((orderedIds: string[]) => {
      const byId = new Map(state.accounts.map((a) => [a.id, a]));
      const reordered = orderedIds
        .map((id) => byId.get(id))
        .filter((a): a is AccountView => Boolean(a));
      const rest = state.accounts.filter((a) => !orderedIds.includes(a.id));
      state = { ...state, accounts: [...reordered, ...rest] };
      return Promise.resolve(state);
    }),
    setAccountsPaused: vi.fn((ids: string[], paused: boolean) => {
      state = {
        ...state,
        accounts: state.accounts.map((acc) =>
          ids.includes(acc.id) ? { ...acc, triggerMode: paused ? "paused" : "auto" } : acc,
        ),
      };
      return Promise.resolve(state);
    }),
    openAuditLogDir: vi.fn(() => Promise.resolve()),
    getAutostartEnabled: vi.fn(() => Promise.resolve(false)),
    setAutostartEnabled: vi.fn((enabled: boolean) => Promise.resolve(enabled)),
    checkAppUpdate: vi.fn(() => Promise.resolve(null)),
    relaunchApp: vi.fn(() => Promise.resolve()),
  };
}
