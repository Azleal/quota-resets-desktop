import { describe, expect, it } from "vitest";
import { buildSanitizedDiagnostics } from "../lib/diagnostics";
import {
  formatCountdown,
  localizeBackendText,
  localizeOutcome,
} from "../lib/i18n";
import { desktopApi, normalizeSafeOfficialUrl } from "../lib/tauri";
import {
  isValidHhmm,
  parseValidHhmmList,
  resolveTemplateDisplayName,
} from "../lib/templateUtils";
import { makeSnapshot } from "./fixtures";

describe("Security, formatting & localization invariants", () => {
  it("validates external URLs strictly against quota-resets.com and Releases HTTPS", async () => {
    expect(normalizeSafeOfficialUrl("https://quota-resets.com/providers/claude")).toBe(
      "https://quota-resets.com/providers/claude",
    );
    expect(
      normalizeSafeOfficialUrl("https://github.com/Azleal/quota-resets-desktop/releases"),
    ).toBe("https://github.com/Azleal/quota-resets-desktop/releases");
    expect(
      normalizeSafeOfficialUrl("https://github.com/Azleal/quota-resets-desktop/issues"),
    ).toBe("https://github.com/Azleal/quota-resets-desktop/issues");
    expect(
      normalizeSafeOfficialUrl(
        "https://github.com/Azleal/quota-resets-desktop/issues/new?template=bug_report.yml&version=1.0.2",
      ),
    ).toContain("/Azleal/quota-resets-desktop/issues/new");
    expect(normalizeSafeOfficialUrl("https://github.com/other/repo/releases")).toBeNull();
    expect(normalizeSafeOfficialUrl("https://github.com/other/repo/issues")).toBeNull();
    expect(normalizeSafeOfficialUrl("http://github.com/Azleal/quota-resets-desktop/issues")).toBeNull();
    expect(normalizeSafeOfficialUrl("javascript:alert(1)")).toBeNull();
    expect(normalizeSafeOfficialUrl("https://evil.example/providers/claude")).toBeNull();
    await expect(desktopApi.openExternalUrl("javascript:alert(1)")).rejects.toThrow(
      /Only https:\/\/quota-resets\.com/,
    );

    const snap = makeSnapshot();
    const diag = buildSanitizedDiagnostics({
      appVersion: "1.0.2",
      platform: "macOS",
      snapshot: snap,
    });
    expect(diag).toContain("App Version: 1.0.2");
    expect(diag).toContain("Configured Accounts:");
    for (const acc of snap.accounts) {
      if (acc.accountEmail) expect(diag).not.toContain(acc.accountEmail);
      if (acc.isolationDir) expect(diag).not.toContain(acc.isolationDir);
      if (acc.alias) expect(diag).not.toContain(acc.alias);
    }
  });

  it("formats sub-minute countdowns accurately and rejects invalid HH:MM times", () => {
    expect(formatCountdown(null)).toBe("--");
    expect(formatCountdown(-5)).toBe("--");
    expect(formatCountdown(0)).toBe("0s");
    expect(formatCountdown(29)).toBe("29s");
    expect(formatCountdown(59)).toBe("59s");
    expect(formatCountdown(120)).toBe("2m");

    expect(isValidHhmm("00:00")).toBe(true);
    expect(isValidHhmm("23:59")).toBe(true);
    expect(isValidHhmm("24:00")).toBe(false);
    expect(isValidHhmm("25:99")).toBe(false);
    expect(isValidHhmm("09:60")).toBe(false);

    expect(parseValidHhmmList("08:00, 25:99, 13:30")).toEqual({
      valid: ["08:00", "13:30"],
      invalid: ["25:99"],
    });
  });

  it("localizes built-in templates, audit outcomes, and backend reason strings across locales", () => {
    const { templates } = makeSnapshot();
    expect(resolveTemplateDisplayName("preset:workday_prewarm", templates, "zh")).toBe("工作时段预热");
    expect(resolveTemplateDisplayName("preset:workday_prewarm", templates, "en")).toBe(
      "Workday Pre-warm",
    );
    expect(resolveTemplateDisplayName("preset:always_rolling", templates, "zh")).toBe(
      "全天候即刻滚动（推荐）",
    );
    expect(resolveTemplateDisplayName(null, templates, "en")).toBe("Custom Override");

    expect(localizeOutcome("ok", "zh")).toBe("成功");
    expect(localizeOutcome("ok", "en")).toBe("OK");
    expect(localizeBackendText("2 个模型分档池", "en")).toBe("2 Model Tiers");
    expect(localizeBackendText("策略限制：当前不在活跃时段 09:00-18:00", "en")).toBe(
      "Policy: outside active hours 09:00-18:00",
    );
    expect(localizeBackendText("CLI 需要重新授权登录", "en")).toBe(
      "CLI requires re-authentication",
    );
    expect(localizeBackendText("CLI 执行异常，已熔断停机: exit 1", "en")).toBe(
      "CLI error; circuit breaker tripped: exit 1",
    );
    expect(localizeBackendText("测试通知已发送成功", "en")).toBe(
      "Webhook test notification sent",
    );
  });
});
