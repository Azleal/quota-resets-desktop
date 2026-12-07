import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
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

    // Settings navigation is last in sidebar
    const navButtons = Array.from(document.querySelectorAll(".sidebar-nav > .nav-item"));
    expect(navButtons[navButtons.length - 1]).toHaveTextContent("Settings");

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

    fireEvent.click(screen.getByRole("tab", { name: "About" }));
    expect(within(screen.getByRole("main")).getByText("Quota Resets")).toBeInTheDocument();
    expect(screen.getByText("v0.1.0")).toBeInTheDocument();
    fireEvent.click(
      within(screen.getByRole("main")).getByRole("button", { name: "Open quota-resets.com ↗" }),
    );
    await waitFor(() => {
      expect(api.openExternalUrl).toHaveBeenCalledWith("https://quota-resets.com");
    });

    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    expect(await screen.findByText(/Up to date \(v0\.1\.0\)/)).toBeInTheDocument();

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
      body: "Added cross-platform updater",
      downloadAndInstall: downloadFn,
    });
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    const updateDialog = await screen.findByRole("dialog", { name: "Software Update" });
    expect(within(updateDialog).getByText("New Version Available: v0.2.0")).toBeInTheDocument();
    fireEvent.click(within(updateDialog).getByRole("button", { name: "Download & Install" }));
    fireEvent.click(await within(updateDialog).findByRole("button", { name: "Restart Now" }));
    expect(api.relaunchApp).toHaveBeenCalled();
    fireEvent.click(within(updateDialog).getByRole("button", { name: "Later" }));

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
});
