import { useEffect, useMemo, useState } from "react";
import { ProviderIcon } from "../components/ProviderIcon";
import { MESSAGES, localizeOutcome, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView, AuditLogEntry, LogSummary7d, ProviderId } from "../types";

export type LogCategory = "all" | "operations" | "probe";

export interface LogsPageProps {
  logs: AuditLogEntry[];
  summary7dFromServer?: LogSummary7d | null;
  accounts?: AccountView[];
  logFilePath?: string | null;
  locale: Locale;
  theme?: "dark" | "light";
  onClearLogs: (scope: LogCategory) => Promise<void> | void;
  onOpenLogDir?: () => void;
}

interface ParsedPrompt {
  prompt: string | null;
  model: string | null;
}

function splitPromptAndModel(sentPrompt: string | null): ParsedPrompt {
  if (!sentPrompt) return { prompt: null, model: null };
  const match = sentPrompt.match(/^(.*?)\s*\[model:\s*([^\]]+)\]\s*$/);
  if (!match) return { prompt: sentPrompt, model: null };
  return { prompt: match[1].trim() || null, model: match[2].trim() || null };
}

function formatMinuteDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

function formatFullSecondDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

function formatConsumedTokens(entry: AuditLogEntry): string {
  if (entry.totalTokens !== null) {
    return `${entry.totalTokens}`;
  }
  if (entry.inputTokens !== null || entry.outputTokens !== null) {
    return `${(entry.inputTokens ?? 0) + (entry.outputTokens ?? 0)}`;
  }
  return "—";
}

function formatActionLabel(action: string, locale: Locale): string {
  const isZh = locale === "zh";
  switch (action) {
    case "probe":
      return isZh ? "/usage 探测" : "/usage Probe";
    case "warmup_sent":
      return isZh ? "唤醒激活" : "Warmup";
    case "manual_trigger":
      return isZh ? "手动激活" : "Manual Trigger";
    case "auth_login":
      return isZh ? "CLI 登录" : "CLI Login";
    case "auth_complete":
      return isZh ? "授权验证" : "Auth Check";
    case "reset_breaker":
      return isZh ? "解除熔断" : "Reset Breaker";
    case "circuit_break":
      return isZh ? "限流熔断" : "Circuit Break";
    case "pulse_stream":
      return isZh ? "实时推送" : "Pulse Stream";
    case "pulse_fallback":
      return isZh ? "官网脉冲" : "Pulse Sync";
    case "pulse_probe":
      return isZh ? "脉冲核验" : "Pulse Probe";
    case "reset_timer":
      return isZh ? "定点核验" : "Exact Reset";
    case "half_open_retry":
      return isZh ? "半开试探" : "Half-Open Retry";
    case "warmup_retry":
      return isZh ? "退避重试" : "Backoff Retry";
    case "self_heal":
      return isZh ? "环境自愈" : "Self-Heal";
    case "circuit_auto_recovered":
      return isZh ? "熔断恢复" : "Auto-Recovered";
    default:
      return action;
  }
}

