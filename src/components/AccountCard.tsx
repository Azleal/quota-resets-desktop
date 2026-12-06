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

function formatFutureCountdown(iso: string | null): string | null {
  if (!iso) return null;
  const ms = Date.parse(iso);
  if (!Number.isFinite(ms)) return null;
  const diffSec = Math.max(0, Math.floor((ms - Date.now()) / 1000));
  return formatCountdown(diffSec);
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
          <ProviderIcon providerId={account.providerId} color={accent} size={24} />
          <div>
            <div className="card-title-row">
              <span className="card-name">{account.alias}</span>
              {account.planTier ? <span className="tier-badge">{account.planTier}</span> : null}
              {account.accountEmail ? (
                <span className="identity-chip tabular">{account.accountEmail}</span>
              ) : null}
            </div>
            <div className="card-vendor">
              {meta.displayName} ·{" "}
              {account.isolationDir
                ? `${account.isolationEnvVar ?? "Profile"}: ${account.isolationDir}`
                : t.isolationDefault}
              {account.workspaceDir ? ` · ${t.workspaceLabel}: ${account.workspaceDir}` : ""}
            </div>
          </div>
        </div>

        <div className="card-head-right">
          <span className={`status-pill status-${account.status}`}>
            {t[STATUS_MSG_KEY[account.status]]}
          </span>
          {account.supportsAutoWarmup ? (
            <span className="card-countdown-inline tabular">
              {formatCountdown(account.remainingSeconds)}
            </span>
          ) : (
            <span className="card-countdown-inline tabular">Auto Weekly</span>
          )}
        </div>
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

      {account.autoBlockReason && !account.circuitBroken ? (
        <div className="policy-alert">{account.autoBlockReason}</div>
      ) : null}

      {account.quotaGroups.length > 0 ? (
        <div className="quota-groups-list">
          {account.quotaGroups.map((group) => {
            const p5 = group.fiveHour;
            const pw = group.weekly;
            const p5Reset = p5 ? formatFutureCountdown(p5.resetAt) : null;
            const pwReset = pw ? formatShortTime(pw.resetAt, locale) : null;
            return (
              <div key={group.groupName} className="quota-group-row">
                <div className="quota-group-info">
                  <div className="quota-group-name">{group.groupName}</div>
                  {group.modelsSummary ? (
                    <div className="quota-group-models">{group.modelsSummary}</div>
                  ) : null}
                </div>

                <div className="quota-group-bucket">
                  <div className="stat-label">{t.remaining5hLabel}</div>
                  {p5 ? (
                    <>
                      <div className="quota-bucket-val tabular">
                        <strong>{p5.remainingPercent.toFixed(1)}%</strong>
                        {p5.unstarted ? (
                          <span className="unstarted-badge">{t.unstartedWindow}</span>
                        ) : p5Reset ? (
                          <span className="hint-text">({p5Reset})</span>
                        ) : null}
                      </div>
                      <div className="quota-meter-track" aria-hidden="true">
                        <div
                          className="quota-meter-fill"
                          style={{
                            width: `${Math.max(0, Math.min(100, p5.remainingPercent))}%`,
                            background: accent,
                          }}
                        />
                      </div>
                    </>
                  ) : (
                    <span className="hint-text">--</span>
                  )}
                </div>

                <div className="quota-group-bucket">
                  <div className="stat-label">{t.remainingWeeklyLabel}</div>
                  {pw ? (
                    <>
                      <div className="quota-bucket-val tabular">
                        <strong>{pw.remainingPercent.toFixed(1)}%</strong>
                        {pwReset ? <span className="hint-text">({pwReset})</span> : null}
                      </div>
                      <div className="quota-meter-track" aria-hidden="true">
                        <div
                          className="quota-meter-fill"
                          style={{
                            width: `${Math.max(0, Math.min(100, pw.remainingPercent))}%`,
                            background: accent,
                          }}
                        />
                      </div>
                    </>
                  ) : (
                    <span className="hint-text">--</span>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      ) : account.remainingPercent !== null || account.weeklyRemainingPercent !== null ? (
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
        <div className="card-actions-right">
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
    </article>
  );
}
