import { ProviderIcon } from "../components/ProviderIcon";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import { resolveTemplateDisplayName } from "../lib/templateUtils";
import type { AccountView, StrategyTemplateRecord } from "../types";

export interface AccountsPageProps {
  accounts: AccountView[];
  templates?: StrategyTemplateRecord[];
  locale: Locale;
  theme?: "dark" | "light";
  onAddAccount: () => void;
  onEditAccount: (acc: AccountView) => void;
  onDeleteAccount: (accountId: string) => void;
}

export function AccountsPage({
  accounts,
  templates = [],
  locale,
  theme = "dark",
  onAddAccount,
  onEditAccount,
  onDeleteAccount,
}: AccountsPageProps) {
  const t = MESSAGES[locale];

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navAccounts}</h1>
          <p className="hint-text">{t.zeroCustodyNote}</p>
        </div>
        <button type="button" className="primary-btn" onClick={onAddAccount}>
          {t.addAccountBtn}
        </button>
      </header>

      <div className="panel-card table-panel-card accounts-panel-card">
        <div className="table-scroll-wrap">
          <table className="data-table fixed-table accounts-table">
            <colgroup>
              <col className="accounts-col-alias" />
              <col className="accounts-col-vendor" />
              <col className="accounts-col-email" />
              <col className="accounts-col-workspace" />
              <col />
              <col className="accounts-col-actions" />
            </colgroup>
            <thead>
              <tr>
                <th>{locale === "zh" ? "备注" : "Alias"}</th>
                <th className="vendor-logo-th">{locale === "zh" ? "厂商" : "Vendor"}</th>
                <th>{locale === "zh" ? "识别账号" : "Account"}</th>
                <th>{locale === "zh" ? "隔离空间" : "Workspace"}</th>
                <th>{locale === "zh" ? "触发模板" : "Template"}</th>
                <th>{locale === "zh" ? "操作" : "Actions"}</th>
              </tr>
            </thead>
            <tbody>
              {accounts.length === 0 ? (
                <tr>
                  <td colSpan={6}>
                    <p className="hint-text table-empty-hint">
                      {t.emptyAccountsHint}
                    </p>
                  </td>
                </tr>
              ) : (
                accounts.map((acc) => {
                  const meta = PROVIDER_META_MAP[acc.providerId];
                  const accent = theme === "light" ? meta.accentLight : meta.accentDark;
                  const wsLeaf =
                    acc.workspaceDir?.split(/[/\\]/).filter(Boolean).pop() ??
                    acc.isolationDir.split(/[/\\]/).filter(Boolean).pop();
                  const fullWorkspace = acc.workspaceDir ?? acc.isolationDir;
                  const tplName = resolveTemplateDisplayName(acc.templateId, templates, locale);
                  const tplText =
                    acc.template === "notify_only" || acc.triggerMode === "manual"
                      ? tplName
                      : acc.template === "scheduled_times" || acc.triggerMode === "scheduled"
                        ? `${tplName} (${acc.scheduledTimes.join(", ") || "--"})`
                        : `${tplName} (${acc.activeStartHhmm}–${acc.activeEndHhmm})`;

                return (
                  <tr key={acc.id}>
                    <td data-tooltip={acc.alias} data-tooltip-pos="bottom">
                      <div className="ellipsis-line">
                        <strong>{acc.alias}</strong>
                      </div>
                    </td>
                    <td
                      className="vendor-logo-cell"
                      data-tooltip={meta.displayName}
                      data-tooltip-pos="bottom"
                    >
                      <ProviderIcon providerId={acc.providerId} color={accent} size={16} />
                    </td>
                    <td
                      className="tabular"
                      data-tooltip={acc.accountEmail ?? undefined}
                      data-tooltip-pos="bottom"
                    >
                      <div className="ellipsis-line">{acc.accountEmail ?? "--"}</div>
                    </td>
                    <td className="tabular" data-tooltip={fullWorkspace} data-tooltip-pos="bottom">
                      <div className="ellipsis-line">{wsLeaf ?? t.isolationDefault}</div>
                    </td>
                    <td className="tabular" data-tooltip={tplText} data-tooltip-pos="bottom">
                      <div className="ellipsis-line">{tplText}</div>
                    </td>
                    <td>
                      <div className="btn-row no-wrap">
                        <button
                          type="button"
                          className="pill-btn compact"
                          onClick={() => onEditAccount(acc)}
                        >
                          {t.editBtn}
                        </button>
                        <button
                          type="button"
                          className="pill-btn compact danger"
                          onClick={() => onDeleteAccount(acc.id)}
                        >
                          {t.deleteBtn}
                        </button>
                      </div>
                    </td>
                  </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
