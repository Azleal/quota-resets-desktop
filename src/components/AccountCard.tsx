import { MESSAGES, formatCountdown, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView, QuotaBucketInfo, WindowStatus } from "../types";
import { IconBolt, IconKey, IconRefresh, IconSliders } from "./CardActionIcons";
import {
  QuotaBucketMeter,
  QuotaGroupRow,
  formatFullTime,
  formatShortTime,
} from "./QuotaGroupRow";

export interface AccountCardProps {
  account: AccountView;
  locale: Locale;
  theme: "dark" | "light";
  busyAction?: "probing" | "triggering" | null;
  onTriggerNow: (accountId: string) => void;
  onProbeUsage: (accountId: string) => void;
  onStartAuth: (account: AccountView) => void;
  onEdit: (account: AccountView) => void;
  onResetBreaker: (accountId: string) => void;
}

const STATUS_MSG_KEY: Record<WindowStatus, keyof (typeof MESSAGES)["zh"]> = {
  active_counting: "statusActiveCounting",
  ready_idle: "statusReadyIdle",
  exhausted_waiting: "statusExhaustedWaiting",
  fixed_auto: "statusFixedAuto",
  unknown: "statusUnknown",
};

function makeFallbackBucket(id: string, label: string, pct: number | null): QuotaBucketInfo | null {
  if (pct === null) return null;
  return { id, label, remainingPercent: pct, resetAt: null, unstarted: false };
}

