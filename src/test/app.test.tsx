import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { AccountCard } from "../components/AccountCard";
import { desktopApi, normalizeSafeOfficialUrl, type DesktopApi } from "../lib/tauri";
import type {
  AccountProfile,
  AccountView,
  AppSettings,
  DashboardSnapshot,
  StrategyTemplateRecord,
} from "../types";

function makeSnapshot(): DashboardSnapshot {
  return {
    settings: {
      globalMode: "auto",
      probeIntervalSeconds: 60,
      osNotifications: true,
      webhookUrl: "",
      locale: "en",
      theme: "dark",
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
        name: "Always Rolling (24/7)",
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

function makeMockApi(): DesktopApi {
  let state = makeSnapshot();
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
          a.id === id ? { ...a, circuitBroken: false, circuitReason: null } : a,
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
                    ? {
                        ...g,
                        fiveHour: {
                          ...g.fiveHour,
                          remainingPercent: 99.89,
                          unstarted: false,
                        },
                      }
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
      Promise.resolve({
        accountId,
        program: "claude",
        args: ["auth", "login"],
      }),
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
      const saved: StrategyTemplateRecord = {
        ...tpl,
        modified: tpl.builtin,
      };
      state = {
        ...state,
        templates: [...state.templates.filter((item) => item.id !== saved.id), saved],
        accounts: syncAccounts
          ? state.accounts.map((acc) =>
              acc.templateId === saved.id
                ? {
                    ...acc,
                    triggerMode:
                      acc.triggerMode === "paused" ? "paused" : saved.triggerMode,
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
          ids.includes(acc.id)
            ? { ...acc, triggerMode: paused ? "paused" : "auto" }
            : acc,
        ),
      };
      return Promise.resolve(state);
    }),
    openAuditLogDir: vi.fn(() => Promise.resolve()),
    checkAppUpdate: vi.fn(() => Promise.resolve(null)),
    relaunchApp: vi.fn(() => Promise.resolve()),
  };
}

describe("Quota Resets UI & Security", () => {
  it("validates external URLs strictly against quota-resets.com HTTPS", async () => {
    expect(normalizeSafeOfficialUrl("https://quota-resets.com/providers/claude")).toBe(
      "https://quota-resets.com/providers/claude",
    );
    expect(
      normalizeSafeOfficialUrl("https://github.com/Azleal/quota-resets-desktop/releases"),
    ).toBe("https://github.com/Azleal/quota-resets-desktop/releases");
    expect(normalizeSafeOfficialUrl("https://github.com/other/repo/releases")).toBeNull();
    expect(normalizeSafeOfficialUrl("javascript:alert(1)")).toBeNull();
    expect(normalizeSafeOfficialUrl("https://evil.example/providers/claude")).toBeNull();
    await expect(desktopApi.openExternalUrl("javascript:alert(1)")).rejects.toThrow(
      /Only https:\/\/quota-resets\.com/,
    );
  });

  it("renders grouped vendor cards with model tiers, auth PTY, token logs, and trimmed navigation", async () => {
    const api = makeMockApi();
    render(<App api={api} />);

    // Initial vendor tab opens Google Antigravity (first active vendor in PROVIDER_META_LIST) without "All Vendors"
    expect(await screen.findByText("AGY Work")).toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: /All Vendors/i })).not.toBeInTheDocument();
    const vendorTabs = screen.getAllByRole("tab");
    expect(vendorTabs.map((tab) => tab.textContent?.replace(/\d+$/, "").trim())).toEqual([
      "Google Antigravity",
      "OpenAI Codex",
      "xAI Grok",
      "Claude Code",
    ]);
    expect(screen.queryByText("Claude Main")).not.toBeInTheDocument();

    // Switch to Claude Code tab to verify card details, inline rename, PTY auth & breaker
    fireEvent.click(screen.getByRole("tab", { name: /Claude Code/ }));
    expect(await screen.findByText("Claude Main")).toBeInTheDocument();
    expect(screen.getAllByText(/alice@example\.com/).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("Claude Max").length).toBeGreaterThanOrEqual(1);
    expect(screen.queryByText("AGY Work")).not.toBeInTheDocument();

    // Templates / Schedules nav item must be removed
    expect(screen.queryByRole("button", { name: "Schedules" })).not.toBeInTheDocument();

    // Instant [data-tooltip] attributes exist on icon buttons and editable card alias, opening downwards from card header
    expect(screen.getByText("Claude Main")).toHaveAttribute(
      "data-tooltip",
      "Double-click to rename alias",
    );
    expect(screen.getByText("Claude Main")).toHaveAttribute("data-tooltip-pos", "bottom");
    const refreshBtn = screen.getByRole("button", { name: "Claude Main Refresh" });
    expect(refreshBtn).toHaveAttribute("data-tooltip");
    expect(refreshBtn).toHaveAttribute("data-tooltip-pos", "bottom");
    expect(screen.getByRole("button", { name: "Claude Main Auth Login" })).toHaveAttribute(
      "data-tooltip-pos",
      "bottom",
    );

    // Official vendor marks render for all 4 vendors via filled SVG paths
    for (const vendorId of ["claude", "codex", "agy", "grok"] as const) {
      const iconPath = document.querySelector(`[data-provider-icon="${vendorId}"] svg path`);
      expect(iconPath).not.toBeNull();
      expect(iconPath?.getAttribute("d")?.length).toBeGreaterThan(20);
    }

    // Inline double-click rename updates account alias via upsertAccount
    fireEvent.dblClick(screen.getByText("Claude Main"));
    const renameInput = screen.getByLabelText("Double-click to rename alias");
    fireEvent.change(renameInput, { target: { value: "Claude Primary" } });
    fireEvent.keyDown(renameInput, { key: "Enter" });
    await waitFor(() => {
      expect(api.upsertAccount).toHaveBeenCalledWith(
        expect.objectContaining({ id: "claude-main", alias: "Claude Primary" }),
      );
    });
    expect(await screen.findByText("Claude Primary")).toBeInTheDocument();

    // Collapsible sidebar toggles compact icon-rail class
    const shell = document.querySelector(".desktop-shell");
    expect(shell).not.toHaveClass("collapsed");
    fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(shell).toHaveClass("collapsed");
    fireEvent.click(screen.getByRole("button", { name: "Expand sidebar" }));
    expect(shell).not.toHaveClass("collapsed");

    // Open Auth-Only PTY modal via compact icon button & verify loading feedback while /usage probe runs
    let resolveProbe!: (val: { dashboard: DashboardSnapshot; summary: string; authRequired: boolean }) => void;
    (api.probeAccountUsage as ReturnType<typeof vi.fn>).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveProbe = resolve;
        }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Claude Primary Auth Login" }));
    expect(await screen.findByText("Auth-Only PTY")).toBeInTheDocument();
    await waitFor(() => {
      expect(api.startAuthSession).toHaveBeenCalledWith(
        "claude-main",
        expect.any(Number),
        expect.any(Number),
      );
    });
    fireEvent.click(screen.getByRole("button", { name: "Verify & Finish" }));
    expect(await screen.findByText(/Probing official CLI \/usage/i)).toBeInTheDocument();
    resolveProbe({
      dashboard: await api.getDashboard(),
      summary: "5h Left: 88.5% · Weekly: 95.0%",
      authRequired: false,
    });
    await waitFor(() => {
      expect(api.closeAuthSession).toHaveBeenCalledWith("claude-main");
      expect(api.probeAccountUsage).toHaveBeenCalledWith("claude-main");
    });

    // Card actions compacted: no Calibrate/Details clutter; Refresh & Edit icon buttons are accessible
    expect(screen.queryByRole("button", { name: "Calibrate" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Details/i })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Claude Primary Refresh" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Claude Primary Edit Policy" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Reset Breaker" }));
    await waitFor(() => {
      expect(screen.queryByText("Rate limit reached")).not.toBeInTheDocument();
    });

    // Claude Main has autoBlockReason: null so manual Trigger Now is NOT shown while active hours hit
    expect(screen.queryByRole("button", { name: "Trigger Now" })).not.toBeInTheDocument();

    // Switch to Google Antigravity vendor tab: verifies compact single-line model labels and unmatched manual Trigger Now
    fireEvent.click(screen.getByRole("tab", { name: /Google Antigravity/ }));
    expect(screen.getByText("AGY Work")).toBeInTheDocument();
    expect(screen.getByText("Gemini Models")).toBeInTheDocument();
    expect(screen.getByText("Neon")).toBeInTheDocument();
    expect(screen.getAllByText("Gemini 4 Neon").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Gemini 4 Carbon")).toBeInTheDocument();
    expect(screen.getByLabelText("Gemini Models (Neon +2)")).toBeInTheDocument();
    expect(screen.getByText("Claude and GPT models")).toBeInTheDocument();
    expect(screen.getAllByText("Claude Opus 5.5").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Claude Sonnet 5.5")).toBeInTheDocument();
    expect(screen.getByLabelText("Claude and GPT models (Claude Opus 5.5 +1)")).toBeInTheDocument();
    expect(screen.getByText("Unstarted · Ready")).toBeInTheDocument();

    // AGY Work has quotaGroups[0].fiveHour.resetAt="2026-12-06T20:00:00.000Z" (windowStartedAt=null, lastWarmupAt=null):
    // footer Warmup displays real derived window start time (resetAt - 5h = 15:00Z) rather than "--" or click time
    const expectedDerivedStart = new Intl.DateTimeFormat("en-US", {
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    }).format(new Date(Date.parse("2026-12-06T20:00:00.000Z") - 300 * 60_000));
    expect(screen.getByText(`Warmup ${expectedDerivedStart}`)).toBeInTheDocument();

    const triggerBtns = screen.getAllByRole("button", { name: "Trigger Now" });
    expect(triggerBtns).toHaveLength(1);
    fireEvent.click(triggerBtns[0]!);
    await waitFor(() => {
      expect(api.triggerAccountNow).toHaveBeenCalledWith("agy-work");
    });
    expect(await screen.findByText("Window activated · 5h 99.89%")).toBeInTheDocument();
    expect(screen.getByText("99.89%")).toBeInTheDocument();

    // Switch to xAI Grok tab
    fireEvent.click(screen.getByRole("tab", { name: /xAI Grok/ }));
    expect(screen.getByText("Grok Weekly")).toBeInTheDocument();

    // Two distinct non-ASCII aliases added while on Google Antigravity tab default to agy, omit bloated hints & manual tier/dir, select preset template cleanly
    fireEvent.click(screen.getByRole("tab", { name: /Google Antigravity/ }));
    const callsBeforeAdd = (api.upsertAccount as ReturnType<typeof vi.fn>).mock.calls.length;
    for (const [idx, alias] of ["工作号 2", "个人号 2"].entries()) {
      fireEvent.click(screen.getByRole("button", { name: "+ Add Account" }));
      expect(screen.queryByLabelText(/Isolation Profile/i)).not.toBeInTheDocument();
      expect(screen.queryByLabelText(/Subscription Tier/i)).not.toBeInTheDocument();
      expect(screen.queryByText(/Zero Credential Custody/i)).not.toBeInTheDocument();
      expect(screen.queryByText(/deterministic random sandbox workspace/i)).not.toBeInTheDocument();
      expect(screen.getByRole("combobox", { name: "Strategy Template" })).toHaveAttribute(
        "data-value",
        "preset:always_rolling",
      );
      if (idx === 0) {
        // Provider dropdown opens downward custom listbox cleanly
        fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
        const providerMenu = screen.getByRole("listbox", { name: "Provider" });
        fireEvent.click(within(providerMenu).getByRole("button", { name: /Google Antigravity/ }));

        fireEvent.click(screen.getByRole("combobox", { name: "Strategy Template" }));
        const tplMenu = screen.getByRole("listbox", { name: "Strategy Template" });
        fireEvent.click(within(tplMenu).getByRole("button", { name: /Workday Pre-warm/ }));
        expect(screen.getByText(/07:30–21:30/)).toBeInTheDocument();
        // Expand optional override and tweak start time via clickable selects
        fireEvent.click(screen.getByText(/Per-Account Override/i));
        fireEvent.change(screen.getByLabelText("Active Start Hour"), { target: { value: "08" } });
        fireEvent.change(screen.getByLabelText("Active Start Minute"), { target: { value: "30" } });
      }
      const aliasInput = screen.getByPlaceholderText(/Codex Work/i);
      expect(aliasInput).toHaveAttribute("maxLength", "24");
      fireEvent.change(aliasInput, { target: { value: alias } });
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(await screen.findByText(alias)).toBeInTheDocument();
    }
    const upsertMock = api.upsertAccount as ReturnType<typeof vi.fn>;
    expect(upsertMock.mock.calls[callsBeforeAdd]![0].id).not.toBe(
      upsertMock.mock.calls[callsBeforeAdd + 1]![0].id,
    );
    expect(upsertMock.mock.calls[callsBeforeAdd]![0].providerId).toBe("agy");
    expect(upsertMock.mock.calls[callsBeforeAdd]![0].templateId).toBeNull();
    expect(upsertMock.mock.calls[callsBeforeAdd]![0].activeStartHhmm).toBe("08:30");
    expect(upsertMock.mock.calls[callsBeforeAdd + 1]![0].templateId).toBe("preset:always_rolling");

    // Batch Select mode: whole card click selects item, Pause/Resume disabled until selected, paused cards show Resume (never Trigger Now) & suppress duplicate warn alert
    fireEvent.click(screen.getByRole("button", { name: "Batch Select" }));
    expect(screen.getByRole("button", { name: "Pause" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Resume" })).toBeDisabled();
    const agySelectableCard = screen.getByText("AGY Work").closest('[role="checkbox"]');
    expect(agySelectableCard).not.toBeNull();
    fireEvent.click(agySelectableCard!);
    expect(agySelectableCard).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("button", { name: "Pause" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    await waitFor(() => {
      expect(api.setAccountsPaused).toHaveBeenCalledWith(["agy-work"], true);
    });
    expect(await screen.findByText("Paused")).toBeInTheDocument();
    // Floating toast uses overlay class and doesn't push layout
    expect(document.querySelector(".toast-banner.toast-floating")).toBeInTheDocument();
    // Paused AGY Work shows direct Resume button instead of Trigger Now and suppresses redundant warn banner
    const agyCard = screen.getByText("AGY Work").closest(".account-card")!;
    expect(within(agyCard as HTMLElement).queryByRole("button", { name: "Trigger Now" })).not.toBeInTheDocument();
    expect(within(agyCard as HTMLElement).getByRole("button", { name: "Resume" })).toBeInTheDocument();
    expect(agyCard.querySelector(".card-inline-alert.warn")).not.toBeInTheDocument();

    fireEvent.click(within(agyCard as HTMLElement).getByRole("button", { name: "Resume" }));
    await waitFor(() => {
      expect(api.setAccountsPaused).toHaveBeenCalledWith(["agy-work"], false);
    });

    fireEvent.click(screen.getByRole("button", { name: "Reorder" }));
    expect(screen.queryByText("Gemini Models")).not.toBeInTheDocument();
    // Simulate smooth pointer drag (<50% row height) producing translucent ghost & dashed drop slot
    const reorderRows = Array.from(document.querySelectorAll<HTMLElement>("[data-reorder-id]"));
    reorderRows.forEach((row, i) => {
      row.getBoundingClientRect = () => ({
        x: 20,
        y: i * 52,
        left: 20,
        top: i * 52,
        right: 520,
        bottom: i * 52 + 44,
        width: 500,
        height: 44,
        toJSON: () => ({}),
      });
    });
    fireEvent(
      reorderRows[0]!,
      new MouseEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, clientY: 22 }),
    );
    expect(document.querySelector(".reorder-ghost-floating")).toBeInTheDocument();
    expect(document.querySelector(".reorder-row-placeholder")).toBeInTheDocument();
    fireEvent(
      window,
      new MouseEvent("pointermove", { bubbles: true, cancelable: true, clientY: 42 }),
    );
    expect(screen.getByText("Drop slot #2")).toBeInTheDocument();
    // Minor reverse micro-jitter (e.g. -4px to clientY 38) must NOT bounce back to Drop slot #1
    fireEvent(
      window,
      new MouseEvent("pointermove", { bubbles: true, cancelable: true, clientY: 38 }),
    );
    expect(screen.getByText("Drop slot #2")).toBeInTheDocument();
    fireEvent(window, new MouseEvent("pointerup", { bubbles: true, cancelable: true }));
    expect(document.querySelector(".reorder-ghost-floating")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Save Order" }));
    await waitFor(() => {
      expect(api.reorderAccounts).toHaveBeenCalled();
    });
    const reorderedArg = (api.reorderAccounts as ReturnType<typeof vi.fn>).mock.calls[0]![0] as string[];
    expect(reorderedArg.indexOf("agy-work")).toBeGreaterThan(0);

    // Strategy Templates page allows creating custom templates cleanly without showing irrelevant fields on notify_only
    fireEvent.click(screen.getByRole("button", { name: "Strategy Templates" }));
    expect(screen.getByText("Always Rolling (24/7)")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "+ New Template" }));
    fireEvent.change(screen.getByLabelText("Template Name"), {
      target: { value: "Night Owl Shift" },
    });
    fireEvent.change(screen.getByLabelText("Active Start Hour"), { target: { value: "10" } });
    fireEvent.change(screen.getByLabelText("Active End Hour"), { target: { value: "22" } });
    fireEvent.change(screen.getByLabelText("Active End Minute"), { target: { value: "00" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(api.upsertStrategyTemplate).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "Night Owl Shift",
          activeStartHhmm: "10:00",
          activeEndHhmm: "22:00",
          builtin: false,
        }),
        true,
      );
    });
    expect(await screen.findByText("Night Owl Shift")).toBeInTheDocument();

    // Every template supports viewing Details, and built-in presets like Workday Pre-warm allow editing schedule hours
    const detailButtons = screen.getAllByRole("button", { name: "Details" });
    fireEvent.click(detailButtons[1]!);
    expect(screen.getByRole("dialog", { name: "Strategy Template Details" })).toBeInTheDocument();
    expect(screen.getByText("07:30 – 21:30")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Edit Template" }));
    expect(screen.getByLabelText("Template Name")).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Active Start Hour"), { target: { value: "09" } });
    fireEvent.change(screen.getByLabelText("Active End Hour"), { target: { value: "18" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(api.upsertStrategyTemplate).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "preset:workday_prewarm",
          builtin: true,
          activeStartHhmm: "09:30",
          activeEndHhmm: "18:30",
        }),
        true,
      );
    });

    // Modified built-in preset can be restored back to factory default
    const resetButtons = screen.getAllByRole("button", { name: "Reset Default" });
    const modifiedResetBtn = resetButtons.find((btn) => !(btn as HTMLButtonElement).disabled);
    expect(modifiedResetBtn).toBeDefined();
    fireEvent.click(modifiedResetBtn!);
    await waitFor(() => {
      expect(api.resetBuiltinStrategyTemplate).toHaveBeenCalledWith("preset:workday_prewarm", true);
    });
    expect(screen.getByText(/07:30–21:30/)).toBeInTheDocument();

    // Settings is placed last in sidebar nav and exposes horizontal tabs on the right pane
    const navButtons = Array.from(document.querySelectorAll(".sidebar-nav > .nav-item"));
    expect(navButtons[navButtons.length - 1]).toHaveTextContent("Settings");

    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(screen.getByRole("tab", { name: "Alerts & Probe" })).toBeInTheDocument();
    expect(screen.queryByText(/Pulse JSON/i)).not.toBeInTheDocument();
    const probeInput = screen.getByLabelText(/Local CLI \/usage Probe Interval/i);
    fireEvent.change(probeInput, { target: { value: "90" } });
    fireEvent.click(screen.getByRole("button", { name: "Test Webhook" }));
    expect(await screen.findByText("Webhook sent OK")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenLastCalledWith(
        expect.objectContaining({ probeIntervalSeconds: 90 }),
      );
    });

    fireEvent.click(screen.getByRole("tab", { name: "Appearance & Language" }));
    fireEvent.click(within(screen.getByRole("main")).getByRole("button", { name: "Light" }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenLastCalledWith(
        expect.objectContaining({ theme: "light" }),
      );
    });

    fireEvent.click(screen.getByRole("tab", { name: "About" }));
    expect(within(screen.getByRole("main")).getByText("Quota Resets")).toBeInTheDocument();
    expect(screen.queryByText(/Quota Resets Desktop/i)).not.toBeInTheDocument();
    expect(screen.getByText("v0.1.0")).toBeInTheDocument();
    expect(screen.getByText("https://quota-resets.com")).toBeInTheDocument();
    fireEvent.click(within(screen.getByRole("main")).getByRole("button", { name: "Open quota-resets.com ↗" }));
    await waitFor(() => {
      expect(api.openExternalUrl).toHaveBeenCalledWith("https://quota-resets.com");
    });

    // Update flow: Check for Updates -> up to date -> available update modal -> Download & Install -> Restart Now
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    expect(await screen.findByText(/Up to date \(v0\.1\.0\)/)).toBeInTheDocument();

    const downloadFn = vi.fn(async (onProgress?: (pct: number | null, d: number, t: number | null) => void) => {
      onProgress?.(60, 6_000_000, 10_000_000);
      onProgress?.(100, 10_000_000, 10_000_000);
    });
    (api.checkAppUpdate as ReturnType<typeof vi.fn>).mockResolvedValueOnce({
      version: "0.2.0",
      currentVersion: "0.1.0",
      date: "2026-12-07T12:00:00Z",
      body: "Added cross-platform updater",
      downloadAndInstall: downloadFn,
    });
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    const updateDialog = await screen.findByRole("dialog", { name: "Software Update" });
    expect(within(updateDialog).getByText("New Version Available: v0.2.0")).toBeInTheDocument();
    expect(within(updateDialog).getByText("Added cross-platform updater")).toBeInTheDocument();
    fireEvent.click(within(updateDialog).getByRole("button", { name: "Download & Install" }));
    await waitFor(() => {
      expect(downloadFn).toHaveBeenCalled();
    });
    fireEvent.click(await within(updateDialog).findByRole("button", { name: "Restart Now" }));
    expect(api.relaunchApp).toHaveBeenCalled();
    fireEvent.click(within(updateDialog).getByRole("button", { name: "Later" }));

    // Audit Logs tab displays minute-precision dates, log file path, Tokens column without %, category tabs, detail modal, and two-step clear confirmation
    fireEvent.click(screen.getByRole("button", { name: "Audit Logs" }));
    expect(screen.getByText("/tmp/logs/audit-logs.jsonl")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Log Folder" }));
    expect(api.openAuditLogDir).toHaveBeenCalled();
    expect(screen.getByText("Claude Primary")).toBeInTheDocument();
    expect(screen.getByText("16")).toBeInTheDocument();
    expect(screen.getByText(/Warmup · gemini-4-neon/)).toBeInTheDocument();
    expect(screen.getAllByText(/2026-12-06 \d{2}:\d{2}$/).length).toBeGreaterThanOrEqual(2);

    fireEvent.click(screen.getByRole("tab", { name: /\/usage Probes \(1\)/ }));
    expect(screen.queryByText(/Warmup · gemini-4-neon/)).not.toBeInTheDocument();
    expect(screen.getByText(/Gemini Models: 5h 99\.6%/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /Actions & Auth \(1\)/ }));
    expect(screen.getByText(/Warmup · gemini-4-neon/)).toBeInTheDocument();

    fireEvent.click(screen.getAllByRole("button", { name: "View" })[0]!);
    expect(await screen.findByText("Audit Log Details")).toBeInTheDocument();
    expect(screen.getByText("gemini-4-neon")).toBeInTheDocument();
    expect(screen.getByText("hi")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    await waitFor(() => {
      expect(screen.queryByText("Audit Log Details")).not.toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Clear Logs" }));
    expect(await screen.findByText("Confirm Clear Logs")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Confirm Clear" }));
    await waitFor(() => {
      expect(api.clearAuditLogs).toHaveBeenCalledWith("operations");
    });

    fireEvent.click(screen.getByRole("button", { name: "Accounts" }));
    const deleteButtons = screen.getAllByRole("button", { name: "Delete" });
    fireEvent.click(deleteButtons[0]!);
    await waitFor(() => {
      expect(api.deleteAccount).toHaveBeenCalled();
    });
  });

  it("renders two-decimal quota percentages and marks weekly <= 0.5% depleted with red bar and Waiting Reset prompt", () => {
    const baseMain = makeSnapshot().accounts.find((a) => a.id === "claude-main")!;
    const { container: exhaustedContainer } = render(
      <AccountCard
        account={{
          ...baseMain,
          id: "zoe-depleted",
          alias: "zoe",
          providerId: "agy",
          exhausted: true,
          status: "exhausted_waiting",
          remainingSeconds: 490_000,
          remainingPercent: 69.27,
          weeklyRemainingPercent: 0.49,
          quotaGroups: [
            {
              groupName: "Gemini Models",
              modelsSummary: "Gemini 4 Hydrogen",
              warmupModel: "gemini-4-hydrogen-low",
              fiveHour: {
                id: "0-5h",
                label: "5h",
                remainingPercent: 69.27,
                resetAt: "2026-12-07T15:00:00.000Z",
                unstarted: false,
              },
              weekly: {
                id: "0-weekly",
                label: "weekly",
                remainingPercent: 0.49,
                resetAt: "2026-12-12T22:00:00.000Z",
                unstarted: false,
              },
            },
          ],
        }}
        locale="zh"
        theme="dark"
        onTriggerNow={() => undefined}
        onProbeUsage={() => undefined}
        onStartAuth={() => undefined}
        onEdit={() => undefined}
        onRenameAlias={() => undefined}
        onResetBreaker={() => undefined}
      />,
    );
    expect(within(exhaustedContainer as HTMLElement).getByText("69.27%")).toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).getByText("0.49%")).toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).getByText(/已耗尽 · 等待 Reset/)).toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).queryByText(/已用光 · 等待 Reset/)).not.toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).getAllByText(/重置/).length).toBe(2);
    expect(exhaustedContainer.querySelector(".quota-meter-sub.is-exhausted")).toHaveTextContent(/重置/);
    expect(exhaustedContainer.querySelectorAll(".quota-meter-cell.is-exhausted")).toHaveLength(1);
    expect(
      exhaustedContainer.querySelector(".quota-meter-cell.is-exhausted .quota-meter-fill"),
    ).toHaveStyle({ background: "var(--danger)" });

    const { container: boundaryHealthyContainer } = render(
      <AccountCard
        account={{
          ...baseMain,
          id: "zoe-healthy",
          alias: "zoe-ok",
          providerId: "agy",
          exhausted: false,
          status: "active_counting",
          remainingSeconds: 7200,
          remainingPercent: 69.27,
          weeklyRemainingPercent: 0.51,
          quotaGroups: [
            {
              groupName: "Gemini Models",
              modelsSummary: "Gemini 4 Hydrogen",
              warmupModel: "gemini-4-hydrogen-low",
              fiveHour: {
                id: "0-5h",
                label: "5h",
                remainingPercent: 69.27,
                resetAt: "2026-12-07T15:00:00.000Z",
                unstarted: false,
              },
              weekly: {
                id: "0-weekly",
                label: "weekly",
                remainingPercent: 0.51,
                resetAt: "2026-12-12T22:00:00.000Z",
                unstarted: false,
              },
            },
          ],
        }}
        locale="zh"
        theme="dark"
        onTriggerNow={() => undefined}
        onProbeUsage={() => undefined}
        onStartAuth={() => undefined}
        onEdit={() => undefined}
        onRenameAlias={() => undefined}
        onResetBreaker={() => undefined}
      />,
    );
    expect(within(boundaryHealthyContainer as HTMLElement).getByText("0.51%")).toBeInTheDocument();
    expect(boundaryHealthyContainer.querySelectorAll(".quota-meter-cell.is-exhausted")).toHaveLength(
      0,
    );

    // Codex ChatGPT Free 30-day pool displays 月 / 30d label and derives real window start time instead of future date
    const nowMs = Date.now();
    const reset30dIso = new Date(nowMs + 30 * 24 * 60 * 60_000).toISOString();
    const { container: codexFreeContainer } = render(
      <AccountCard
        account={{
          ...baseMain,
          id: "codex-free-card",
          alias: "Codex Free",
          providerId: "codex",
          planTier: "ChatGPT Free",
          windowDurationMinutes: 43_200,
          remainingPercent: 100.0,
          weeklyRemainingPercent: null,
          quotaGroups: [
            {
              groupName: "Codex Models",
              modelsSummary: "GPT Codex Series",
              warmupModel: null,
              fiveHour: {
                id: "codex-5h",
                label: "30d",
                remainingPercent: 100.0,
                resetAt: reset30dIso,
                unstarted: false,
                windowDurationMinutes: 43_200,
              },
              weekly: null,
            },
          ],
        }}
        locale="zh"
        theme="dark"
        onTriggerNow={() => undefined}
        onProbeUsage={() => undefined}
        onStartAuth={() => undefined}
        onEdit={() => undefined}
        onRenameAlias={() => undefined}
        onResetBreaker={() => undefined}
      />,
    );
    expect(within(codexFreeContainer as HTMLElement).getByText("月")).toBeInTheDocument();
    expect(within(codexFreeContainer as HTMLElement).queryByText("5h")).not.toBeInTheDocument();
  });
});
