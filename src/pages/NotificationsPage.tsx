import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { MarkdownNotes } from "../components/MarkdownNotes";
import { WEBSITE_BASE_URL } from "../lib/constants";
import { buildFeedbackIssueUrl, buildSanitizedDiagnostics } from "../lib/diagnostics";
import { MESSAGES, formatBytes, localizeBackendText, type Locale } from "../lib/i18n";
import { isTauriRuntime } from "../lib/tauri";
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
  onNotify,
  onCheckUpdate,
  onOpenUpdateModal,
  onRelaunchUpdate,
}: NotificationsPageProps) {
  const t = MESSAGES[locale];
  const hasUpgrade = hasPendingUpdate(updateState);
  const [section, setSection] = useState<SettingsSection>("alerts");
  const [appVersion, setAppVersion] = useState("--");
  const [probeIntervalInput, setProbeIntervalInput] = useState(
    String(snapshot.settings.probeIntervalSeconds),
  );
  const [osNotifications, setOsNotifications] = useState(snapshot.settings.osNotifications);
  const [webhookUrl, setWebhookUrl] = useState(snapshot.settings.webhookUrl);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [prefError, setPrefError] = useState<string | null>(null);
  const [doctorItems, setDoctorItems] = useState<DoctorCheckItem[] | null>(null);
  const [doctorBusy, setDoctorBusy] = useState(false);
  const [doctorError, setDoctorError] = useState<string | null>(null);

  useEffect(() => {
    setProbeIntervalInput(String(snapshot.settings.probeIntervalSeconds));
    setOsNotifications(snapshot.settings.osNotifications);
    setWebhookUrl(snapshot.settings.webhookUrl);
  }, [
    snapshot.settings.probeIntervalSeconds,
    snapshot.settings.osNotifications,
    snapshot.settings.webhookUrl,
  ]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void getVersion()
      .then((ver) => {
        if (ver) setAppVersion(ver);
      })
      .catch(() => undefined);
  }, []);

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
    try {
      await onUpdateSettings({
        ...snapshot.settings,
        probeIntervalSeconds: parsedInterval,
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

  const subtitleText =
    section === "alerts"
      ? locale === "zh"
        ? "额度实时数据由本地官方 CLI /usage 探针获取；官网 Reset 通过 WebSocket 实时推送（断线每 5 分钟 ±10s 兜底），收到后立即核验开窗。"
        : "Quotas are probed via local official CLI /usage; official resets push live over WebSocket (5m ±10s fallback poll) and trigger immediate verification."
      : section === "preferences"
        ? locale === "zh"
          ? "调整界面主题与显示语言。"
          : "Customize appearance theme and interface language."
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
        <div className="panel-card settings-pref-card">
          <div className="settings-pref-row">
            <div>
              <div className="settings-pref-title">{t.appName}</div>
              <div className="hint-text">
                {hasUpgrade && updateState.info
                  ? locale === "zh"
                    ? `发现新版本 v${updateState.info.version}`
                    : `Update available: v${updateState.info.version}`
                  : updateState.status === "up_to_date"
                    ? locale === "zh"
                      ? `当前已是最新版本 (v${appVersion})`
                      : `Up to date (v${appVersion})`
                    : t.appSubtitle}
                {updateState.lastCheckedAt
                  ? ` · ${locale === "zh" ? "上次检查" : "Checked"} ${updateState.lastCheckedAt.slice(11, 16)} UTC`
                  : ""}
              </div>
            </div>
            <div className="btn-row">
              <span className="tier-badge tabular">v{appVersion}</span>
              {updateState.status === "ready_to_restart" && onRelaunchUpdate ? (
                <button type="button" className="primary-btn compact" onClick={onRelaunchUpdate}>
                  <span className="update-red-dot" aria-hidden="true" />
                  <span>{t.restartToUpdateBtn}</span>
                </button>
              ) : (updateState.status === "available" ||
                  (updateState.status === "error" && updateState.info)) &&
                onOpenUpdateModal ? (
                <button type="button" className="primary-btn compact" onClick={onOpenUpdateModal}>
                  <span className="update-red-dot" aria-hidden="true" />
                  <span>{t.downloadAndUpdateBtn}</span>
                </button>
              ) : onCheckUpdate ? (
                <button
                  type="button"
                  className="pill-btn compact"
                  disabled={updateState.status === "checking" || updateState.status === "downloading"}
                  onClick={onCheckUpdate}
                >
                  {updateState.status === "checking"
                    ? t.checkingUpdateBtn
                    : updateState.status === "downloading"
                      ? updateState.totalBytes && updateState.progressPct !== null
                        ? `${t.downloadingUpdateBtn} ${updateState.progressPct}%`
                        : `${t.downloadingUpdateBtn} (${formatBytes(updateState.downloadedBytes)})`
                      : t.checkUpdateBtn}
                </button>
              ) : null}
            </div>
          </div>

          {updateState.error && !updateState.info ? (
            <div className="error-box error-box-my" role="alert">
              {updateState.error}
            </div>
          ) : null}

          {updateState.info &&
          (updateState.status === "available" ||
            updateState.status === "downloading" ||
            updateState.status === "ready_to_restart" ||
            updateState.status === "error") ? (
            <div className="about-update-card" role="region" aria-label={t.updateDetailsLabel}>
              <div className="about-update-head">
                <div>
                  <div className="settings-pref-title">
                    {t.newVersionPrefix}: v{updateState.info.version}
                  </div>
                  <div className="hint-text tabular">
                    {locale === "zh"
                      ? `当前 v${updateState.info.currentVersion}${updateState.info.date ? ` · 发布于 ${updateState.info.date.slice(0, 10)}` : ""}`
                      : `Current v${updateState.info.currentVersion}${updateState.info.date ? ` · Released ${updateState.info.date.slice(0, 10)}` : ""}`}
                  </div>
                </div>
                <span className="tier-badge tabular">v{updateState.info.version}</span>
              </div>
              {updateState.info.body ? (
                <div className="log-detail-block block-mt-10">
                  <div className="log-detail-label">{t.updateDetailsLabel}</div>
                  <div className="log-detail-pre update-notes-md">
                    <MarkdownNotes content={updateState.info.body} />
                  </div>
                </div>
              ) : null}
              {updateState.error ? (
                <div className="error-box block-mt-10" role="alert">
                  {updateState.error}
                </div>
              ) : null}
              {updateState.status === "downloading" || updateState.status === "ready_to_restart" ? (
                <div className="update-progress-wrap block-mt-10">
                  <div className="template-select-head">
                    <span className="hint-text">
                      {updateState.status === "ready_to_restart"
                        ? locale === "zh"
                          ? "安装包校验完成，重启即可生效"
                          : "Update verified and ready to install"
                        : updateState.totalBytes && updateState.progressPct !== null
                          ? `${t.downloadingUpdateBtn} ${updateState.progressPct}%`
                          : `${t.downloadingUpdateBtn} (${formatBytes(updateState.downloadedBytes)})`}
                    </span>
                    {updateState.totalBytes ? (
                      <span className="table-sub-muted tabular">
                        {formatBytes(updateState.downloadedBytes)} /{" "}
                        {formatBytes(updateState.totalBytes)}
                      </span>
                    ) : null}
                  </div>
                  <div className="update-progress-track" aria-hidden="true">
                    <div
                      className={`update-progress-fill ${updateState.status === "downloading" && !(updateState.totalBytes && updateState.progressPct !== null) ? "indeterminate" : ""}`}
                      style={{
                        width:
                          updateState.status === "ready_to_restart"
                            ? "100%"
                            : updateState.totalBytes && updateState.progressPct !== null
                              ? `${updateState.progressPct}%`
                              : "42%",
                      }}
                    />
                  </div>
                </div>
              ) : null}
            </div>
          ) : null}

          <div className="settings-pref-row">
            <div>
              <div className="settings-pref-title">
                {locale === "zh" ? "官方网站与版本发布" : "Official Website & Releases"}
              </div>
              <div className="hint-text">{WEBSITE_BASE_URL}</div>
            </div>
            <div className="btn-row">
              {onOpenReleases ? (
                <button type="button" className="pill-btn compact" onClick={onOpenReleases}>
                  {t.openReleasesBtn}
                </button>
              ) : null}
              <button type="button" className="pill-btn compact" onClick={onOpenWebsite}>
                {t.openWebsite}
              </button>
            </div>
          </div>

          {onRunDoctor ? (
            <div className="settings-pref-row doctor-row">
              <div className="doctor-main">
                <div className="settings-pref-title">
                  {locale === "zh" ? "环境与网络自检" : "Environment Diagnostics"}
                </div>
                <div className="hint-text">
                  {locale === "zh"
                    ? "检测本地 CLI 安装状态以及官网与 GitHub 更新源连通性。"
                    : "Verify local CLI availability and reachability to website and GitHub Releases."}
                </div>
                {doctorError ? (
                  <div className="error-box block-mt-10" role="alert">
                    {doctorError}
                  </div>
                ) : null}
                {doctorItems ? (
                  <div className="doctor-list block-mt-10">
                    {doctorItems.map((item) => (
                      <div key={item.id} className="doctor-item">
                        <span className={`doctor-dot status-${item.status}`} aria-hidden="true" />
                        <span className="doctor-label">{item.label}</span>
                        <span className="hint-text tabular">
                          {item.detail}
                          {item.latencyMs !== null ? ` · ${item.latencyMs}ms` : ""}
                        </span>
                      </div>
                    ))}
                  </div>
                ) : null}
              </div>
              <button
                type="button"
                className="pill-btn compact"
                disabled={doctorBusy}
                onClick={() => {
                  setDoctorBusy(true);
                  setDoctorError(null);
                  void onRunDoctor()
                    .then((res) => setDoctorItems(res))
                    .catch((err) =>
                      setDoctorError(err instanceof Error ? err.message : String(err)),
                    )
                    .finally(() => setDoctorBusy(false));
                }}
              >
                {doctorBusy
                  ? locale === "zh"
                    ? "检测中..."
                    : "Checking..."
                  : locale === "zh"
                    ? "运行自检"
                    : "Run Doctor"}
              </button>
            </div>
          ) : null}

          <div className="settings-pref-row">
            <div>
              <div className="settings-pref-title">{t.feedbackRowTitle}</div>
              <div className="hint-text">{t.feedbackRowDesc}</div>
            </div>
            <div className="btn-row">
              <button
                type="button"
                className="pill-btn compact"
                onClick={() => {
                  const text = buildSanitizedDiagnostics({
                    appVersion,
                    platform:
                      typeof navigator !== "undefined" ? navigator.platform : "unknown",
                    snapshot,
                    updateState,
                  });
                  if (typeof navigator !== "undefined" && navigator.clipboard) {
                    void navigator.clipboard
                      .writeText(text)
                      .then(() => onNotify?.(t.diagnosticsCopiedToast))
                      .catch(() => undefined);
                  }
                }}
              >
                {t.copyDiagnosticsBtn}
              </button>
              {onOpenIssues ? (
                <button
                  type="button"
                  className="pill-btn compact"
                  onClick={() => {
                    const diagnostics = buildSanitizedDiagnostics({
                      appVersion,
                      platform:
                        typeof navigator !== "undefined" ? navigator.platform : "unknown",
                      snapshot,
                      updateState,
                    });
                    onOpenIssues(
                      buildFeedbackIssueUrl({
                        appVersion: appVersion === "--" ? undefined : appVersion,
                        diagnostics,
                      }),
                    );
                  }}
                >
                  {t.openIssuesBtn}
                </button>
              ) : null}
            </div>
          </div>

          <div className="settings-pref-row" role="group" aria-label={t.telemetryTitle}>
            <div>
              <div className="settings-pref-title">{t.telemetryTitle}</div>
              <div className="hint-text">{t.telemetryDesc}</div>
            </div>
            <div className="btn-row">
              {([true, false] as const).map((enabledVal) => (
                <button
                  key={String(enabledVal)}
                  type="button"
                  aria-pressed={snapshot.settings.telemetryEnabled === enabledVal}
                  className={`pill-btn compact ${snapshot.settings.telemetryEnabled === enabledVal ? "active" : ""}`}
                  onClick={() => void handleQuickPreference({ telemetryEnabled: enabledVal })}
                >
                  {enabledVal ? t.telemetryOnLabel : t.telemetryOffLabel}
                </button>
              ))}
            </div>
          </div>

          {prefError ? (
            <div className="error-box block-mt-10" role="alert">
              {prefError}
            </div>
          ) : null}

          <div className="settings-pref-foot">
            <p className="hint-text">{t.zeroCustodyNote}</p>
          </div>
        </div>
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

          <div className="settings-pref-row settings-pref-row-last">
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
