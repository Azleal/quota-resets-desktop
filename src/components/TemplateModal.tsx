import { useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import { isValidHhmm, parseValidHhmmList, resolveTemplateDisplayName } from "../lib/templateUtils";
import type { StrategyTemplate, StrategyTemplateRecord, TriggerMode } from "../types";
import { CustomSelect } from "./CustomSelect";
import { TimeSelectPair } from "./TimeSelectPair";

export type TemplateModalMode = "create" | "edit" | "duplicate";

export interface TemplateModalProps {
  initial?: StrategyTemplateRecord | null;
  mode?: TemplateModalMode;
  boundCount?: number;
  locale: Locale;
  onSave: (tpl: StrategyTemplateRecord, syncAccounts: boolean) => Promise<void>;
  onResetDefault?: (templateId: string, syncAccounts: boolean) => Promise<void>;
  onClose: () => void;
}

export function TemplateModal({
  initial,
  mode = "create",
  boundCount = 0,
  locale,
  onSave,
  onResetDefault,
  onClose,
}: TemplateModalProps) {
  const t = MESSAGES[locale];
  const isEditing = mode === "edit" && Boolean(initial);
  const isBuiltinEdit = Boolean(isEditing && initial?.builtin);

  const [name, setName] = useState(() => {
    if (!initial) return "";
    const resolved = resolveTemplateDisplayName(initial.id, [initial], locale);
    return mode === "duplicate" ? `${resolved} (${locale === "zh" ? "自定义" : "Custom"})` : resolved;
  });
  const [baseTemplate, setBaseTemplate] = useState<StrategyTemplate>(
    initial?.baseTemplate === "notify_only"
      ? "notify_only"
      : initial?.baseTemplate === "scheduled_times"
        ? "scheduled_times"
        : "always_rolling",
  );
  const [activeStart, setActiveStart] = useState(initial?.activeStartHhmm ?? "00:00");
  const [activeEnd, setActiveEnd] = useState(initial?.activeEndHhmm ?? "23:59");
  const [weekdaysOnly, setWeekdaysOnly] = useState(initial?.weekdaysOnly ?? false);
  const [scheduledRaw, setScheduledRaw] = useState(
    (initial?.scheduledTimes.length ? initial.scheduledTimes : ["08:00", "13:30"]).join(", "),
  );
  const [promptText, setPromptText] = useState(initial?.promptText ?? ".");
  const [syncAccounts, setSyncAccounts] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  function deriveTriggerMode(tpl: StrategyTemplate): TriggerMode {
    if (tpl === "notify_only") return "manual";
    if (tpl === "scheduled_times") return "scheduled";
    return "auto";
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    const trimmedName = name.trim();
    if (!trimmedName) {
      setError(locale === "zh" ? "请输入模板名称" : "Template name is required");
      return;
    }
    if (baseTemplate !== "notify_only" && baseTemplate !== "scheduled_times") {
      if (!isValidHhmm(activeStart) || !isValidHhmm(activeEnd)) {
        setError(t.invalidHhmmErr);
        return;
      }
    }
    let scheduledTimes: string[] = [];
    if (baseTemplate === "scheduled_times") {
      const parsedSlots = parseValidHhmmList(scheduledRaw);
      if (parsedSlots.invalid.length > 0) {
        setError(t.invalidHhmmErr);
        return;
      }
      scheduledTimes = parsedSlots.valid;
      if (scheduledTimes.length === 0) {
        setError(
          locale === "zh"
            ? "固定时刻模板至少需要一个有效的 HH:MM 时刻（如 08:00）"
            : "Scheduled template requires at least one valid HH:MM time",
        );
        return;
      }
    }

    const id =
      isEditing && initial
        ? initial.id
        : `custom:${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
    const resolvedBase: StrategyTemplate =
      baseTemplate === "always_rolling" &&
      (isBuiltinEdit && initial?.baseTemplate === "workday_prewarm"
        ? true
        : activeStart !== "00:00" || activeEnd !== "23:59" || weekdaysOnly)
        ? "workday_prewarm"
        : baseTemplate;

    setSaving(true);
    setError(null);
    try {
      await onSave(
        {
          id,
          name: trimmedName,
          builtin: isBuiltinEdit,
          baseTemplate: isBuiltinEdit && initial ? initial.baseTemplate : resolvedBase,
          triggerMode: deriveTriggerMode(
            isBuiltinEdit && initial ? initial.baseTemplate : resolvedBase,
          ),
          activeStartHhmm: activeStart,
          activeEndHhmm: activeEnd,
          weekdaysOnly,
          scheduledTimes,
          promptText: promptText.trim() || ".",
        },
        syncAccounts,
      );
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={
        isEditing
          ? locale === "zh"
            ? "编辑策略模板"
            : "Edit Strategy Template"
          : locale === "zh"
            ? "新建策略模板"
            : "New Strategy Template"
      }
    >
      <form className="modal-card modal-spacious" onSubmit={(e) => void handleSubmit(e)}>
        <div className="modal-header-clean">
          <h3>
            {isEditing
              ? locale === "zh"
                ? "编辑策略模板"
                : "Edit Strategy Template"
              : locale === "zh"
                ? "新建策略模板"
                : "New Strategy Template"}
          </h3>
        </div>

        {error ? (
          <div className="error-box" role="alert">
            {error}
          </div>
        ) : null}

        <div className="modal-section-stack">
          <div className="form-grid">
            <label className="field-label">
              <span>{locale === "zh" ? "模板名称" : "Template Name"}</span>
              <input
                className="field-input"
                value={name}
                disabled={isBuiltinEdit}
                onChange={(e) => setName(e.target.value)}
                placeholder={locale === "zh" ? "如：工作日早班 08:30–22:00" : "e.g. Workday 08:30–22:00"}
                maxLength={48}
              />
            </label>

            <div className="field-label">
              <span>{locale === "zh" ? "触发方式" : "Trigger Mode"}</span>
              <CustomSelect
                ariaLabel={locale === "zh" ? "触发方式" : "Trigger Mode"}
                value={baseTemplate}
                disabled={isBuiltinEdit}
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
                onChange={(val) => setBaseTemplate(val as StrategyTemplate)}
              />
            </div>
          </div>

          {baseTemplate !== "notify_only" ? (
            <>
              {baseTemplate === "scheduled_times" ? (
                <div className="form-grid">
                  <label className="field-label">
                    <span>{locale === "zh" ? "定时触发点 (HH:MM，逗号分隔)" : "Scheduled Times (HH:MM)"}</span>
                    <input
                      className="field-input"
                      value={scheduledRaw}
                      onChange={(e) => setScheduledRaw(e.target.value)}
                      placeholder="08:00, 13:30"
                    />
                  </label>
                  <label className="field-label">
                    <span>{locale === "zh" ? "极简唤醒消息" : "Warmup Prompt"}</span>
                    <input
                      className="field-input"
                      value={promptText}
                      maxLength={120}
                      onChange={(e) => setPromptText(e.target.value)}
                    />
                  </label>
                </div>
              ) : (
                <>
                  <TimeSelectPair
                    activeStart={activeStart}
                    activeEnd={activeEnd}
                    locale={locale}
                    onChangeStart={setActiveStart}
                    onChangeEnd={setActiveEnd}
                  />
                  <label className="field-label">
                    <span>{locale === "zh" ? "极简唤醒消息" : "Warmup Prompt"}</span>
                    <input
                      className="field-input"
                      value={promptText}
                      maxLength={120}
                      onChange={(e) => setPromptText(e.target.value)}
                    />
                  </label>
                </>
              )}

              <label className="check-row">
                <input
                  type="checkbox"
                  checked={weekdaysOnly}
                  onChange={(e) => setWeekdaysOnly(e.target.checked)}
                />
                <span>{locale === "zh" ? "仅工作日自动触发（周末休眠省额度）" : "Weekdays only"}</span>
              </label>
            </>
          ) : (
            <p className="hint-text">
              {locale === "zh"
                ? "此模式只保留余量轮询与重置提醒，不会向官方 CLI 发送激活消息。"
                : "Quota probing and reset notifications only; no warmup messages will be sent."}
            </p>
          )}

          {isEditing && boundCount > 0 ? (
            <label className="check-row sync-check-row">
              <input
                type="checkbox"
                checked={syncAccounts}
                onChange={(e) => setSyncAccounts(e.target.checked)}
              />
              <span>
                {locale === "zh"
                  ? `保存后同步更新当前关联的 ${boundCount} 个账号配置`
                  : `Sync changes to all ${boundCount} linked accounts`}
              </span>
            </label>
          ) : null}
        </div>

        <div className="modal-actions">
          {isBuiltinEdit && initial?.modified && onResetDefault ? (
            <button
              type="button"
              className="pill-btn"
              disabled={saving}
              style={{ marginRight: "auto" }}
              onClick={() => {
                setSaving(true);
                setError(null);
                void onResetDefault(initial.id, syncAccounts)
                  .then(() => onClose())
                  .catch((err) => setError(err instanceof Error ? err.message : String(err)))
                  .finally(() => setSaving(false));
              }}
            >
              {t.resetDefaultBtn}
            </button>
          ) : null}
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
