import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { MESSAGES, formatCountdown, type Locale } from "../lib/i18n";
import type { ModelQuotaGroup, QuotaBucketInfo } from "../types";

export function formatShortTime(iso: string | null, locale: Locale, withDate = true): string | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  return new Intl.DateTimeFormat(locale === "zh" ? "zh-CN" : "en-US", {
    ...(withDate ? { month: "2-digit", day: "2-digit" } : {}),
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
    hourCycle: "h23",
  }).format(new Date(ms));
}

export function formatFullTime(iso: string | null, locale: Locale): string | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  return new Intl.DateTimeFormat(locale === "zh" ? "zh-CN" : "en-US", {
    dateStyle: "short",
    timeStyle: "medium",
    hour12: false,
    hourCycle: "h23",
  }).format(new Date(ms));
}

function formatFutureCountdown(iso: string | null, nowMs = Date.now()): string | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  const diffMs = ms - nowMs;
  if (diffMs <= 0) return null;
  if (diffMs < 1000) return "1s";
  return formatCountdown(Math.floor(diffMs / 1000));
}

/** 提炼简洁的主模型展示短名，避免与分组标题重复并保持单行排布（完整名称收进 Tooltip）。 */
function compactModelLabel(modelName: string, groupName: string): string {
  const lowerGroup = groupName.toLowerCase();
  if (lowerGroup.includes("gemini")) {
    const stripped = modelName.replace(/^Gemini\s+\d+(?:\.\d+)?\s+/i, "").trim();
    if (stripped) return stripped;
  }
  return modelName;
}

export const FIVE_HOUR_EXHAUSTED_PCT = 1.0;
export const WEEKLY_EXHAUSTED_PCT = 1.0;
export const QUOTA_LOW_WARN_PCT = 10.0;

export function isBucketDepleted(bucket: QuotaBucketInfo | null, isWeekly = false): boolean {
  if (!bucket) return false;
  return bucket.remainingPercent < (isWeekly ? WEEKLY_EXHAUSTED_PCT : FIVE_HOUR_EXHAUSTED_PCT);
}

export function isBucketLow(bucket: QuotaBucketInfo | null, isWeekly = false): boolean {
  if (!bucket || isBucketDepleted(bucket, isWeekly)) return false;
  return bucket.remainingPercent < QUOTA_LOW_WARN_PCT;
}

interface QuotaBucketMeterProps {
  label: string;
  bucket: QuotaBucketInfo | null;
  isWeekly?: boolean;
  forceDanger?: boolean;
  weeklyDepletedHint?: boolean;
  accent: string;
  locale: Locale;
  nowMs?: number;
}

export function QuotaBucketMeter({
  label,
  bucket,
  isWeekly = false,
  forceDanger = false,
  weeklyDepletedHint = false,
  accent,
  locale,
  nowMs = Date.now(),
}: QuotaBucketMeterProps) {
  const t = MESSAGES[locale];
  const resetMs = bucket?.resetAt ? Date.parse(bucket.resetAt) : Number.NaN;
  const hasValidReset = Number.isFinite(resetMs);
  const hasFutureReset = hasValidReset && resetMs > nowMs;
  const countdown = bucket && hasFutureReset ? formatFutureCountdown(bucket.resetAt, nowMs) : null;
  const shortReset = bucket && hasValidReset ? formatShortTime(bucket.resetAt, locale, true) : null;
  const fullReset = bucket && hasValidReset ? formatFullTime(bucket.resetAt, locale) : null;
  const isOverdue = Boolean(bucket && hasValidReset && resetMs <= nowMs);
  const depleted = isBucketDepleted(bucket, isWeekly) || forceDanger;
  const low = !depleted && isBucketLow(bucket, isWeekly);
  const fillColor = depleted ? "var(--danger)" : low ? "var(--warn)" : accent;

  return (
    <div className={`quota-meter-cell ${depleted ? "is-exhausted" : low ? "is-low" : ""}`}>
      <div className="quota-meter-line">
        <span className="quota-meter-k">{label}</span>
        {bucket ? (
          <>
            <div className="quota-meter-track" aria-hidden="true">
              <div
                className="quota-meter-fill"
                style={{
                  width: `${Math.max(0, Math.min(100, bucket.remainingPercent))}%`,
                  background: fillColor,
                }}
              />
            </div>
            <strong className="quota-meter-pct tabular">
              {bucket.remainingPercent.toFixed(2)}%
            </strong>
          </>
        ) : (
          <span className="hint-text tabular">--</span>
        )}
      </div>
      {!bucket && weeklyDepletedHint ? (
        <div className="quota-meter-sub is-exhausted">
          <span className="ellipsis-line">{t.weeklyDepletedNo5h}</span>
        </div>
      ) : bucket?.unstarted && !depleted ? (
        <div className="quota-meter-sub">
          <span
            className="unstarted-badge"
            data-tooltip={fullReset ? `${t.resetsPrefix}: ${fullReset}` : undefined}
          >
            {t.unstartedWindow}
          </span>
        </div>
      ) : hasFutureReset && (countdown || shortReset) ? (
        <div
          className={`quota-meter-sub tabular ${depleted ? "is-exhausted" : low ? "is-low" : ""}`}
          data-tooltip={fullReset ? `${t.resetsPrefix}: ${fullReset}` : undefined}
        >
          <span className="ellipsis-line">
            {countdown ?? ""}
            {countdown && shortReset ? " · " : ""}
            {shortReset ? `${t.resetsPrefix} ${shortReset}` : ""}
          </span>
        </div>
      ) : isOverdue ? (
        <div
          className={`quota-meter-sub tabular ${depleted ? "is-exhausted" : "is-overdue"}`}
          data-tooltip={fullReset ? `${t.resetsPrefix}: ${fullReset}` : undefined}
        >
          <span className="ellipsis-line">
            {t.resetDuePendingRefresh}
            {shortReset ? ` · ${shortReset}` : ""}
          </span>
        </div>
      ) : null}
    </div>
  );
}

