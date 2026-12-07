import { ProviderIcon } from "../components/ProviderIcon";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView } from "../types";

export interface AccountsPageProps {
  accounts: AccountView[];
  locale: Locale;
  theme?: "dark" | "light";
  onAddAccount: () => void;
  onEditAccount: (acc: AccountView) => void;
  onDeleteAccount: (accountId: string) => void;
}

export function AccountsPage({
  accounts,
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

      <div className="panel-card table-panel-card">
        <div className="table-scroll-wrap">
          <table className="data-table fixed-table accounts-table">
            <colgroup>
              <col style={{ width: "16%" }} />
              <col style={{ width: "54px" }} />
              <col style={{ width: "26%" }} />
              <col style={{ width: "18%" }} />
              <col />
              <col style={{ width: "152px" }} />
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
              {accounts.map((acc) => {
                const meta = PROVIDER_META_MAP[acc.providerId];
                const accent = theme === "light" ? meta.accentLight : meta.accentDark;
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
              })}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
