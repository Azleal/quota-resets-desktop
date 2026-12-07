import { useState } from "react";
import { AccountCard } from "../components/AccountCard";
import { ProviderIcon } from "../components/ProviderIcon";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_LIST, PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView, DashboardSnapshot, ProviderId, TriggerMode } from "../types";

export interface OverviewPageProps {
  snapshot: DashboardSnapshot;
  locale: Locale;
  busyAccounts?: Record<string, "probing" | "triggering">;
  onSetGlobalMode: (mode: TriggerMode) => void;
  onTriggerNow: (accountId: string) => void;
  onProbeUsage: (accountId: string) => void;
  onStartAuth: (account: AccountView) => void;
  onEdit: (account: AccountView) => void;
  onRenameAlias: (account: AccountView, nextAlias: string) => void | Promise<void>;
  onResetBreaker: (accountId: string) => void;
  onAddAccount: (defaultVendor: ProviderId) => void;
}

const MODE_HINTS: Record<Locale, Record<TriggerMode, string>> = {
  zh: {
    auto: "自动激活：按各账号配置的时段与策略，在恢复 100% / 未开窗时自动触发",
    scheduled: "定时激活：忽略滚动余量触发，仅按各账号配置的固定时刻 HH:MM 触发",
    manual: "仅手动：暂停所有后台自动激活，仅保留余量轮询监控",
    paused: "已暂停：全局暂停所有自动触发行为",
  },
  en: {
    auto: "Auto: automatically activates accounts when full/ready inside configured schedule",
    scheduled: "Scheduled: triggers only at each account's configured fixed HH:MM times",
    manual: "Manual: disables background auto-activation while keeping quota probing active",
    paused: "Paused: globally suspends all automatic triggers",
  },
};

export function OverviewPage({
  snapshot,
  locale,
  busyAccounts = {},
  onSetGlobalMode,
  onTriggerNow,
  onProbeUsage,
  onStartAuth,
  onEdit,
  onRenameAlias,
  onResetBreaker,
  onAddAccount,
}: OverviewPageProps) {
  const [activeVendor, setActiveVendor] = useState<ProviderId>(() => {
    const firstActive = PROVIDER_META_LIST.find((m) =>
      snapshot.accounts.some((acc) => acc.providerId === m.id),
    );
    return firstActive?.id ?? PROVIDER_META_LIST[0]!.id;
  });
  const t = MESSAGES[locale];

  const activeMeta = PROVIDER_META_MAP[activeVendor];
  const visibleAccounts = snapshot.accounts.filter((a) => a.providerId === activeVendor);

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navOverview}</h1>
          <p className="hint-text">
            {locale === "zh"
              ? `CLI /usage 本地轮询每 ${snapshot.settings.probeIntervalSeconds}s 执行`
              : `Probing local official CLIs every ${snapshot.settings.probeIntervalSeconds}s`}
          </p>
        </div>
        <div className="btn-row">
          <button type="button" className="primary-btn" onClick={() => onAddAccount(activeVendor)}>
            {t.addAccountBtn}
          </button>
        </div>
      </header>

      <div className="overview-toolbar">
        <div className="vendor-tabs" role="tablist" aria-label="Vendors">
          {PROVIDER_META_LIST.map((p) => {
            const count = snapshot.accounts.filter((a) => a.providerId === p.id).length;
            const accent = snapshot.settings.theme === "light" ? p.accentLight : p.accentDark;
            const isActive = activeVendor === p.id;
            return (
              <button
                key={p.id}
                type="button"
                role="tab"
                aria-selected={isActive}
                className={`vendor-tab ${isActive ? "active" : ""}`}
                onClick={() => setActiveVendor(p.id)}
              >
                <ProviderIcon providerId={p.id} color={accent} size={15} />
                <span>{p.displayName}</span>
                <span className="vendor-tab-count tabular">{count}</span>
              </button>
            );
          })}
        </div>

        <div className="btn-row" role="group" aria-label="Global Mode">
          {(
            [
              ["auto", t.modeAuto],
              ["scheduled", t.modeScheduled],
              ["manual", t.modeManual],
              ["paused", t.modePaused],
            ] as const
          ).map(([mode, label]) => (
            <button
              key={mode}
              type="button"
              className={`pill-btn compact ${snapshot.settings.globalMode === mode ? "active" : ""}`}
              aria-pressed={snapshot.settings.globalMode === mode}
              data-tooltip={MODE_HINTS[locale][mode]}
              data-tooltip-align="right"
              onClick={() => onSetGlobalMode(mode)}
            >
              {label}
            </button>
          ))}
        </div>
      </div>

      {visibleAccounts.length === 0 ? (
        <div className="panel-card empty-state-card">
          <p className="hint-text">
            {locale === "zh"
              ? `暂无 ${activeMeta.displayName} 账号，点击右上角「${t.addAccountBtn}」添加。`
              : `No ${activeMeta.displayName} accounts configured yet. Click "${t.addAccountBtn}" to add one.`}
          </p>
        </div>
      ) : (
        <div className="accounts-stack">
          {visibleAccounts.map((acc) => (
            <AccountCard
              key={acc.id}
              account={acc}
              locale={locale}
              theme={snapshot.settings.theme}
              busyAction={busyAccounts[acc.id] ?? null}
              onTriggerNow={onTriggerNow}
              onProbeUsage={onProbeUsage}
              onStartAuth={onStartAuth}
              onEdit={onEdit}
              onRenameAlias={onRenameAlias}
              onResetBreaker={onResetBreaker}
            />
          ))}
        </div>
      )}
    </div>
  );
}