export interface QuotaGroupRowProps {
  group: ModelQuotaGroup;
  accent: string;
  locale: Locale;
  nowMs?: number;
}

export function formatPrimaryBucketLabel(
  bucket: QuotaBucketInfo | null,
  defaultLabel: string,
  locale: Locale,
): string {
  const mins = bucket?.windowDurationMinutes;
  if (!mins || mins <= 0) return defaultLabel;
  if (mins >= 28 * 1440) {
    return locale === "zh" ? "月" : "30d";
  }
  if (mins >= 1440) {
    return `${Math.round(mins / 1440)}d`;
  }
  if (mins === 300) return "5h";
  return `${Math.max(1, Math.round(mins / 60))}h`;
}

export function QuotaGroupRow({ group, accent, locale, nowMs = Date.now() }: QuotaGroupRowProps) {
  const t = MESSAGES[locale];
  const primaryLabel = formatPrimaryBucketLabel(group.fiveHour, t.remaining5hShort, locale);
  const badgeRef = useRef<HTMLSpanElement | null>(null);
  const tooltipRef = useRef<HTMLSpanElement | null>(null);
  const [tooltipOpen, setTooltipOpen] = useState(false);
  const [tooltipStyle, setTooltipStyle] = useState<CSSProperties | undefined>(undefined);
  const modelList = group.modelsSummary
    ? group.modelsSummary
        .split(",")
        .map((m) => m.trim())
        .filter(Boolean)
    : [];
  const leadModel = modelList[0] ? compactModelLabel(modelList[0], group.groupName) : null;
  const extraCount = Math.max(0, modelList.length - 1);

  const updateModelTooltipPosition = useCallback(() => {
    if (typeof window === "undefined" || !badgeRef.current) return;
    const rect = badgeRef.current.getBoundingClientRect();
    const tipBox = tooltipRef.current?.getBoundingClientRect();
    const vw = window.innerWidth || 1280;
    const vh = window.innerHeight || 800;
    const maxW = Math.max(tipBox?.width ?? 0, 280);
    const tipHeight = Math.min(tipBox?.height || 180, 220);
    const margin = 8;
    const left = Math.max(margin, Math.min(rect.left, vw - maxW - margin));
    const openUp = rect.bottom + tipHeight + 6 > vh - margin && rect.top > tipHeight + margin;
    setTooltipStyle(
      openUp
        ? {
            position: "fixed",
            left: `${Math.round(left)}px`,
            bottom: `${Math.round(vh - rect.top + 6)}px`,
            top: "auto",
            right: "auto",
          }
        : {
            position: "fixed",
            left: `${Math.round(left)}px`,
            top: `${Math.round(rect.bottom + 6)}px`,
            bottom: "auto",
            right: "auto",
          },
    );
  }, []);

  useLayoutEffect(() => {
    if (!tooltipOpen) return;
    updateModelTooltipPosition();
  }, [tooltipOpen, updateModelTooltipPosition]);

  useEffect(() => {
    if (!tooltipOpen) return;
    const close = () => setTooltipOpen(false);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  }, [tooltipOpen]);

  return (
    <div className="quota-row">
      <div className="quota-row-group">
        <span className="quota-group-name">{group.groupName}</span>
        {leadModel ? (
          <span
            ref={badgeRef}
            className="model-overflow-badge"
            tabIndex={0}
            aria-label={`${group.groupName} (${leadModel}${extraCount > 0 ? ` +${extraCount}` : ""})`}
            onMouseEnter={() => {
              setTooltipOpen(true);
              updateModelTooltipPosition();
            }}
            onMouseLeave={() => setTooltipOpen(false)}
            onFocus={() => {
              setTooltipOpen(true);
              updateModelTooltipPosition();
            }}
            onBlur={() => setTooltipOpen(false)}
          >
            <span className="model-lead-text">{leadModel}</span>
            {extraCount > 0 ? <span className="model-extra-count">+{extraCount}</span> : null}
            <span
              ref={tooltipRef}
              className={`model-tooltip ${tooltipOpen ? "open" : ""}`}
              role="tooltip"
              style={tooltipStyle}
            >
              {modelList.map((m) => (
                <span key={m} className="model-tooltip-item">
                  {m}
                </span>
              ))}
              {group.warmupModel ? (
                <span className="model-tooltip-meta">
                  {t.warmupModelLabel}: {group.warmupModel}
                </span>
              ) : null}
            </span>
          </span>
        ) : null}
      </div>

      <QuotaBucketMeter
        label={primaryLabel}
        bucket={group.fiveHour}
        forceDanger={isBucketDepleted(group.weekly, true)}
        weeklyDepletedHint={isBucketDepleted(group.weekly, true) && !group.fiveHour}
        accent={accent}
        locale={locale}
        nowMs={nowMs}
      />
      <QuotaBucketMeter
        label={t.remainingWeeklyShort}
        bucket={group.weekly}
        isWeekly
        accent={accent}
        locale={locale}
        nowMs={nowMs}
      />
    </div>
  );
}
