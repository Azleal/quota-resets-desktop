import { useEffect, useState } from "react";
import { ProviderIcon } from "../components/ProviderIcon";
import { TemplateModal, type TemplateModalMode } from "../components/TemplateModal";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import { formatRuleSummary, resolveTemplateDisplayName } from "../lib/templateUtils";
import type { AccountView, StrategyTemplateRecord } from "../types";

export interface TemplatesPageProps {
  templates: StrategyTemplateRecord[];
  accounts: AccountView[];
  locale: Locale;
  onSaveTemplate: (tpl: StrategyTemplateRecord, syncAccounts: boolean) => Promise<void>;
  onDeleteTemplate: (templateId: string) => Promise<void>;
  onResetTemplate: (templateId: string, syncAccounts: boolean) => Promise<void>;
}

function formatTriggerModeLabel(tpl: StrategyTemplateRecord, locale: Locale): string {
  const isZh = locale === "zh";
  if (tpl.baseTemplate === "notify_only" || tpl.triggerMode === "manual") {
    return isZh ? "仅通知不发消息" : "Notify Only";
  }
  if (tpl.baseTemplate === "scheduled_times" || tpl.triggerMode === "scheduled") {
    return isZh ? "每日固定时刻触发" : "Fixed Daily Times";
  }
  return isZh ? "自动滚动激活" : "Auto Rolling";
}

