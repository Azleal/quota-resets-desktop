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
        <div className="quota-meter-sub tabular" title={fullReset ?? undefined}>
          {countdown ?? ""}
          {countdown && shortReset ? " · " : ""}
          {shortReset ? `${t.resetsPrefix} ${shortReset}` : ""}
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
  const primaryModels = modelList.slice(0, 2);
  const hiddenCount = Math.max(0, modelList.length - primaryModels.length);
  const fullTooltip = [
    ...modelList,
    group.warmupModel ? `${t.warmupModelLabel}: ${group.warmupModel}` : null,
  ]
    .filter(Boolean)
    .join("\n");

  return (
    <div className="quota-row">
      <div className="quota-row-group">
        <div className="quota-group-name">{group.groupName}</div>
        {modelList.length > 0 ? (
          <div className="model-inline-row">
            {primaryModels.map((modelName) => (
              <span key={modelName} className="model-tag">
                {modelName}
              </span>
            ))}
            {hiddenCount > 0 ? (
              <span
                className="model-overflow-badge"
                tabIndex={0}
                aria-label={`${group.groupName} (+${hiddenCount})`}
                title={fullTooltip}
              >
                +{hiddenCount}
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
