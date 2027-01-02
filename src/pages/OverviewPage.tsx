import { useState } from "react";
import { AccountCard } from "../components/AccountCard";
import { AccountReorderList } from "../components/AccountReorderList";
import { ProviderIcon } from "../components/ProviderIcon";
import { useNowTick } from "../lib/countdown";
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
  onSetAccountsPaused: (accountIds: string[], paused: boolean) => Promise<void>;
  onReorderAccounts: (orderedAccountIds: string[]) => Promise<void>;
}

function mergeCategoryOrder(
  allAccounts: AccountView[],
  activeVendor: ProviderId,
  orderedVendorIds: string[],
): string[] {
  const vendorQueue = [...orderedVendorIds];
  return allAccounts.map((acc) => {
    if (acc.providerId !== activeVendor) return acc.id;
    return vendorQueue.shift() ?? acc.id;
  });
}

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
  onSetAccountsPaused,
  onReorderAccounts,
}: OverviewPageProps) {
  const [activeVendor, setActiveVendor] = useState<ProviderId | "all" | "attention">(() => {
    const firstActive = PROVIDER_META_LIST.find((m) =>
      snapshot.accounts.some((acc) => acc.providerId === m.id),
    );
    return firstActive?.id ?? PROVIDER_META_LIST[0]!.id;
  });
  const [isSelecting, setIsSelecting] = useState(false);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [isReordering, setIsReordering] = useState(false);
  const [draftOrderIds, setDraftOrderIds] = useState<string[]>([]);
  const [busyBatch, setBusyBatch] = useState(false);
  const t = MESSAGES[locale];

  const isAggregateTab = activeVendor === "all" || activeVendor === "attention";
  const addDefaultVendor: ProviderId = isAggregateTab
    ? PROVIDER_META_LIST[0]!.id
    : activeVendor;
  const activeMeta = isAggregateTab ? null : PROVIDER_META_MAP[activeVendor];
  const attentionAccounts = snapshot.accounts.filter(
    (a) => a.circuitBroken || !a.sessionHealthy,
  );
  const visibleAccounts =
    activeVendor === "all"
      ? snapshot.accounts
      : activeVendor === "attention"
        ? attentionAccounts
        : snapshot.accounts.filter((a) => a.providerId === activeVendor);
  const nowMs = useNowTick(visibleAccounts.length > 0 && !isReordering);
  const visibleIdSet = new Set(visibleAccounts.map((a) => a.id));
  const selectedVisibleIds = selectedIds.filter((id) => visibleIdSet.has(id));
  const allVisibleSelected =
    visibleAccounts.length > 0 && selectedVisibleIds.length === visibleAccounts.length;
  const isGlobalPaused = snapshot.settings.globalMode === "paused";

  const reorderAccounts = isReordering
    ? draftOrderIds
        .map((id) => visibleAccounts.find((a) => a.id === id))
        .filter((a): a is AccountView => Boolean(a))
        .concat(visibleAccounts.filter((a) => !draftOrderIds.includes(a.id)))
    : visibleAccounts;

  function switchVendor(nextVendor: ProviderId | "all" | "attention") {
    setActiveVendor(nextVendor);
    setSelectedIds([]);
    setIsSelecting(false);
    setIsReordering(false);
  }

  function toggleSelect(accountId: string) {
    setSelectedIds((prev) =>
      prev.includes(accountId) ? prev.filter((id) => id !== accountId) : [...prev, accountId],
    );
  }

  function toggleSelectAllInCategory() {
    if (allVisibleSelected) {
      setSelectedIds([]);
    } else {
      setSelectedIds(visibleAccounts.map((a) => a.id));
    }
  }

  async function runBatchPause(paused: boolean) {
    if (selectedVisibleIds.length === 0) return;
    setBusyBatch(true);
    try {
      await onSetAccountsPaused(selectedVisibleIds, paused);
      setSelectedIds([]);
      setIsSelecting(false);
    } finally {
      setBusyBatch(false);
    }
  }

  async function saveReorder() {
    if (isAggregateTab) return;
    setBusyBatch(true);
    try {
      const merged = mergeCategoryOrder(
        snapshot.accounts,
        activeVendor,
        reorderAccounts.map((a) => a.id),
      );
      await onReorderAccounts(merged);
      setIsReordering(false);
    } finally {
      setBusyBatch(false);
    }
  }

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
          <button
            type="button"
            className={`pill-btn ${isGlobalPaused ? "danger active" : ""}`}
            aria-pressed={isGlobalPaused}
            data-tooltip={
              isGlobalPaused
                ? locale === "zh"
                  ? "全局自动激活已暂停，点击恢复全局自动运行"
                  : "Global auto-activation paused — click to resume"
                : locale === "zh"
                  ? "全局自动化运行中，点击可一键全局暂停所有自动触发"
                  : "Global automation active — click to pause all"
            }
            data-tooltip-align="right"
            data-tooltip-pos="bottom"
            onClick={() => onSetGlobalMode(isGlobalPaused ? "auto" : "paused")}
          >
            {isGlobalPaused
              ? locale === "zh"
                ? "全局已暂停（点击恢复）"
                : "Global Paused (Resume)"
              : locale === "zh"
                ? "全局运行中"
                : "Global Active"}
          </button>
          <button type="button" className="primary-btn" onClick={() => onAddAccount(addDefaultVendor)}>
            {t.addAccountBtn}
          </button>
        </div>
      </header>

      <div className="overview-toolbar">
        <div className="vendor-tabs" role="tablist" aria-label={t.vendorsTablistLabel}>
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
                onClick={() => switchVendor(p.id)}
              >
                <ProviderIcon providerId={p.id} color={accent} size={15} />
                <span>{p.displayName}</span>
                <span className="vendor-tab-count tabular">{count}</span>
              </button>
            );
          })}
          {snapshot.accounts.length > 0 ? (
            <button
              type="button"
              role="tab"
              aria-selected={activeVendor === "all"}
              className={`vendor-tab ${activeVendor === "all" ? "active" : ""}`}
              onClick={() => switchVendor("all")}
            >
              <span>{t.allProviders}</span>
              <span className="vendor-tab-count tabular">{snapshot.accounts.length}</span>
            </button>
          ) : null}
          {attentionAccounts.length > 0 ? (
            <button
              type="button"
              role="tab"
              aria-selected={activeVendor === "attention"}
              className={`vendor-tab ${activeVendor === "attention" ? "active" : ""}`}
              onClick={() => switchVendor("attention")}
            >
              <span className="update-red-dot" aria-hidden="true" />
              <span>{locale === "zh" ? "需关注" : "Attention"}</span>
              <span className="vendor-tab-count tabular">{attentionAccounts.length}</span>
            </button>
          ) : null}
        </div>

        {visibleAccounts.length > 0 && !isSelecting && !isReordering ? (
          <div className="btn-row">
            <button
              type="button"
              className="pill-btn compact"
              onClick={() => {
                setSelectedIds([]);
                setIsSelecting(true);
              }}
            >
              {t.batchManageBtn}
            </button>
            <button
              type="button"
              className="pill-btn compact"
              disabled={isAggregateTab || visibleAccounts.length < 2}
              onClick={() => {
                setDraftOrderIds(visibleAccounts.map((a) => a.id));
                setIsReordering(true);
              }}
            >
              {t.reorderBtn}
            </button>
          </div>
        ) : null}
      </div>

      {visibleAccounts.length > 0 && isSelecting ? (
        <div className="category-action-bar">
          <div className="btn-row">
            <button
              type="button"
              className={`pill-btn compact ${allVisibleSelected ? "active" : ""}`}
              onClick={toggleSelectAllInCategory}
            >
              {allVisibleSelected
                ? locale === "zh"
                  ? "取消全选"
                  : "Deselect All"
                : t.selectAllInCategory}
            </button>
            <span className="hint-text">
              {selectedVisibleIds.length > 0
                ? locale === "zh"
                  ? `已选 ${selectedVisibleIds.length} 个 · 点击卡片可切换选中`
                  : `${selectedVisibleIds.length} selected · click any item to toggle`
                : locale === "zh"
                  ? "点击下方任意账号卡片即可选中"
                  : "Click any account item below to select"}
            </span>
          </div>

          <div className="btn-row">
            <button
              type="button"
              className="pill-btn compact"
              disabled={selectedVisibleIds.length === 0 || busyBatch}
              onClick={() => void runBatchPause(true)}
            >
              {t.pauseSelectedBtn}
            </button>
            <button
              type="button"
              className="pill-btn compact"
              disabled={selectedVisibleIds.length === 0 || busyBatch}
              onClick={() => void runBatchPause(false)}
            >
              {t.resumeSelectedBtn}
            </button>
            <button
              type="button"
              className="primary-btn compact"
              disabled={busyBatch}
              onClick={() => {
                setSelectedIds([]);
                setIsSelecting(false);
              }}
            >
              {t.exitSelectBtn}
            </button>
          </div>
        </div>
      ) : null}

      {visibleAccounts.length > 0 && isReordering ? (
        <div className="category-action-bar">
          <span className="hint-text">{t.reorderHint}</span>
          <div className="btn-row">
            <button
              type="button"
              className="pill-btn compact"
              disabled={busyBatch}
              onClick={() => setIsReordering(false)}
            >
              {t.cancelBtn}
            </button>
            <button
              type="button"
              className="primary-btn compact"
              disabled={busyBatch}
              onClick={() => void saveReorder()}
            >
              {t.reorderDoneBtn}
            </button>
          </div>
        </div>
      ) : null}

      <div className="page-scroll-body">
        {visibleAccounts.length === 0 ? (
          <div className="panel-card empty-state-card">
            <p className="hint-text">
              {activeVendor === "attention"
                ? locale === "zh"
                  ? "当前没有需要关注的异常或待授权账号。"
                  : "All accounts look healthy right now."
                : locale === "zh"
                  ? `暂无 ${activeMeta?.displayName ?? t.allProviders} 账号，点击右上角「${t.addAccountBtn}」添加。`
                  : `No ${activeMeta?.displayName ?? t.allProviders} accounts configured yet. Click "${t.addAccountBtn}" to add one.`}
            </p>
          </div>
        ) : isReordering ? (
          <AccountReorderList
            accounts={reorderAccounts}
            locale={locale}
            theme={snapshot.settings.theme}
            onChangeOrder={setDraftOrderIds}
          />
        ) : (
          <div className="accounts-stack">
            {visibleAccounts.map((acc) => (
              <AccountCard
                key={acc.id}
                account={acc}
                locale={locale}
                theme={snapshot.settings.theme}
                nowMs={nowMs}
                busyAction={busyAccounts[acc.id] ?? null}
                selectionMode={isSelecting}
                selected={selectedVisibleIds.includes(acc.id)}
                onToggleSelect={toggleSelect}
                onResumeAccount={(id) => void onSetAccountsPaused([id], false)}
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
    </div>
  );
}
