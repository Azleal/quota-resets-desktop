import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { MarkdownNotes } from "./MarkdownNotes";
import { WEBSITE_BASE_URL } from "../lib/constants";
import { buildFeedbackIssueUrl, buildSanitizedDiagnostics } from "../lib/diagnostics";
import { formatErrorMessage, formatLocalShortTime } from "../lib/format";
import { MESSAGES, formatBytes, type Locale } from "../lib/i18n";
import { isTauriRuntime } from "../lib/tauri";
import { hasPendingUpdate, type AppUpdateState } from "../lib/updater";
import type { AppSettings, DashboardSnapshot, DoctorCheckItem } from "../types";

export interface AboutSettingsTabProps {
  snapshot: DashboardSnapshot;
  locale: Locale;
  updateState: AppUpdateState;
  prefError: string | null;
  onQuickPreference: (patch: Partial<AppSettings>) => Promise<void>;
  onOpenWebsite: () => void;
  onOpenReleases?: () => void;
  onOpenIssues?: (url: string) => void;
  onRunDoctor?: () => Promise<DoctorCheckItem[]>;
  onNotify?: (msg: string) => void;
  onCheckUpdate?: () => void;
  onOpenUpdateModal?: () => void;
  onRelaunchUpdate?: () => void;
}

export function AboutSettingsTab({
  snapshot,
  locale,
  updateState,
  prefError,
  onQuickPreference,
  onOpenWebsite,
  onOpenReleases,
  onOpenIssues,
  onRunDoctor,
  onNotify,
  onCheckUpdate,
  onOpenUpdateModal,
  onRelaunchUpdate,
}: AboutSettingsTabProps) {
  const t = MESSAGES[locale];
  const hasUpgrade = hasPendingUpdate(updateState);
  const [appVersion, setAppVersion] = useState("--");
  const [doctorItems, setDoctorItems] = useState<DoctorCheckItem[] | null>(null);
  const [doctorBusy, setDoctorBusy] = useState(false);
  const [doctorError, setDoctorError] = useState<string | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    void getVersion()
      .then((ver) => {
        if (ver) setAppVersion(ver);
      })
      .catch(() => undefined);
  }, []);

  const getDiagnosticsText = () =>
    buildSanitizedDiagnostics({
      appVersion,
      platform: typeof navigator !== "undefined" ? navigator.platform : "unknown",
      snapshot,
      updateState,
    });

  return (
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
              ? ` · ${locale === "zh" ? "上次检查" : "Checked"} ${formatLocalShortTime(updateState.lastCheckedAt, locale)}`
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
                .catch((err) => setDoctorError(formatErrorMessage(err)))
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
              const text = getDiagnosticsText();
              if (typeof navigator !== "undefined" && navigator.clipboard) {
                void navigator.clipboard
                  .writeText(text)
                  .then(() => onNotify?.(t.diagnosticsCopiedToast))
                  .catch(() =>
                    onNotify?.(
                      locale === "zh"
                        ? "复制失败，请检查系统剪贴板权限"
                        : "Copy failed; check clipboard permissions",
                    ),
                  );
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
                onOpenIssues(
                  buildFeedbackIssueUrl({
                    appVersion: appVersion === "--" ? undefined : appVersion,
                    diagnostics: getDiagnosticsText(),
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
              onClick={() => void onQuickPreference({ telemetryEnabled: enabledVal })}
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
  );
}
