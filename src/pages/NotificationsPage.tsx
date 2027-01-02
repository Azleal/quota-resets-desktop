import { useEffect, useState } from "react";
import { AboutSettingsTab } from "../components/AboutSettingsTab";
import { MESSAGES, localizeBackendText, type Locale } from "../lib/i18n";
import { isValidHhmm } from "../lib/templateUtils";
import { INITIAL_UPDATE_STATE, hasPendingUpdate, type AppUpdateState } from "../lib/updater";
import type { AppSettings, DashboardSnapshot, DoctorCheckItem } from "../types";

export interface NotificationsPageProps {
  snapshot: DashboardSnapshot;
  locale: Locale;
  updateState?: AppUpdateState;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
  onTestWebhook: (url: string) => Promise<string>;
  onOpenWebsite: () => void;
  onOpenReleases?: () => void;
  onOpenIssues?: (url: string) => void;
  onRunDoctor?: () => Promise<DoctorCheckItem[]>;
  onGetAutostart?: () => Promise<boolean>;
  onSetAutostart?: (enabled: boolean) => Promise<boolean>;
  onNotify?: (msg: string) => void;
  onCheckUpdate?: () => void;
  onOpenUpdateModal?: () => void;
  onRelaunchUpdate?: () => void;
}

type SettingsSection = "alerts" | "preferences" | "about";

