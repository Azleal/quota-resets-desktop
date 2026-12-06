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
  const lastProbeText = formatShortTime(account.lastProbeAt, locale);
  const lastWarmupText = formatShortTime(account.lastWarmupAt, locale);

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

      <div className="account-meta-strip">
        <div className="meta-kv">
          <span className="meta-k">{t.accountEmailLabel}</span>
          <span className="meta-v tabular">
            {account.accountEmail ??
              (locale === "zh"
                ? account.providerId === "agy"
                  ? "AGY CLI 未返回邮箱（可在编辑策略中标注）"
                  : "探测/登录后自动显示"
                : "Not reported by CLI")}
          </span>
        </div>
        <div className="meta-kv">
          <span className="meta-k">{locale === "zh" ? "订阅档位" : "Plan Tier"}</span>
          <span className="meta-v tabular">
            {account.planTier ??
              (locale === "zh" ? "可在编辑策略中标注" : "Unset")}
          </span>
        </div>
        {account.workspaceDir ? (
          <div className="meta-kv">
            <span className="meta-k">{t.workspaceLabel}</span>
            <span className="meta-v tabular">{account.workspaceDir}</span>
          </div>
        ) : null}
        <div className="meta-kv">
          <span className="meta-k">{locale === "zh" ? "最近探测" : "Last Probe"}</span>
          <span className="meta-v tabular">{lastProbeText ?? "--"}</span>
        </div>
        <div className="meta-kv">
          <span className="meta-k">{locale === "zh" ? "最近激活" : "Last Warmup"}</span>
          <span className="meta-v tabular">{lastWarmupText ?? "--"}</span>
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
            const p5Countdown = p5 ? formatFutureCountdown(p5.resetAt) : null;
            const p5ResetTime = p5 ? formatShortTime(p5.resetAt, locale) : null;
            const pwCountdown = pw ? formatFutureCountdown(pw.resetAt) : null;
            const pwResetTime = pw ? formatShortTime(pw.resetAt, locale) : null;
            const modelList = group.modelsSummary
              ? group.modelsSummary
                  .split(",")
                  .map((m) => m.trim())
                  .filter(Boolean)
              : [];

            return (
              <div key={group.groupName} className="quota-group-block">
                <div className="quota-group-header">
                  <div className="quota-group-name">{group.groupName}</div>
                  {modelList.length > 0 ? (
                    <div className="model-tags-row">
                      {modelList.map((modelName) => (
                        <span key={modelName} className="model-tag">
                          {modelName}
                        </span>
                      ))}
                    </div>
                  ) : null}
                </div>

                <div className="quota-buckets-grid">
                  <div className="quota-bucket-card">
                    <div className="quota-bucket-top">
                      <span className="stat-label">{t.remaining5hLabel}</span>
                      {p5 ? (
                        <strong className="tabular">{p5.remainingPercent.toFixed(1)}%</strong>
                      ) : (
                        <span className="hint-text">--</span>
                      )}
                    </div>
                    {p5 ? (
                      <>
                        <div className="quota-meter-track" aria-hidden="true">
                          <div
                            className="quota-meter-fill"
                            style={{
                              width: `${Math.max(0, Math.min(100, p5.remainingPercent))}%`,
                              background: accent,
                            }}
                          />
                        </div>
                        <div className="quota-bucket-sub tabular">
                          {p5.unstarted ? (
                            <span className="unstarted-badge">{t.unstartedWindow}</span>
                          ) : (
                            <span>
                              {p5Countdown ? `${p5Countdown} · ` : ""}
                              {p5ResetTime ? `${locale === "zh" ? "重置" : "Resets"} ${p5ResetTime}` : ""}
                            </span>
                          )}
                        </div>
                      </>
                    ) : null}
                  </div>

                  <div className="quota-bucket-card">
                    <div className="quota-bucket-top">
                      <span className="stat-label">{t.remainingWeeklyLabel}</span>
                      {pw ? (
                        <strong className="tabular">{pw.remainingPercent.toFixed(1)}%</strong>
                      ) : (
                        <span className="hint-text">--</span>
                      )}
                    </div>
                    {pw ? (
                      <>
                        <div className="quota-meter-track" aria-hidden="true">
                          <div
                            className="quota-meter-fill"
                            style={{
                              width: `${Math.max(0, Math.min(100, pw.remainingPercent))}%`,
                              background: accent,
                            }}
                          />
                        </div>
                        <div className="quota-bucket-sub tabular">
                          {pwCountdown ? `${pwCountdown} · ` : ""}
                          {pwResetTime ? `${locale === "zh" ? "重置" : "Resets"} ${pwResetTime}` : ""}
                        </div>
                      </>
                    ) : null}
                  </div>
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
