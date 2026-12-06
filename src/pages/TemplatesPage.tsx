import { MESSAGES, type Locale } from "../lib/i18n";
import type { AppSettings, DashboardSnapshot } from "../types";

export interface TemplatesPageProps {
  snapshot: DashboardSnapshot;
  locale: Locale;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
}

export function TemplatesPage({ snapshot, locale, onUpdateSettings }: TemplatesPageProps) {
  const t = MESSAGES[locale];
  const { settings } = snapshot;

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navTemplates}</h1>
          <p className="hint-text">
            {locale === "zh"
              ? "配置全局 Dry-Run 安全演练锁、自动触发保护与内置策略模板说明。"
              : "Configure global safety switches and strategy templates."}
          </p>
        </div>
      </header>

      <div className="panel-card" style={{ marginBottom: 16 }}>
        <label className="check-row">
          <input
            type="checkbox"
            checked={settings.dryRun}
            onChange={(e) => void onUpdateSettings({ ...settings, dryRun: e.target.checked })}
          />
          <span>
            <strong>{t.dryRunActive}</strong> —{" "}
            {locale === "zh"
              ? "开启后仅记录模拟唤醒与沙盒命令行，不实际向 Agent 发消息；核验无误后可关闭。"
              : "Simulates triggers without sending prompts to live CLI sessions."}
          </span>
        </label>
      </div>

      <div className="cards-grid">
        <div className="panel-card">
          <h3>{t.tplWorkday}</h3>
          <p className="hint-text">
            {locale === "zh"
              ? "在工作日设定时间段内，一旦 5h 窗口恢复就绪立即唤醒，避开凌晨无人时段白耗周期。"
              : "Activates ready 5h rolling windows during workday hours."}
          </p>
        </div>
        <div className="panel-card">
          <h3>{t.tplAlways}</h3>
          <p className="hint-text">
            {locale === "zh"
              ? "24 小时全天候一旦窗口到期即刻滚动点亮，适合自动化批处理高强度工作流。"
              : "Rolls windows continuously 24/7 whenever idle."}
          </p>
        </div>
        <div className="panel-card">
          <h3>{t.tplScheduled}</h3>
          <p className="hint-text">
            {locale === "zh"
              ? "按账号内配置的每日固定时刻（如 08:00、13:30）定点检测并触发激活。"
              : "Triggers at explicit daily HH:MM checkpoints."}
          </p>
        </div>
        <div className="panel-card">
          <h3>{t.tplNotifyOnly}</h3>
          <p className="hint-text">
            {locale === "zh"
              ? "仅监听本地到期与官网 Reset 公告并弹出系统通知，xAI Grok 默认锁定此模式。"
              : "Sends desktop alerts without invoking CLI prompts (required for Grok)."}
          </p>
        </div>
      </div>
    </div>
  );
}
