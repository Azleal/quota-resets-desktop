import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { AccountCard } from "../components/AccountCard";
import { localizeBackendText } from "../lib/i18n";
import { makeMockApi, makeSnapshot } from "./fixtures";

describe("Overview, live countdowns, batch actions & reorder", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("renders vendor cards, inline rename, breaker reset, batch pause/resume, and smooth reorder", async () => {
    const api = makeMockApi();
    render(<App api={api} />);

    expect(await screen.findByText("AGY Work")).toBeInTheDocument();
    expect(screen.getByText("2 Model Tiers")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: /All Vendors/i })).toBeInTheDocument();
    const vendorTabs = screen.getAllByRole("tab");
    expect(vendorTabs.map((tab) => tab.textContent?.replace(/\d+$/, "").trim())).toEqual([
      "Google Antigravity",
      "OpenAI Codex",
      "xAI Grok",
      "Claude Code",
      "All Vendors",
      "Attention",
    ]);

    fireEvent.click(screen.getByRole("tab", { name: /Claude Code/ }));
    expect(await screen.findByText("Claude Main")).toBeInTheDocument();
    // ready_idle with remainingSeconds=0 must NOT render stale "· 0m"
    expect(screen.getByText("Ready · Idle")).toBeInTheDocument();
    expect(screen.queryByText(/Ready · Idle · 0[ms]/)).not.toBeInTheDocument();
    expect(screen.getAllByText(/alice@example\.com/).length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("Claude Max").length).toBeGreaterThanOrEqual(1);

    expect(screen.getByText("Claude Main")).toHaveAttribute("data-tooltip", "Double-click to rename alias");
    expect(screen.getByText("Claude Main")).toHaveAttribute("data-tooltip-pos", "bottom");

    for (const vendorId of ["claude", "codex", "agy", "grok"] as const) {
      const iconPath = document.querySelector(`[data-provider-icon="${vendorId}"] svg path`);
      expect(iconPath).not.toBeNull();
      expect(iconPath?.getAttribute("d")?.length).toBeGreaterThan(20);
    }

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

    const shell = document.querySelector(".desktop-shell");
    expect(shell).not.toHaveClass("collapsed");
    fireEvent.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(shell).toHaveClass("collapsed");
    fireEvent.click(screen.getByRole("button", { name: "Expand sidebar" }));
    expect(shell).not.toHaveClass("collapsed");

    fireEvent.click(screen.getByRole("button", { name: "Reset Breaker" }));
    await waitFor(() => {
      expect(screen.queryByText("Rate limit reached")).not.toBeInTheDocument();
    });
    expect(screen.queryByRole("button", { name: "Trigger Now" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /Google Antigravity/ }));
    expect(screen.getByText("Neon")).toBeInTheDocument();
    expect(screen.getAllByText("Gemini 4 Neon").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("Gemini 4 Carbon")).toBeInTheDocument();
    const modelBadge = screen.getByLabelText("Gemini Models (Neon +2)");
    expect(modelBadge).toBeInTheDocument();
    fireEvent.mouseEnter(modelBadge);
    expect(modelBadge.querySelector(".model-tooltip")).toHaveClass("open");
    fireEvent.scroll(window);
    expect(modelBadge.querySelector(".model-tooltip")).not.toHaveClass("open");
    expect(screen.getByText("Unstarted · Ready")).toBeInTheDocument();

    const expectedDerivedStart = new Intl.DateTimeFormat("en-US", {
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
      hourCycle: "h23",
    }).format(new Date(Date.parse("2026-12-06T20:00:00.000Z") - 300 * 60_000));
    expect(screen.getByText(`Warmup ${expectedDerivedStart}`)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Trigger Now" }));
    expect(await screen.findByText("Window activated · 5h 99.89%")).toBeInTheDocument();
    expect(screen.getByText("99.89%")).toBeInTheDocument();

    // Add a second AGY account so reorder list has >=2 items
    fireEvent.click(screen.getByRole("button", { name: "+ Add Account" }));
    fireEvent.change(screen.getByPlaceholderText(/Codex Work/i), { target: { value: "AGY Second" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("AGY Second")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Batch Select" }));
    expect(screen.getByRole("button", { name: "Pause" })).toBeDisabled();
    const agySelectableCard = screen.getByText("AGY Work").closest('[role="checkbox"]');
    fireEvent.click(agySelectableCard!);
    expect(agySelectableCard).toHaveAttribute("aria-checked", "true");
    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    await waitFor(() => {
      expect(api.setAccountsPaused).toHaveBeenCalledWith(["agy-work"], true);
    });
    expect(await screen.findByText("Paused")).toBeInTheDocument();
    const agyCard = screen.getByText("AGY Work").closest(".account-card")!;
    expect(within(agyCard as HTMLElement).queryByRole("button", { name: "Trigger Now" })).not.toBeInTheDocument();
    expect(within(agyCard as HTMLElement).getByRole("button", { name: "Resume" })).toBeInTheDocument();
    fireEvent.click(within(agyCard as HTMLElement).getByRole("button", { name: "Resume" }));
    await waitFor(() => {
      expect(api.setAccountsPaused).toHaveBeenCalledWith(["agy-work"], false);
    });

    fireEvent.click(screen.getByRole("button", { name: "Reorder" }));
    const reorderRows = Array.from(document.querySelectorAll<HTMLElement>("[data-reorder-id]"));
    reorderRows.forEach((row, i) => {
      row.getBoundingClientRect = () => ({
        x: 20, y: i * 52, left: 20, top: i * 52, right: 520, bottom: i * 52 + 44,
        width: 500, height: 44, toJSON: () => ({}),
      });
    });
    fireEvent(reorderRows[0]!, new MouseEvent("pointerdown", { bubbles: true, cancelable: true, button: 0, clientY: 22 }));
    fireEvent(window, new MouseEvent("pointermove", { bubbles: true, cancelable: true, clientY: 42 }));
    expect(screen.getByText("Drop slot #2")).toBeInTheDocument();
    fireEvent(window, new MouseEvent("pointerup", { bubbles: true, cancelable: true }));
    fireEvent.click(screen.getByRole("button", { name: "Save Order" }));
    await waitFor(() => expect(api.reorderAccounts).toHaveBeenCalled());
  });

  it("renders per-group retry backoff and partial group circuit-break alerts with Reset Breaker", async () => {
    const snap = makeSnapshot();
    const agyAcc = {
      ...snap.accounts[1]!,
      circuitBroken: false,
      backoffStates: [
        {
          scopeKey: "gemini-models",
          consecutiveFailures: 2,
          maxRetries: 4,
          nextRetryAt: new Date(Date.now() + 5 * 60_000).toISOString(),
          halfOpenStage: 0,
          circuitBroken: false,
          lastError: "400 location error",
        },
        {
          scopeKey: "claude-and-gpt-models",
          consecutiveFailures: 5,
          maxRetries: 4,
          nextRetryAt: new Date(Date.now() + 60 * 60_000).toISOString(),
          halfOpenStage: 0,
          circuitBroken: true,
          lastError: "403 Verify account",
        },
      ],
    };
    const onResetBreaker = vi.fn();
    render(
      <AccountCard
        account={agyAcc}
        locale="en"
        theme="dark"
        onTriggerNow={vi.fn()}
        onProbeUsage={vi.fn()}
        onStartAuth={vi.fn()}
        onEdit={vi.fn()}
        onRenameAlias={vi.fn()}
        onResetBreaker={onResetBreaker}
      />,
    );
    expect(screen.getByText(/\[Gemini Models\] Retry backoff \(2\/4\)/)).toBeInTheDocument();
    expect(
      screen.getByText(/\[Claude and GPT models\] Circuit breaker active · Next auto probe/),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Reset Breaker" }));
    expect(onResetBreaker).toHaveBeenCalledWith("agy-work");
    expect(
      localizeBackendText("[Claude and GPT models] 连续重试失败，已熔断待自动试探: line1\nline2", "en"),
    ).toBe("[Claude and GPT models] Retries exhausted; circuit-broken (auto-probe scheduled): line1\nline2");
  });

  it("shows consecutive probe failure warning indicator and tooltip in AccountCard footer", () => {
    const acc = {
      ...makeSnapshot().accounts[1]!,
      consecutiveProbeFailures: 3,
      lastProbeError: "PTY modal timeout",
    };
    render(
      <AccountCard
        account={acc}
        locale="en"
        theme="dark"
        onTriggerNow={vi.fn()}
        onProbeUsage={vi.fn()}
        onStartAuth={vi.fn()}
        onEdit={vi.fn()}
        onRenameAlias={vi.fn()}
        onResetBreaker={vi.fn()}
      />,
    );
    const indicator = screen.getByText(/3×!/);
    expect(indicator).toBeInTheDocument();
    expect(indicator).toHaveAttribute("data-tooltip", expect.stringContaining("PTY modal timeout"));
  });

  it("ticks live sub-minute countdowns every second without showing stale 0m after expiration", async () => {
    vi.useFakeTimers();
    const baseMs = Date.parse("2026-12-07T12:00:00.000Z");
    vi.setSystemTime(baseMs);

    const snap = makeSnapshot();
    const activeResetIso = new Date(baseMs + 28_000).toISOString();
    snap.accounts = [
      {
        ...snap.accounts[1]!,
        id: "agy-live",
        alias: "AGY Live",
        status: "active_counting",
        nextResetAt: activeResetIso,
        remainingSeconds: 28,
        quotaGroups: [
          {
            groupName: "Gemini Models",
            modelsSummary: "Gemini 4 Neon",
            warmupModel: null,
            fiveHour: {
              id: "g-5h",
              label: "5h",
              remainingPercent: 82.5,
              resetAt: activeResetIso,
              unstarted: false,
            },
            weekly: null,
          },
        ],
      },
    ];
    const api = makeMockApi(snap);
    render(<App api={api} />);
    await act(async () => {
      await Promise.resolve();
    });

    expect(screen.getByText(/Active Counting · 28s/)).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(screen.getByText(/Active Counting · 25s/)).toBeInTheDocument();

    // Advance past remaining 25s to verify post-expiration suppression (no stale 0m/0s or past "Resets ...")
    act(() => {
      vi.advanceTimersByTime(27_000);
    });
    expect(screen.getByText("Active Counting")).toBeInTheDocument();
    expect(screen.queryByText(/Active Counting · 0[ms]/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Resets \d{2}\/\d{2}/)).not.toBeInTheDocument();
  });

  it("renders two-decimal percentages, <1% red with weekly->5h cascade, <10% yellow, overdue reset text, and Codex Free 30d label", () => {
    const baseMain = makeSnapshot().accounts[0]!;
    const future5h = new Date(Date.now() + 3 * 3600_000).toISOString();
    const futureWeekly = new Date(Date.now() + 5 * 86_400_000).toISOString();
    const past5h = new Date(Date.now() - 60_000).toISOString();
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
          remainingPercent: 100.0,
          weeklyRemainingPercent: 0.99,
          quotaGroups: [
            {
              groupName: "Gemini Models",
              modelsSummary: "Gemini 4 Hydrogen",
              warmupModel: "gemini-4-hydrogen-low",
              fiveHour: {
                id: "0-5h",
                label: "5h",
                remainingPercent: 100.0,
                resetAt: future5h,
                unstarted: false,
              },
              weekly: {
                id: "0-weekly",
                label: "weekly",
                remainingPercent: 0.99,
                resetAt: futureWeekly,
                unstarted: false,
              },
            },
            {
              groupName: "Claude and GPT models",
              modelsSummary: "Claude Sonnet 5.5",
              warmupModel: "claude-sonnet-5-5-low",
              fiveHour: null,
              weekly: {
                id: "1-weekly",
                label: "weekly",
                remainingPercent: 0.0,
                resetAt: futureWeekly,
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
    expect(within(exhaustedContainer as HTMLElement).getByText("100.00%")).toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).getByText("0.99%")).toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).getByText(/已耗尽 · 等待 Reset/)).toBeInTheDocument();
    expect(within(exhaustedContainer as HTMLElement).getByText("周额度已耗尽")).toBeInTheDocument();
    // Weekly < 1% marks BOTH weekly and 5h cells red across both groups (4 cells total)
    expect(exhaustedContainer.querySelectorAll(".quota-meter-cell.is-exhausted")).toHaveLength(4);
    expect(
      exhaustedContainer.querySelector(".quota-meter-cell.is-exhausted .quota-meter-fill"),
    ).toHaveStyle({ background: "var(--danger)" });

    // 1.00% <= pct < 10.00% renders yellow (.is-low), never red; overdue resetAt stays visible
    const { container: warnContainer } = render(
      <AccountCard
        account={{
          ...baseMain,
          id: "zoe-warn",
          alias: "zoe-warn",
          providerId: "agy",
          exhausted: false,
          status: "active_counting",
          remainingSeconds: 0,
          remainingPercent: 9.99,
          weeklyRemainingPercent: 1.0,
          quotaGroups: [
            {
              groupName: "Gemini Models",
              modelsSummary: "Gemini 4 Hydrogen",
              warmupModel: "gemini-4-hydrogen-low",
              fiveHour: {
                id: "0-5h",
                label: "5h",
                remainingPercent: 9.99,
                resetAt: past5h,
                unstarted: false,
              },
              weekly: {
                id: "0-weekly",
                label: "weekly",
                remainingPercent: 1.0,
                resetAt: futureWeekly,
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
    expect(within(warnContainer as HTMLElement).getByText("1.00%")).toBeInTheDocument();
    expect(within(warnContainer as HTMLElement).getByText(/已到重置时间 · 待刷新/)).toBeInTheDocument();
    expect(warnContainer.querySelectorAll(".quota-meter-cell.is-exhausted")).toHaveLength(0);
    expect(warnContainer.querySelectorAll(".quota-meter-cell.is-low")).toHaveLength(2);
    expect(
      warnContainer.querySelector(".quota-meter-cell.is-low .quota-meter-fill"),
    ).toHaveStyle({ background: "var(--warn)" });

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
          remainingPercent: 10.0,
          weeklyRemainingPercent: 10.0,
          quotaGroups: [
            {
              groupName: "Gemini Models",
              modelsSummary: "Gemini 4 Hydrogen",
              warmupModel: "gemini-4-hydrogen-low",
              fiveHour: {
                id: "0-5h",
                label: "5h",
                remainingPercent: 10.0,
                resetAt: future5h,
                unstarted: false,
              },
              weekly: {
                id: "0-weekly",
                label: "weekly",
                remainingPercent: 10.0,
                resetAt: futureWeekly,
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
    expect(within(boundaryHealthyContainer as HTMLElement).getAllByText("10.00%")).toHaveLength(2);
    expect(boundaryHealthyContainer.querySelectorAll(".quota-meter-cell.is-exhausted")).toHaveLength(0);
    expect(boundaryHealthyContainer.querySelectorAll(".quota-meter-cell.is-low")).toHaveLength(0);

    const reset30dIso = new Date(Date.now() + 30 * 24 * 60 * 60_000).toISOString();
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