export function TemplatesPage({
  templates,
  accounts,
  locale,
  onSaveTemplate,
  onDeleteTemplate,
  onResetTemplate,
}: TemplatesPageProps) {
  const t = MESSAGES[locale];
  const [modalTarget, setModalTarget] = useState<{
    tpl: StrategyTemplateRecord | null;
    mode: TemplateModalMode;
    key: number;
  } | null>(null);
  const [detailTarget, setDetailTarget] = useState<StrategyTemplateRecord | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!detailTarget) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setDetailTarget(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [detailTarget]);

  function getBoundAccounts(templateId: string): AccountView[] {
    return accounts.filter((a) => a.templateId === templateId);
  }

  async function handleDelete(tpl: StrategyTemplateRecord) {
    setError(null);
    try {
      await onDeleteTemplate(tpl.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleReset(tpl: StrategyTemplateRecord, syncAccounts = true) {
    setError(null);
    try {
      await onResetTemplate(tpl.id, syncAccounts);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  const detailBound = detailTarget ? getBoundAccounts(detailTarget.id) : [];

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <div className="page-title-with-tip">
            <h1>{t.navTemplates}</h1>
            <button
              type="button"
              className="info-tip-btn"
              aria-label={t.templatesScheduleScopeTip}
              data-tooltip={t.templatesScheduleScopeTip}
              data-tooltip-pos="bottom"
            >
              ?
            </button>
          </div>
          <p className="hint-text">
            {locale === "zh"
              ? "一行一条管理内置与自定义策略模板；支持直接编辑内置模板时段及查看每个模板的详情与绑定账号。"
              : "Manage built-in and custom templates one per row. Built-in schedules are editable and every template shows linked accounts in Details."}
          </p>
        </div>
        <button
          type="button"
          className="primary-btn"
          onClick={() => setModalTarget({ tpl: null, mode: "create", key: Date.now() })}
        >
          {locale === "zh" ? "+ 新建模板" : "+ New Template"}
        </button>
      </header>

      {error ? (
        <div className="error-box" role="alert">
          {error}
        </div>
      ) : null}

      <div className="templates-grid">
        {templates.map((tpl, index) => {
          const bound = getBoundAccounts(tpl.id).length;
          const tooltipPos = index === 0 ? "bottom" : undefined;
          return (
            <article key={tpl.id} className="panel-card template-card">
              <div className="template-main">
                <div className="template-title-row">
                  <strong>{resolveTemplateDisplayName(tpl.id, templates, locale)}</strong>
                  <span className={`tier-badge ${tpl.builtin ? "pending" : ""}`}>
                    {tpl.builtin
                      ? locale === "zh"
                        ? "内置"
                        : "Built-in"
                      : locale === "zh"
                        ? "自定义"
                        : "Custom"}
                  </span>
                </div>
                <p className="hint-text template-summary">{formatRuleSummary(tpl, locale)}</p>
              </div>

              <div className="template-right">
                <span className="status-pill tabular">
                  {locale === "zh" ? `${bound} 个账号` : `${bound} linked`}
                </span>
                <div className="btn-row no-wrap">
                  <button
                    type="button"
                    className="pill-btn compact"
                    onClick={() => setDetailTarget(tpl)}
                  >
                    {locale === "zh" ? "详情" : "Details"}
                  </button>
                  <button
                    type="button"
                    className="pill-btn compact"
                    onClick={() => setModalTarget({ tpl, mode: "edit", key: Date.now() })}
                  >
                    {locale === "zh" ? "编辑" : "Edit"}
                  </button>
                  <button
                    type="button"
                    className="pill-btn compact"
                    onClick={() => setModalTarget({ tpl, mode: "duplicate", key: Date.now() })}
                  >
                    {locale === "zh" ? "复制新建" : "Duplicate"}
                  </button>
                  {tpl.builtin ? (
                    <button
                      type="button"
                      className="pill-btn compact"
                      disabled={!tpl.modified}
                      data-tooltip={
                        tpl.modified
                          ? locale === "zh"
                            ? "恢复内置默认参数并同步关联账号"
                            : "Restore default schedule & sync linked accounts"
                          : locale === "zh"
                            ? "当前已为系统默认配置"
                            : "Already at built-in default"
                      }
                      data-tooltip-align="right"
                      data-tooltip-pos={tooltipPos}
                      onClick={() => void handleReset(tpl, true)}
                    >
                      {t.resetDefaultBtn}
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="pill-btn compact danger"
                      disabled={bound > 0}
                      data-tooltip={
                        bound > 0
                          ? locale === "zh"
                            ? `仍有 ${bound} 个账号正在使用此模板`
                            : `${bound} accounts still use this template`
                          : undefined
                      }
                      data-tooltip-align="right"
                      data-tooltip-pos={tooltipPos}
                      onClick={() => void handleDelete(tpl)}
                    >
                      {t.deleteBtn}
                    </button>
                  )}
                </div>
              </div>
            </article>
          );
        })}
      </div>

      {detailTarget ? (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={locale === "zh" ? "策略模板详情" : "Strategy Template Details"}
        >
          <div className="modal-card modal-spacious log-detail-modal">
            <div className="modal-head-row">
              <div>
                <h2 style={{ margin: 0 }}>
                  {resolveTemplateDisplayName(detailTarget.id, templates, locale)}
                </h2>
                <p className="hint-text" style={{ marginTop: 4 }}>
                  {detailTarget.builtin
                    ? locale === "zh"
                      ? "系统内置策略模板（允许编辑执行时段并同步账号，不可删除）"
                      : "Built-in strategy template (editable schedule, protected from deletion)"
                    : locale === "zh"
                      ? "用户自定义策略模板"
                      : "Custom strategy template"}
                </p>
              </div>
              <span className={`tier-badge ${detailTarget.builtin ? "pending" : ""}`}>
                {detailTarget.builtin
                  ? locale === "zh"
                    ? "内置"
                    : "Built-in"
                  : locale === "zh"
                    ? "自定义"
                    : "Custom"}
              </span>
            </div>

            <div className="log-detail-grid">
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "触发模式" : "Trigger Mode"}</span>
                <span>{formatTriggerModeLabel(detailTarget, locale)}</span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "激活时段" : "Active Window"}</span>
                <span className="tabular">
                  {detailTarget.baseTemplate === "notify_only"
                    ? "—"
                    : detailTarget.baseTemplate === "scheduled_times"
                      ? detailTarget.scheduledTimes.join(", ") || "--"
                      : `${detailTarget.activeStartHhmm} – ${detailTarget.activeEndHhmm}`}
                </span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "生效日期" : "Days"}</span>
                <span>
                  {detailTarget.weekdaysOnly
                    ? locale === "zh"
                      ? "仅工作日"
                      : "Weekdays only"
                    : locale === "zh"
                      ? "每天（含周末）"
                      : "All days"}
                </span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "唤醒消息" : "Warmup Prompt"}</span>
                <span className="tabular">
                  {detailTarget.baseTemplate === "notify_only" ? "—" : detailTarget.promptText || "."}
                </span>
              </div>
            </div>

            <div className="log-detail-block">
              <div className="log-detail-label">
                {locale === "zh"
                  ? `已关联账号 (${detailBound.length})`
                  : `Linked Accounts (${detailBound.length})`}
              </div>
              {detailBound.length === 0 ? (
                <p className="hint-text">
                  {locale === "zh" ? "暂无账号使用此模板" : "No accounts currently linked"}
                </p>
              ) : (
                <div className="bound-accounts-list">
                  {detailBound.map((acc) => {
                    const meta = PROVIDER_META_MAP[acc.providerId];
                    return (
                      <div key={acc.id} className="bound-account-chip">
                        <ProviderIcon providerId={acc.providerId} size={14} />
                        <strong>{acc.alias}</strong>
                        <span className="table-sub-muted">
                          {acc.accountEmail ?? meta.displayName}
                        </span>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            <div className="modal-actions">
              {detailTarget.builtin && detailTarget.modified ? (
                <button
                  type="button"
                  className="pill-btn"
                  style={{ marginRight: "auto" }}
                  onClick={() => {
                    const target = detailTarget;
                    setDetailTarget(null);
                    void handleReset(target, true);
                  }}
                >
                  {t.resetDefaultBtn}
                </button>
              ) : null}
              <button
                type="button"
                className="pill-btn"
                onClick={() => {
                  const target = detailTarget;
                  setDetailTarget(null);
                  setModalTarget({ tpl: target, mode: "edit", key: Date.now() });
                }}
              >
                {locale === "zh" ? "编辑模板" : "Edit Template"}
              </button>
              <button type="button" className="primary-btn" onClick={() => setDetailTarget(null)}>
                {locale === "zh" ? "关闭" : "Close"}
              </button>
            </div>
          </div>
        </div>
      ) : null}

      {modalTarget ? (
        <TemplateModal
          key={modalTarget.key}
          initial={modalTarget.tpl}
          mode={modalTarget.mode}
          boundCount={
            modalTarget.tpl && modalTarget.mode === "edit"
              ? getBoundAccounts(modalTarget.tpl.id).length
              : 0
          }
          locale={locale}
          onSave={onSaveTemplate}
          onResetDefault={onResetTemplate}
          onClose={() => setModalTarget(null)}
        />
      ) : null}
    </div>
  );
}
