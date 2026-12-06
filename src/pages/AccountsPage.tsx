import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView } from "../types";

export interface AccountsPageProps {
  accounts: AccountView[];
  locale: Locale;
  onAddAccount: () => void;
  onEditAccount: (acc: AccountView) => void;
  onDeleteAccount: (accountId: string) => void;
}

export function AccountsPage({
  accounts,
  locale,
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

      <div className="panel-card table-panel-card">
        <div className="table-scroll-wrap">
          <table className="data-table fixed-table accounts-table">
            <colgroup>
              <col style={{ width: "130px" }} />
              <col style={{ width: "110px" }} />
              <col style={{ width: "210px" }} />
              <col style={{ width: "155px" }} />
              <col style={{ width: "160px" }} />
              <col style={{ width: "148px" }} />
            </colgroup>
            <thead>
              <tr>
                <th>{locale === "zh" ? "备注" : "Alias"}</th>
                <th>{locale === "zh" ? "厂商" : "Provider"}</th>
                <th>{locale === "zh" ? "识别账号" : "Account"}</th>
                <th>{locale === "zh" ? "隔离空间" : "Workspace"}</th>
                <th>{locale === "zh" ? "触发模板" : "Template"}</th>
                <th>{locale === "zh" ? "操作" : "Actions"}</th>
              </tr>
            </thead>
            <tbody>
              {accounts.map((acc) => {
                const meta = PROVIDER_META_MAP[acc.providerId];
                const wsLeaf =
                  acc.workspaceDir?.split(/[/\\]/).filter(Boolean).pop() ??
                  acc.isolationDir.split(/[/\\]/).filter(Boolean).pop();
                const fullWorkspace = acc.workspaceDir ?? acc.isolationDir;
                const tplText = `${acc.template} (${acc.activeStartHhmm}–${acc.activeEndHhmm})`;

                return (
                  <tr key={acc.id}>
                    <td data-tooltip={acc.alias} data-tooltip-pos="bottom">
                      <div className="ellipsis-line">
                        <strong>{acc.alias}</strong>
                      </div>
                    </td>
                    <td data-tooltip={meta.displayName} data-tooltip-pos="bottom">
                      <div className="ellipsis-line">{meta.displayName}</div>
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
              })}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
