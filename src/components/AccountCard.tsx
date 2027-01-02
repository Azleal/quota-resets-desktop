import { useRef, useState } from "react";
import { resolveLiveRemainingSeconds } from "../lib/countdown";
import { MESSAGES, formatCountdown, localizeBackendText, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView, QuotaBucketInfo, WindowStatus } from "../types";
import { IconBolt, IconKey, IconRefresh, IconSliders } from "./CardActionIcons";
import {
  QuotaBucketMeter,
  QuotaGroupRow,
  formatFullTime,
  formatPrimaryBucketLabel,
  formatShortTime,
  isBucketDepleted,
} from "./QuotaGroupRow";

export interface AccountCardProps {
  account: AccountView;
  locale: Locale;
  theme: "dark" | "light";
  nowMs?: number;
  busyAction?: "probing" | "triggering" | null;
  selectionMode?: boolean;
  selected?: boolean;
  onToggleSelect?: (accountId: string) => void;
  onResumeAccount?: (accountId: string) => void;
  onTriggerNow: (accountId: string) => void;
  onProbeUsage: (accountId: string) => void;
  onStartAuth: (account: AccountView) => void;
  onEdit: (account: AccountView) => void;
  onRenameAlias: (account: AccountView, nextAlias: string) => void | Promise<void>;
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

function resolveWindowStartedAt(account: AccountView, nowMs: number): string | null {
  if (!account.supportsAutoWarmup || account.windowDurationMinutes <= 0) {
    return null;
  }
  const nowCeiling = nowMs + 60_000;
  const startedTimes = account.quotaGroups
    .map((g) => {
      const b = g.fiveHour;
      if (!b || b.unstarted || !b.resetAt) return Number.NaN;
      const resetMs = Date.parse(b.resetAt);
      const mins = b.windowDurationMinutes ?? account.windowDurationMinutes;
      if (!Number.isFinite(resetMs) || mins <= 0) return Number.NaN;
      const startedMs = resetMs - mins * 60_000;
      return startedMs <= nowCeiling ? startedMs : Number.NaN;
    })
    .filter((ms) => Number.isFinite(ms));
  if (startedTimes.length > 0) {
    return new Date(Math.min(...startedTimes)).toISOString();
  }
  if (!account.exhausted && account.nextResetAt) {
    const allUnstarted =
      account.quotaGroups.length > 0 &&
      account.quotaGroups.every((g) => !g.fiveHour || g.fiveHour.unstarted);
    if (!allUnstarted) {
      const resetMs = Date.parse(account.nextResetAt);
      const startedMs = Number.isFinite(resetMs)
        ? resetMs - account.windowDurationMinutes * 60_000
        : Number.NaN;
      if (Number.isFinite(startedMs) && startedMs <= nowCeiling) {
        return new Date(startedMs).toISOString();
      }
    }
  }
  if (account.lastWarmupAt) {
    return account.lastWarmupAt;
  }
  if (account.windowStartedAt) {
    const ms = Date.parse(account.windowStartedAt);
    if (Number.isFinite(ms) && ms <= nowCeiling) {
      return account.windowStartedAt;
    }
  }
  return null;
}

export function AccountCard({
  account,
  locale,
  theme,
  nowMs = Date.now(),
  busyAction = null,
  selectionMode = false,
  selected = false,
  onToggleSelect,
  onResumeAccount,
  onTriggerNow,
  onProbeUsage,
  onStartAuth,
  onEdit,
  onRenameAlias,
  onResetBreaker,
}: AccountCardProps) {
  const t = MESSAGES[locale];
  const meta = PROVIDER_META_MAP[account.providerId];
  const accent = theme === "light" ? meta.accentLight : meta.accentDark;
  const glowColor = account.providerId === "codex" ? "#10b981" : accent;
  const isBusy = busyAction !== null;
  const [editingAlias, setEditingAlias] = useState(false);
  const [aliasDraft, setAliasDraft] = useState(account.alias);
  const cancelRenameRef = useRef(false);

  function startAliasEdit() {
    if (isBusy) return;
    cancelRenameRef.current = false;
    setAliasDraft(account.alias);
    setEditingAlias(true);
  }

  function commitAliasEdit() {
    if (cancelRenameRef.current) {
      cancelRenameRef.current = false;
      return;
    }
    const trimmed = aliasDraft.trim();
    setEditingAlias(false);
    if (trimmed && trimmed !== account.alias) {
      void onRenameAlias(account, trimmed);
    }
  }

  const windowStartIso = resolveWindowStartedAt(account, nowMs);
  const shortProbe = formatShortTime(account.lastProbeAt, locale, false);
  const fullProbe = formatFullTime(account.lastProbeAt, locale);
  const shortWarmup = formatShortTime(windowStartIso, locale, false);
  const fullWarmup = formatFullTime(windowStartIso, locale);
  const nextResetMs = account.nextResetAt ? Date.parse(account.nextResetAt) : Number.NaN;
  const fullReset =
    account.status !== "ready_idle" && Number.isFinite(nextResetMs) && nextResetMs > nowMs
      ? formatFullTime(account.nextResetAt, locale)
      : null;

  const wsLeaf = account.workspaceDir?.split(/[/\\]/).filter(Boolean).pop();
  const profileHint = [
    account.isolationEnvVar,
    account.workspaceDir ?? account.isolationDir,
  ]
    .filter(Boolean)
    .join(": ");

  const liveRemaining = resolveLiveRemainingSeconds(account, nowMs);
  const countdownLabel = account.supportsAutoWarmup
    ? formatCountdown(liveRemaining)
    : t.fixedWeeklyBadge;
  const showCountdownInBadge =
    account.supportsAutoWarmup &&
    account.status !== "ready_idle" &&
    liveRemaining !== null &&
    liveRemaining > 0 &&
    countdownLabel !== "--";
  const statusText = showCountdownInBadge
    ? `${t[STATUS_MSG_KEY[account.status]]} · ${countdownLabel}`
    : t[STATUS_MSG_KEY[account.status]];

  const localizedTier = localizeBackendText(account.planTier, locale);
  const localizedCircuitReason = localizeBackendText(account.circuitReason, locale);
  const localizedBlockReason = localizeBackendText(account.autoBlockReason, locale);

  const fallback5h = makeFallbackBucket("fallback-5h", "5h", account.remainingPercent);
  const fallbackWeekly = makeFallbackBucket("fallback-wk", "weekly", account.weeklyRemainingPercent);

  const probeTitle = shortProbe
    ? `${t.probeUsageHint} (${t.lastProbeShort}: ${fullProbe ?? shortProbe})`
    : t.probeUsageHint;
  const triggerTitle = shortWarmup
    ? `${t.triggerNowHint} (${t.lastWarmupShort}: ${fullWarmup ?? shortWarmup})`
    : t.triggerNowHint;

  const isPaused = account.triggerMode === "paused";
  const backoffStates = account.backoffStates ?? [];
  const brokenScopes = backoffStates.filter((b) => b.circuitBroken);
  const retryingScopes = backoffStates.filter((b) => !b.circuitBroken && b.consecutiveFailures > 0);
  const showWarnAlert =
    Boolean(account.autoBlockReason) &&
    !account.circuitBroken &&
    !isPaused &&
    account.template !== "notify_only";

  function formatScopeLabel(scopeKey: string): string | null {
    if (scopeKey === "__account__") return null;
    const matched = account.quotaGroups.find(
      (g) => g.groupName.toLowerCase().replace(/[^a-z0-9]/g, "-").replace(/^-+|-+$/g, "") === scopeKey,
    );
    return matched?.groupName ?? scopeKey;
  }

  function formatRetryCountdown(iso: string | null): string | null {
    if (!iso) return null;
    const ms = Date.parse(iso);
    if (!Number.isFinite(ms)) return null;
    const diffSec = Math.max(0, Math.floor((ms - nowMs) / 1000));
    return formatCountdown(diffSec);
  }

  const primaryHalfOpenEta = brokenScopes
    .map((b) => formatRetryCountdown(b.nextRetryAt))
    .find((v): v is string => Boolean(v));

  return (
    <article
      className={`account-card ${selectionMode ? "selectable" : ""} ${selected ? "selected" : ""}`}
      style={{
        ["--card-accent" as string]: accent,
        ["--card-glow" as string]: glowColor,
      }}
      role={selectionMode ? "checkbox" : undefined}
      aria-checked={selectionMode ? selected : undefined}
      tabIndex={selectionMode ? 0 : undefined}
      onClick={
        selectionMode && onToggleSelect
          ? (e) => {
              e.stopPropagation();
              onToggleSelect(account.id);
            }
          : undefined
      }
      onKeyDown={
        selectionMode && onToggleSelect
          ? (e) => {
              if (e.key === " " || e.key === "Enter") {
                e.preventDefault();
                onToggleSelect(account.id);
              }
            }
          : undefined
      }
    >
      <span className="card-glow" aria-hidden="true" />
      <header className="card-head">
        <div className="card-identity">
          {selectionMode ? (
            <span
              className={`card-select-pill ${selected ? "checked" : ""}`}
              aria-hidden="true"
            >
              {selected ? "✓" : ""}
            </span>
          ) : null}
          {editingAlias && !selectionMode ? (
            <input
              type="text"
              className="inline-alias-input"
              aria-label={t.doubleClickRenameHint}
              value={aliasDraft}
              autoFocus
              maxLength={24}
              onChange={(e) => setAliasDraft(e.target.value)}
              onBlur={commitAliasEdit}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  commitAliasEdit();
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  cancelRenameRef.current = true;
                  setAliasDraft(account.alias);
                  setEditingAlias(false);
                }
              }}
            />
          ) : (
            <span
              className={`card-name ${selectionMode ? "" : "card-name-editable"}`}
              data-tooltip={selectionMode ? undefined : t.doubleClickRenameHint}
              data-tooltip-pos="bottom"
              onDoubleClick={selectionMode ? undefined : startAliasEdit}
            >
              {account.alias}
            </span>
          )}
          {localizedTier ? (
            <span className="tier-badge">{localizedTier}</span>
          ) : (
            <span
              className="tier-badge pending"
              data-tooltip={t.tierPendingHint}
              data-tooltip-pos="bottom"
            >
              {t.tierPending}
            </span>
          )}
          <span
            className="identity-inline tabular"
            data-tooltip={profileHint || undefined}
            data-tooltip-pos="bottom"
          >
            <span className="ellipsis-line">
              {account.accountEmail ?? t.emailPending}
              {" · "}
              {wsLeaf ?? t.isolationDefault}
            </span>
          </span>
        </div>

        <div className="card-head-right">
          {account.triggerMode === "paused" ? (
            <span className="status-pill status-paused">{t.statusPausedBadge}</span>
          ) : null}
          <span
            className={`status-pill status-${account.status} tabular`}
            data-tooltip={fullReset ? `${t.resetsPrefix}: ${fullReset}` : undefined}
            data-tooltip-pos="bottom"
          >
            {statusText}
          </span>

          {!selectionMode ? (
            <div className="card-actions-inline">
              {isPaused && onResumeAccount ? (
                <button
                  type="button"
                  className="primary-btn compact"
                  disabled={isBusy}
                  onClick={() => onResumeAccount(account.id)}
                >
                  {t.resumeSelectedBtn}
                </button>
              ) : account.supportsAutoWarmup &&
                account.sessionHealthy &&
                !account.circuitBroken &&
                account.autoBlockReason !== null ? (
                <button
                  type="button"
                  className="primary-btn compact"
                  disabled={isBusy}
                  data-tooltip={triggerTitle}
                  data-tooltip-align="right"
                  data-tooltip-pos="bottom"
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
                  data-tooltip={t.reauthHint}
                  data-tooltip-align="right"
                  data-tooltip-pos="bottom"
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
                  data-tooltip={busyAction === "probing" ? t.probingLabel : probeTitle}
                  data-tooltip-align="right"
                  data-tooltip-pos="bottom"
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
                  data-tooltip={t.authLoginHint}
                  data-tooltip-align="right"
                  data-tooltip-pos="bottom"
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
                data-tooltip={t.editBtnHint}
                data-tooltip-align="right"
                data-tooltip-pos="bottom"
                onClick={() => onEdit(account)}
              >
                <IconSliders />
              </button>
            </div>
          ) : null}
        </div>
      </header>

      {!account.sessionHealthy ? (
        <div className="card-inline-alert danger" role="alert">
          <span>{t.sessionNeedReauth}</span>
        </div>
      ) : null}

      {account.circuitBroken ? (
        <div className="card-inline-alert danger" role="alert">
          <span>
            {localizedCircuitReason ?? t.defaultCircuitReason}
            {primaryHalfOpenEta ? ` · ${t.nextHalfOpenPrefix} ${primaryHalfOpenEta}` : ""}
          </span>
          <button
            type="button"
            className="pill-btn compact"
            disabled={isBusy}
            onClick={() => onResetBreaker(account.id)}
          >
            {t.resetBreakerBtn}
          </button>
        </div>
      ) : brokenScopes.length > 0 ? (
        <div className="card-inline-alert danger" role="alert">
          <span>
            {brokenScopes
              .map((b) => {
                const label = formatScopeLabel(b.scopeKey);
                const eta = formatRetryCountdown(b.nextRetryAt);
                const prefix = label ? `[${label}] ` : "";
                return `${prefix}${t.defaultCircuitReason}${eta ? ` · ${t.nextHalfOpenPrefix} ${eta}` : ""}`;
              })
              .join(" | ")}
          </span>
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

      {retryingScopes.length > 0 && !account.circuitBroken ? (
        <div className="card-inline-alert warn">
          {retryingScopes
            .map((b) => {
              const label = formatScopeLabel(b.scopeKey);
              const eta = formatRetryCountdown(b.nextRetryAt);
              const prefix = label ? `[${label}] ` : "";
              return `${prefix}${t.retryBackoffPrefix} (${b.consecutiveFailures}/${b.maxRetries})${eta ? ` · ${eta}` : ""}`;
            })
            .join(" | ")}
        </div>
      ) : null}

      {showWarnAlert && localizedBlockReason ? (
        <div className="card-inline-alert warn">{localizedBlockReason}</div>
      ) : null}

      {account.quotaGroups.length > 0 ? (
        <div className="quota-table">
          {account.quotaGroups.map((group) => (
            <QuotaGroupRow
              key={group.groupName}
              group={group}
              accent={accent}
              locale={locale}
              nowMs={nowMs}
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
              label={formatPrimaryBucketLabel(fallback5h, t.remaining5hShort, locale)}
              bucket={fallback5h}
              forceDanger={isBucketDepleted(fallbackWeekly, true)}
              weeklyDepletedHint={isBucketDepleted(fallbackWeekly, true) && !fallback5h}
              accent={accent}
              locale={locale}
              nowMs={nowMs}
            />
            <QuotaBucketMeter
              label={t.remainingWeeklyShort}
              bucket={fallbackWeekly}
              isWeekly
              accent={accent}
              locale={locale}
              nowMs={nowMs}
            />
          </div>
        </div>
      ) : null}

      <footer className="card-micro-foot tabular">
        <span
          style={
            (account.consecutiveProbeFailures ?? 0) > 0
              ? { color: "var(--warn)" }
              : undefined
          }
          data-tooltip={
            (account.consecutiveProbeFailures ?? 0) > 0
              ? `${t.probeFailPrefix} ${account.consecutiveProbeFailures}×${account.lastProbeError ? `: ${account.lastProbeError}` : ""}${fullProbe ? ` (${fullProbe})` : ""}`
              : (fullProbe ?? undefined)
          }
        >
          {t.lastProbeShort} {shortProbe ?? "--"}
          {(account.consecutiveProbeFailures ?? 0) > 0
            ? ` · ${account.consecutiveProbeFailures}×!`
            : ""}
        </span>
        <span aria-hidden="true">·</span>
        <span
          data-tooltip={
            fullWarmup
              ? `${locale === "zh" ? "窗口开始时间" : "Window started"}: ${fullWarmup}`
              : undefined
          }
        >
          {t.lastWarmupShort} {shortWarmup ?? "--"}
        </span>
      </footer>
    </article>
  );
}
