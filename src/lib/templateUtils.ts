import { MESSAGES, type Locale } from "./i18n";
import type { StrategyTemplate, StrategyTemplateRecord, TriggerMode } from "../types";

const HHMM_RE = /^(?:[01]\d|2[0-3]):[0-5]\d$/;

export function isValidHhmm(value: string): boolean {
  return HHMM_RE.test(value.trim());
}

export function parseValidHhmmList(raw: string): { valid: string[]; invalid: string[] } {
  const valid: string[] = [];
  const invalid: string[] = [];
  for (const part of raw.split(",")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    if (isValidHhmm(trimmed)) {
      valid.push(trimmed);
    } else {
      invalid.push(trimmed);
    }
  }
  return { valid, invalid };
}

export function formatRuleSummary(
  rule: {
    baseTemplate: StrategyTemplate;
    triggerMode: TriggerMode;
    activeStartHhmm: string;
    activeEndHhmm: string;
    weekdaysOnly: boolean;
    scheduledTimes: string[];
    promptText: string;
  },
  locale: Locale,
): string {
  const isZh = locale === "zh";
  if (rule.baseTemplate === "notify_only" || rule.triggerMode === "manual") {
    return isZh ? "仅检测余量与到期提醒（不发送消息）" : "Notify & probe only (no messages)";
  }
  if (rule.baseTemplate === "scheduled_times" || rule.triggerMode === "scheduled") {
    const slots = rule.scheduledTimes.length > 0 ? rule.scheduledTimes.join(", ") : "--";
    const dayStr = rule.weekdaysOnly
      ? isZh
        ? "仅工作日"
        : "Weekdays"
      : isZh
        ? "每天"
        : "Daily";
    return isZh
      ? `固定时刻：${slots} · ${dayStr} · 消息 "${rule.promptText || "."}"`
      : `Fixed slots: ${slots} · ${dayStr} · Prompt "${rule.promptText || "."}"`;
  }
  const windowLabel =
    rule.activeStartHhmm === "00:00" && rule.activeEndHhmm === "23:59"
      ? isZh
        ? "全天候 24h"
        : "24/7"
      : `${rule.activeStartHhmm}–${rule.activeEndHhmm}`;
  const dayStr = rule.weekdaysOnly
    ? isZh
      ? "仅工作日"
      : "Weekdays"
    : isZh
      ? "全周"
      : "All days";
  return isZh
    ? `自动滚动 · ${windowLabel} · ${dayStr} · 消息 "${rule.promptText || "."}"`
    : `Auto rolling · ${windowLabel} · ${dayStr} · Prompt "${rule.promptText || "."}"`;
}

const BUILTIN_NAME_KEY: Record<string, keyof (typeof MESSAGES)["zh"]> = {
  "preset:workday_prewarm": "tplWorkday",
  "preset:always_rolling": "tplAlways",
  "preset:scheduled_times": "tplScheduled",
  "preset:notify_only": "tplNotifyOnly",
};

export function resolveTemplateDisplayName(
  templateId: string | null,
  templates: StrategyTemplateRecord[],
  locale: Locale,
): string {
  if (templateId) {
    const builtinKey = BUILTIN_NAME_KEY[templateId];
    if (builtinKey) return MESSAGES[locale][builtinKey];
    const matched = templates.find((t) => t.id === templateId);
    if (matched) return matched.name;
  }
  return locale === "zh" ? "单账号自定义" : "Custom Override";
}
