import { useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_LIST, PROVIDER_META_MAP } from "../lib/providers";
import type { AccountProfile, ProviderId, StrategyTemplate, TriggerMode } from "../types";

export interface AccountModalProps {
  initial?: AccountProfile | null;
  defaultProviderId?: ProviderId;
  locale: Locale;
  onSave: (account: AccountProfile) => Promise<void>;
  onClose: () => void;
}

export function AccountModal({
  initial,
  defaultProviderId = "codex",
  locale,
  onSave,
  onClose,
}: AccountModalProps) {
  const t = MESSAGES[locale];
  const [providerId, setProviderId] = useState<ProviderId>(
    initial?.providerId ?? defaultProviderId,
  );
  const [alias, setAlias] = useState(initial?.alias ?? "");
  const [triggerMode, setTriggerMode] = useState<TriggerMode>(initial?.triggerMode ?? "auto");
  const [template, setTemplate] = useState<StrategyTemplate>(initial?.template ?? "always_rolling");
  const [activeStart, setActiveStart] = useState(initial?.activeStartHhmm ?? "00:00");
  const [activeEnd, setActiveEnd] = useState(initial?.activeEndHhmm ?? "23:59");
  const [weekdaysOnly, setWeekdaysOnly] = useState(initial?.weekdaysOnly ?? false);
  const [scheduledRaw, setScheduledRaw] = useState(
    (initial?.scheduledTimes ?? ["08:00", "13:30"]).join(", "),
  );
  const [promptText, setPromptText] = useState(initial?.promptText ?? ".");
  const [error, setError] = useState<string | null>(null);

  const meta = PROVIDER_META_MAP[providerId];

  function applyTemplate(nextTpl: StrategyTemplate) {
    setTemplate(nextTpl);
    if (nextTpl === "workday_prewarm") {
      setTriggerMode("auto");
      setActiveStart("07:30");
      setActiveEnd("21:30");
      setWeekdaysOnly(true);
    } else if (nextTpl === "always_rolling") {
      setTriggerMode("auto");
      setActiveStart("00:00");
      setActiveEnd("23:59");
      setWeekdaysOnly(false);
    } else if (nextTpl === "scheduled_times") {
      setTriggerMode("scheduled");
    } else {
      setTriggerMode("manual");
    }
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!alias.trim()) {
      setError(locale === "zh" ? "请填写账号名称" : "Alias is required");
      return;
    }
    const slug = alias
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/(^-|-$)/g, "");
    const uniqueSuffix =
      typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
        ? crypto.randomUUID().slice(0, 8)
        : Math.random().toString(36).slice(2, 10);
    const id = initial?.id ?? `${providerId}-${slug || "acc"}-${uniqueSuffix}`;
    const scheduledTimes = scheduledRaw
      .split(",")
      .map((s) => s.trim())
      .filter((s) => /^\d{2}:\d{2}$/.test(s));

    try {
      await onSave({
        id,
        providerId,
        alias: alias.trim(),
        // 隔离目录与随机工作区由桌面端后端按账号唯一自动分配并持久化复用，无需手工配置
        isolationDir: initial?.isolationDir ?? "",
        workspaceDir: initial?.workspaceDir ?? null,
        accountEmail: initial?.accountEmail ?? null,
        planTier: initial?.planTier ?? null,
        quotaGroups: initial?.quotaGroups ?? [],
        triggerMode: meta.supportsAutoWarmup ? triggerMode : "manual",
        template: meta.supportsAutoWarmup ? template : "notify_only",
        activeStartHhmm: activeStart,
        activeEndHhmm: activeEnd,
        weekdaysOnly,
        scheduledTimes,
        windowDurationMinutes: meta.supportsAutoWarmup ? (initial?.windowDurationMinutes || 300) : 0,
        promptText: promptText.trim() || ".",
        windowStartedAt: initial?.windowStartedAt ?? null,
        nextResetAt: initial?.nextResetAt ?? null,
        exhausted: initial?.exhausted ?? false,
        remainingPercent: initial?.remainingPercent ?? null,
        weeklyRemainingPercent: initial?.weeklyRemainingPercent ?? null,
        sessionHealthy: initial?.sessionHealthy ?? true,
        circuitBroken: initial?.circuitBroken ?? false,
        circuitReason: initial?.circuitReason ?? null,
        lastWarmupAt: initial?.lastWarmupAt ?? null,
        lastProbeAt: initial?.lastProbeAt ?? null,
      });
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true">
      <form className="modal-card" onSubmit={handleSubmit}>
        <h3>{initial ? t.editBtn : t.addAccountBtn}</h3>
        <p className="hint-text">{t.zeroCustodyNote}</p>

        {error ? (
          <div className="error-box" role="alert">
            {error}
          </div>
        ) : null}

        <div className="form-grid">
          <label className="field-label">
            <span>{locale === "zh" ? "厂商" : "Provider"}</span>
            <select
              className="field-input"
              value={providerId}
              disabled={Boolean(initial)}
              onChange={(e) => setProviderId(e.target.value as ProviderId)}
            >
              {PROVIDER_META_LIST.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.displayName}
                </option>
              ))}
            </select>
          </label>

          <label className="field-label">
            <span>{locale === "zh" ? "备注名称" : "Account Alias"}</span>
            <input
              className="field-input"
              value={alias}
              onChange={(e) => setAlias(e.target.value)}
              placeholder={locale === "zh" ? "如 Codex 工作号 / AGY 账号2" : "e.g. Codex Work #2"}
            />
          </label>
        </div>

        <p className="hint-text" style={{ marginTop: 10 }}>
          {locale === "zh"
            ? "保存后会自动分配独立认证目录与专属随机空工作区；邮箱、订阅档位与模型配额在授权后自动读取。"
            : "An isolated credential profile and deterministic random sandbox workspace will be assigned automatically; email and tier are detected upon login."}
        </p>

        {meta.supportsAutoWarmup ? (
          <details className="strategy-details" open={Boolean(initial)}>
            <summary>
              {locale === "zh" ? "触发策略与时段设置（默认全天候自动滚动）" : "Trigger Strategy (Default 24/7 Rolling)"}
            </summary>
            <div style={{ marginTop: 12 }}>
              <div className="field-label" style={{ marginBottom: 6 }}>
                <span>{locale === "zh" ? "快捷策略模板" : "Strategy Template"}</span>
              </div>
              <div className="btn-row">
                {(
                  [
                    ["workday_prewarm", t.tplWorkday],
                    ["always_rolling", t.tplAlways],
                    ["scheduled_times", t.tplScheduled],
                    ["notify_only", t.tplNotifyOnly],
                  ] as const
                ).map(([tpl, label]) => (
                  <button
                    key={tpl}
                    type="button"
                    className={`pill-btn ${template === tpl ? "active" : ""}`}
                    onClick={() => applyTemplate(tpl)}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            <div className="form-grid" style={{ marginTop: 12 }}>
              {[
                {
                  key: "start",
                  label: locale === "zh" ? "唤醒起始时间" : "Active Start",
                  value: activeStart,
                  onChange: setActiveStart,
                },
                {
                  key: "end",
                  label: locale === "zh" ? "唤醒结束时间" : "Active End",
                  value: activeEnd,
                  onChange: setActiveEnd,
                },
              ].map((field) => {
                const [rawH = "09", rawM = "00"] = field.value.split(":");
                const curH = /^\d{2}$/.test(rawH) ? rawH : "09";
                const curM = /^\d{2}$/.test(rawM) ? rawM : "00";
                const hours = Array.from({ length: 24 }, (_, i) => String(i).padStart(2, "0"));
                const minuteSet = new Set(
                  Array.from({ length: 12 }, (_, i) => String(i * 5).padStart(2, "0")),
                );
                minuteSet.add(curM);
                const minutes = Array.from(minuteSet).sort();
                return (
                  <div key={field.key} className="field-label" role="group" aria-label={field.label}>
                    <span>{field.label}</span>
                    <div className="time-select-pair">
                      <select
                        className="field-input time-select"
                        aria-label={`${field.label} ${locale === "zh" ? "时" : "Hour"}`}
                        value={curH}
                        onChange={(e) => field.onChange(`${e.target.value}:${curM}`)}
                      >
                        {hours.map((h) => (
                          <option key={h} value={h}>
                            {h}
                          </option>
                        ))}
                      </select>
                      <span className="time-select-sep" aria-hidden="true">
                        :
                      </span>
                      <select
                        className="field-input time-select"
                        aria-label={`${field.label} ${locale === "zh" ? "分" : "Minute"}`}
                        value={curM}
                        onChange={(e) => field.onChange(`${curH}:${e.target.value}`)}
                      >
                        {minutes.map((m) => (
                          <option key={m} value={m}>
                            {m}
                          </option>
                        ))}
                      </select>
                    </div>
                  </div>
                );
              })}
            </div>

            <div className="form-grid" style={{ marginTop: 10 }}>
              <label className="field-label">
                <span>{locale === "zh" ? "定时触发点 (HH:MM)" : "Scheduled Slots"}</span>
                <input
                  className="field-input"
                  value={scheduledRaw}
                  onChange={(e) => setScheduledRaw(e.target.value)}
                />
              </label>
              <label className="field-label">
                <span>{locale === "zh" ? "极简唤醒消息" : "Minimal Warmup Prompt"}</span>
                <input
                  className="field-input"
                  value={promptText}
                  maxLength={120}
                  onChange={(e) => setPromptText(e.target.value)}
                />
              </label>
            </div>

            <label className="check-row" style={{ marginTop: 10 }}>
              <input
                type="checkbox"
                checked={weekdaysOnly}
                onChange={(e) => setWeekdaysOnly(e.target.checked)}
              />
              <span>{locale === "zh" ? "仅工作日自动触发（周末休眠省额度）" : "Weekdays only"}</span>
            </label>
          </details>
        ) : (
          <p className="hint-text" style={{ marginTop: 12 }}>
            {locale === "zh"
              ? "xAI Grok 采用固定周周期自动重置，无需发送消息激活，仅开启重置时间戳同步与系统提醒。"
              : "xAI Grok resets on a fixed schedule and only supports notifications."}
          </p>
        )}

        <div className="modal-actions">
          <button type="button" className="pill-btn" onClick={onClose}>
            {t.cancelBtn}
          </button>
          <button type="submit" className="primary-btn">
            {t.saveBtn}
          </button>
        </div>
      </form>
    </div>
  );
}
