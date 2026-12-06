import { useState } from "react";
import { AccountCard } from "../components/AccountCard";
import { ProviderIcon } from "../components/ProviderIcon";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_LIST } from "../lib/providers";
import type { AccountView, DashboardSnapshot, ProviderId, TriggerMode } from "../types";

export interface OverviewPageProps {
  snapshot: DashboardSnapshot;
  locale: Locale;
  onSetGlobalMode: (mode: TriggerMode) => void;
  onTriggerNow: (accountId: string) => void;
  onProbeUsage: (accountId: string) => void;
  onStartAuth: (account: AccountView) => void;
  onCalibrate: (account: AccountView) => void;
  onEdit: (account: AccountView) => void;
  onResetBreaker: (accountId: string) => void;
  onOpenDetailUrl: (url: string) => void;
  onAddAccount: () => void;
}

export function OverviewPage({
  snapshot,
  locale,
  onSetGlobalMode,
  onTriggerNow,
  onProbeUsage,
  onStartAuth,
  onCalibrate,
  onEdit,
  onResetBreaker,
  onOpenDetailUrl,
  onAddAccount,
}: OverviewPageProps) {
  const [filterVendor, setFilterVendor] = useState<ProviderId | "all">("all");
  const t = MESSAGES[locale];

  const visibleAccounts = snapshot.accounts.filter((a) =>
    filterVendor === "all" ? true : a.providerId === filterVendor,
  );
  const pulseMap = new Map(snapshot.pulses.map((p) => [p.providerId, p]));

  const vendorGroups = PROVIDER_META_LIST.map((meta) => ({
    meta,
    items: visibleAccounts.filter((acc) => acc.providerId === meta.id),
  })).filter((g) => g.items.length > 0);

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
          <button type="button" className="primary-btn" onClick={onAddAccount}>
            {t.addAccountBtn}
          </button>
        </div>
      </header>

      <div className="control-strip">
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
              className={`pill-btn ${snapshot.settings.globalMode === mode ? "active" : ""}`}
              aria-pressed={snapshot.settings.globalMode === mode}
              onClick={() => onSetGlobalMode(mode)}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="btn-row" role="group" aria-label="Vendor Filter">
          <button
            type="button"
            className={`pill-btn ${filterVendor === "all" ? "active" : ""}`}
            onClick={() => setFilterVendor("all")}
          >
            {t.allProviders}
          </button>
          {PROVIDER_META_LIST.map((p) => (
            <button
              key={p.id}
              type="button"
              className={`pill-btn ${filterVendor === p.id ? "active" : ""}`}
              onClick={() => setFilterVendor(p.id)}
            >
              {p.displayName}
            </button>
          ))}
        </div>
      </div>

      {vendorGroups.length === 0 ? (
        <div className="panel-card empty-state-card">
          <p className="hint-text">{t.emptyAccountsHint}</p>
        </div>
      ) : (
        <div className="vendor-sections">
          {vendorGroups.map(({ meta, items }) => {
            const accent = snapshot.settings.theme === "light" ? meta.accentLight : meta.accentDark;
            return (
              <section key={meta.id} className="vendor-section" aria-label={meta.displayName}>
                <header className="vendor-section-head">
                  <div className="vendor-section-title">
                    <ProviderIcon providerId={meta.id} color={accent} size={18} />
                    <h2>{meta.displayName}</h2>
                    <span className="status-pill tabular">{items.length}</span>
                  </div>
                </header>

                <div className="accounts-stack">
                  {items.map((acc) => (
                    <AccountCard
                      key={acc.id}
                      account={acc}
                      pulse={pulseMap.get(acc.providerId)}
                      locale={locale}
                      theme={snapshot.settings.theme}
                      onTriggerNow={onTriggerNow}
                      onProbeUsage={onProbeUsage}
                      onStartAuth={onStartAuth}
                      onCalibrate={onCalibrate}
                      onEdit={onEdit}
                      onResetBreaker={onResetBreaker}
                      onOpenDetailUrl={onOpenDetailUrl}
                    />
                  ))}
                </div>
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}