export function AccountCard({
  account,
  locale,
  theme,
  busyAction = null,
  onTriggerNow,
  onProbeUsage,
  onStartAuth,
  onEdit,
  onResetBreaker,
}: AccountCardProps) {
  const t = MESSAGES[locale];
  const meta = PROVIDER_META_MAP[account.providerId];
  const accent = theme === "light" ? meta.accentLight : meta.accentDark;
  const isBusy = busyAction !== null;

  const shortProbe = formatShortTime(account.lastProbeAt, locale, false);
  const fullProbe = formatFullTime(account.lastProbeAt, locale);
  const shortWarmup = formatShortTime(account.lastWarmupAt, locale, false);
  const fullWarmup = formatFullTime(account.lastWarmupAt, locale);
  const fullReset = formatFullTime(account.nextResetAt, locale);

  const wsLeaf = account.workspaceDir?.split(/[/\\]/).filter(Boolean).pop();
  const profileHint = [
    account.isolationEnvVar,
    account.workspaceDir ?? account.isolationDir,
  ]
    .filter(Boolean)
    .join(": ");

  const countdownLabel = account.supportsAutoWarmup
    ? formatCountdown(account.remainingSeconds)
    : t.fixedWeeklyBadge;
  const statusText =
    account.supportsAutoWarmup && countdownLabel !== "--"
      ? `${t[STATUS_MSG_KEY[account.status]]} · ${countdownLabel}`
      : t[STATUS_MSG_KEY[account.status]];

  const fallback5h = makeFallbackBucket("fallback-5h", "5h", account.remainingPercent);
  const fallbackWeekly = makeFallbackBucket("fallback-wk", "weekly", account.weeklyRemainingPercent);

  const probeTitle = shortProbe
    ? `${t.probeUsageHint} (${t.lastProbeShort}: ${fullProbe ?? shortProbe})`
    : t.probeUsageHint;
  const triggerTitle = shortWarmup
    ? `${t.triggerNowHint} (${t.lastWarmupShort}: ${fullWarmup ?? shortWarmup})`
    : t.triggerNowHint;

  return (
    <article className="account-card" style={{ ["--card-accent" as string]: accent }}>
      <header className="card-head">
        <div className="card-identity">
          <span className="card-name">{account.alias}</span>
          {account.planTier ? (
            <span className="tier-badge">{account.planTier}</span>
          ) : (
            <span className="tier-badge pending" title={t.tierPendingHint}>
              {t.tierPending}
            </span>
          )}
          <span className="identity-inline tabular" title={profileHint || undefined}>
            {account.accountEmail ?? t.emailPending}
            {" · "}
            {wsLeaf ?? t.isolationDefault}
          </span>
        </div>

        <div className="card-head-right">
          <span
            className={`status-pill status-${account.status} tabular`}
            title={fullReset ? `${t.resetsPrefix}: ${fullReset}` : undefined}
          >
            {statusText}
          </span>

          <div className="card-actions-inline">
            {account.supportsAutoWarmup ? (
              <button
                type="button"
                className="primary-btn compact"
                disabled={isBusy}
                title={triggerTitle}
                onClick={() => onTriggerNow(account.id)}
              >
                {busyAction === "triggering" ? (
                  <span className="btn-inline-loading">
                    <span className="spinner-dot" aria-hidden="true" />
                    {t.triggeringLabel}
                  </span>
                ) : (
                  <span className="btn-inline-loading">
                    <IconBolt />
                    {t.triggerNow}
                  </span>
                )}
              </button>
            ) : null}

            {!account.sessionHealthy && account.supportsAuthShell ? (
              <button
                type="button"
                className="primary-btn compact"
                disabled={isBusy}
                title={t.reauthHint}
                onClick={() => onStartAuth(account)}
              >
                <span className="btn-inline-loading">
                  <IconKey />
                  {t.reauthRequiredBtn}
                </span>
              </button>
            ) : null}

            {account.supportsAutoWarmup ? (
              <button
                type="button"
                className="icon-btn"
                disabled={isBusy}
                aria-label={`${account.alias} ${t.probeUsageBtn}`}
                title={busyAction === "probing" ? t.probingLabel : probeTitle}
                onClick={() => onProbeUsage(account.id)}
              >
                <IconRefresh className={busyAction === "probing" ? "icon-spin" : undefined} />
              </button>
            ) : null}

            {account.sessionHealthy && account.supportsAuthShell ? (
              <button
                type="button"
                className="icon-btn"
                disabled={isBusy}
                aria-label={`${account.alias} ${t.authLoginBtn}`}
                title={t.authLoginHint}
                onClick={() => onStartAuth(account)}
              >
                <IconKey />
              </button>
            ) : null}

            <button
              type="button"
              className="icon-btn"
              disabled={isBusy}
              aria-label={`${account.alias} ${t.editBtn}`}
              title={t.editBtnHint}
              onClick={() => onEdit(account)}
            >
              <IconSliders />
            </button>
          </div>
        </div>
      </header>

      {!account.sessionHealthy ? (
        <div className="card-inline-alert danger" role="alert">
          <span>{t.sessionNeedReauth}</span>
        </div>
      ) : null}

      {account.circuitBroken ? (
        <div className="card-inline-alert danger" role="alert">
          <span>{account.circuitReason ?? "Circuit breaker active"}</span>
          <button
            type="button"
            className="pill-btn compact"
            disabled={isBusy}
            onClick={() => onResetBreaker(account.id)}
          >
            {t.resetBreakerBtn}
          </button>
        </div>
      ) : null}

      {account.autoBlockReason && !account.circuitBroken ? (
        <div className="card-inline-alert warn">{account.autoBlockReason}</div>
      ) : null}

      {account.quotaGroups.length > 0 ? (
        <div className="quota-table">
          {account.quotaGroups.map((group) => (
            <QuotaGroupRow
              key={group.groupName}
              group={group}
              accent={accent}
              locale={locale}
            />
          ))}
        </div>
      ) : fallback5h || fallbackWeekly ? (
        <div className="quota-table">
          <div className="quota-row">
            <div className="quota-row-group">
              <div className="quota-group-name">{meta.displayName}</div>
            </div>
            <QuotaBucketMeter
              label={t.remaining5hShort}
              bucket={fallback5h}
              accent={accent}
              locale={locale}
            />
            <QuotaBucketMeter
              label={t.remainingWeeklyShort}
              bucket={fallbackWeekly}
              accent={accent}
              locale={locale}
            />
          </div>
        </div>
      ) : null}

      <footer className="card-micro-foot tabular">
        <span title={fullProbe ?? undefined}>
          {t.lastProbeShort} {shortProbe ?? "--"}
        </span>
        <span aria-hidden="true">·</span>
        <span title={fullWarmup ?? undefined}>
          {t.lastWarmupShort} {shortWarmup ?? "--"}
        </span>
      </footer>
    </article>
  );
}
