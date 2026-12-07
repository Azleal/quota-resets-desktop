import { useState } from "react";
import { TemplateModal } from "../components/TemplateModal";
import { MESSAGES, type Locale } from "../lib/i18n";
import { formatRuleSummary } from "../lib/templateUtils";
import type { AccountView, StrategyTemplateRecord } from "../types";

export interface TemplatesPageProps {
  templates: StrategyTemplateRecord[];
  accounts: AccountView[];
  locale: Locale;
  onSaveTemplate: (tpl: StrategyTemplateRecord, syncAccounts: boolean) => Promise<void>;
  onDeleteTemplate: (templateId: string) => Promise<void>;
}

export function TemplatesPage({
  templates,
  accounts,
  locale,
  onSaveTemplate,
  onDeleteTemplate,
}: TemplatesPageProps) {
  const t = MESSAGES[locale];
  const [modalTarget, setModalTarget] = useState<{
    tpl: StrategyTemplateRecord | null;
    key: number;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);

  function countBound(templateId: string): number {
    return accounts.filter((a) => a.templateId === templateId).length;
  }

  async function handleDelete(tpl: StrategyTemplateRecord) {
    setError(null);
    try {
      await onDeleteTemplate(tpl.id);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navTemplates}</h1>
          <p className="hint-text">
            {locale === "zh"
              ? "预置常用内置策略并支持自定义模板；新增账号直接复用，修改自定义模板可一键同步所有关联账号。"
              : "Manage built-in presets and custom schedules. Changes to custom templates can sync automatically to linked accounts."}
          </p>
        </div>
        <button
          type="button"
          className="primary-btn"
          onClick={() => setModalTarget({ tpl: null, key: Date.now() })}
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
        {templates.map((tpl) => {
          const bound = countBound(tpl.id);
          return (
            <article key={tpl.id} className="panel-card template-card">
              <div className="template-main">
                <div className="template-title-row">
                  <strong>{tpl.name}</strong>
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
                <p className="hint-text template-summary">
                  {formatRuleSummary(tpl, locale)}
                </p>
              </div>

              <div className="template-right">
                <span className="status-pill tabular">
                  {locale === "zh" ? `${bound} 个账号` : `${bound} linked`}
                </span>
                <div className="btn-row no-wrap">
                  <button
                    type="button"
                    className="pill-btn compact"
                    onClick={() =>
                      setModalTarget({
                        tpl: { ...tpl, builtin: true },
                        key: Date.now(),
                      })
                    }
                  >
                    {locale === "zh" ? "复制新建" : "Duplicate"}
                  </button>
                  {!tpl.builtin ? (
                    <>
                      <button
                        type="button"
                        className="pill-btn compact"
                        onClick={() => setModalTarget({ tpl, key: Date.now() })}
                      >
                        {locale === "zh" ? "编辑" : "Edit"}
                      </button>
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
                        onClick={() => void handleDelete(tpl)}
                      >
                        {t.deleteBtn}
                      </button>
                    </>
                  ) : null}
                </div>
              </div>
            </article>
          );
        })}
      </div>

      {modalTarget ? (
        <TemplateModal
          key={modalTarget.key}
          initial={modalTarget.tpl}
          boundCount={modalTarget.tpl && !modalTarget.tpl.builtin ? countBound(modalTarget.tpl.id) : 0}
          locale={locale}
          onSave={onSaveTemplate}
          onClose={() => setModalTarget(null)}
        />
      ) : null}
    </div>
  );
}
