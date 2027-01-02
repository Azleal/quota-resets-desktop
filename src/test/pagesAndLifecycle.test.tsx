import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { useAppUpdater } from "../lib/useAppUpdater";
import { NotificationsPage } from "../pages/NotificationsPage";
import { makeMockApi, makeSnapshot } from "./fixtures";

describe("Settings, Audit Logs, Accounts & App lifecycle", () => {
  it("validates settings inputs, drives update flow, localizes audit logs, and handles IPC failures", async () => {
    const api = makeMockApi();
    (api.testWebhook as ReturnType<typeof vi.fn>).mockResolvedValueOnce("测试通知已发送成功");
    render(<App api={api} />);
    await screen.findByText("AGY Work");

    // Failed IPC command surfaces toast cleanly instead of unhandled rejection
    (api.setGlobalMode as ReturnType<typeof vi.fn>).mockRejectedValueOnce(
      new Error("Settings DB locked"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Global Active" }));
    expect(await screen.findByText("Settings DB locked")).toBeInTheDocument();

    // Settings navigation sits directly below Audit Logs (consecutive flow, no bottom push class)
    const navButtons = Array.from(document.querySelectorAll(".sidebar-nav > .nav-item"));
    expect(navButtons[navButtons.length - 2]).toHaveTextContent("Audit Logs");
    expect(navButtons[navButtons.length - 1]).toHaveTextContent("Settings");
    expect(navButtons[navButtons.length - 1]).not.toHaveClass("nav-item-bottom");
    expect(document.querySelector(".brand-upgrade-btn")).not.toBeInTheDocument();
    expect(screen.queryByTestId("nav-settings-update-dot")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    const probeInput = screen.getByLabelText(/Local CLI \/usage Probe Interval/i);
    for (const badVal of ["", "10", "60.5", "3601"]) {
      fireEvent.change(probeInput, { target: { value: badVal } });
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(await screen.findByText(/integer between 30 and 3600/)).toBeInTheDocument();
    }

    fireEvent.change(probeInput, { target: { value: "90" } });
    fireEvent.click(screen.getByRole("button", { name: "Test Webhook" }));
    expect(await screen.findByText("Webhook test notification sent")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenLastCalledWith(
        expect.objectContaining({ probeIntervalSeconds: 90 }),
      );
    });

    fireEvent.click(screen.getByRole("tab", { name: "Appearance & Language" }));
    (api.updateSettings as ReturnType<typeof vi.fn>).mockRejectedValueOnce(
      new Error("Preference write denied"),
    );
    fireEvent.click(within(screen.getByRole("main")).getByRole("button", { name: "Light" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Preference write denied");
    fireEvent.click(within(screen.getByRole("main")).getByRole("button", { name: "Light" }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenLastCalledWith(
        expect.objectContaining({ theme: "light" }),
      );
    });

    const autostartGroup = screen.getByRole("group", { name: "Launch at Login" });
    await waitFor(() => {
      expect(within(autostartGroup).getByRole("button", { name: "Off" })).toHaveAttribute(
        "aria-pressed",
        "true",
      );
    });
    fireEvent.click(within(autostartGroup).getByRole("button", { name: "On" }));
    await waitFor(() => {
      expect(api.setAutostartEnabled).toHaveBeenCalledWith(true);
      expect(within(autostartGroup).getByRole("button", { name: "On" })).toHaveAttribute(
        "aria-pressed",
        "true",
      );
    });

    fireEvent.click(screen.getByRole("tab", { name: "About" }));
    expect(within(screen.getByRole("main")).getByText("Quota Resets")).toBeInTheDocument();
    expect(screen.getByText("v--")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Feedback ↗" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy Diagnostics" })).toBeInTheDocument();
    const telemetryGroup = screen.getByRole("group", {
      name: /Anonymous Install & Version Stats/i,
    });
    expect(within(telemetryGroup).getByRole("button", { name: "On" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    fireEvent.click(within(telemetryGroup).getByRole("button", { name: "Off" }));
    await waitFor(() => {
      expect(api.updateSettings).toHaveBeenLastCalledWith(
        expect.objectContaining({ telemetryEnabled: false }),
      );
    });
    fireEvent.click(
      within(screen.getByRole("main")).getByRole("button", { name: "Open quota-resets.com ↗" }),
    );
    await waitFor(() => {
      expect(api.openExternalUrl).toHaveBeenCalledWith("https://quota-resets.com");
    });

    (api.checkAppUpdate as ReturnType<typeof vi.fn>).mockRejectedValueOnce(
      new Error("Release feed unreachable"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    expect(await within(screen.getByRole("main")).findAllByRole("alert")).toHaveLength(1);
    expect(screen.getByRole("alert")).toHaveTextContent("Release feed unreachable");

    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    expect(await screen.findByText(/Up to date \(v--\)/)).toBeInTheDocument();

    const downloadFn = vi.fn(
      async (onProgress?: (pct: number | null, d: number, t: number | null) => void) => {
        onProgress?.(60, 6_000_000, 10_000_000);
        onProgress?.(100, 10_000_000, 10_000_000);
      },
    );
    (api.checkAppUpdate as ReturnType<typeof vi.fn>).mockResolvedValueOnce({
      version: "0.2.0",
      currentVersion: "0.1.0",
      date: "2026-12-07T12:00:00Z",
      body: "### Release Highlights\n\n- **Updater**: Added cross-platform updater with `--model haiku` support\n  - Nested verification item",
      downloadAndInstall: downloadFn,
    });
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    const updateDialog = await screen.findByRole("dialog", { name: "Software Update" });
    expect(within(updateDialog).getByText("New Version Available: v0.2.0")).toBeInTheDocument();
    expect(within(updateDialog).getByRole("heading", { name: "Release Highlights" })).toBeInTheDocument();
    expect(within(updateDialog).getByText("Updater")).toBeInTheDocument();
    expect(within(updateDialog).getByText("--model haiku").tagName).toBe("CODE");
    expect(within(updateDialog).getByText("Nested verification item")).toBeInTheDocument();
    expect(within(updateDialog).queryByText(/### Release Highlights/)).not.toBeInTheDocument();

    // Closing modal preserves update prompt next to Quota Resets, Settings & About red-dot badges, and rendered notes
    fireEvent.click(within(updateDialog).getByRole("button", { name: "Later" }));
    const upgradeBtn = document.querySelector<HTMLButtonElement>(".brand-upgrade-btn");
    expect(upgradeBtn).toBeInTheDocument();
    expect(upgradeBtn).toHaveTextContent("Update");
    expect(screen.getByTestId("nav-settings-update-dot")).toBeInTheDocument();
    expect(screen.getByTestId("about-tab-update-dot")).toBeInTheDocument();

    const aboutRegion = screen.getByRole("region", { name: "Update Details" });
    expect(within(aboutRegion).getByText(/Released 2026-12-07/)).toBeInTheDocument();
    expect(within(aboutRegion).getByText(/Added cross-platform updater/)).toBeInTheDocument();
    expect(within(aboutRegion).getByRole("heading", { name: "Release Highlights" })).toBeInTheDocument();
    expect(within(aboutRegion).getByText("--model haiku").tagName).toBe("CODE");

    // Clicking sidebar upgrade icon re-opens upgrade flow directly
    fireEvent.click(upgradeBtn!);
    const reopenedDialog = await screen.findByRole("dialog", { name: "Software Update" });

    // Error during download keeps About card error alert (without duplicate) + retry Download & Install button
    downloadFn.mockRejectedValueOnce(new Error("Download checksum mismatch"));
    fireEvent.click(within(reopenedDialog).getByRole("button", { name: "Download & Install" }));
    expect(await within(reopenedDialog).findByRole("alert")).toHaveTextContent(
      "Download checksum mismatch",
    );
    fireEvent.click(within(reopenedDialog).getByRole("button", { name: "Later" }));
    expect(within(aboutRegion).getByRole("alert")).toHaveTextContent("Download checksum mismatch");
    expect(within(screen.getByRole("main")).getAllByText("Download checksum mismatch")).toHaveLength(1);

    // Retry with deferred download so we also test menu check / re-entrancy while downloading
    let finishDeferredDownload!: () => void;
    downloadFn.mockImplementationOnce(
      async (onProgress?: (pct: number | null, d: number, t: number | null) => void) => {
        onProgress?.(50, 5_000_000, 10_000_000);
        await new Promise<void>((resolve) => {
          finishDeferredDownload = resolve;
        });
      },
    );
    fireEvent.click(within(screen.getByRole("main")).getByRole("button", { name: "Download & Install" }));
    const retryDialog = await screen.findByRole("dialog", { name: "Software Update" });
    fireEvent.click(within(retryDialog).getByRole("button", { name: "Download & Install" }));
    expect(await within(retryDialog).findByText("Downloading update... 50%")).toBeInTheDocument();

    finishDeferredDownload();
    fireEvent.click(await within(retryDialog).findByRole("button", { name: "Restart Now" }));
    expect(api.relaunchApp).toHaveBeenCalled();

    // Clicking sidebar upgrade icon while ready_to_restart invokes relaunch directly without losing state
    fireEvent.click(upgradeBtn!);
    expect(api.relaunchApp).toHaveBeenCalledTimes(2);
    fireEvent.click(within(retryDialog).getByRole("button", { name: "Later" }));

    // Audit Logs: localized outcome, two-decimal remainingPct, category tabs, two-step clear
    fireEvent.click(screen.getByRole("button", { name: "Audit Logs" }));
    expect(screen.getByText("/tmp/logs/audit-logs.jsonl")).toBeInTheDocument();
    expect(screen.getAllByText("OK").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText(/Warmup · gemini-4-neon/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: /\/usage Probes \(1\)/ }));
    expect(screen.queryByText(/Warmup · gemini-4-neon/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("tab", { name: /Actions & Auth \(1\)/ }));

    fireEvent.click(screen.getAllByRole("button", { name: "View" })[0]!);
    expect(await screen.findByText("Audit Log Details")).toBeInTheDocument();
    expect(screen.getByText(/100\.00%/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));

    fireEvent.click(screen.getByRole("button", { name: "Clear Logs" }));
    expect(await screen.findByText("Confirm Clear Logs")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Confirm Clear" }));
    await waitFor(() => {
      expect(api.clearAuditLogs).toHaveBeenCalledWith("operations");
    });

    fireEvent.click(screen.getByRole("button", { name: "Accounts" }));
    expect(screen.getByText("Notify Only")).toBeInTheDocument();
    expect(screen.queryByText("Notify Only (00:00–23:59)")).not.toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: "Delete" })[0]!);
    const deleteDialog = await screen.findByRole("dialog", { name: "Confirm Delete Account" });
    expect(api.deleteAccount).not.toHaveBeenCalled();
    fireEvent.click(within(deleteDialog).getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(api.deleteAccount).toHaveBeenCalled();
    });
  });

  it("preserves unsaved NotificationsPage draft inputs when background snapshots refresh", async () => {
    const snap1 = makeSnapshot();
    const snap2 = {
      ...snap1,
      settings: { ...snap1.settings },
    };
    const { rerender } = render(
      <NotificationsPage
        snapshot={snap1}
        locale="en"
        onUpdateSettings={vi.fn().mockResolvedValue(undefined)}
        onTestWebhook={vi.fn().mockResolvedValue("OK")}
        onOpenWebsite={vi.fn()}
      />,
    );
    const intervalInput = screen.getByLabelText(/Local CLI \/usage Probe Interval/i) as HTMLInputElement;
    fireEvent.change(intervalInput, { target: { value: "120" } });
    await act(async () => {
      rerender(
        <NotificationsPage
          snapshot={snap2}
          locale="en"
          onUpdateSettings={vi.fn().mockResolvedValue(undefined)}
          onTestWebhook={vi.fn().mockResolvedValue("OK")}
          onOpenWebsite={vi.fn()}
        />,
      );
    });
    expect(intervalInput.value).toBe("120");
  });

  it("prevents synchronous re-entrant checks and preserves active downloading state on menu update check", async () => {
    const api = makeMockApi();
    let finishDownload!: () => void;
    (api.checkAppUpdate as ReturnType<typeof vi.fn>).mockResolvedValue({
      version: "0.2.0",
      currentVersion: "0.1.0",
      downloadAndInstall: vi.fn(
        async (onProgress?: (pct: number | null, d: number, t: number | null) => void) => {
          onProgress?.(40, 4_000_000, 10_000_000);
          await new Promise<void>((resolve) => {
            finishDownload = resolve;
          });
        },
      ),
    });

    const { result } = renderHook(() => useAppUpdater(api, "en", vi.fn()));

    // Synchronous duplicate check invocations trigger only once
    await act(async () => {
      const p1 = result.current.handleCheckUpdate(true);
      const p2 = result.current.handleCheckUpdate(true);
      await Promise.all([p1, p2]);
    });
    expect(api.checkAppUpdate).toHaveBeenCalledTimes(1);
    expect(result.current.updateState.status).toBe("available");

    // Start download -> close modal -> menu check re-opens modal without clearing downloading progress
    let dlPromise!: Promise<void>;
    act(() => {
      dlPromise = result.current.handleDownloadAndInstall();
    });
    expect(result.current.updateState.status).toBe("downloading");
    act(() => {
      result.current.setUpdateModalOpen(false);
    });
    await act(async () => {
      await result.current.handleCheckUpdate(true);
    });
    expect(api.checkAppUpdate).toHaveBeenCalledTimes(1);
    expect(result.current.updateState.status).toBe("downloading");
    expect(result.current.updateModalOpen).toBe(true);

    await act(async () => {
      finishDownload();
      await dlPromise;
    });
    expect(result.current.updateState.status).toBe("ready_to_restart");
  });

  it("runs automatic startup update check with retry and focus re-check after up_to_date", async () => {
    vi.useFakeTimers();
    try {
      const api = makeMockApi();
      const checkMock = api.checkAppUpdate as ReturnType<typeof vi.fn>;
      checkMock
        .mockRejectedValueOnce(new Error("Temporary network error"))
        .mockResolvedValueOnce(null);

      const { result } = renderHook(() =>
        useAppUpdater(api, "zh", vi.fn(), {
          enableAutoCheck: true,
          initialDelayMs: 50,
          retryDelaysMs: [100],
          periodicIntervalMs: 600_000,
          focusCooldownMs: 200,
        }),
      );

      // Initial startup check fires and fails silently, then schedules retry
      await act(async () => {
        await vi.advanceTimersByTimeAsync(60);
      });
      expect(checkMock).toHaveBeenCalledTimes(1);
      expect(result.current.updateState.status).toBe("idle");

      // Bounded retry runs and finds no update yet
      await act(async () => {
        await vi.advanceTimersByTimeAsync(110);
      });
      expect(checkMock).toHaveBeenCalledTimes(2);

      // Manual check says up_to_date; background focus re-check after cooldown must still discover 0.3.0
      checkMock.mockResolvedValueOnce(null);
      await act(async () => {
        await result.current.handleCheckUpdate(false);
      });
      expect(result.current.updateState.status).toBe("up_to_date");

      checkMock.mockResolvedValueOnce({
        version: "0.3.0",
        currentVersion: "0.1.0",
        body: "### Auto Fix\n\n- Focus re-check discovered v0.3.0",
        downloadAndInstall: vi.fn(),
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(250);
        window.dispatchEvent(new Event("focus"));
        await Promise.resolve();
      });

      expect(result.current.updateState.status).toBe("available");
      expect(result.current.updateState.info?.version).toBe("0.3.0");
      expect(result.current.updateModalOpen).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
