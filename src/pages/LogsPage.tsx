import { MESSAGES, type Locale } from "../lib/i18n";
import type { AuditLogEntry } from "../types";

export interface LogsPageProps {
  logs: AuditLogEntry[];
  locale: Locale;
}

function formatTokens(entry: AuditLogEntry): string {
  const parts: string[] = [];
  if (entry.inputTokens !== null || entry.outputTokens !== null) {
    parts.push(`in:${entry.inputTokens ?? 0} / out:${entry.outputTokens ?? 0}`);
  }
  if (entry.totalTokens !== null) {
    parts.push(`total:${entry.totalTokens}`);
  }
  if (entry.costUsd !== null) {
    parts.push(`$${entry.costUsd.toFixed(4)}`);
  }
  if (entry.remainingPercent !== null) {
    parts.push(`${entry.remainingPercent.toFixed(1)}%`);
  }
  return parts.length > 0 ? parts.join(" · ") : "—";
}

export function LogsPage({ logs, locale }: LogsPageProps) {
  const t = MESSAGES[locale];

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navLogs}</h1>
        </div>
      </header>

      <div className="panel-card">
        {logs.length === 0 ? (
          <p className="hint-text">{t.noLogsYet}</p>
        ) : (
          <table className="data-table">
            <thead>
              <tr>
                <th>{locale === "zh" ? "时间" : "Time"}</th>
                <th>{locale === "zh" ? "厂商" : "Provider"}</th>
                <th>{locale === "zh" ? "动作" : "Action"}</th>
                <th>{locale === "zh" ? "发送消息" : "Prompt"}</th>
                <th>{locale === "zh" ? "Token 与余量" : "Tokens & Quota"}</th>
                <th>{locale === "zh" ? "结果" : "Outcome"}</th>
                <th>{locale === "zh" ? "详情" : "Message"}</th>
              </tr>
            </thead>
            <tbody>
              {logs.map((entry) => (
                <tr key={entry.id}>
                  <td className="tabular">{new Date(entry.createdAt).toLocaleString()}</td>
                  <td>{entry.providerId}</td>
                  <td className="tabular">{entry.action}</td>
                  <td className="tabular">
                    {entry.sentPrompt ? (
                      <code className="code-chip">{entry.sentPrompt}</code>
                    ) : (
                      "—"
                    )}
                  </td>
                  <td className="tabular">{formatTokens(entry)}</td>
                  <td>{entry.outcome}</td>
                  <td>{entry.message}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </div>
  );
}
