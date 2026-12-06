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

      <div className="panel-card">
        <table className="data-table">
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
              return (
                <tr key={acc.id}>
                  <td>
                    <strong>{acc.alias}</strong>
                  </td>
                  <td>{meta.displayName}</td>
                  <td className="tabular">{acc.accountEmail ?? "--"}</td>
                  <td className="tabular">{wsLeaf ?? t.isolationDefault}</td>
                  <td>
                    {acc.template} ({acc.activeStartHhmm}–{acc.activeEndHhmm})
                  </td>
                  <td>
                    <div className="btn-row">
                      <button type="button" className="pill-btn" onClick={() => onEditAccount(acc)}>
                        {t.editBtn}
                      </button>
                      <button
                        type="button"
                        className="pill-btn danger"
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
  );
}