export function NotificationsPage({
  snapshot,
  locale,
  updateState = INITIAL_UPDATE_STATE,
  onUpdateSettings,
  onTestWebhook,
  onOpenWebsite,
  onOpenReleases,
  onOpenIssues,
  onRunDoctor,
  onGetAutostart,
  onSetAutostart,
  onNotify,
  onCheckUpdate,
  onOpenUpdateModal,
  onRelaunchUpdate,
}: NotificationsPageProps) {
  const t = MESSAGES[locale];
  const hasUpgrade = hasPendingUpdate(updateState);
  const [section, setSection] = useState<SettingsSection>("alerts");
  const [probeIntervalInput, setProbeIntervalInput] = useState(
    String(snapshot.settings.probeIntervalSeconds),
  );
  const [osNotifications, setOsNotifications] = useState(snapshot.settings.osNotifications);
  const [webhookUrl, setWebhookUrl] = useState(snapshot.settings.webhookUrl);
  const [notifyOnCritical, setNotifyOnCritical] = useState(
    snapshot.settings.notifyOnCritical ?? true,
  );
  const [notifyOnPulseReset, setNotifyOnPulseReset] = useState(
    snapshot.settings.notifyOnPulseReset ?? true,
  );
  const [notifyOnWarmup, setNotifyOnWarmup] = useState(snapshot.settings.notifyOnWarmup ?? true);
  const [quietHoursEnabled, setQuietHoursEnabled] = useState(
    snapshot.settings.quietHoursEnabled ?? false,
  );
  const [quietHoursStart, setQuietHoursStart] = useState(
    snapshot.settings.quietHoursStart ?? "23:00",
  );
  const [quietHoursEnd, setQuietHoursEnd] = useState(
    snapshot.settings.quietHoursEnd ?? "08:00",
  );
  const [feedback, setFeedback] = useState<string | null>(null);
  const [prefError, setPrefError] = useState<string | null>(null);
  const [autostartEnabled, setAutostartEnabled] = useState<boolean | null>(null);
  const [autostartBusy, setAutostartBusy] = useState(false);

  useEffect(() => {
    if (!onGetAutostart) return;
    let cancelled = false;
    void onGetAutostart()
      .then((enabled) => {
        if (!cancelled) setAutostartEnabled(Boolean(enabled));
      })
      .catch(() => {
        if (!cancelled) setAutostartEnabled(false);
      });
    return () => {
      cancelled = true;
    };
  }, [onGetAutostart]);

  useEffect(() => {
    setProbeIntervalInput(String(snapshot.settings.probeIntervalSeconds));
    setOsNotifications(snapshot.settings.osNotifications);
    setWebhookUrl(snapshot.settings.webhookUrl);
    setNotifyOnCritical(snapshot.settings.notifyOnCritical ?? true);
    setNotifyOnPulseReset(snapshot.settings.notifyOnPulseReset ?? true);
    setNotifyOnWarmup(snapshot.settings.notifyOnWarmup ?? true);
    setQuietHoursEnabled(snapshot.settings.quietHoursEnabled ?? false);
    setQuietHoursStart(snapshot.settings.quietHoursStart ?? "23:00");
    setQuietHoursEnd(snapshot.settings.quietHoursEnd ?? "08:00");
  }, [
    snapshot.settings.probeIntervalSeconds,
    snapshot.settings.osNotifications,
    snapshot.settings.webhookUrl,
    snapshot.settings.notifyOnCritical,
    snapshot.settings.notifyOnPulseReset,
    snapshot.settings.notifyOnWarmup,
    snapshot.settings.quietHoursEnabled,
    snapshot.settings.quietHoursStart,
    snapshot.settings.quietHoursEnd,
  ]);

  async function handleSave(e: React.FormEvent) {
    e.preventDefault();
    const parsedInterval = Number(probeIntervalInput.trim());
    if (
      !Number.isInteger(parsedInterval) ||
      parsedInterval < 30 ||
      parsedInterval > 3600
    ) {
      setFeedback(t.invalidProbeIntervalErr);
      return;
    }
    if (quietHoursEnabled && (!isValidHhmm(quietHoursStart) || !isValidHhmm(quietHoursEnd))) {
      setFeedback(t.invalidHhmmErr);
      return;
    }
    try {
      await onUpdateSettings({
        ...snapshot.settings,
        probeIntervalSeconds: parsedInterval,
        osNotifications,
        webhookUrl,
        notifyOnCritical,
        notifyOnPulseReset,
        notifyOnWarmup,
        quietHoursEnabled,
        quietHoursStart,
        quietHoursEnd,
      });
      setFeedback(locale === "zh" ? "设置已保存" : "Settings saved");
    } catch (err) {
      setFeedback(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleTest() {
    try {
      const res = await onTestWebhook(webhookUrl);
      setFeedback(localizeBackendText(res, locale) ?? res);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setFeedback(localizeBackendText(msg, locale) ?? msg);
    }
  }

  async function handleQuickPreference(patch: Partial<AppSettings>) {
    setPrefError(null);
    try {
      await onUpdateSettings({
        ...snapshot.settings,
        ...patch,
      });
    } catch (err) {
      setPrefError(err instanceof Error ? err.message : String(err));
    }
  }

  async function handleToggleAutostart(nextEnabled: boolean) {
    if (!onSetAutostart) return;
    setPrefError(null);
    setAutostartBusy(true);
    try {
      const actual = await onSetAutostart(nextEnabled);
      setAutostartEnabled(Boolean(actual));
    } catch (err) {
      setPrefError(err instanceof Error ? err.message : String(err));
    } finally {
      setAutostartBusy(false);
    }
  }

  const subtitleText =
    section === "alerts"
      ? locale === "zh"
        ? "额度实时数据由本地官方 CLI /usage 探针获取；官网 Reset 通过 WebSocket 实时推送（断线每 5 分钟 ±10s 兜底），收到后立即核验开窗。"
        : "Quotas are probed via local official CLI /usage; official resets push live over WebSocket (5m ±10s fallback poll) and trigger immediate verification."
      : section === "preferences"
        ? locale === "zh"
          ? "调整界面主题、显示语言与开机启动行为。"
          : "Customize appearance theme, display language, and launch-at-login behavior."
        : locale === "zh"
          ? "版本信息、官方站点与安全零托管说明。"
          : "Version info, official site, and zero-custody architecture notes.";

  return (
    <div className="page-wrap">
      <header className="page-head">
        <div>
          <h1>{t.navSettings}</h1>
          <p className="hint-text">{subtitleText}</p>
        </div>
      </header>

      <div className="settings-tabs" role="tablist" aria-label={t.navSettings}>
        <button
          type="button"
          role="tab"
          aria-selected={section === "alerts"}
          className={`settings-tab ${section === "alerts" ? "active" : ""}`}
          onClick={() => setSection("alerts")}
        >
          {t.navSettingsAlerts}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={section === "preferences"}
          className={`settings-tab ${section === "preferences" ? "active" : ""}`}
          onClick={() => setSection("preferences")}
        >
          {t.navSettingsPrefs}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={section === "about"}
          className={`settings-tab ${section === "about" ? "active" : ""}`}
          onClick={() => setSection("about")}
        >
          <span>{t.navSettingsAbout}</span>
          {hasUpgrade ? (
            <span
              className="update-red-dot tab-update-dot"
              aria-hidden="true"
              data-testid="about-tab-update-dot"
            />
          ) : null}
        </button>
      </div>

      <div className="page-scroll-body">
        {section === "about" ? (
        <AboutSettingsTab
          snapshot={snapshot}
          locale={locale}
          updateState={updateState}
          prefError={prefError}
          onQuickPreference={handleQuickPreference}
          onOpenWebsite={onOpenWebsite}
          onOpenReleases={onOpenReleases}
          onOpenIssues={onOpenIssues}
          onRunDoctor={onRunDoctor}
          onNotify={onNotify}
          onCheckUpdate={onCheckUpdate}
          onOpenUpdateModal={onOpenUpdateModal}
          onRelaunchUpdate={onRelaunchUpdate}
        />
      ) : section === "preferences" ? (
        <div className="panel-card settings-pref-card">
          {prefError ? (
            <div className="error-box error-box-mb" role="alert">
              {prefError}
            </div>
          ) : null}
          <div className="settings-pref-row">
            <div>
              <div className="settings-pref-title">
                {locale === "zh" ? "界面主题" : "Appearance Theme"}
              </div>
              <div className="hint-text">
                {locale === "zh" ? "切换深色或浅色面板" : "Switch between Dark and Light modes"}
              </div>
            </div>
            <div className="btn-row">
              {(["dark", "light"] as const).map((themeVal) => (
                <button
                  key={themeVal}
                  type="button"
                  className={`pill-btn ${snapshot.settings.theme === themeVal ? "active" : ""}`}
                  onClick={() => void handleQuickPreference({ theme: themeVal })}
                >
                  {themeVal === "dark"
                    ? locale === "zh"
                      ? "深色"
                      : "Dark"
                    : locale === "zh"
                      ? "浅色"
                      : "Light"}
                </button>
              ))}
            </div>
          </div>

          <div className={`settings-pref-row ${onSetAutostart ? "" : "settings-pref-row-last"}`}>
            <div>
              <div className="settings-pref-title">
                {locale === "zh" ? "显示语言" : "Display Language"}
              </div>
              <div className="hint-text">
                {locale === "zh" ? "选择桌面界面语言" : "Choose UI language"}
              </div>
            </div>
            <div className="btn-row">
              {(
                [
                  ["zh", "中文"],
                  ["en", "English"],
                ] as const
              ).map(([locVal, label]) => (
                <button
                  key={locVal}
                  type="button"
                  className={`pill-btn ${snapshot.settings.locale === locVal ? "active" : ""}`}
                  onClick={() => void handleQuickPreference({ locale: locVal })}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {onSetAutostart ? (
            <div
              className="settings-pref-row settings-pref-row-last"
              role="group"
              aria-label={locale === "zh" ? "开机自动启动" : "Launch at Login"}
            >
              <div>
                <div className="settings-pref-title">
                  {locale === "zh" ? "开机自动启动" : "Launch at Login"}
                </div>
                <div className="hint-text">
                  {locale === "zh"
                    ? "登录系统后自动在托盘/菜单栏静默运行"
                    : "Start silently in the menu bar / system tray on login"}
                </div>
              </div>
              <div className="btn-row">
                {([true, false] as const).map((enabledVal) => (
                  <button
                    key={String(enabledVal)}
                    type="button"
                    disabled={autostartBusy || autostartEnabled === null}
                    aria-pressed={autostartEnabled === enabledVal}
                    className={`pill-btn ${autostartEnabled === enabledVal ? "active" : ""}`}
                    onClick={() => void handleToggleAutostart(enabledVal)}
                  >
                    {enabledVal
                      ? locale === "zh"
                        ? "开启"
                        : "On"
                      : locale === "zh"
                        ? "关闭"
                        : "Off"}
                  </button>
                ))}
              </div>
            </div>
          ) : null}
        </div>
      ) : (
        <form className="panel-card" noValidate onSubmit={(e) => void handleSave(e)}>
          <div className="form-grid">
            <label className="field-label">
              <span>
                {locale === "zh"
                  ? "本地 CLI /usage 探测间隔（秒，30–3600）"
                  : "Local CLI /usage Probe Interval (sec, 30–3600)"}
              </span>
              <input
                type="number"
                min={30}
                max={3600}
                className="field-input"
                value={probeIntervalInput}
                onChange={(e) => setProbeIntervalInput(e.target.value)}
              />
            </label>
            <label className="field-label">
              <span>{locale === "zh" ? "个人 IM / 手机 Webhook（可选）" : "Personal Webhook (Optional)"}</span>
              <input
                className="field-input"
                value={webhookUrl}
                onChange={(e) => setWebhookUrl(e.target.value)}
                placeholder={
                  locale === "zh"
                    ? "https://api.day.app/<key>/ 或 Slack/Discord Webhook"
                    : "https://api.day.app/<key>/ or Slack/Discord Webhook"
                }
              />
            </label>
          </div>

          <label className="check-row block-mt-12">
            <input
              type="checkbox"
              checked={osNotifications}
              onChange={(e) => setOsNotifications(e.target.checked)}
            />
            <span>
              {locale === "zh"
                ? "启用 macOS / Windows 桌面原生提醒（窗口激活、限流熔断与需重新授权时通知）"
                : "Enable OS native desktop notifications"}
            </span>
          </label>

          <div className="notify-grid block-mt-12">
            <label className="check-row">
              <input
                type="checkbox"
                checked={notifyOnCritical}
                onChange={(e) => setNotifyOnCritical(e.target.checked)}
              />
              <span>
                {locale === "zh"
                  ? "异常告警（熔断 / 需重新授权）"
                  : "Critical alerts (breaker / re-auth)"}
              </span>
            </label>
            <label className="check-row">
              <input
                type="checkbox"
                checked={notifyOnPulseReset}
                onChange={(e) => setNotifyOnPulseReset(e.target.checked)}
              />
              <span>
                {locale === "zh" ? "官方全局 Reset 推送" : "Official global reset notices"}
              </span>
            </label>
            <label className="check-row">
              <input
                type="checkbox"
                checked={notifyOnWarmup}
                onChange={(e) => setNotifyOnWarmup(e.target.checked)}
              />
              <span>
                {locale === "zh" ? "常规自动唤醒成功" : "Routine warmup success"}
              </span>
            </label>
          </div>

          <div className="quiet-hours-row block-mt-12">
            <label className="check-row">
              <input
                type="checkbox"
                checked={quietHoursEnabled}
                onChange={(e) => setQuietHoursEnabled(e.target.checked)}
              />
              <span>
                {locale === "zh"
                  ? "免打扰时段（静默常规与 Reset 提醒，保留异常告警）"
                  : "Quiet hours (silence routine & reset alerts; keep critical)"}
              </span>
            </label>
            {quietHoursEnabled ? (
              <div className="btn-row">
                <input
                  className="field-input quiet-time-input"
                  aria-label={locale === "zh" ? "免打扰开始时间" : "Quiet hours start"}
                  value={quietHoursStart}
                  onChange={(e) => setQuietHoursStart(e.target.value)}
                  placeholder="23:00"
                />
                <span className="hint-text">—</span>
                <input
                  className="field-input quiet-time-input"
                  aria-label={locale === "zh" ? "免打扰结束时间" : "Quiet hours end"}
                  value={quietHoursEnd}
                  onChange={(e) => setQuietHoursEnd(e.target.value)}
                  placeholder="08:00"
                />
              </div>
            ) : null}
          </div>

          {feedback ? (
            <p className="hint-text" style={{ marginTop: 10 }}>
              {feedback}
            </p>
          ) : null}

          <div className="modal-actions">
            <button type="button" className="pill-btn" onClick={() => void handleTest()}>
              {t.testWebhookBtn}
            </button>
            <button type="submit" className="primary-btn">
              {t.saveBtn}
            </button>
          </div>
        </form>
      )}
      </div>
    </div>
  );
}
