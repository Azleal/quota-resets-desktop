import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { desktopApi, normalizeSafeOfficialUrl, type DesktopApi } from "../lib/tauri";
import type { AccountProfile, AppSettings, DashboardSnapshot } from "../types";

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
        autoBlockReason: null,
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
        sentPrompt: ".",
        inputTokens: 12,
        outputTokens: 4,
        totalTokens: 16,
        costUsd: 0.0012,
        remainingPercent: 100,
        durationMs: 420,
      },
    ],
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
    triggerAccountNow: vi.fn(() => Promise.resolve("Window activated")),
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
  };
}

describe("Quota Resets Desktop UI & Security", () => {
  it("validates external URLs strictly against quota-resets.com HTTPS", async () => {
    expect(normalizeSafeOfficialUrl("https://quota-resets.com/providers/claude")).toBe(
      "https://quota-resets.com/providers/claude",
    );
    expect(normalizeSafeOfficialUrl("javascript:alert(1)")).toBeNull();
    expect(normalizeSafeOfficialUrl("https://evil.example/providers/claude")).toBeNull();
    await expect(desktopApi.openExternalUrl("javascript:alert(1)")).rejects.toThrow(
      /Only https:\/\/quota-resets\.com/,
    );
  });

  it("renders grouped vendor cards with model tiers, auth PTY, token logs, and trimmed navigation", async () => {
    const api = makeMockApi();
    render(<App api={api} />);

    expect(await screen.findByText("Claude Main")).toBeInTheDocument();
    expect(screen.getAllByText(/alice@example\.com/).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("Claude Max").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Gemini Models")).toBeInTheDocument();
    expect(screen.getAllByText("Gemini 4 Neon").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Gemini 4 Carbon")).toBeInTheDocument();
    expect(screen.getByLabelText("Gemini Models (+1)")).toBeInTheDocument();
    expect(screen.getByText("Claude and GPT models")).toBeInTheDocument();
    expect(screen.getByText("Claude Opus 5.5")).toBeInTheDocument();
    expect(screen.getByText("Claude Sonnet 5.5")).toBeInTheDocument();
    expect(screen.getByText("Unstarted · Ready")).toBeInTheDocument();
    expect(screen.getByText("Grok Weekly")).toBeInTheDocument();

    // Templates / Schedules nav item must be removed
    expect(screen.queryByRole("button", { name: "Schedules" })).not.toBeInTheDocument();

    // Open Auth-Only PTY modal via compact icon button & verify loading feedback while /usage probe runs
    let resolveProbe!: (val: { dashboard: DashboardSnapshot; summary: string; authRequired: boolean }) => void;
    (api.probeAccountUsage as ReturnType<typeof vi.fn>).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveProbe = resolve;
        }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Claude Main Auth Login" }));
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
    expect(screen.getByRole("button", { name: "Claude Main Refresh" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Claude Main Edit Policy" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Reset Breaker" }));
    await waitFor(() => {
      expect(screen.queryByText("Rate limit reached")).not.toBeInTheDocument();
    });

    fireEvent.click(screen.getAllByRole("button", { name: "Trigger Now" })[0]!);
    expect(await screen.findByText("Window activated")).toBeInTheDocument();

    // Two distinct non-ASCII aliases must not collide on account ID, omit manual tier/email/dir fields, and default to always_rolling
    for (const alias of ["工作号 2", "个人号 2"]) {
      fireEvent.click(screen.getByRole("button", { name: "+ Add Account" }));
      expect(screen.queryByLabelText(/Isolation Profile/i)).not.toBeInTheDocument();
      expect(screen.queryByLabelText(/Subscription Tier/i)).not.toBeInTheDocument();
      fireEvent.change(screen.getByPlaceholderText(/Codex Work/i), { target: { value: alias } });
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(await screen.findByText(alias)).toBeInTheDocument();
    }
    const upsertMock = api.upsertAccount as ReturnType<typeof vi.fn>;
    expect(upsertMock.mock.calls[0]![0].id).not.toBe(upsertMock.mock.calls[1]![0].id);
    expect(upsertMock.mock.calls[0]![0].template).toBe("always_rolling");

    // Settings & Alerts tab: pulse/rss controls must NOT be exposed
    fireEvent.click(screen.getByRole("button", { name: "Settings & Alerts" }));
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

    // Audit Logs tab displays sentPrompt + token usage; Accounts tab deletes cleanly
    fireEvent.click(screen.getByRole("button", { name: "Audit Logs" }));
    expect(screen.getByText("Live window opened")).toBeInTheDocument();
    expect(screen.getByText(".")).toBeInTheDocument();
    expect(screen.getByText(/in:12 \/ out:4 · total:16/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Accounts" }));
    const deleteButtons = screen.getAllByRole("button", { name: "Delete" });
    fireEvent.click(deleteButtons[0]!);
    await waitFor(() => {
      expect(api.deleteAccount).toHaveBeenCalled();
    });
  });
});