export function LogsPage({
  logs,
  summary7dFromServer = null,
  accounts = [],
  logFilePath = null,
  locale,
  theme = "dark",
  onClearLogs,
  onOpenLogDir,
}: LogsPageProps) {
  const t = MESSAGES[locale];
  const [category, setCategory] = useState<LogCategory>("all");
  const [errorsOnly, setErrorsOnly] = useState(false);
  const [accountFilter, setAccountFilter] = useState("all");
  const [selected, setSelected] = useState<AuditLogEntry | null>(null);
  const [confirmClearScope, setConfirmClearScope] = useState<LogCategory | null>(null);
  const [clearing, setClearing] = useState(false);

  const accountById = useMemo(
    () => new Map(accounts.map((acc) => [acc.id, acc])),
    [accounts],
  );

  const summary7d = useMemo(() => {
    if (summary7dFromServer) return summary7dFromServer;
    const cutoff = Date.now() - 7 * 24 * 3600 * 1000;
    let warmups = 0;
    let blocks = 0;
    let probes = 0;
    for (const entry of logs) {
      const ts = new Date(entry.createdAt).getTime();
      if (!Number.isNaN(ts) && ts < cutoff) continue;
      if (entry.outcome === "error" || entry.outcome === "warn") blocks += 1;
      if (entry.action === "probe" || entry.action === "pulse_probe") probes += 1;
      else if (
        entry.outcome === "ok" &&
        (entry.action === "warmup_sent" ||
          entry.action === "manual_trigger" ||
          entry.action === "circuit_auto_recovered")
      ) {
        warmups += 1;
      }
    }
    return { warmups, blocks, probes };
  }, [logs, summary7dFromServer]);

  const operationCount = useMemo(
    () => logs.filter((entry) => entry.action !== "probe").length,
    [logs],
  );
  const probeCount = useMemo(
    () => logs.filter((entry) => entry.action === "probe").length,
    [logs],
  );
  const filteredLogs = useMemo(
    () =>
      logs.filter((entry) => {
        if (category === "operations" && entry.action === "probe") return false;
        if (category === "probe" && entry.action !== "probe") return false;
        if (errorsOnly && entry.outcome !== "error" && entry.outcome !== "warn") return false;
        if (accountFilter !== "all" && entry.accountId !== accountFilter) return false;
        return true;
      }),
    [logs, category, errorsOnly, accountFilter],
  );

  useEffect(() => {
    if (!selected && !confirmClearScope) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setSelected(null);
        if (!clearing) setConfirmClearScope(null);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selected, confirmClearScope, clearing]);

  function resolveAccountLabel(entry: AuditLogEntry): {
    alias: string;
    detail: string;
    providerName: string;
    accent: string;
  } {
    const acc = entry.accountId ? accountById.get(entry.accountId) : undefined;
    const meta = PROVIDER_META_MAP[entry.providerId as ProviderId];
    const providerName = meta?.displayName ?? entry.providerId;
    const accent = meta ? (theme === "light" ? meta.accentLight : meta.accentDark) : "var(--accent)";
    if (!acc) {
      const fallbackId = entry.accountId ?? "—";
      return { alias: fallbackId, detail: `${fallbackId} · ${providerName}`, providerName, accent };
    }
    const emailPart = acc.accountEmail ? ` (${acc.accountEmail})` : "";
    return {
      alias: acc.alias,
      detail: `${acc.alias}${emailPart} · ${providerName}`,
      providerName,
      accent,
    };
  }

  async function handleConfirmClear() {
    if (!confirmClearScope) return;
    setClearing(true);
    try {
      await onClearLogs(confirmClearScope);
      setConfirmClearScope(null);
    } catch {
      setConfirmClearScope(null);
    } finally {
      setClearing(false);
    }
  }

  const selectedParsed = selected ? splitPromptAndModel(selected.sentPrompt) : null;
  const selectedAcc = selected ? resolveAccountLabel(selected) : null;

  const scopeLabel = (scope: LogCategory) => {
    if (scope === "operations") return locale === "zh" ? "核心操作（激活/授权/熔断）" : "Actions & Auth";
    if (scope === "probe") return locale === "zh" ? "/usage 探测日志" : "/usage Probe Logs";
    return locale === "zh" ? "全部审计日志" : "All Audit Logs";
  };

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navLogs}</h1>
          <p className="hint-text">
            {locale === "zh"
              ? "区分核心激活/授权操作与高频 /usage 探测；时间精确到分钟，所有记录永久追加至本地日志文件。"
              : "Separate activation/auth events from frequent /usage probes; all records persist append-only to your local log file."}
          </p>
          {logFilePath ? (
            <p className="hint-text tabular hint-mt-4">
              {locale === "zh" ? "日志文件：" : "Log file: "}
              <code>{logFilePath}</code>
            </p>
          ) : null}
        </div>
        <div className="btn-row">
          {onOpenLogDir ? (
            <button type="button" className="pill-btn" onClick={onOpenLogDir}>
              {locale === "zh" ? "打开日志目录" : "Open Log Folder"}
            </button>
          ) : null}
          <button
            type="button"
            className="pill-btn danger"
            disabled={
              category === "all"
                ? logs.length === 0
                : category === "operations"
                  ? operationCount === 0
                  : probeCount === 0
            }
            onClick={() => setConfirmClearScope(category)}
          >
            {locale === "zh" ? "清理日志" : "Clear Logs"}
          </button>
        </div>
      </header>

      <div className="control-strip control-strip-mb">
        <div className="btn-row" role="tablist" aria-label={t.navLogs}>
          {(
            [
              ["all", `${locale === "zh" ? "全部" : "All"} (${logs.length})`],
              ["operations", `${locale === "zh" ? "激活 / 授权操作" : "Actions & Auth"} (${operationCount})`],
              ["probe", `${locale === "zh" ? "/usage 探测" : "/usage Probes"} (${probeCount})`],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={category === id}
              className={`pill-btn ${category === id ? "active" : ""}`}
              onClick={() => setCategory(id)}
            >
              {label}
            </button>
          ))}
        </div>
        <div className="btn-row log-filter-right">
          <span className="hint-text tabular log-summary-line">
            {locale === "zh"
              ? `近 7 天（全账号）：唤醒 ${summary7d.warmups} · 异常 ${summary7d.blocks} · 探测 ${summary7d.probes}`
              : `7d (all): Warmups ${summary7d.warmups} · Issues ${summary7d.blocks} · Probes ${summary7d.probes}`}
          </span>
          <button
            type="button"
            aria-pressed={errorsOnly}
            className={`pill-btn compact ${errorsOnly ? "active" : ""}`}
            onClick={() => setErrorsOnly((v) => !v)}
          >
            {locale === "zh" ? "仅异常" : "Errors Only"}
          </button>
          {accounts.length > 0 ? (
            <select
              className="log-filter-select"
              aria-label={locale === "zh" ? "按账号筛选" : "Filter by account"}
              value={accountFilter}
              onChange={(e) => setAccountFilter(e.target.value)}
            >
              <option value="all">{locale === "zh" ? "全部账号" : "All Accounts"}</option>
              {accounts.map((acc) => (
                <option key={acc.id} value={acc.id}>
                  {acc.alias}
                </option>
              ))}
            </select>
          ) : null}
        </div>
      </div>

      <div className="panel-card table-panel-card">
        {filteredLogs.length === 0 ? (
          <p className="hint-text table-empty-pad">
            {t.noLogsYet}
          </p>
        ) : (
          <div className="table-scroll-wrap">
            <table className="data-table fixed-table logs-table">
              <colgroup>
                <col className="logs-col-time" />
                <col className="logs-col-vendor" />
                <col className="logs-col-account" />
                <col className="logs-col-action" />
                <col className="logs-col-tokens" />
                <col className="logs-col-outcome" />
                <col />
                <col className="logs-col-detail" />
              </colgroup>
              <thead>
                <tr>
                  <th>{locale === "zh" ? "时间" : "Time"}</th>
                  <th className="vendor-logo-th">{locale === "zh" ? "厂商" : "Vendor"}</th>
                  <th>{locale === "zh" ? "账号备注" : "Account"}</th>
                  <th>{locale === "zh" ? "动作 / 模型" : "Action / Model"}</th>
                  <th>{locale === "zh" ? "Token" : "Tokens"}</th>
                  <th>{locale === "zh" ? "结果" : "Outcome"}</th>
                  <th>{locale === "zh" ? "消息 / 摘要" : "Message / Summary"}</th>
                  <th>{locale === "zh" ? "详情" : "Detail"}</th>
                </tr>
              </thead>
              <tbody>
                {filteredLogs.map((entry) => {
                  const accInfo = resolveAccountLabel(entry);
                  const parsed = splitPromptAndModel(entry.sentPrompt);
                  const minuteTime = formatMinuteDateTime(entry.createdAt);
                  const fullSecondTime = formatFullSecondDateTime(entry.createdAt);
                  const actionText = formatActionLabel(entry.action, locale);
                  const actionModel = parsed.model ? `${actionText} · ${parsed.model}` : actionText;
                  const tokenText = formatConsumedTokens(entry);
                  const tokenDetail =
                    entry.inputTokens !== null || entry.outputTokens !== null
                      ? locale === "zh"
                        ? `输入: ${entry.inputTokens ?? 0} / 输出: ${entry.outputTokens ?? 0} / 总计: ${tokenText}`
                        : `in: ${entry.inputTokens ?? 0} / out: ${entry.outputTokens ?? 0} / total: ${tokenText}`
                      : tokenText;
                  const summary = parsed.prompt
                    ? `${parsed.prompt} — ${entry.message}`
                    : entry.message;

                  return (
                    <tr
                      key={entry.id}
                      className="log-row-clickable"
                      onClick={() => setSelected(entry)}
                    >
                      <td className="tabular" data-tooltip={fullSecondTime} data-tooltip-pos="bottom">
                        <div className="log-time-cell">{minuteTime}</div>
                      </td>
                      <td
                        className="vendor-logo-cell"
                        data-tooltip={accInfo.providerName}
                        data-tooltip-pos="bottom"
                      >
                        <ProviderIcon
                          providerId={entry.providerId as ProviderId}
                          color={accInfo.accent}
                          size={16}
                        />
                      </td>
                      <td data-tooltip={accInfo.detail} data-tooltip-pos="bottom">
                        <div className="ellipsis-line">
                          <strong>{accInfo.alias}</strong>
                        </div>
                      </td>
                      <td className="tabular" data-tooltip={actionModel} data-tooltip-pos="bottom">
                        <div className="ellipsis-line">{actionModel}</div>
                      </td>
                      <td
                        className="tabular"
                        data-tooltip={tokenDetail !== "—" ? tokenDetail : undefined}
                        data-tooltip-pos="bottom"
                      >
                        <div className="ellipsis-line">{tokenText}</div>
                      </td>
                      <td>
                        <span className={`log-outcome-pill outcome-${entry.outcome}`}>
                          {localizeOutcome(entry.outcome, locale)}
                        </span>
                      </td>
                      <td data-tooltip={summary} data-tooltip-pos="bottom">
                        <div className="ellipsis-line">{summary}</div>
                      </td>
                      <td>
                        <button
                          type="button"
                          className="pill-btn compact"
                          onClick={(e) => {
                            e.stopPropagation();
                            setSelected(entry);
                          }}
                        >
                          {locale === "zh" ? "查看" : "View"}
                        </button>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {confirmClearScope ? (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label={locale === "zh" ? "确认清理日志" : "Confirm Clear Logs"}
        >
          <div className="modal-card" style={{ width: "min(440px, 92vw)" }}>
            <h2>{locale === "zh" ? "确认清理日志" : "Confirm Clear Logs"}</h2>
            <p className="hint-text" style={{ marginTop: 8 }}>
              {locale === "zh"
                ? `即将删除当前分类「${scopeLabel(confirmClearScope)}」下的审计记录，清理后无法恢复。`
                : `This will permanently delete "${scopeLabel(confirmClearScope)}". This action cannot be undone.`}
            </p>
            {(errorsOnly || accountFilter !== "all") ? (
              <div className="error-box block-mt-10" role="alert">
                {locale === "zh"
                  ? "注意：清理将作用于整个分类，忽略当前的「仅异常」与账号筛选条件。"
                  : "Warning: Clearing removes the entire category and ignores the current Errors Only / Account filters."}
              </div>
            ) : null}
            {confirmClearScope !== "all" ? (
              <div className="modal-actions" style={{ justifyContent: "space-between" }}>
                <button
                  type="button"
                  className="pill-btn danger"
                  disabled={clearing}
                  onClick={() => setConfirmClearScope("all")}
                >
                  {locale === "zh" ? "改为清空全部日志" : "Switch to Clear All"}
                </button>
                <div className="btn-row">
                  <button
                    type="button"
                    className="pill-btn"
                    disabled={clearing}
                    onClick={() => setConfirmClearScope(null)}
                  >
                    {t.cancelBtn}
                  </button>
                  <button
                    type="button"
                    className="danger-btn"
                    disabled={clearing}
                    onClick={() => void handleConfirmClear()}
                  >
                    {clearing
                      ? locale === "zh"
                        ? "清理中..."
                        : "Clearing..."
                      : locale === "zh"
                        ? "确认清理"
                        : "Confirm Clear"}
                  </button>
                </div>
              </div>
            ) : (
              <div className="modal-actions">
                <button
                  type="button"
                  className="pill-btn"
                  disabled={clearing}
                  onClick={() => setConfirmClearScope(null)}
                >
                  {t.cancelBtn}
                </button>
                <button
                  type="button"
                  className="danger-btn"
                  disabled={clearing}
                  onClick={() => void handleConfirmClear()}
                >
                  {clearing
                    ? locale === "zh"
                      ? "清理中..."
                      : "Clearing..."
                    : locale === "zh"
                      ? "确认清理"
                      : "Confirm Clear"}
                </button>
              </div>
            )}
          </div>
        </div>
      ) : null}

      {selected && selectedParsed && selectedAcc ? (
        <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label={t.navLogs}>
          <div className="modal-card log-detail-modal">
            <h2>{locale === "zh" ? "审计执行详情" : "Audit Log Details"}</h2>
            <p className="hint-text">{selectedAcc.detail}</p>

            <div className="log-detail-grid">
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "执行时间" : "Timestamp"}</span>
                <span className="tabular">{formatFullSecondDateTime(selected.createdAt)}</span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "目标账号" : "Account"}</span>
                <span>{selectedAcc.alias}</span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "动作 / 结果" : "Action / Outcome"}</span>
                <span className="tabular">
                  {formatActionLabel(selected.action, locale)} ·{" "}
                  {localizeOutcome(selected.outcome, locale)}
                  {selected.durationMs !== null ? ` (${selected.durationMs}ms)` : ""}
                </span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "使用模型" : "Model"}</span>
                <span className="tabular">
                  {selectedParsed.model ?? (locale === "zh" ? "CLI 默认模型" : "CLI Default")}
                </span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "输入 / 输出 Token" : "In / Out Tokens"}</span>
                <span className="tabular">
                  {selected.inputTokens ?? "--"} / {selected.outputTokens ?? "--"}
                </span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "总 Token / 费用 / 余量" : "Total / Cost / Quota"}</span>
                <span className="tabular">
                  {selected.totalTokens ?? "--"} tok ·{" "}
                  {selected.costUsd !== null ? `$${selected.costUsd.toFixed(4)}` : "--"} ·{" "}
                  {selected.remainingPercent !== null
                    ? `${selected.remainingPercent.toFixed(2)}%`
                    : "--"}
                </span>
              </div>
            </div>

            {selectedParsed.prompt || selected.sentPrompt ? (
              <div className="log-detail-block">
                <div className="log-detail-label">{locale === "zh" ? "发送唤醒消息" : "Sent Prompt"}</div>
                <pre className="log-detail-pre">
                  {selectedParsed.prompt ?? selected.sentPrompt}
                </pre>
              </div>
            ) : null}

            <div className="log-detail-block">
              <div className="log-detail-label">{locale === "zh" ? "完整返回与诊断日志" : "Execution Output"}</div>
              <pre className="log-detail-pre">{selected.message}</pre>
            </div>

            <div className="modal-actions">
              <button type="button" className="primary-btn" onClick={() => setSelected(null)}>
                {locale === "zh" ? "关闭" : "Close"}
              </button>
            </div>
          </div>
        </div>
      ) : null}
    </div>
  );
}
