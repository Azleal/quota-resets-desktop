import { useRef } from "react";
import { ProviderIcon } from "../components/ProviderIcon";
import {
  exportSanitizedConfig,
  parseImportedConfig,
  toNewAccountProfile,
} from "../lib/configBackup";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import { resolveTemplateDisplayName } from "../lib/templateUtils";
import type { AccountProfile, AccountView, StrategyTemplateRecord } from "../types";

export interface AccountsPageProps {
  accounts: AccountView[];
  templates?: StrategyTemplateRecord[];
  locale: Locale;
  theme?: "dark" | "light";
  onAddAccount: () => void;
  onEditAccount: (acc: AccountView) => void;
  onDeleteAccount: (accountId: string) => void;
  onImportAccount?: (acc: AccountProfile) => Promise<void>;
  onNotify?: (msg: string) => void;
}

export function AccountsPage({
  accounts,
  templates = [],
  locale,
  theme = "dark",
  onAddAccount,
  onEditAccount,
  onDeleteAccount,
  onImportAccount,
  onNotify,
}: AccountsPageProps) {
  const t = MESSAGES[locale];
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  function handleExport() {
    const json = exportSanitizedConfig(accounts);
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    const day = new Date().toISOString().slice(0, 10);
    a.href = url;
    a.download = `quota-resets-config-${day}.json`;
    a.click();
    URL.revokeObjectURL(url);
    onNotify?.(
      locale === "zh"
        ? `已导出 ${accounts.length} 个账号的脱敏策略配置`
        : `Exported ${accounts.length} sanitized account configs`,
    );
  }

  async function handleImportFile(file: File | undefined) {
    if (!file || !onImportAccount) return;
    try {
      const items = parseImportedConfig(await file.text());
      const stamp = Date.now().toString(36);
      for (let i = 0; i < items.length; i += 1) {
        await onImportAccount(toNewAccountProfile(items[i], `${stamp}-${i}`));
      }
      onNotify?.(
        locale === "zh"
          ? `已导入 ${items.length} 个账号配置，请逐个完成 CLI 授权登录`
          : `Imported ${items.length} account configs; sign in to each CLI`,
      );
    } catch (err) {
      const detail = err instanceof Error ? err.message : String(err);
      onNotify?.(locale === "zh" ? `导入失败：${detail}` : `Import failed: ${detail}`);
    }
  }

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navAccounts}</h1>
          <p className="hint-text">{t.zeroCustodyNote}</p>
        </div>
        <div className="btn-row">
          <button
            type="button"
            className="pill-btn"
            disabled={accounts.length === 0}
            onClick={handleExport}
          >
            {locale === "zh" ? "导出配置" : "Export"}
          </button>
          {onImportAccount ? (
            <>
              <input
                ref={fileInputRef}
                type="file"
                accept="application/json,.json"
                className="file-input-hidden"
                aria-label={locale === "zh" ? "导入脱敏配置文件" : "Import sanitized config"}
                onChange={(e) => {
                  const file = e.target.files?.[0];
                  e.target.value = "";
                  void handleImportFile(file);
                }}
              />
              <button
                type="button"
                className="pill-btn"
                onClick={() => fileInputRef.current?.click()}
              >
                {locale === "zh" ? "导入配置" : "Import"}
              </button>
            </>
          ) : null}
          <button type="button" className="primary-btn" onClick={onAddAccount}>
            {t.addAccountBtn}
          </button>
        </div>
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
