import { useEffect, useRef, useState } from "react";
import { ProviderIcon } from "../components/ProviderIcon";
import {
  exportSanitizedConfig,
  MAX_IMPORT_FILE_BYTES,
  parseImportedConfig,
  toNewAccountProfile,
  type SanitizedAccountBackup,
} from "../lib/configBackup";
import { formatErrorMessage } from "../lib/format";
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
  const [confirmDelete, setConfirmDelete] = useState<AccountView | null>(null);
  const [pendingImport, setPendingImport] = useState<SanitizedAccountBackup[] | null>(null);
  const [importing, setImporting] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);

  useEffect(() => {
    if (!confirmDelete && !pendingImport) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !importing) {
        setConfirmDelete(null);
        setPendingImport(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [confirmDelete, pendingImport, importing]);

  function handleExport() {
    const json = exportSanitizedConfig(accounts);
    const blob = new Blob([json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    const day = new Date().toISOString().slice(0, 10);
    a.href = url;
    a.download = `quota-resets-config-${day}.json`;
    a.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    onNotify?.(
      locale === "zh"
        ? `已导出 ${accounts.length} 个账号的脱敏策略配置`
        : `Exported ${accounts.length} sanitized account configs`,
    );
  }

  async function handleSelectImportFile(file: File | undefined) {
    if (!file || !onImportAccount) return;
    setImportError(null);
    if (file.size > MAX_IMPORT_FILE_BYTES) {
      setImportError(
        locale === "zh"
          ? "配置文件过大（上限 1 MB）"
          : "Config file is too large (max 1 MB)",
      );
      return;
    }
    try {
      const items = parseImportedConfig(await file.text());
      if (items.length === 0) {
        setImportError(locale === "zh" ? "文件中没有可导入的账号" : "No accounts found in file");
        return;
      }
      setPendingImport(items);
    } catch (err) {
      setImportError(
        locale === "zh"
          ? `导入校验失败：${formatErrorMessage(err)}`
          : `Import validation failed: ${formatErrorMessage(err)}`,
      );
    }
  }

  async function handleConfirmImport() {
    if (!pendingImport || !onImportAccount) return;
    setImporting(true);
    setImportError(null);
    const stamp = Date.now().toString(36);
    let okCount = 0;
    let failedCount = 0;
    let firstErr = "";
    for (let i = 0; i < pendingImport.length; i += 1) {
      try {
        await onImportAccount(toNewAccountProfile(pendingImport[i], `${stamp}-${i}`));
        okCount += 1;
      } catch (err) {
        failedCount += 1;
        if (!firstErr) firstErr = formatErrorMessage(err);
      }
    }
    setImporting(false);
    setPendingImport(null);
    if (failedCount > 0) {
      setImportError(
        locale === "zh"
          ? `已导入 ${okCount} 个，失败 ${failedCount} 个（${firstErr}）`
          : `Imported ${okCount}, failed ${failedCount} (${firstErr})`,
      );
    } else {
      onNotify?.(
        locale === "zh"
          ? `已导入 ${okCount} 个账号配置，请逐个完成 CLI 授权登录`
          : `Imported ${okCount} account configs; sign in to each CLI`,
      );
    }
  }

  const existingKeys = new Set(
    accounts.map((a) => `${a.providerId}:${a.alias.trim().toLowerCase()}`),
  );
  const duplicateCount = pendingImport
    ? pendingImport.filter((i) => existingKeys.has(`${i.providerId}:${i.alias.trim().toLowerCase()}`))
        .length
    : 0;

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
                  void handleSelectImportFile(file);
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

      {importError ? (
        <div className="error-box error-box-mb" role="alert">
          {importError}
        </div>
      ) : null}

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
                    <p className="hint-text table-empty-hint">{t.emptyAccountsHint}</p>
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
                            onClick={() => setConfirmDelete(acc)}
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

      {confirmDelete ? (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={locale === "zh" ? "确认删除账号" : "Confirm Delete Account"}
          onClick={(e) => {
            if (e.target === e.currentTarget) setConfirmDelete(null);
          }}
        >
          <div className="modal-card" style={{ width: "min(440px, 92vw)" }}>
            <h2>{locale === "zh" ? "确认删除账号" : "Confirm Delete Account"}</h2>
            <p className="hint-text block-mt-10">
              {locale === "zh"
                ? `即将永久删除账号「${confirmDelete.alias}」及其内部隔离空间与退避记录，操作不可恢复。`
                : `This will permanently delete "${confirmDelete.alias}", its internal isolation directory, and backoff state.`}
            </p>
            <div className="modal-actions">
              <button type="button" className="pill-btn" onClick={() => setConfirmDelete(null)}>
                {t.cancelBtn}
              </button>
              <button
                type="button"
                className="danger-btn"
                onClick={() => {
                  const targetId = confirmDelete.id;
                  setConfirmDelete(null);
                  onDeleteAccount(targetId);
                }}
              >
                {t.deleteBtn}
              </button>
            </div>
          </div>
        </div>
      ) : null}

      {pendingImport ? (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={locale === "zh" ? "确认导入配置" : "Confirm Config Import"}
          onClick={(e) => {
            if (e.target === e.currentTarget && !importing) setPendingImport(null);
          }}
        >
          <div className="modal-card" style={{ width: "min(460px, 92vw)" }}>
            <h2>{locale === "zh" ? "确认导入脱敏配置" : "Confirm Config Import"}</h2>
            <p className="hint-text block-mt-10">
              {locale === "zh"
                ? `将新增 ${pendingImport.length} 个账号策略配置（不含任何凭证与本地路径），导入后需逐个完成 CLI 授权登录。`
                : `Ready to import ${pendingImport.length} sanitized account strategy configs (zero credentials or paths).`}
            </p>
            {duplicateCount > 0 ? (
              <div className="error-box block-mt-10" role="alert">
                {locale === "zh"
                  ? `检测到 ${duplicateCount} 个与现有账号同厂商且同名的条目，导入后将作为新账号并存。`
                  : `${duplicateCount} entries share the same vendor and alias as existing accounts and will be added as new entries.`}
              </div>
            ) : null}
            <div className="modal-actions">
              <button
                type="button"
                className="pill-btn"
                disabled={importing}
                onClick={() => setPendingImport(null)}
              >
                {t.cancelBtn}
              </button>
              <button
                type="button"
                className="primary-btn"
                disabled={importing}
                onClick={() => void handleConfirmImport()}
              >
                {importing
                  ? locale === "zh"
                    ? "导入中..."
                    : "Importing..."
                  : locale === "zh"
                    ? "确认导入"
                    : "Confirm Import"}
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
