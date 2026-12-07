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
  }).format(new Date(ms));
}

function formatFutureCountdown(iso: string | null): string | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  const diffSec = Math.max(0, Math.floor((ms - Date.now()) / 1000));
  return formatCountdown(diffSec);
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

interface QuotaBucketMeterProps {
  label: string;
  bucket: QuotaBucketInfo | null;
  accent: string;
  locale: Locale;
}

export function QuotaBucketMeter({ label, bucket, accent, locale }: QuotaBucketMeterProps) {
  const t = MESSAGES[locale];
  const countdown = bucket ? formatFutureCountdown(bucket.resetAt) : null;
  const shortReset = bucket ? formatShortTime(bucket.resetAt, locale, true) : null;
  const fullReset = bucket ? formatFullTime(bucket.resetAt, locale) : null;

  return (
    <div className="quota-meter-cell">
      <div className="quota-meter-line">
        <span className="quota-meter-k">{label}</span>
        {bucket ? (
          <>
            <div className="quota-meter-track" aria-hidden="true">
              <div
                className="quota-meter-fill"
                style={{
                  width: `${Math.max(0, Math.min(100, bucket.remainingPercent))}%`,
                  background: accent,
                }}
              />
            </div>
            <strong className="quota-meter-pct tabular">
              {bucket.remainingPercent.toFixed(1)}%
            </strong>
          </>
        ) : (
          <span className="hint-text tabular">--</span>
        )}
      </div>
      {bucket?.unstarted ? (
        <div className="quota-meter-sub">
          <span className="unstarted-badge">{t.unstartedWindow}</span>
        </div>
      ) : countdown || shortReset ? (
        <div
          className="quota-meter-sub tabular"
          data-tooltip={fullReset ? `${t.resetsPrefix}: ${fullReset}` : undefined}
        >
          <span className="ellipsis-line">
            {countdown ?? ""}
            {countdown && shortReset ? " · " : ""}
            {shortReset ? `${t.resetsPrefix} ${shortReset}` : ""}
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
}

export function QuotaGroupRow({ group, accent, locale }: QuotaGroupRowProps) {
  const t = MESSAGES[locale];
  const modelList = group.modelsSummary
    ? group.modelsSummary
        .split(",")
        .map((m) => m.trim())
        .filter(Boolean)
    : [];
  const leadModel = modelList[0] ? compactModelLabel(modelList[0], group.groupName) : null;
  const extraCount = Math.max(0, modelList.length - 1);

  return (
    <div className="quota-row">
      <div className="quota-row-group">
        <span className="quota-group-name">{group.groupName}</span>
        {leadModel ? (
          <span
            className="model-overflow-badge"
            tabIndex={0}
            aria-label={`${group.groupName} (${leadModel}${extraCount > 0 ? ` +${extraCount}` : ""})`}
          >
            <span className="model-lead-text">{leadModel}</span>
            {extraCount > 0 ? <span className="model-extra-count">+{extraCount}</span> : null}
            <span className="model-tooltip" role="tooltip">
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
        label={t.remaining5hShort}
        bucket={group.fiveHour}
        accent={accent}
        locale={locale}
      />
      <QuotaBucketMeter
        label={t.remainingWeeklyShort}
        bucket={group.weekly}
        accent={accent}
        locale={locale}
      />
    </div>
  );
}
