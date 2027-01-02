import { useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_LIST, PROVIDER_META_MAP } from "../lib/providers";
import {
  formatRuleSummary,
  isValidHhmm,
  parseValidHhmmList,
  resolveTemplateDisplayName,
} from "../lib/templateUtils";
import type {
  AccountProfile,
  ProviderId,
  StrategyTemplate,
  StrategyTemplateRecord,
  TriggerMode,
} from "../types";
import { DEFAULT_PROVIDER_ID } from "../lib/constants";
import { CustomSelect } from "./CustomSelect";
import { ProviderIcon } from "./ProviderIcon";
import { TimeSelectPair } from "./TimeSelectPair";

export interface AccountModalProps {
  initial?: AccountProfile | null;
  defaultProviderId?: ProviderId;
  templates: StrategyTemplateRecord[];
  locale: Locale;
  onSave: (account: AccountProfile) => Promise<void>;
  onManageTemplates?: () => void;
  onClose: () => void;
}

export function AccountModal({
  initial,
  defaultProviderId = DEFAULT_PROVIDER_ID,
  templates,
  locale,
  onSave,
  onManageTemplates,
  onClose,
}: AccountModalProps) {
  const t = MESSAGES[locale];
  const [providerId, setProviderId] = useState<ProviderId>(
    initial?.providerId ?? defaultProviderId,
  );
  const [alias, setAlias] = useState(initial?.alias ?? "");

  const defaultPresetId =
    templates.find((tpl) => tpl.id === "preset:always_rolling")?.id ??
    templates[0]?.id ??
    "preset:always_rolling";

  const [selectedTemplateId, setSelectedTemplateId] = useState<string>(
    initial ? initial.templateId ?? "" : defaultPresetId,
  );
  const [triggerMode, setTriggerMode] = useState<TriggerMode>(initial?.triggerMode ?? "auto");
  const [keepPaused, setKeepPaused] = useState<boolean>(initial?.triggerMode === "paused");
  const [template, setTemplate] = useState<StrategyTemplate>(initial?.template ?? "always_rolling");
  const [activeStart, setActiveStart] = useState(initial?.activeStartHhmm ?? "00:00");
  const [activeEnd, setActiveEnd] = useState(initial?.activeEndHhmm ?? "23:59");
  const [weekdaysOnly, setWeekdaysOnly] = useState(initial?.weekdaysOnly ?? false);
  const [scheduledRaw, setScheduledRaw] = useState(
    (initial?.scheduledTimes ?? ["08:00", "13:30"]).join(", "),
  );
  const [promptText, setPromptText] = useState(initial?.promptText ?? ".");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const meta = PROVIDER_META_MAP[providerId];

  function selectTemplate(nextId: string) {
    setSelectedTemplateId(nextId);
    const chosen = templates.find((item) => item.id === nextId);
    if (!chosen) return;
    setTemplate(chosen.baseTemplate);
    if (!keepPaused) {
      setTriggerMode(chosen.triggerMode);
    }
    setActiveStart(chosen.activeStartHhmm);
    setActiveEnd(chosen.activeEndHhmm);
    setWeekdaysOnly(chosen.weekdaysOnly);
    setScheduledRaw(
      (chosen.scheduledTimes.length ? chosen.scheduledTimes : ["08:00", "13:30"]).join(", "),
    );
    setPromptText(chosen.promptText);
  }

  function deriveModeForTemplate(tpl: StrategyTemplate): TriggerMode {
    if (keepPaused) return "paused";
    if (tpl === "notify_only") return "manual";
    if (tpl === "scheduled_times") return "scheduled";
    return "auto";
  }

  function markCustomOverride(updater: () => void, promoteTo?: StrategyTemplate) {
    setSelectedTemplateId("");
    const targetTpl =
      promoteTo ?? (template === "notify_only" ? "always_rolling" : template);
    if (targetTpl !== template) {
      setTemplate(targetTpl);
      if (!keepPaused) {
        setTriggerMode(
          targetTpl === "scheduled_times"
            ? "scheduled"
            : targetTpl === "notify_only"
              ? "manual"
              : "auto",
        );
      }
    }
    updater();
  }

  const parsedSlots = parseValidHhmmList(scheduledRaw);
  const parsedScheduled = template === "scheduled_times" ? parsedSlots.valid : [];

  const rulePreview = formatRuleSummary(
    {
      baseTemplate: template,
      triggerMode,
      activeStartHhmm: activeStart,
      activeEndHhmm: activeEnd,
      weekdaysOnly,
      scheduledTimes: parsedScheduled,
      promptText: promptText.trim() || ".",
    },
    locale,
  );

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const trimmedAlias = alias.trim();
    if (!trimmedAlias) {
      setError(locale === "zh" ? "请填写账号名称" : "Alias is required");
      return;
    }
    if (trimmedAlias.length > 24) {
      setError(t.aliasTooLongErr);
      return;
    }
    if (meta.supportsAutoWarmup) {
      if (template !== "notify_only" && template !== "scheduled_times") {
        if (!isValidHhmm(activeStart) || !isValidHhmm(activeEnd)) {
          setError(t.invalidHhmmErr);
          return;
        }
      }
      if (
        template === "scheduled_times" &&
        (parsedSlots.invalid.length > 0 || parsedScheduled.length === 0)
      ) {
        setError(t.invalidHhmmErr);
        return;
      }
    }
    const slug = trimmedAlias
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/(^-|-$)/g, "");
    const suffix = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
    const id = initial?.id ?? `${providerId}-${slug || "acc"}-${suffix}`;

    setSaving(true);
    setError(null);
    try {
      await onSave({
        id,
        providerId,
        alias: trimmedAlias,
        isolationDir: initial?.isolationDir ?? "",
        workspaceDir: initial?.workspaceDir ?? null,
        accountEmail: initial?.accountEmail ?? null,
        planTier: initial?.planTier ?? null,
        quotaGroups: initial?.quotaGroups ?? [],
        templateId: meta.supportsAutoWarmup ? selectedTemplateId || null : "preset:notify_only",
        triggerMode: meta.supportsAutoWarmup
          ? keepPaused
            ? "paused"
            : triggerMode
          : "manual",
        template: meta.supportsAutoWarmup ? template : "notify_only",
        activeStartHhmm: activeStart,
        activeEndHhmm: activeEnd,
        weekdaysOnly,
        scheduledTimes: parsedScheduled,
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
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true">
      <form className="modal-card modal-spacious" onSubmit={(e) => void handleSubmit(e)}>
        <div className="modal-header-clean">
          <h3>{initial ? t.editBtn : t.addAccountBtn}</h3>
        </div>

        {error ? (
          <div className="error-box" role="alert">
            {error}
          </div>
        ) : null}

        <div className="modal-section-stack">
          <div className="form-grid">
            <div className="field-label">
              <span>{locale === "zh" ? "厂商" : "Provider"}</span>
              <CustomSelect
                ariaLabel={locale === "zh" ? "厂商" : "Provider"}
                value={providerId}
                disabled={Boolean(initial)}
                options={PROVIDER_META_LIST.map((p) => ({
                  value: p.id,
                  label: p.displayName,
                  leading: <ProviderIcon providerId={p.id} size={14} />,
                }))}
                onChange={(val) => setProviderId(val as ProviderId)}
              />
            </div>

            <label className="field-label">
              <div className="template-select-head">
                <span>{locale === "zh" ? "备注名称" : "Account Alias"}</span>
                <span className="table-sub-muted tabular">{alias.trim().length}/24</span>
              </div>
              <input
                className="field-input"
                value={alias}
                maxLength={24}
                onChange={(e) => setAlias(e.target.value)}
                placeholder={locale === "zh" ? "如 Codex 工作号 / AGY 账号2" : "e.g. Codex Work #2"}
              />
            </label>
          </div>

          {meta.supportsAutoWarmup ? (
            <>
              <div className="field-label">
                <div className="template-select-head">
                  <span>{locale === "zh" ? "应用策略模板" : "Strategy Template"}</span>
                  {onManageTemplates ? (
                    <button
                      type="button"
                      className="link-btn"
                      onClick={() => {
                        onClose();
                        onManageTemplates();
                      }}
                    >
                      {locale === "zh" ? "管理模板 →" : "Manage Templates →"}
                    </button>
                  ) : null}
                </div>
                <CustomSelect
                  ariaLabel={locale === "zh" ? "应用策略模板" : "Strategy Template"}
                  value={selectedTemplateId}
                  options={[
                    ...templates.map((tpl) => ({
                      value: tpl.id,
                      label: resolveTemplateDisplayName(tpl.id, templates, locale),
                    })),
                    ...(!selectedTemplateId
                      ? [
                          {
                            value: "",
                            label: locale === "zh" ? "单账号自定义规则" : "Custom Per-Account Override",
                          },
                        ]
                      : []),
                  ]}
                  onChange={selectTemplate}
                />
              </div>

              {initial?.triggerMode === "paused" ? (
                <label className="check-row">
                  <input
                    type="checkbox"
                    checked={keepPaused}
                    onChange={(e) => {
                      const nextPaused = e.target.checked;
                      setKeepPaused(nextPaused);
                      if (!nextPaused) {
                        const matched = templates.find((item) => item.id === selectedTemplateId);
                        setTriggerMode(
                          matched?.triggerMode ??
                            (template === "notify_only"
                              ? "manual"
                              : template === "scheduled_times"
                                ? "scheduled"
                                : "auto"),
                        );
                      }
                    }}
                  />
                  <span>{t.keepPausedLabel}</span>
                </label>
              ) : null}

              <div className="template-preview-box">{rulePreview}</div>

              <details className="strategy-details">
                <summary>
                  {locale === "zh"
                    ? "单账号微调覆盖（仅特例需要时展开）"
                    : "Per-Account Override (Optional)"}
                </summary>
                <div className="modal-section-stack" style={{ marginTop: 12 }}>
                  <div className="field-label">
                    <span>{locale === "zh" ? "触发方式" : "Trigger Mode"}</span>
                    <CustomSelect
                      ariaLabel={locale === "zh" ? "单账号触发方式" : "Override Trigger Mode"}
                      value={template === "workday_prewarm" ? "always_rolling" : template}
                      options={[
                        {
                          value: "always_rolling",
                          label: locale === "zh" ? "按时段 / 全天候自动滚动" : "Auto Rolling (Range / 24x7)",
                        },
                        {
                          value: "scheduled_times",
                          label: locale === "zh" ? "每日固定时刻触发" : "Fixed Daily Times",
                        },
                        {
                          value: "notify_only",
                          label: locale === "zh" ? "仅通知不发消息" : "Notify Only",
                        },
                      ]}
                      onChange={(val) => {
                        const nextTpl = val as StrategyTemplate;
                        setSelectedTemplateId("");
                        setTemplate(nextTpl);
                        setTriggerMode(deriveModeForTemplate(nextTpl));
                      }}
                    />
                  </div>
                  {template !== "notify_only" ? (
                    <>
                      {template === "scheduled_times" ? (
                        <div className="form-grid">
                          <label className="field-label">
                            <span>{locale === "zh" ? "定时触发点 (HH:MM)" : "Scheduled Slots"}</span>
                            <input
                              className="field-input"
                              value={scheduledRaw}
                              onChange={(e) =>
                                markCustomOverride(
                                  () => setScheduledRaw(e.target.value),
                                  "scheduled_times",
                                )
                              }
                            />
                          </label>
                          <label className="field-label">
                            <span>{locale === "zh" ? "极简唤醒消息" : "Minimal Warmup Prompt"}</span>
                            <input
                              className="field-input"
                              value={promptText}
                              maxLength={120}
                              onChange={(e) => markCustomOverride(() => setPromptText(e.target.value))}
                            />
                          </label>
                        </div>
                      ) : (
                        <>
                          <TimeSelectPair
                            activeStart={activeStart}
                            activeEnd={activeEnd}
                            locale={locale}
                            onChangeStart={(val) =>
                              markCustomOverride(() => setActiveStart(val), "always_rolling")
                            }
                            onChangeEnd={(val) =>
                              markCustomOverride(() => setActiveEnd(val), "always_rolling")
                            }
                          />
                          <label className="field-label">
                            <span>{locale === "zh" ? "极简唤醒消息" : "Minimal Warmup Prompt"}</span>
                            <input
                              className="field-input"
                              value={promptText}
                              maxLength={120}
                              onChange={(e) => markCustomOverride(() => setPromptText(e.target.value))}
                            />
                          </label>
                        </>
                      )}
                      <label className="check-row">
                        <input
                          type="checkbox"
                          checked={weekdaysOnly}
                          onChange={(e) =>
                            markCustomOverride(() => setWeekdaysOnly(e.target.checked))
                          }
                        />
                        <span>{locale === "zh" ? "仅工作日自动触发（周末休眠省额度）" : "Weekdays only"}</span>
                      </label>
                    </>
                  ) : null}
                </div>
              </details>
            </>
          ) : (
            <div className="template-preview-box">
              {locale === "zh"
                ? "xAI Grok 采用固定周周期自动重置，无需发送唤醒消息。"
                : "xAI Grok resets on a fixed weekly schedule and requires no warmup."}
            </div>
          )}
        </div>

        <div className="modal-actions">
          <button type="button" className="pill-btn" disabled={saving} onClick={onClose}>
            {t.cancelBtn}
          </button>
          <button type="submit" className="primary-btn" disabled={saving}>
            {t.saveBtn}
          </button>
        </div>
      </form>
    </div>
  );
}
