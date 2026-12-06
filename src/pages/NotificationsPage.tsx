import { useEffect, useState } from "react";
import { MESSAGES, type Locale } from "../lib/i18n";
import type { AppSettings, DashboardSnapshot } from "../types";

export interface NotificationsPageProps {
  snapshot: DashboardSnapshot;
  locale: Locale;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
  onTestWebhook: (url: string) => Promise<string>;
  onSyncNow: () => void;
}

export function NotificationsPage({
  snapshot,
  locale,
  onUpdateSettings,
  onTestWebhook,
  onSyncNow,
}: NotificationsPageProps) {
  const t = MESSAGES[locale];
  const [pulseUrl, setPulseUrl] = useState(snapshot.settings.pulseUrl);
  const [rssUrl, setRssUrl] = useState(snapshot.settings.rssUrl);
  const [pollIntervalSeconds, setPollIntervalSeconds] = useState(
    snapshot.settings.pollIntervalSeconds,
  );
  const [probeIntervalSeconds, setProbeIntervalSeconds] = useState(
    snapshot.settings.probeIntervalSeconds,
  );
  const [useRssFallback, setUseRssFallback] = useState(snapshot.settings.useRssFallback);
  const [osNotifications, setOsNotifications] = useState(snapshot.settings.osNotifications);
  const [webhookUrl, setWebhookUrl] = useState(snapshot.settings.webhookUrl);
  const [feedback, setFeedback] = useState<string | null>(null);

  useEffect(() => {
    setPulseUrl(snapshot.settings.pulseUrl);
    setRssUrl(snapshot.settings.rssUrl);
    setPollIntervalSeconds(snapshot.settings.pollIntervalSeconds);
    setProbeIntervalSeconds(snapshot.settings.probeIntervalSeconds);
    setUseRssFallback(snapshot.settings.useRssFallback);
    setOsNotifications(snapshot.settings.osNotifications);
    setWebhookUrl(snapshot.settings.webhookUrl);
  }, [snapshot.settings]);

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    try {
      // 仅合并同步与通知字段到最新 settings，避免覆盖 dryRun / locale / globalMode
      await onUpdateSettings({
        ...snapshot.settings,
        pulseUrl,
        rssUrl,
        pollIntervalSeconds,
        probeIntervalSeconds,
        useRssFallback,
        osNotifications,
        webhookUrl,
      });
      setFeedback(locale === "zh" ? "设置已保存" : "Settings saved");
    } catch (err) {
      setFeedback(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleTest() {
    try {
      const res = await onTestWebhook(webhookUrl);
      setFeedback(res);
    } catch (err) {
      setFeedback(err instanceof Error ? err.message : String(err));
    }
  }

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navNotifications}</h1>
          <p className="hint-text">
            {locale === "zh"
              ? "桌面端通过 ETag/304 轻量订阅官方 Reset 更新时间，个人状态永不上传服务端。"
              : "Polls official reset timestamps using ETag/304; personal states remain local."}
          </p>
        </div>
        <button type="button" className="pill-btn" onClick={onSyncNow}>
          {t.syncNowBtn}
        </button>
      </header>

      <form className="panel-card" onSubmit={handleSave}>
        <div className="form-grid">
          <label className="field-label">
            <span>{locale === "zh" ? "轻量脉冲接口 (pulse.json)" : "Pulse JSON Endpoint"}</span>
            <input
              className="field-input"
              value={pulseUrl}
              onChange={(e) => setPulseUrl(e.target.value)}
            />
          </label>
          <label className="field-label">
            <span>{locale === "zh" ? "兼容 RSS 源 (rss.xml)" : "RSS Fallback Endpoint"}</span>
            <input
              className="field-input"
              value={rssUrl}
              onChange={(e) => setRssUrl(e.target.value)}
            />
          </label>
        </div>

        <div className="form-grid" style={{ marginTop: 10 }}>
          <label className="field-label">
            <span>{locale === "zh" ? "同步间隔（秒，60–3600）" : "Pulse Poll Interval (sec)"}</span>
            <input
              type="number"
              min={60}
              max={3600}
              className="field-input"
              value={pollIntervalSeconds}
              onChange={(e) => setPollIntervalSeconds(Number(e.target.value) || 180)}
            />
          </label>
          <label className="field-label">
            <span>
              {locale === "zh" ? "CLI /usage 轮询间隔（秒，30–3600）" : "CLI /usage Probe Interval (sec)"}
            </span>
            <input
              type="number"
              min={30}
              max={3600}
              className="field-input"
              value={probeIntervalSeconds}
              onChange={(e) => setProbeIntervalSeconds(Number(e.target.value) || 60)}
            />
          </label>
          <label className="field-label">
            <span>{locale === "zh" ? "手机/IM Webhook（可选）" : "User Webhook (Optional)"}</span>
            <input
              className="field-input"
              value={webhookUrl}
              onChange={(e) => setWebhookUrl(e.target.value)}
              placeholder="https://api.day.app/<key>/ 或 Slack/Discord Webhook"
            />
          </label>
        </div>

        <label className="check-row" style={{ marginTop: 12 }}>
          <input
            type="checkbox"
            checked={useRssFallback}
            onChange={(e) => setUseRssFallback(e.target.checked)}
          />
          <span>{locale === "zh" ? "改用 RSS 协议拉取官方 Reset 时间" : "Use RSS feed instead of pulse.json"}</span>
        </label>

        <label className="check-row" style={{ marginTop: 8 }}>
          <input
            type="checkbox"
            checked={osNotifications}
            onChange={(e) => setOsNotifications(e.target.checked)}
          />
          <span>{locale === "zh" ? "启用 macOS / Windows 系统桌面通知" : "Enable OS native notifications"}</span>
        </label>

        {feedback ? <p className="hint-text" style={{ marginTop: 10 }}>{feedback}</p> : null}

        <div className="modal-actions">
          <button type="button" className="pill-btn" onClick={() => void handleTest()}>
            {t.testWebhookBtn}
          </button>
          <button type="submit" className="primary-btn">
            {t.saveBtn}
          </button>
        </div>
      </form>
    </div>
  );
}
