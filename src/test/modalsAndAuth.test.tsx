import { StrictMode } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { AccountModal } from "../components/AccountModal";
import { AuthTerminalModal } from "../components/AuthTerminalModal";
import { TemplateModal } from "../components/TemplateModal";
import { UpdateModal } from "../components/UpdateModal";
import type { DashboardSnapshot } from "../types";
import { makeMockApi, makeSnapshot } from "./fixtures";

describe("Modals, Auth PTY & Update flow", () => {
  it("keeps Auth PTY alive across locale switch, handles verify retry via Reconnect PTY", async () => {
    const api = makeMockApi();
    const snap = makeSnapshot();
    const acc = snap.accounts[0]!;
    const onVerified = vi.fn();
    const onClose = vi.fn();

    const { rerender } = render(
      <AuthTerminalModal
        account={acc}
        locale="en"
        api={api}
        onVerified={onVerified}
        onClose={onClose}
      />,
    );
    await waitFor(() => {
      expect(api.startAuthSession).toHaveBeenCalledTimes(1);
    });

    // Toggling UI language must NOT restart/kill live PTY session
    rerender(
      <AuthTerminalModal
        account={acc}
        locale="zh"
        api={api}
        onVerified={onVerified}
        onClose={onClose}
      />,
    );
    expect(api.startAuthSession).toHaveBeenCalledTimes(1);
    expect(screen.getByText("独立授权终端")).toBeInTheDocument();

    // First verify fails after closing PTY -> offers Reconnect PTY button inside modal
    (api.probeAccountUsage as ReturnType<typeof vi.fn>).mockRejectedValueOnce(
      new Error("CLI not authenticated yet"),
    );
    fireEvent.click(screen.getByRole("button", { name: "验证并完成" }));
    expect(await screen.findByText(/CLI not authenticated yet/)).toBeInTheDocument();
    const reconnectBtn = await screen.findByRole("button", { name: "重新连接终端" });
    fireEvent.click(reconnectBtn);
    await waitFor(() => {
      expect(api.startAuthSession).toHaveBeenCalledTimes(2);
    });

    // Second verify succeeds
    let resolveProbe!: (val: { dashboard: DashboardSnapshot; summary: string; authRequired: boolean }) => void;
    (api.probeAccountUsage as ReturnType<typeof vi.fn>).mockImplementationOnce(
      () => new Promise((resolve) => {
        resolveProbe = resolve;
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "验证并完成" }));
    expect(await screen.findByText(/Probing|官方 CLI \/usage/)).toBeInTheDocument();
    resolveProbe({ dashboard: snap, summary: "5h Left: 88.5%", authRequired: false });
    await waitFor(() => {
      expect(onVerified).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it("handles AccountModal non-ASCII aliases, paused preservation on template switch, and strict HH:MM rejection", async () => {
    const api = makeMockApi();
    render(<App api={api} />);
    await screen.findByText("AGY Work");

    const callsBeforeAdd = (api.upsertAccount as ReturnType<typeof vi.fn>).mock.calls.length;
    for (const [idx, alias] of ["工作号 2", "个人号 2"].entries()) {
      fireEvent.click(screen.getByRole("button", { name: "+ Add Account" }));
      expect(screen.queryByLabelText(/Isolation Profile/i)).not.toBeInTheDocument();
      expect(screen.getByRole("combobox", { name: "Strategy Template" })).toHaveAttribute(
        "data-value",
        "preset:always_rolling",
      );
      if (idx === 0) {
        fireEvent.click(screen.getByRole("combobox", { name: "Provider" }));
        fireEvent.click(
          within(screen.getByRole("listbox", { name: "Provider" })).getByRole("button", {
            name: /Google Antigravity/,
          }),
        );
        fireEvent.click(screen.getByRole("combobox", { name: "Strategy Template" }));
        fireEvent.click(
          within(screen.getByRole("listbox", { name: "Strategy Template" })).getByRole("button", {
            name: /Workday Pre-warm/,
          }),
        );
        fireEvent.click(screen.getByText(/Per-Account Override/i));
        fireEvent.change(screen.getByLabelText("Active Start Hour"), { target: { value: "08" } });
        fireEvent.change(screen.getByLabelText("Active Start Minute"), { target: { value: "30" } });
        // Invalid HH:MM blocks save cleanly
        fireEvent.change(screen.getByPlaceholderText(/Codex Work/i), { target: { value: alias } });
        // Invalid Scheduled Slots without selecting scheduled_times does NOT block rolling save; select scheduled_times to test strict HH:MM validation
        fireEvent.click(screen.getByRole("combobox", { name: "Override Trigger Mode" }));
        fireEvent.click(
          within(screen.getByRole("listbox", { name: "Override Trigger Mode" })).getByRole("button", {
            name: /Fixed Daily Times/,
          }),
        );
        fireEvent.change(screen.getByLabelText("Scheduled Slots"), { target: { value: "25:99" } });
        fireEvent.click(screen.getByRole("button", { name: "Save" }));
        expect(await screen.findByRole("alert")).toHaveTextContent(/00:00–23:59/);
        // Switch back to Auto Rolling so hidden invalid Scheduled Slots does not block save
        fireEvent.click(screen.getByRole("combobox", { name: "Override Trigger Mode" }));
        fireEvent.click(
          within(screen.getByRole("listbox", { name: "Override Trigger Mode" })).getByRole("button", {
            name: /Auto Rolling/,
          }),
        );
      } else {
        fireEvent.change(screen.getByPlaceholderText(/Codex Work/i), { target: { value: alias } });
      }
      fireEvent.click(screen.getByRole("button", { name: "Save" }));
      expect(await screen.findByText(alias)).toBeInTheDocument();
    }
    const upsertMock = api.upsertAccount as ReturnType<typeof vi.fn>;
    expect(upsertMock.mock.calls[callsBeforeAdd]![0].id).not.toBe(
      upsertMock.mock.calls[callsBeforeAdd + 1]![0].id,
    );
    expect(upsertMock.mock.calls[callsBeforeAdd]![0].activeStartHhmm).toBe("08:30");

    // Standalone AccountModal negative & promotion cases: empty alias rejected, Save error re-enables, notify_only promotes on override edit
    cleanup();
    const snap = makeSnapshot();
    const notifyOnlyAcc = {
      ...snap.accounts[0]!,
      templateId: "preset:notify_only",
      template: "notify_only" as const,
      triggerMode: "manual" as const,
    };
    const onSaveNotify = vi
      .fn()
      .mockRejectedValueOnce(new Error("Write failed"))
      .mockResolvedValueOnce(undefined);
    render(
      <AccountModal
        initial={notifyOnlyAcc}
        templates={snap.templates}
        locale="en"
        onSave={onSaveNotify}
        onClose={() => undefined}
      />,
    );
    const aliasInputStandalone = screen.getByPlaceholderText(/Codex Work/i);
    fireEvent.change(aliasInputStandalone, { target: { value: "  " } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Alias is required");
    fireEvent.change(aliasInputStandalone, { target: { value: "Claude Promoted" } });
    fireEvent.click(screen.getByText(/Per-Account Override/i));
    fireEvent.click(screen.getByRole("combobox", { name: "Override Trigger Mode" }));
    fireEvent.click(
      within(screen.getByRole("listbox", { name: "Override Trigger Mode" })).getByRole("button", {
        name: /Auto Rolling/,
      }),
    );
    fireEvent.change(screen.getByLabelText("Active Start Hour"), { target: { value: "09" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Write failed");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(onSaveNotify).toHaveBeenLastCalledWith(
        expect.objectContaining({
          alias: "Claude Promoted",
          template: "always_rolling",
          triggerMode: "auto",
        }),
      );
    });

    // Paused account keeps triggerMode="paused" even after switching template
    cleanup();
    const onSavePaused = vi.fn().mockResolvedValue(undefined);
    const pausedAcc = { ...snap.accounts[0]!, triggerMode: "paused" as const };
    render(
      <AccountModal
        initial={pausedAcc}
        templates={snap.templates}
        locale="en"
        onSave={onSavePaused}
        onClose={() => undefined}
      />,
    );
    fireEvent.click(screen.getByRole("combobox", { name: "Strategy Template" }));
    fireEvent.click(
      within(screen.getByRole("listbox", { name: "Strategy Template" })).getByRole("button", {
        name: /Workday Pre-warm/,
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(onSavePaused).toHaveBeenCalledWith(
        expect.objectContaining({
          id: "claude-main",
          triggerMode: "paused",
          templateId: "preset:workday_prewarm",
        }),
      );
    });
  });

  it("manages strategy templates and renders indeterminate vs determinate UpdateModal states", async () => {
    const api = makeMockApi();
    render(<App api={api} />);
    await screen.findByText("AGY Work");

    fireEvent.click(screen.getByRole("button", { name: "Strategy Templates" }));
    expect(screen.getByText("Always Rolling (24/7 Recommended)")).toBeInTheDocument();
    const templatesTipBtn = screen.getByRole("button", {
      name: /apply only to 5-hour windows/i,
    });
    expect(templatesTipBtn).toHaveAttribute(
      "data-tooltip",
      expect.stringMatching(/Weekly quota resets open immediately/i),
    );
    fireEvent.click(screen.getByRole("button", { name: "+ New Template" }));
    expect(screen.getByLabelText("Active Start Hour")).not.toHaveAttribute("data-tooltip");
    fireEvent.change(screen.getByLabelText("Template Name"), { target: { value: "Night Owl Shift" } });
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

    fireEvent.click(screen.getAllByRole("button", { name: "Details" })[1]!);
    expect(screen.getByRole("dialog", { name: "Strategy Template Details" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Edit Template" }));
    expect(screen.getByLabelText("Template Name")).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Active Start Hour"), { target: { value: "09" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => {
      expect(api.upsertStrategyTemplate).toHaveBeenCalledWith(
        expect.objectContaining({ id: "preset:workday_prewarm", activeStartHhmm: "09:30" }),
        true,
      );
    });

    const resetBtn = screen.getAllByRole("button", { name: "Reset Default" }).find((b) => !(b as HTMLButtonElement).disabled);
    fireEvent.click(resetBtn!);
    await waitFor(() => {
      expect(api.resetBuiltinStrategyTemplate).toHaveBeenCalledWith("preset:workday_prewarm", true);
    });

    // Standalone TemplateModal negative checks: empty name, invalid scheduled slot ignored when switching back to rolling, save rejection surfaced
    cleanup();
    const onTplSave = vi.fn().mockRejectedValueOnce(new Error("DB busy")).mockResolvedValueOnce(undefined);
    render(<TemplateModal locale="en" onSave={onTplSave} onClose={() => undefined} />);
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Template name is required");
    fireEvent.change(screen.getByLabelText("Template Name"), { target: { value: "Fixed Test" } });
    fireEvent.click(screen.getByRole("combobox", { name: "Trigger Mode" }));
    fireEvent.click(
      within(screen.getByRole("listbox", { name: "Trigger Mode" })).getByRole("button", {
        name: /Fixed Daily Times/,
      }),
    );
    fireEvent.change(screen.getByLabelText(/Scheduled Times/i), { target: { value: "25:99" } });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/00:00–23:59/);
    fireEvent.click(screen.getByRole("combobox", { name: "Trigger Mode" }));
    fireEvent.click(
      within(screen.getByRole("listbox", { name: "Trigger Mode" })).getByRole("button", {
        name: /Auto Rolling/,
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("DB busy");
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() => expect(onTplSave).toHaveBeenCalledTimes(2));

    // Standalone indeterminate UpdateModal does NOT show fake 0%
    cleanup();
    render(
      <UpdateModal
        updateState={{
          status: "downloading",
          info: { version: "0.2.0", currentVersion: "0.1.0", downloadAndInstall: vi.fn() },
          progressPct: null,
          downloadedBytes: 2_621_440,
          totalBytes: null,
          error: null,
        }}
        locale="en"
        onDownloadInstall={() => undefined}
        onRelaunch={() => undefined}
        onOpenReleases={() => undefined}
        onClose={() => undefined}
      />,
    );
    expect(screen.getByText("Downloading update... (2.5 MB)")).toBeInTheDocument();
    expect(screen.queryByText(/0%/)).not.toBeInTheDocument();

    // StrictMode mount does not spawn & immediately close Mount 2 live PTY session
    cleanup();
    const strictApi = makeMockApi();
    const acc = makeSnapshot().accounts[0]!;
    render(
      <StrictMode>
        <AuthTerminalModal
          account={acc}
          locale="en"
          api={strictApi}
          onVerified={vi.fn()}
          onClose={vi.fn()}
        />
      </StrictMode>,
    );
    await waitFor(() => {
      expect(strictApi.startAuthSession).toHaveBeenCalledTimes(1);
    });
    expect(strictApi.closeAuthSession).not.toHaveBeenCalled();
  });
});
