import { useEffect, useMemo, useState } from "react";
import { ProviderIcon } from "../components/ProviderIcon";
import { MESSAGES, type Locale } from "../lib/i18n";
import { PROVIDER_META_MAP } from "../lib/providers";
import type { AccountView, AuditLogEntry, ProviderId } from "../types";

export interface LogsPageProps {
  logs: AuditLogEntry[];
  accounts?: AccountView[];
  locale: Locale;
  theme?: "dark" | "light";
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

function formatFullDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

function formatTokensSummary(entry: AuditLogEntry): string {
  const parts: string[] = [];
  if (entry.totalTokens !== null) {
    parts.push(`${entry.totalTokens} tok`);
  } else if (entry.inputTokens !== null || entry.outputTokens !== null) {
    parts.push(`${entry.inputTokens ?? 0}/${entry.outputTokens ?? 0}`);
  }
  if (entry.costUsd !== null) {
    parts.push(`$${entry.costUsd.toFixed(4)}`);
  }
  if (entry.remainingPercent !== null) {
    parts.push(`${entry.remainingPercent.toFixed(1)}%`);
  }
  return parts.length > 0 ? parts.join(" · ") : "—";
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
    case "pulse_fallback":
      return isZh ? "官网兜底" : "Pulse Sync";
    default:
      return action;
  }
}

export function LogsPage({ logs, accounts = [], locale, theme = "dark" }: LogsPageProps) {
  const t = MESSAGES[locale];
  const [selected, setSelected] = useState<AuditLogEntry | null>(null);

  const accountById = useMemo(
    () => new Map(accounts.map((acc) => [acc.id, acc])),
    [accounts],
  );

  useEffect(() => {
    if (!selected) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setSelected(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [selected]);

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

  const selectedParsed = selected ? splitPromptAndModel(selected.sentPrompt) : null;
  const selectedAcc = selected ? resolveAccountLabel(selected) : null;

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navLogs}</h1>
          <p className="hint-text">
            {locale === "zh"
              ? "单行紧凑展示执行记录；悬停备注查看账号邮箱，点击任意行或「查看」展开完整消息、模型与 Token 消耗。"
              : "Compact audit view; hover alias for account email, or click any row / View for prompt, model, and token details."}
          </p>
        </div>
      </header>

      <div className="panel-card table-panel-card">
        {logs.length === 0 ? (
          <p className="hint-text">{t.noLogsYet}</p>
        ) : (
          <div className="table-scroll-wrap">
            <table className="data-table fixed-table logs-table">
              <colgroup>
                <col style={{ width: "164px" }} />
                <col style={{ width: "48px" }} />
                <col style={{ width: "13%" }} />
                <col style={{ width: "15%" }} />
                <col style={{ width: "16%" }} />
                <col style={{ width: "70px" }} />
                <col />
                <col style={{ width: "68px" }} />
              </colgroup>
              <thead>
                <tr>
                  <th>{locale === "zh" ? "时间" : "Time"}</th>
                  <th className="vendor-logo-th">{locale === "zh" ? "厂商" : "Vendor"}</th>
                  <th>{locale === "zh" ? "账号备注" : "Account"}</th>
                  <th>{locale === "zh" ? "动作 / 模型" : "Action / Model"}</th>
                  <th>{locale === "zh" ? "Token / 余量" : "Tokens / Quota"}</th>
                  <th>{locale === "zh" ? "结果" : "Outcome"}</th>
                  <th>{locale === "zh" ? "消息 / 摘要" : "Message / Summary"}</th>
                  <th>{locale === "zh" ? "详情" : "Detail"}</th>
                </tr>
              </thead>
              <tbody>
                {logs.map((entry) => {
                  const accInfo = resolveAccountLabel(entry);
                  const parsed = splitPromptAndModel(entry.sentPrompt);
                  const fullTime = formatFullDateTime(entry.createdAt);
                  const actionText = formatActionLabel(entry.action, locale);
                  const actionModel = parsed.model ? `${actionText} · ${parsed.model}` : actionText;
                  const summary = parsed.prompt
                    ? `${parsed.prompt} — ${entry.message}`
                    : entry.message;

                  return (
                    <tr
                      key={entry.id}
                      className="log-row-clickable"
                      onClick={() => setSelected(entry)}
                    >
                      <td className="tabular" data-tooltip={fullTime} data-tooltip-pos="bottom">
                        <div className="ellipsis-line">{fullTime}</div>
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
                        data-tooltip={formatTokensSummary(entry)}
                        data-tooltip-pos="bottom"
                      >
                        <div className="ellipsis-line">{formatTokensSummary(entry)}</div>
                      </td>
                      <td>
                        <span className={`log-outcome-pill outcome-${entry.outcome}`}>
                          {entry.outcome}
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

      {selected && selectedParsed && selectedAcc ? (
        <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label={t.navLogs}>
          <div className="modal-card log-detail-modal">
            <h2>{locale === "zh" ? "审计执行详情" : "Audit Log Details"}</h2>
            <p className="hint-text">{selectedAcc.detail}</p>

            <div className="log-detail-grid">
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "执行时间" : "Timestamp"}</span>
                <span className="tabular">{formatFullDateTime(selected.createdAt)}</span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "目标账号" : "Account"}</span>
                <span>{selectedAcc.alias}</span>
              </div>
              <div className="log-detail-item">
                <span className="log-detail-label">{locale === "zh" ? "动作 / 结果" : "Action / Outcome"}</span>
                <span className="tabular">
                  {formatActionLabel(selected.action, locale)} · {selected.outcome}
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
                    ? `${selected.remainingPercent.toFixed(1)}%`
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
