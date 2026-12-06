import { MESSAGES, formatCountdown, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView, PulseProviderState, WindowStatus } from "../types";
import { ProviderIcon } from "./ProviderIcon";

export interface AccountCardProps {
  account: AccountView;
  pulse?: PulseProviderState;
  locale: Locale;
  theme: "dark" | "light";
  onTriggerNow: (accountId: string) => void;
  onProbeUsage: (accountId: string) => void;
  onStartAuth: (account: AccountView) => void;
  onCalibrate: (account: AccountView) => void;
  onEdit: (account: AccountView) => void;
  onResetBreaker: (accountId: string) => void;
  onOpenDetailUrl: (url: string) => void;
}

const STATUS_MSG_KEY: Record<WindowStatus, keyof (typeof MESSAGES)["zh"]> = {
  active_counting: "statusActiveCounting",
  ready_idle: "statusReadyIdle",
  exhausted_waiting: "statusExhaustedWaiting",
  fixed_auto: "statusFixedAuto",
  unknown: "statusUnknown",
};

function formatShortTime(iso: string | null, locale: Locale): string | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  return new Intl.DateTimeFormat(locale === "zh" ? "zh-CN" : "en-US", {
    dateStyle: "short",
    timeStyle: "short",
  }).format(new Date(ms));
}

export function AccountCard({
  account,
  pulse,
  locale,
  theme,
  onTriggerNow,
  onProbeUsage,
  onStartAuth,
  onCalibrate,
  onEdit,
  onResetBreaker,
  onOpenDetailUrl,
}: AccountCardProps) {
  const t = MESSAGES[locale];
  const meta = PROVIDER_META_MAP[account.providerId];
  const accent = theme === "light" ? meta.accentLight : meta.accentDark;
  const pulseTime = formatShortTime(pulse?.latestResetAt ?? null, locale);

  return (
    <article className="account-card" style={{ ["--card-accent" as string]: accent }}>
      <div className="card-head">
        <div className="card-title-group">
          <ProviderIcon providerId={account.providerId} color={accent} size={22} />
          <div>
            <div className="card-name">{account.alias}</div>
            <div className="card-vendor">
              {meta.displayName} ·{" "}
              {account.isolationDir ? account.isolationDir : t.isolationDefault}
            </div>
          </div>
        </div>
        <span className={`status-pill status-${account.status}`}>
          {t[STATUS_MSG_KEY[account.status]]}
        </span>
      </div>

      {!account.sessionHealthy ? (
        <div className="breaker-alert">
          <span>{t.sessionNeedReauth}</span>
          {account.supportsAuthShell ? (
            <button type="button" className="pill-btn" onClick={() => onStartAuth(account)}>
              {t.reauthRequiredBtn}
            </button>
          ) : null}
        </div>
      ) : null}

      {account.circuitBroken ? (
        <div className="breaker-alert">
          <span>{account.circuitReason ?? "Circuit breaker active"}</span>
          <button
            type="button"
            className="pill-btn"
            onClick={() => onResetBreaker(account.id)}
          >
            {t.resetBreakerBtn}
          </button>
        </div>
      ) : null}

      <div className="card-metric-row">
        <div>
          <div className="stat-label">{t[STATUS_MSG_KEY[account.status]]}</div>
          <div className="card-metric tabular">
            {account.supportsAutoWarmup ? formatCountdown(account.remainingSeconds) : "Auto Weekly"}
          </div>
          {account.remainingPercent !== null || account.weeklyRemainingPercent !== null ? (
            <div className="quota-pct-row tabular">
              {account.remainingPercent !== null ? (
                <span>
                  {t.remaining5hLabel}: <strong>{account.remainingPercent.toFixed(1)}%</strong>
                </span>
              ) : null}
              {account.weeklyRemainingPercent !== null ? (
                <span>
                  {t.remainingWeeklyLabel}: <strong>{account.weeklyRemainingPercent.toFixed(1)}%</strong>
                </span>
              ) : null}
            </div>
          ) : null}
        </div>
        <div className="pulse-chip">
          <span className="pulse-meta">
            {t.officialPulseLabel}: {pulseTime ?? t.noPulseYet}
          </span>
          <button
            type="button"
            className="link-btn"
            aria-label={`${account.alias} ${t.viewOnWeb}`}
            onClick={() => onOpenDetailUrl(pulse?.detailUrl ?? account.officialDetailUrl)}
          >
            {t.viewOnWeb}
          </button>
        </div>
      </div>

      <div className="card-actions">
        {account.supportsAutoWarmup ? (
          <>
            <button
              type="button"
              className="primary-btn small"
              onClick={() => onTriggerNow(account.id)}
            >
              {t.triggerNow}
            </button>
            <button type="button" className="pill-btn" onClick={() => onProbeUsage(account.id)}>
              {t.probeUsageBtn}
            </button>
          </>
        ) : null}
        {account.supportsAuthShell ? (
          <button type="button" className="pill-btn" onClick={() => onStartAuth(account)}>
            {account.sessionHealthy ? t.authLoginBtn : t.reauthRequiredBtn}
          </button>
        ) : null}
        <button type="button" className="pill-btn" onClick={() => onCalibrate(account)}>
          {t.calibrateBtn}
        </button>
        <button type="button" className="pill-btn" onClick={() => onEdit(account)}>
          {t.editBtn}
        </button>
      </div>
    </article>
  );
}
